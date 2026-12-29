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
    tag::Tag,
    v_flex, v_virtual_list, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    TitleBar, VirtualListScrollHandle,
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
    /// 资源评估页模型（在线选址画像）。
    pub profiler: crate::profiler_view::ProfilerModel,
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
            profiler: crate::profiler_view::ProfilerModel::default(),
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

    /// 自定义标题栏：品牌标 + 应用名，右端齿轮打开设置面板。
    fn title_bar(&self, metrics: &LayoutMetrics, cx: &Context<Self>) -> TitleBar {
        TitleBar::new()
            .pl(metrics.px(16.))
            .pr(metrics.px(8.))
            .h(metrics.title_bar_height())
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .size(metrics.control_height())
                            .items_center()
                            .justify_center()
                            .rounded(metrics.radius())
                            .bg(self.theme.primary)
                            .child(
                                Icon::default()
                                    .data(include_bytes!("../assets/electricity.svg"))
                                    .text_color(self.theme.primary_foreground),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_0()
                            .child(
                                div()
                                    .text_size(metrics.type_heading())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.theme.foreground)
                                    .child("WSPViewer"),
                            )
                            .child(
                                div()
                                    .text_size(metrics.type_label())
                                    .text_color(self.theme.muted_foreground)
                                    .child("双细则考核指标"),
                            ),
                    ),
            )
            .child(
                Button::new("open-settings")
                    .icon(Icon::new(IconName::Settings))
                    .ghost()
                    .large()
                    .tooltip("设置")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_open = !this.settings_open;
                        cx.notify();
                    })),
            )
    }

    /// 评估页状态栏：不涉及区域/指标上下文。
    fn profile_status_bar(&self, metrics: &LayoutMetrics) -> StatusBar {
        StatusBar::new()
            .flex_shrink_0()
            .h(metrics.status_bar_height())
            .px(metrics.px(16.))
            .text_size(metrics.type_label())
            .left(
                h_flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(
                        Icon::new(IconName::Info)
                            .small()
                            .text_color(self.theme.muted_foreground),
                    )
                    .child("资源评估 · 在线数据（Open-Meteo 再分析）"),
            )
            .right(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .child("装机口径：风电 50MW · 光伏 20MW"),
            )
    }
    /// 按查询过滤字体列表并重建虚拟列表行高；首项恒为系统默认字体。
    fn rebuild_fonts(&mut self, query: &str) {
        self.rebuild_fonts_for_scale(
            query,
            crate::layout::scale_for_font_size(self.settings.font_size),
        );
    }

    /// 评估页在线数据徽章（琥珀色警示语义）。
    fn profile_online_badge(&self, metrics: &LayoutMetrics) -> AnyElement {
        div()
            .px(metrics.px(8.))
            .py(metrics.px(3.))
            .rounded_full()
            .bg(self.theme.warning.opacity(0.14))
            .text_size(metrics.type_label())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.theme.warning)
            .child("在线数据 · 再分析 9–30 km")
            .into_any_element()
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
            .rounded(metrics.radius_lg())
            .bg(self.theme.popover)
            .border_1()
            .border_color(self.theme.border)
            .shadow_md()
    }

    /// 分段切换：轨道留白 + 选项内边距，选中项抬起为卡片表面。
    fn segmented_switch(
        &self,
        metrics: &LayoutMetrics,
        items: Vec<(SharedString, String, String, bool)>,
        cx: &Context<Self>,
        on_pick: impl Fn(&mut Self, String, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let mut bar = h_flex()
            .items_center()
            .gap(metrics.px(4.))
            .p(metrics.px(4.))
            .rounded(metrics.radius_lg())
            .bg(self.theme.muted)
            .border_1()
            .border_color(self.theme.border);
        for (id, value, label, selected) in items {
            let pick = on_pick.clone();
            bar = bar.child(
                div()
                    .id(id.clone())
                    .role(gpui_kit::Role::Button)
                    .aria_label(label.clone())
                    .h(metrics.px(36.))
                    .px(metrics.px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(metrics.radius())
                    .cursor_pointer()
                    .text_size(metrics.type_body())
                    .when(selected, |this| {
                        this.bg(self.theme.popover)
                            .text_color(self.theme.primary)
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow_sm()
                    })
                    .when(!selected, |this| {
                        this.text_color(self.theme.muted_foreground).hover(|st| {
                            st.bg(self.theme.secondary_hover)
                                .text_color(self.theme.foreground)
                        })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        pick(this, value.clone(), cx);
                    }))
                    .child(label),
            );
        }
        bar.into_any_element()
    }

    /// 小徽章：语义色浅底 + 同色文字，字号与标签尺度一致。
    fn chip(&self, metrics: &LayoutMetrics, text: String, color: Hsla) -> AnyElement {
        div()
            .px(metrics.px(8.))
            .py(metrics.px(3.))
            .rounded_full()
            .bg(color.opacity(0.14))
            .text_size(metrics.type_label())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(text)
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
            .rounded(metrics.radius_lg())
            .bg(self.theme.popover)
            .border_1()
            .border_color(self.theme.border)
            .shadow_md()
            .child(
                div()
                    .px(metrics.px(8.))
                    .pb(metrics.px(4.))
                    .text_size(metrics.type_label())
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
                    .items_center()
                    .gap_2()
                    .px(metrics.px(10.))
                    .py(metrics.px(8.))
                    .rounded(metrics.radius())
                    .hover(|s| s.bg(self.theme.list_hover))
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
                            .text_size(metrics.type_label())
                            .child(h.region_name.clone()),
                    )
                    .child(
                        Tag::secondary()
                            .text_size(metrics.type_label())
                            .child(h.scene_label.clone()),
                    )
                    .child(
                        div()
                            .text_size(metrics.type_body())
                            .child(h.title.clone()),
                    ),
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
                    .text_size(metrics.type_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("设置"),
            )
            .child(
                Button::new("close-settings")
                    .icon(Icon::new(IconName::Close))
                    .ghost()
                    .large()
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
            .rounded(metrics.radius_lg())
            .shadow_lg()
            .p(metrics.px(16.))
            .flex_col()
            .gap_3()
            .child(header);

        if let Some(name) = &self.missing_font {
            panel = panel.child(
                div()
                    .text_size(metrics.type_label())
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
                                            .text_size(metrics.type_body())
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
                    .text_size(metrics.type_label())
                    .text_color(theme.muted_foreground)
                    .child("字体"),
            )
            .child(
                div().h(metrics.settings_font_input_height()).child(
                    Input::new(&self.font_query)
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
                    .text_size(metrics.type_label())
                    .text_color(theme.muted_foreground)
                    .child("字号"),
            )
            .child(
                Button::new("font-dec")
                    .icon(Icon::new(IconName::Minus))
                    .ghost()
                    .large()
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
                    .text_size(metrics.type_body())
                    .child(format!("{} px", self.settings.font_size.round())),
            )
            .child(
                Button::new("font-inc")
                    .icon(Icon::new(IconName::Plus))
                    .ghost()
                    .large()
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
                    .text_size(metrics.type_label())
                    .text_color(theme.muted_foreground)
                    .child("主题"),
            )
            .child(
                Button::new("theme-light")
                    .label("亮色")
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
        let (energy_regions, _, _) = self.energy_counts();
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
                    .rounded(metrics.radius_lg())
                    .bg(if active {
                        self.theme.secondary
                    } else {
                        self.theme.popover
                    })
                    .border_1()
                    .border_color(if active {
                        self.theme.primary.opacity(0.55)
                    } else {
                        self.theme.border
                    })
                    .when(active, |this| this.shadow_md())
                    .when(!active, |this| this.shadow_sm())
                    .cursor_pointer()
                    .hover(|st| {
                        st.border_color(self.theme.primary.opacity(0.45))
                            .bg(self.theme.secondary_hover)
                    })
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
                                            .text_size(metrics.type_heading())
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
                                    .text_size(metrics.type_caption())
                                    .text_color(self.theme.muted_foreground)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(applicability),
                            )
                            .child(
                                div()
                                    .text_size(metrics.type_caption())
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
                    .pb(metrics.px(8.))
                    .child(
                        Icon::new(IconName::Map)
                            .text_color(self.theme.primary),
                    )
                    .child(
                        div()
                            .text_size(metrics.type_heading())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.theme.foreground)
                            .child("地区"),
                    )
                    .child(self.chip(
                        &metrics,
                        format!("{} · {}", self.energy_label(), energy_regions),
                        self.theme.primary,
                    )),
            );
        // 能源分段切换（考核页工具栏与评估页工具栏共用，保证评估页可切回）。
        // AnyElement 非 Copy 且两页互斥渲染，这里用闭包按需构建。
        let energy_switch = |this: &Self, metrics: &LayoutMetrics, cx: &mut Context<Self>| {
            this.segmented_switch(
                metrics,
                vec![
                    (
                        SharedString::from("energy-pv"),
                        "pv".to_string(),
                        "光伏".to_string(),
                        this.energy == "pv",
                    ),
                    (
                        SharedString::from("energy-wind"),
                        "wind".to_string(),
                        "风电".to_string(),
                        this.energy == "wind",
                    ),
                    (
                        SharedString::from("energy-profile"),
                        "profile".to_string(),
                        "评估".to_string(),
                        this.energy == "profile",
                    ),
                ],
                cx,
                |this, value, cx| {
                    if value == "profile" {
                        this.energy = "profile";
                        cx.notify();
                    } else {
                        this.select_energy(if value == "wind" { "wind" } else { "pv" }, cx);
                    }
                },
            )
        };
        // 右侧内容列整栏滚动：工具栏、场景、指标与详情一起走，避免下半截滚动区过矮。
        let mut body = v_flex()
            .w_full()
            .min_h_full()
            .p(metrics.px(16.))
            .gap_3();
        let search_empty = self.search.read(cx).value().is_empty();
        let search_box = div()
            .w(metrics.search_width())
            .h(metrics.search_height())
            .child(
                Input::new(&self.search)
                    .cleanable(true)
                    .size_full()
                    .prefix(
                        Icon::new(IconName::Search)
                            .text_color(self.theme.muted_foreground),
                    )
                    .when(search_empty, |this| this.suffix(Kbd::label("Ctrl K"))),
            );
        // 工具栏卡：能源分段切换 + 搜索。
        body = body.child(
            self.card(&metrics)
                .px(metrics.px(16.))
                .py(metrics.px(12.))
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(energy_switch(self, &metrics, cx))
                        .child(search_box),
                ),
        );
        // 评估页：全宽接管内容区，不走考核浏览的侧栏布局；
        // 工具栏保留能源分段切换（同考核页风格），保证可以切回。
        if self.energy == "profile" {
            let profile_body = v_flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p(metrics.px(16.))
                .gap_3()
                .child(
                    self.card(&metrics)
                        .px(metrics.px(16.))
                        .py(metrics.px(12.))
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(energy_switch(self, &metrics, cx))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(self.profile_online_badge(&metrics))
                                        .child(
                                            div()
                                                .text_size(metrics.type_caption())
                                                .text_color(self.theme.muted_foreground)
                                                .child("考核浏览保持离线"),
                                        ),
                                ),
                        ),
                )
                .child(crate::profiler_view::profiler_view(
                    &self.profiler,
                    self.map.as_ref(),
                    &self.theme,
                    &metrics,
                    cx,
                ));
            let right = div().flex_1().min_w_0().h_full().child(profile_body);
            let title_bar = self.title_bar(&metrics, cx);
            let status_bar = self.profile_status_bar(&metrics);
            let mut root = v_flex()
                .size_full()
                .relative()
                .bg(self.theme.background)
                .text_color(self.theme.foreground)
                .child(title_bar)
                .child(div().flex_1().min_h_0().child(right))
                .child(status_bar);
            if self.settings_open {
                root = root.child(self.settings_panel(&metrics, cx));
            }
            return root;
        }

        body = body.child(self.hits_view(&metrics, cx));

        if let Some(sel) = self.sel.clone() {
            let region = self.regions.iter().find(|r| r.id == sel.region_id);
            let region_name = region.map(|r| r.name.clone()).unwrap_or_default();
            let region_sort_order = region.map(|r| r.sort_order).unwrap_or_default();

            // 场景分段切换。
            let scene_items: Vec<(SharedString, String, String, bool)> = self
                .scenes
                .iter()
                .find(|(r, _)| r == &sel.region_id)
                .map(|(_, v)| {
                    v.iter()
                        .map(|s| {
                            (
                                SharedString::from(format!("scene-{}", s.key)),
                                s.key.clone(),
                                s.label.clone(),
                                s.key == sel.scene_key,
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let scene_switch = self.segmented_switch(
                &metrics,
                scene_items,
                cx,
                |this, key, cx| this.select_scene(key, cx),
            );
            let scene_label = self
                .scenes
                .iter()
                .find(|(r, _)| r == &sel.region_id)
                .and_then(|(_, v)| v.iter().find(|s| s.key == sel.scene_key))
                .map(|s| s.label.clone())
                .unwrap_or_default();
            body = body.child(
                self.card(&metrics)
                    .px(metrics.px(16.))
                    .py(metrics.px(12.))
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
                                            .text_color(self.theme.primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(metrics.type_heading())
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
                            .child(scene_switch),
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
                    let summary =
                        crate::html::method_summary(m.method_html.as_deref().unwrap_or(""));
                    cards = cards.child(
                        div()
                            .id(SharedString::from(format!("metric-card-{}", m.id)))
                            .flex_1()
                            .min_w(metrics.px(220.))
                            .p(metrics.px(16.))
                            .rounded(metrics.radius_lg())
                            .bg(if active {
                                self.theme.secondary
                            } else {
                                self.theme.popover
                            })
                            .border_1()
                            .border_color(if active {
                                self.theme.primary.opacity(0.55)
                            } else {
                                self.theme.border
                            })
                            .shadow_md()
                            .cursor_pointer()
                            .hover(|st| st.border_color(self.theme.primary.opacity(0.45)))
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
                                                self.chip(
                                                    &metrics,
                                                    hot.join(" · "),
                                                    self.theme.red,
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(metrics.type_heading())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.theme.foreground)
                                            .child(m.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(metrics.type_body())
                                            .text_color(self.theme.muted_foreground)
                                            .line_clamp(2)
                                            .child(if summary.is_empty() {
                                                "暂无考核方式说明".to_string()
                                            } else {
                                                summary
                                            }),
                                    ),
                            ),
                    );
                }
                body = body.child(cards);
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
                body = body.child(h_flex().w_full().justify_center().child(content));
            }
        } else {
            // 空态：图标 + 主文案 + 行动指引，整体在右栏居中。
            body = body.child(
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
                            .text_color(self.theme.muted_foreground.opacity(0.7)),
                    )
                    .child(
                        div()
                            .text_size(metrics.type_body())
                            .child("在左侧选择一个区域开始浏览"),
                    )
                    .child(
                        div()
                            .text_size(metrics.type_label())
                            .text_color(self.theme.muted_foreground.opacity(0.8))
                            .child("可按能源类型筛选，或按 Ctrl+K 搜索指标"),
                    ),
            );
        }

        let right = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(self.theme.background)
            .child(
                div()
                    .size_full()
                    .overflow_y_scrollbar()
                    .child(body),
            );

        // 自定义标题栏：品牌标 + 应用名，右端齿轮打开设置面板。
        let title_bar = self.title_bar(&metrics, cx);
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
            .h(metrics.status_bar_height())
            .px(metrics.px(16.))
            .text_size(metrics.type_label())
            .left(
                h_flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(
                        Icon::new(IconName::Info)
                            .small()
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
