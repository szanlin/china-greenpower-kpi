//! 窗口状态、导航与整体布局。

use std::rc::Rc;

use gpui_kit::component::theme::Theme;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, h_resizable,
    input::{Input, InputEvent, InputState},
    kbd::Kbd,
    resizable_panel,
    scroll::ScrollableElement as _,
    status_bar::StatusBar,
    tab::{Tab, TabBar},
    tag::Tag,
    v_flex, v_virtual_list, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _,
    Sizable as _, TitleBar, VirtualListScrollHandle,
};
use gpui_kit::prelude::*;
use gpui_kit::{div, px, size, AnyElement, Entity, FontWeight, Hsla, Pixels, SharedString, Window};

use crate::detail;
use crate::layout::LayoutMetrics;
use crate::model::{Metric, Region, Scene, SearchHit, Store};
use crate::province::{self, map_palette, MapData};
use crate::settings::{self, AppSettings};

/// 选中状态：区域 → 场景 → 指标。
#[derive(Clone, PartialEq, Eq)]
struct Selection {
    region_id: String,
    scene_key: String,
    metric_ix: Option<usize>,
}

pub struct Viewer {
    store: Store,
    /// 渲染期间从 cx.theme() 拷贝，供 helper 方法使用。
    theme: Theme,
    /// 只读快照：区域、每区域场景、每 (region, scene) 的指标。
    regions: Vec<Region>,
    /// 当前能源：`"pv"` 光伏 / `"wind"` 风电。
    energy: &'static str,
    scenes: Vec<(String, Vec<Scene>)>,
    metrics: Vec<(String, String, Vec<Metric>)>,
    sel: Option<Selection>,
    search: Entity<InputState>,
    hits: Vec<SearchHit>,
    #[allow(dead_code)]
    _sub: gpui_kit::Subscription,
    /// 全局 Ctrl+K 拦截器订阅，必须存活到窗口关闭。
    _shortcut_sub: gpui_kit::Subscription,
    /// 内嵌的简化省份地图（约 36 KB 二进制，启动解码一次）。
    map: Option<MapData>,
    /// 当前生效的外观设置（字体 / 字号）。
    settings: AppSettings,
    /// 设置面板是否展开。
    settings_open: bool,
    /// 系统可用字体（已排除 `.SystemUIFont` 并排序去重）。
    fonts: Vec<String>,
    /// 按搜索框过滤后的字体列表；首项恒为系统默认字体。
    filtered_fonts: Vec<String>,
    font_query: Entity<InputState>,
    #[allow(dead_code)]
    _font_sub: gpui_kit::Subscription,
    /// 字体虚拟列表每行尺寸（仅高度生效）。
    font_rows: Rc<Vec<gpui_kit::Size<Pixels>>>,
    font_scroll: VirtualListScrollHandle,
    /// 启动时配置的字体在本机缺失时的名称，用于面板内提示。
    missing_font: Option<String>,
}

impl Viewer {
    pub fn new(
        store: Store,
        settings: AppSettings,
        missing_font: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = settings.normalize();
        // 数据量小（28 区域 / 74 场景 / 86 指标），启动一次性预加载。
        let regions = store.regions().unwrap_or_default();
        let mut scenes = Vec::new();
        let mut metrics = Vec::new();
        for r in &regions {
            let sc = store.scenes(&r.id).unwrap_or_default();
            for s in &sc {
                metrics.push((
                    r.id.clone(),
                    s.key.clone(),
                    store.metrics(&r.id, &s.key).unwrap_or_default(),
                ));
            }
            scenes.push((r.id.clone(), sc));
        }

        // 默认选中 east/ultra（验收基准：准确率 ≥90%）。
        let sel = regions.iter().find(|r| r.id == "east").map(|r| Selection {
            region_id: r.id.clone(),
            scene_key: "ultra".into(),
            metric_ix: Some(0),
        });

        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索指标…")
                .clean_on_escape()
        });
        let sub = cx.subscribe_in(&search, window, |this, state, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                let q = state.read(cx).value().to_string();
                this.hits = if q.trim().is_empty() {
                    vec![]
                } else {
                    this.store.search(&q).unwrap_or_default()
                };
                cx.notify();
            }
        });
        // 全局按键拦截：在按键进入 keymap/焦点分发前处理，任何焦点状态下都生效。
        // - Ctrl+K：聚焦搜索框；
        // - Esc：设置面板展开时关闭面板（覆盖层规范：Esc 关最顶层）。
        // 订阅存入 Viewer，随实体释放自动注销。
        let viewer_for_key = cx.entity().downgrade();
        let search_for_key = search.clone();
        let _shortcut_sub = cx.intercept_keystrokes(move |event, window, cx| {
            let ks = &event.keystroke;
            if ks.modifiers.control
                && !ks.modifiers.alt
                && !ks.modifiers.shift
                && ks.key.eq_ignore_ascii_case("k")
            {
                search_for_key.update(cx, |input, cx| {
                    input.focus(window, cx);
                });
                window.refresh();
                cx.stop_propagation();
                return;
            }
            if ks.key.eq_ignore_ascii_case("escape") && !ks.modifiers.control && !ks.modifiers.alt {
                if let Some(viewer) = viewer_for_key.upgrade() {
                    let closed = viewer.update(cx, |this, cx| {
                        if this.settings_open {
                            this.settings_open = false;
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    });
                    if closed {
                        window.refresh();
                        cx.stop_propagation();
                    }
                }
            }
        });

        // 设置面板：可用字体列表 + 搜索框。
        let mut fonts: Vec<String> = cx
            .text_system()
            .all_font_names()
            .into_iter()
            .filter(|f| f != settings::SYSTEM_FONT)
            .collect();
        fonts.sort();
        fonts.dedup();
        let font_query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索字体…")
                .clean_on_escape()
        });
        let font_sub = cx.subscribe_in(&font_query, window, |this, state, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                let q = state.read(cx).value().to_string();
                this.rebuild_fonts(&q);
                cx.notify();
            }
        });

        let mut this = Self {
            store,
            theme: Theme::global(cx).clone(),
            regions,
            energy: "pv",
            scenes,
            metrics,
            sel,
            search,
            hits: vec![],
            _sub: sub,
            _shortcut_sub,
            map: province::embedded(),
            settings,
            settings_open: false,
            fonts,
            filtered_fonts: vec![],
            font_query,
            _font_sub: font_sub,
            font_rows: Rc::new(Vec::new()),
            font_scroll: VirtualListScrollHandle::new(),
            missing_font,
        };
        this.rebuild_fonts("");
        this
    }

    /// 当前窗口与主题对应的布局尺度。
    fn layout_metrics(&self, window: &Window) -> LayoutMetrics {
        LayoutMetrics::new(window, &self.theme)
    }

    /// 按查询过滤字体列表并重建虚拟列表行高；首项恒为系统默认字体。
    fn rebuild_fonts(&mut self, query: &str) {
        self.rebuild_fonts_for_scale(
            query,
            crate::layout::scale_for_font_size(self.settings.font_size),
        );
    }

    fn rebuild_fonts_for_scale(&mut self, query: &str, scale: f32) {
        let q = query.trim().to_lowercase();
        let mut list = Vec::with_capacity(self.fonts.len() + 1);
        list.push(settings::SYSTEM_FONT.to_string());
        list.extend(
            self.fonts
                .iter()
                .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
                .cloned(),
        );
        self.font_rows = Rc::new(vec![
            size(
                px(crate::layout::FONT_ROW_WIDTH * scale),
                px(crate::layout::SETTINGS_FONT_ROW_HEIGHT * scale),
            );
            list.len()
        ]);
        self.filtered_fonts = list;
    }

    /// 应用并持久化当前设置；主题全局更新后刷新所有窗口。
    fn apply_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = self.settings.clone().normalize();
        crate::theme::apply(
            cx,
            self.settings.dark_theme,
            &self.settings.font_family,
            self.settings.font_size,
        );
        self.settings.save();
        self.theme = cx.theme().clone();
        // 字号变化后虚拟列表行高必须同步重建，否则命中区与绘制错位。
        self.rebuild_fonts_for_scale(
            self.font_query.read(cx).value().as_str(),
            crate::layout::scale_for_font_size(self.settings.font_size),
        );
        cx.notify();
    }

    /// 读写显式 px 文字时按设置字号相对 16px 的基础尺度缩放。
    fn px_scaled(theme: &Theme, base: f32) -> Pixels {
        px(base * crate::layout::scale_for_font_size(theme.font_size.as_f32()))
    }

    fn energy_label(&self) -> &'static str {
        if self.energy == "wind" {
            "风电"
        } else {
            "光伏"
        }
    }

    /// 切换能源 Tab：重置到该能源第一个区域（华东·长三角）。
    fn select_energy(&mut self, energy: &'static str, cx: &mut Context<Self>) {
        self.energy = energy;
        let first = self
            .regions
            .iter()
            .find(|r| r.energy == energy)
            .map(|r| r.id.clone());
        match first {
            Some(id) => self.select_region(id, cx),
            None => {
                self.sel = None;
                cx.notify();
            }
        }
    }

    fn select_region(&mut self, region_id: String, cx: &mut Context<Self>) {
        let scene_key = self
            .scenes
            .iter()
            .find(|(r, _)| r == &region_id)
            .and_then(|(_, v)| v.first())
            .map(|s| s.key.clone())
            .unwrap_or_default();
        self.sel = Some(Selection {
            region_id,
            scene_key,
            metric_ix: Some(0),
        });
        cx.notify();
    }

    fn select_scene(&mut self, scene_key: String, cx: &mut Context<Self>) {
        if let Some(sel) = &mut self.sel {
            sel.scene_key = scene_key;
            sel.metric_ix = Some(0);
            cx.notify();
        }
    }

    fn select_metric(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(sel) = &mut self.sel {
            sel.metric_ix = Some(ix);
            cx.notify();
        }
    }

    /// 卡片表面：圆角 + 细边框 + 轻阴影，画布与卡片靠色阶分层。
    fn card(&self, metrics: &LayoutMetrics) -> gpui_kit::Div {
        div()
            .rounded(metrics.px(12.))
            .bg(self.theme.popover)
            .border_1()
            .border_color(self.theme.border)
            .shadow_sm()
    }

    /// 小徽章：语义色浅底 + 同色文字。
    fn chip(&self, metrics: &LayoutMetrics, text: String, color: Hsla) -> AnyElement {
        div()
            .px(metrics.px(8.))
            .py(metrics.px(2.))
            .rounded_full()
            .bg(color.opacity(0.12))
            .text_size(metrics.px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(text)
            .into_any_element()
    }

    /// 概览统计卡：图标芯片 + 大数字 + 标签。
    fn stat_card(
        &self,
        metrics: &LayoutMetrics,
        icon: AnyElement,
        value: String,
        label: &str,
    ) -> AnyElement {
        self.card(metrics)
            .flex_1()
            .min_w(metrics.px(140.))
            .p(metrics.px(16.))
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .size(metrics.px(36.))
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .rounded(metrics.px(10.))
                            .bg(self.theme.primary.opacity(0.12))
                            .child(icon),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(metrics.px(22.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.theme.foreground)
                                    .child(value),
                            )
                            .child(
                                div()
                                    .text_size(metrics.px(11.))
                                    .text_color(self.theme.muted_foreground)
                                    .child(label.to_string()),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn region_counts(&self, region_id: &str) -> (usize, usize) {
        let scenes = self
            .scenes
            .iter()
            .find(|(r, _)| r == region_id)
            .map(|(_, v)| v.len())
            .unwrap_or(0);
        let metrics = self
            .metrics
            .iter()
            .filter(|(r, _, _)| r == region_id)
            .map(|(_, _, ms)| ms.len())
            .sum();
        (scenes, metrics)
    }

    fn energy_counts(&self) -> (usize, usize, usize) {
        let regions = self
            .regions
            .iter()
            .filter(|r| r.energy == self.energy)
            .count();
        let (mut scenes, mut metrics) = (0, 0);
        for r in self.regions.iter().filter(|r| r.energy == self.energy) {
            let (sc, ms) = self.region_counts(&r.id);
            scenes += sc;
            metrics += ms;
        }
        (regions, scenes, metrics)
    }

    /// 搜索命中列表（FTS）。空查询时不渲染。
    fn hits_view(&self, metrics: &LayoutMetrics, cx: &Context<Self>) -> AnyElement {
        if self.hits.is_empty() {
            return div().into_any_element();
        }
        let mut col = v_flex()
            .gap_1()
            .p(metrics.px(12.))
            .rounded(metrics.px(12.))
            .bg(self.theme.popover)
            .border_1()
            .border_color(self.theme.border)
            .shadow_sm()
            .child(
                div()
                    .px(metrics.px(8.))
                    .pb(metrics.px(4.))
                    .text_size(metrics.px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.theme.muted_foreground)
                    .child(format!("搜索结果 · {} 条", self.hits.len())),
            );
        for h in self.hits.clone() {
            let id = h.metric_id;
            let region = h.region_id.clone();
            let scene = h.scene_key.clone();
            col = col.child(
                h_flex()
                    .id(SharedString::from(format!("hit-{id}")))
                    .gap_2()
                    .px(metrics.px(8.))
                    .py(metrics.px(4.))
                    .rounded_sm()
                    .hover(|s| s.bg(self.theme.sidebar_accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // 跳转：切能源/区域/场景，定位同名指标。
                        if let Some(r) = this.regions.iter().find(|r| r.id == region) {
                            this.energy = if r.energy == "wind" { "wind" } else { "pv" };
                        }
                        let ix = this
                            .metrics
                            .iter()
                            .find(|(r, s, _)| r == &region && s == &scene)
                            .and_then(|(_, _, ms)| ms.iter().position(|m| m.id == id));
                        this.sel = Some(Selection {
                            region_id: region.clone(),
                            scene_key: scene.clone(),
                            metric_ix: ix,
                        });
                        cx.notify();
                    }))
                    .child(
                        Tag::secondary()
                            .small()
                            .text_size(Self::px_scaled(&self.theme, 11.))
                            .child(h.region_name.clone()),
                    )
                    .child(
                        Tag::secondary()
                            .small()
                            .text_size(Self::px_scaled(&self.theme, 11.))
                            .child(h.scene_label.clone()),
                    )
                    .child(div().text_sm().child(h.title.clone())),
            );
        }
        col.into_any_element()
    }

    /// 标题栏齿轮展开的设置面板（绝对定位覆盖内容区右上）。
    fn settings_panel(&self, metrics: &LayoutMetrics, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let metrics = *metrics;
        let header = h_flex()
            .justify_between()
            .items_center()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("设置"),
            )
            .child(
                Button::new("close-settings")
                    .icon(Icon::new(IconName::Close))
                    .ghost()
                    .small()
                    .tooltip("关闭")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_open = false;
                        cx.notify();
                    })),
            );

        let mut panel = v_flex()
            .id("settings-panel")
            .absolute()
            .top(metrics.settings_top())
            .right(metrics.settings_right())
            .w(metrics.settings_width())
            .max_h(metrics.settings_max_height())
            .occlude()
            .bg(theme.popover)
            .text_color(theme.foreground)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .p(metrics.px(16.))
            .flex_col()
            .gap_3()
            .child(header);

        if let Some(name) = &self.missing_font {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(format!("字体 {name} 不可用，已回退默认")),
            );
        }

        // 字体：搜索框 + 虚拟列表。
        let rows = self.font_rows.clone();
        let scroll = self.font_scroll.clone();
        let list = div().h(metrics.settings_font_list_height()).child(
            v_virtual_list(
                cx.entity(),
                "font-list",
                rows,
                move |this, range, _window, cx| {
                    range
                        .filter_map(|ix| {
                            let name = this.filtered_fonts.get(ix)?.clone();
                            let selected = name == this.settings.font_family;
                            let display = if name == settings::SYSTEM_FONT {
                                "系统默认".to_string()
                            } else {
                                name.clone()
                            };
                            let theme = this.theme.clone();
                            let row_height = px(this
                                .font_rows
                                .first()
                                .map(|size| size.height.as_f32())
                                .unwrap_or(crate::layout::SETTINGS_FONT_ROW_HEIGHT));
                            Some(
                                div()
                                    .id(SharedString::from(format!("font-row-{ix}")))
                                    .w_full()
                                    .h(row_height)
                                    .px(metrics.px(8.))
                                    .flex()
                                    .items_center()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme.sidebar_accent))
                                    .when(selected, |s| s.bg(theme.list_active))
                                    .child(
                                        div()
                                            .text_sm()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(display),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.settings.font_family = name.clone();
                                        this.apply_settings(cx);
                                    }))
                                    .into_any_element(),
                            )
                        })
                        .collect::<Vec<_>>()
                },
            )
            .track_scroll(&scroll),
        );

        let font_section = v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("字体"),
            )
            .child(
                div().h(metrics.settings_font_input_height()).child(
                    Input::new(&self.font_query)
                        .small()
                        .cleanable(true)
                        .size_full(),
                ),
            )
            .child(list);

        // 字号：减 / 当前值 / 加。
        let at_min = self.settings.font_size <= settings::MIN_FONT_SIZE + 0.01;
        let at_max = self.settings.font_size >= settings::MAX_FONT_SIZE - 0.01;
        let size_row = h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("字号"),
            )
            .child(
                Button::new("font-dec")
                    .icon(Icon::new(IconName::Minus))
                    .ghost()
                    .small()
                    .tooltip("减小字号")
                    .disabled(at_min)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.font_size =
                            (this.settings.font_size - 1.).max(settings::MIN_FONT_SIZE);
                        this.apply_settings(cx);
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .child(format!("{} px", self.settings.font_size.round())),
            )
            .child(
                Button::new("font-inc")
                    .icon(Icon::new(IconName::Plus))
                    .ghost()
                    .small()
                    .tooltip("增大字号")
                    .disabled(at_max)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.font_size =
                            (this.settings.font_size + 1.).min(settings::MAX_FONT_SIZE);
                        this.apply_settings(cx);
                    })),
            )
            .child(
                Button::new("reset-settings")
                    .label("恢复默认")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings = AppSettings::default();
                        this.missing_font = None;
                        this.font_query
                            .update(cx, |q, cx| q.set_value("", window, cx));
                        this.rebuild_fonts("");
                        this.font_scroll = VirtualListScrollHandle::new();
                        this.apply_settings(cx);
                    })),
            );

        // 明暗主题：亮 / 暗分段切换，即时生效并持久化。
        let dark = self.settings.dark_theme;
        let theme_row = h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("主题"),
            )
            .child(
                Button::new("theme-light")
                    .label("亮色")
                    .small()
                    .when(!dark, |b| b.primary())
                    .when(dark, |b| b.outline())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.dark_theme = false;
                        this.apply_settings(cx);
                    })),
            )
            .child(
                Button::new("theme-dark")
                    .label("暗色")
                    .small()
                    .when(dark, |b| b.primary())
                    .when(!dark, |b| b.outline())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.dark_theme = true;
                        this.apply_settings(cx);
                    })),
            );

        panel
            .child(theme_row)
            .child(font_section)
            .child(size_row)
            .into_any_element()
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = cx.theme().clone();
        map_palette::sync_dark_hint(self.theme.is_dark());
        let metrics = self.layout_metrics(window);

        // 侧栏：当前能源的区域卡片列表（名称 + 适用省份 + 场景/指标计数）。
        let (energy_regions, energy_scenes, energy_metrics) = self.energy_counts();
        let mut region_cards = v_flex().gap_2().p(metrics.px(12.));
        for r in self.regions.iter().filter(|r| r.energy == self.energy) {
            let id = r.id.clone();
            let active = self
                .sel
                .as_ref()
                .map(|s| s.region_id == r.id)
                .unwrap_or(false);
            let (sc, ms) = self.region_counts(&r.id);
            let applicability = r
                .applicability
                .clone()
                .filter(|a| !a.trim().is_empty())
                .unwrap_or_else(|| "适用省份未配置".to_string());
            region_cards = region_cards.child(
                div()
                    .id(SharedString::from(format!("region-{}", r.id)))
                    .w_full()
                    .p(metrics.px(12.))
                    .rounded(metrics.px(12.))
                    .bg(if active {
                        self.theme.list_active
                    } else {
                        self.theme.popover
                    })
                    .border_1()
                    .border_color(if active {
                        self.theme.primary
                    } else {
                        self.theme.border
                    })
                    .shadow_sm()
                    .cursor_pointer()
                    .hover(|st| st.border_color(self.theme.primary.opacity(0.55)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_region(id.clone(), cx);
                    }))
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(metrics.px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.theme.foreground)
                                            .child(r.name.clone()),
                                    )
                                    .child(self.chip(
                                        &metrics,
                                        format!("{ms} 指标"),
                                        self.theme.primary,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(metrics.px(11.))
                                    .text_color(self.theme.muted_foreground)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(applicability),
                            )
                            .child(
                                div()
                                    .text_size(metrics.px(11.))
                                    .text_color(self.theme.muted_foreground)
                                    .child(format!("{sc} 个场景 · {ms} 条指标")),
                            ),
                    ),
            );
        }
        let sidebar = v_flex()
            .size_full()
            .bg(self.theme.sidebar)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px(metrics.px(16.))
                    .pt(metrics.px(16.))
                    .pb(metrics.px(4.))
                    .child(
                        Icon::new(IconName::Map)
                            .small()
                            .text_color(self.theme.primary),
                    )
                    .child(
                        div()
                            .text_size(metrics.px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.theme.foreground)
                            .child("地区"),
                    )
                    .child(self.chip(
                        &metrics,
                        format!("{} · {}", self.energy_label(), energy_regions),
                        self.theme.primary,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(region_cards),
            );

        // 右侧内容列：顶部光伏/风电 Tab（右端搜索框）→ 命中列表 → 场景/指标/详情。
        let mut right = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(self.theme.background)
            .p(metrics.px(16.))
            .gap_3();
        let search_empty = self.search.read(cx).value().is_empty();
        let search_box = div()
            .w(metrics.search_width())
            .h(metrics.search_height())
            .child(
                Input::new(&self.search)
                    .small()
                    .cleanable(true)
                    .size_full()
                    .prefix(
                        Icon::new(IconName::Search)
                            .small()
                            .text_color(self.theme.muted_foreground),
                    )
                    .when(search_empty, |this| this.suffix(Kbd::label("Ctrl K"))),
            );
        let energy_tabs = vec![
            Tab::new()
                .prefix(Icon::new(IconName::Sun).small())
                .label("光伏")
                .selected(self.energy == "pv")
                .on_click(cx.listener(|this, _, _, cx| this.select_energy("pv", cx))),
            Tab::new()
                .prefix(
                    Icon::default()
                        .data(include_bytes!("../assets/wind.svg"))
                        .small(),
                )
                .label("风电")
                .selected(self.energy == "wind")
                .on_click(cx.listener(|this, _, _, cx| this.select_energy("wind", cx))),
        ];
        // 工具栏卡：能源分段切换 + 搜索。
        right = right.child(
            self.card(&metrics)
                .px(metrics.px(16.))
                .py(metrics.px(8.))
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            TabBar::new("energy")
                                .segmented()
                                .small()
                                .children(energy_tabs),
                        )
                        .child(search_box),
                ),
        );
        // 概览统计带：当前能源的真实计数。
        let energy_icon = if self.energy == "wind" {
            Icon::default()
                .data(include_bytes!("../assets/wind.svg"))
                .text_color(self.theme.primary)
                .into_any_element()
        } else {
            Icon::new(IconName::Sun)
                .text_color(self.theme.primary)
                .into_any_element()
        };
        right = right.child(
            h_flex()
                .w_full()
                .gap_3()
                .flex_wrap()
                .child(self.stat_card(
                    &metrics,
                    energy_icon,
                    self.energy_label().to_string(),
                    "当前能源",
                ))
                .child(
                    self.stat_card(
                        &metrics,
                        Icon::new(IconName::Map)
                            .text_color(self.theme.primary)
                            .into_any_element(),
                        energy_regions.to_string(),
                        "区域",
                    ),
                )
                .child(
                    self.stat_card(
                        &metrics,
                        Icon::new(IconName::BookOpen)
                            .text_color(self.theme.primary)
                            .into_any_element(),
                        energy_scenes.to_string(),
                        "场景",
                    ),
                )
                .child(
                    self.stat_card(
                        &metrics,
                        Icon::new(IconName::FileText)
                            .text_color(self.theme.primary)
                            .into_any_element(),
                        energy_metrics.to_string(),
                        "考核指标",
                    ),
                ),
        );
        right = right.child(self.hits_view(&metrics, cx));

        if let Some(sel) = self.sel.clone() {
            let region = self.regions.iter().find(|r| r.id == sel.region_id);
            let region_name = region.map(|r| r.name.clone()).unwrap_or_default();
            let region_sort_order = region.map(|r| r.sort_order).unwrap_or_default();

            // 场景 tab。
            let scene_tabs: Vec<Tab> = self
                .scenes
                .iter()
                .find(|(r, _)| r == &sel.region_id)
                .map(|(_, v)| {
                    v.iter()
                        .map(|s| {
                            let key = s.key.clone();
                            Tab::new()
                                .label(s.label.clone())
                                .selected(s.key == sel.scene_key)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_scene(key.clone(), cx);
                                }))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let scene_label = self
                .scenes
                .iter()
                .find(|(r, _)| r == &sel.region_id)
                .and_then(|(_, v)| v.iter().find(|s| s.key == sel.scene_key))
                .map(|s| s.label.clone())
                .unwrap_or_default();
            right = right.child(
                self.card(&metrics)
                    .px(metrics.px(16.))
                    .py(metrics.px(10.))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .flex_wrap()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::Map)
                                            .small()
                                            .text_color(self.theme.primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(metrics.px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.theme.foreground)
                                            .child(region_name.clone()),
                                    )
                                    .child(self.chip(
                                        &metrics,
                                        self.energy_label().to_string(),
                                        self.theme.primary,
                                    )),
                            )
                            .child(
                                TabBar::new("scenes")
                                    .segmented()
                                    .small()
                                    .children(scene_tabs),
                            ),
                    ),
            );

            // 指标 tab 行（同 segmented 风格，与场景 tab 区分用 pill）。
            let metric_items = self
                .metrics
                .iter()
                .find(|(r, s, _)| r == &sel.region_id && s == &sel.scene_key)
                .map(|(_, _, v)| v.clone())
                .unwrap_or_default();

            if !metric_items.is_empty() {
                let mut cards = h_flex().w_full().gap_3().flex_wrap();
                for (ix, m) in metric_items.iter().enumerate() {
                    let active = sel.metric_ix == Some(ix);
                    let hot: Vec<String> =
                        crate::html::parse_value(m.value_html.as_deref().unwrap_or(""))
                            .iter()
                            .flatten()
                            .filter(|r| r.hot)
                            .map(|r| r.text.trim().to_string())
                            .filter(|t| !t.is_empty())
                            .collect();
                    let summary = crate::html::plain_lines(m.method_html.as_deref().unwrap_or(""))
                        .into_iter()
                        .next()
                        .unwrap_or_default();
                    cards = cards.child(
                        div()
                            .id(SharedString::from(format!("metric-card-{}", m.id)))
                            .flex_1()
                            .min_w(metrics.px(220.))
                            .p(metrics.px(14.))
                            .rounded(metrics.px(12.))
                            .bg(self.theme.popover)
                            .border_1()
                            .border_color(if active {
                                self.theme.primary
                            } else {
                                self.theme.border
                            })
                            .shadow_sm()
                            .cursor_pointer()
                            .hover(|st| st.border_color(self.theme.primary.opacity(0.55)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_metric(ix, cx);
                            }))
                            .child(
                                v_flex()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(self.chip(
                                                &metrics,
                                                format!("指标 {}", m.idx + 1),
                                                self.theme.primary,
                                            ))
                                            .child(if hot.is_empty() {
                                                self.chip(
                                                    &metrics,
                                                    "阈值未明确".to_string(),
                                                    self.theme.muted_foreground,
                                                )
                                            } else {
                                                self.chip(&metrics, hot.join(" · "), self.theme.red)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(metrics.px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.theme.foreground)
                                            .child(m.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(metrics.px(12.))
                                            .text_color(self.theme.muted_foreground)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(if summary.is_empty() {
                                                "暂无考核方式说明".to_string()
                                            } else {
                                                summary
                                            }),
                                    ),
                            ),
                    );
                }
                right = right.child(cards);
            }

            // 顶部两栏：左上省份地图 / 右上指标核心；下方换行展示考核方式、免考条件、引用来源。
            if let Some(m) = sel.metric_ix.and_then(|ix| metric_items.get(ix)) {
                let core = detail::detail_core(m, &region_name, &scene_label, &self.theme);
                let extras = detail::detail_extras(
                    m,
                    &sel.region_id,
                    region_sort_order,
                    &self.store,
                    &self.theme,
                );
                let mut top = h_flex().w_full().items_start().gap(metrics.px(16.));
                if let Some(region) = region {
                    if let Some(map) = self.map.as_ref() {
                        top = top.child(div().w(metrics.map_card_width()).flex_none().child(
                            province::infographic_card(
                                region,
                                map,
                                self.energy,
                                &self.theme,
                                &metrics,
                            ),
                        ));
                    }
                }
                top = top.child(div().flex_1().min_w_0().child(core));

                let content = v_flex()
                    .w_full()
                    .max_w(metrics.content_max_width())
                    .gap(metrics.px(16.))
                    .child(top)
                    .child(extras);
                right = right.child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(h_flex().w_full().justify_center().child(content)),
                );
            }
        } else {
            // 空态：图标 + 主文案 + 行动指引，整体在右栏居中。
            right = right.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .bg(self.theme.background)
                    .p(metrics.px(24.))
                    .text_color(self.theme.muted_foreground)
                    .child(
                        Icon::new(IconName::Map)
                            .size_6()
                            .text_color(self.theme.muted_foreground.opacity(0.7)),
                    )
                    .child(div().text_sm().child("在左侧选择一个区域开始浏览"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(self.theme.muted_foreground.opacity(0.8))
                            .child("可按能源类型筛选，或按 Ctrl+K 搜索指标"),
                    ),
            );
        }

        // 自定义标题栏：品牌标 + 应用名，右端齿轮打开设置面板。
        let title_bar = TitleBar::new()
            .pl(metrics.px(20.))
            .h(metrics.title_bar_height())
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .size(metrics.px(18.))
                            .items_center()
                            .justify_center()
                            .rounded(metrics.px(5.))
                            .bg(self.theme.primary)
                            .child(
                                Icon::default()
                                    .data(include_bytes!("../assets/electricity.svg"))
                                    .small()
                                    .text_color(self.theme.primary_foreground),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.theme.foreground)
                                    .child("WSPViewer"),
                            )
                            .child(
                                div()
                                    .text_size(metrics.px(10.))
                                    .text_color(self.theme.muted_foreground)
                                    .child("双细则考核指标"),
                            ),
                    ),
            )
            .child(
                Button::new("toggle-theme")
                    .label(if self.settings.dark_theme {
                        "亮色"
                    } else {
                        "暗色"
                    })
                    .ghost()
                    .small()
                    .tooltip("切换明暗主题")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.dark_theme = !this.settings.dark_theme;
                        this.apply_settings(cx);
                    })),
            )
            .child(
                Button::new("open-settings")
                    .icon(Icon::new(IconName::Settings))
                    .ghost()
                    .small()
                    .tooltip("设置")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_open = !this.settings_open;
                        cx.notify();
                    })),
            );

        // 可拖拽双栏：侧栏（固定比例）+ 内容。
        let resizable = h_resizable("main-split")
            .child(
                resizable_panel()
                    .size(metrics.sidebar_width())
                    .size_range(metrics.sidebar_min()..metrics.sidebar_max())
                    .child(sidebar),
            )
            .child(resizable_panel().child(right));

        // 底部状态栏：左侧当前上下文，右侧当前能源的规模。
        let mut left = match &self.sel {
            Some(sel) => {
                let region_name = self
                    .regions
                    .iter()
                    .find(|r| r.id == sel.region_id)
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
                let scene_label = self
                    .scenes
                    .iter()
                    .find(|(r, _)| r == &sel.region_id)
                    .and_then(|(_, v)| v.iter().find(|s| s.key == sel.scene_key))
                    .map(|s| s.label.clone())
                    .unwrap_or_default();
                let ms = self
                    .metrics
                    .iter()
                    .find(|(r, s, _)| r == &sel.region_id && s == &sel.scene_key)
                    .map(|(_, _, v)| v);
                match (sel.metric_ix, ms) {
                    (Some(ix), Some(ms)) if !ms.is_empty() => format!(
                        "{} · {} · {} · 指标 {}/{}",
                        self.energy_label(),
                        region_name,
                        scene_label,
                        ix + 1,
                        ms.len()
                    ),
                    _ => format!(
                        "{} · {} · {}",
                        self.energy_label(),
                        region_name,
                        scene_label
                    ),
                }
            }
            None => format!("{} · 未选择区域", self.energy_label()),
        };
        if !self.hits.is_empty() {
            left.push_str(&format!(" · 搜索命中 {}", self.hits.len()));
        }
        let (energy_region_count, _, energy_metric_count) = self.energy_counts();
        let right_text = format!(
            "区域 {} · 指标 {}",
            energy_region_count, energy_metric_count
        );
        let status_bar = StatusBar::new()
            .flex_shrink_0()
            .px_5()
            .left(
                h_flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(
                        Icon::new(IconName::Info)
                            .xsmall()
                            .text_color(self.theme.muted_foreground),
                    )
                    .child(left),
            )
            .right(div().flex_shrink_0().whitespace_nowrap().child(right_text));

        let mut root = v_flex()
            .size_full()
            .relative()
            .bg(self.theme.background)
            .text_color(self.theme.foreground)
            .child(title_bar)
            .child(div().flex_1().min_h_0().child(resizable))
            .child(status_bar);
        if self.settings_open {
            root = root.child(self.settings_panel(&metrics, cx));
        }
        root
    }
}
