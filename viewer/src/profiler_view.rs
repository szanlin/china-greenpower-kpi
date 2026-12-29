//! 资源评估页 UI：地图选点 → 状态机 → 数字卡 + 三图（月度柱状 / 24h 曲线 / 风向玫瑰）。
//!
//! 布局：左省份地图（点击选点），右指标卡列。顶部「在线数据」徽标与
//! 再分析分辨率免责；断网/超时显示错误态 + 重试。考核浏览页离线契约不变。

use std::sync::Arc;

use gpui_kit::component::{h_flex, theme::Theme, v_flex, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, div, fill, point, px, relative, size, AnyElement, Bounds, FontWeight, Hsla,
    MouseButton, MouseDownEvent, PathBuilder, Pixels,
};

use crate::layout::LayoutMetrics;
use crate::profiler::{self, ProfilerState, Profile, SharedCache};
use crate::province;

/// 默认装机口径（对齐 Python demo）：50MW 风电 / 20MW 光伏。
const WIND_MW: f64 = 50.0;
const SOLAR_MW: f64 = 20.0;

// ---------------------------------------------------------------------------
// 状态
// ---------------------------------------------------------------------------

/// 评估页模型（挂在 Viewer 上）。
pub struct ProfilerModel {
    pub state: ProfilerState,
    pub cache: SharedCache,
    /// 年份窗口：最近 N 年（1/3/5）。
    pub window_years: i32,
    /// 选点命中的省份名（地图多边形判定，未命中为 None）。
    pub picked_province: Option<String>,
}

impl Default for ProfilerModel {
    fn default() -> Self {
        Self::new()
    }
}

impl ProfilerModel {
    pub fn new() -> Self {
        Self {
            state: ProfilerState::Idle,
            cache: Arc::new(parking_lot::Mutex::new(profiler::ProfileCache::new(64))),
            window_years: 3,
            picked_province: None,
        }
    }

    /// 选点入口：缓存命中即返回，否则置 Loading 并后台拉取。
    pub fn pick(
        &mut self,
        lat: f64,
        lon: f64,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::prelude::Context<crate::app::Viewer>,
    ) {
        if let Some(p) = self.cache.lock().get(lat, lon) {
            self.state = ProfilerState::Done(p);
            cx.notify();
            return;
        }
        self.state = ProfilerState::Loading { lat, lon };
        cx.notify();

        let years = self.window_years.clamp(1, 5);
        let end_year = latest_complete_year();
        let start_year = end_year - years + 1;
        cx.spawn_in(window, async move |viewer, cx| {
            let fetched = cx
                .background_spawn(async move { fetch_profile(lat, lon, start_year, end_year) })
                .await;
            viewer.update(cx, |viewer, cx| {
                let model = &mut viewer.profiler;
                // 期间用户可能点了别的位置：只覆盖仍是本次坐标的状态。
                if model.state.picked() == Some((lat, lon)) {
                    match fetched {
                        Ok(p) => {
                            model.cache.lock().insert(p.clone());
                            model.state = ProfilerState::Done(Arc::new(p));
                        }
                        Err(e) => {
                            model.state = ProfilerState::Failed { lat, lon, message: e }
                        }
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }
}

/// 数据最新完整年：ERA5 archive 滞后数日，取上一年。
fn latest_complete_year() -> i32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    1970 + (secs / 31_557_600) as i32 - 1
}

/// 后台执行：气象 + 高程 → Profile（阻塞 HTTP，必须在后台线程）。
fn fetch_profile(lat: f64, lon: f64, start_year: i32, end_year: i32) -> Result<Profile, String> {
    let (start_year, end_year) = profiler::clamp_window(start_year, end_year);
    let met = profiler::fetch_meteorology(lat, lon, start_year, end_year)?;
    let (elevation, slope) = profiler::fetch_terrain(lat, lon)?;
    Ok(profiler::assemble_profile(
        lat, lon, start_year, end_year, met, elevation, slope, WIND_MW, SOLAR_MW,
    ))
}

// ---------------------------------------------------------------------------
// 页面渲染
// ---------------------------------------------------------------------------

/// 评估页整页视图（energy == "profile" 时替换考核浏览区）。
pub fn profiler_view(
    model: &ProfilerModel,
    map: Option<&province::MapData>,
    theme: &Theme,
    metrics: &LayoutMetrics,
    cx: &mut gpui_kit::prelude::Context<crate::app::Viewer>,
) -> AnyElement {
    let mut page = v_flex().w_full().min_h_full().p(metrics.px(16.)).gap_3();

    // 标题行。
    page = page.child(
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .text_size(metrics.type_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("资源评估"),
            )
            .child(badge(metrics, "在线数据 · 再分析 9–30 km", theme.warning))
            .child(
                div()
                    .text_size(metrics.type_label())
                    .text_color(theme.muted_foreground)
                    .child("评估需联网（Open-Meteo）；考核浏览保持离线"),
            ),
    );

    // 主体两栏。
    let mut columns = h_flex().w_full().items_start().gap(metrics.px(16.));
    columns = columns.child(
        div()
            .w(metrics.profile_map_width())
            .flex_none()
            .child(picker_card(map, model, theme, metrics, cx)),
    );
    let result = match &model.state {
        ProfilerState::Idle => idle_hint(theme, metrics),
        ProfilerState::Loading { lat, lon } => loading_view(*lat, *lon, theme, metrics),
        ProfilerState::Failed { message, .. } => error_view(message, theme, metrics, cx),
        ProfilerState::Done(p) => profile_view(p, theme, metrics),
    };
    columns = columns.child(div().flex_1().min_w_0().child(result));
    page = page.child(columns);
    page.into_any_element()
}

fn badge(metrics: &LayoutMetrics, text: &str, color: Hsla) -> AnyElement {
    div()
        .px(metrics.px(8.))
        .py(metrics.px(3.))
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_size(metrics.type_label())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text.to_string())
        .into_any_element()
}

/// 左栏：可点击省份地图 + 已选坐标。
fn picker_card(
    map: Option<&province::MapData>,
    model: &ProfilerModel,
    theme: &Theme,
    metrics: &LayoutMetrics,
    cx: &mut gpui_kit::prelude::Context<crate::app::Viewer>,
) -> AnyElement {
    let mut card = v_flex()
        .w_full()
        .gap_2()
        .p(metrics.px(16.))
        .rounded(metrics.radius_lg())
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_md();

    card = card.child(
        h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_size(metrics.type_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("点击地图选点"),
            )
            .child(
                div()
                    .text_size(metrics.type_caption())
                    .text_color(theme.muted_foreground)
                    .child("点击任意位置"),
            ),
    );

    if let Some(map) = map {
        let picked = model.state.picked();
        let map_listener = map.clone();
        let map_owned = map.clone();
        let theme_listener = theme.clone();
        let theme_paint = theme.clone();
        let metrics_owned = *metrics;
        let map_el = div()
            .id("profiler-map")
            .w_full()
            .h(metrics.profile_map_height())
            .rounded(metrics.radius())
            .overflow_hidden()
            .bg(province::map_palette::canvas_fill())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |viewer, event: &MouseDownEvent, window, cx| {
                    let Some(bounds) = *PICKER_BOUNDS.lock() else {
                        return;
                    };
                    let x = event.position.x.as_f32() - bounds.origin.x.as_f32();
                    let y = event.position.y.as_f32() - bounds.origin.y.as_f32();
                    let m = crate::layout::LayoutMetrics::new(window, &theme_listener);
                    if let Some((lon, lat)) = province::pick_lonlat(bounds, (x, y), &m) {
                        let hit = province::province_at(&map_listener, lon, lat);
                        viewer.profiler.picked_province = hit.clone();
                        if hit.is_some() {
                            viewer.profiler.pick(lat, lon, window, cx);
                        }
                    }
                }),
            )
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        // 首帧记录画布 bounds，供鼠标事件换算元素内相对坐标。
                        *PICKER_BOUNDS.lock() = Some(bounds);
                    },
                    move |bounds, _, window, _cx| {
                        province::paint_map(
                            bounds,
                            &map_owned,
                            &[],
                            "wind",
                            &theme_paint,
                            &metrics_owned,
                            window,
                        );
                        paint_picked_marker(bounds, picked, &metrics_owned, window);
                    },
                )
                .size_full(),
            );
        card = card.child(map_el);
    } else {
        card = card.child(
            div()
                .text_size(metrics.type_body())
                .text_color(theme.muted_foreground)
                .child("地图资源未加载"),
        );
    }

    let coord_text = match model.state.picked() {
        Some((lat, lon)) => {
            let prov = match &model.picked_province {
                Some(name) => format!("{name} · "),
                None => String::new(),
            };
            format!("已选：{prov}{lat:.3}°N, {lon:.3}°E")
        }
        None => "未选点".to_string(),
    };
    card = card.child(
        div()
            .text_size(metrics.type_body())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.foreground)
            .child(coord_text),
    );
    card.into_any_element()
}

/// canvas 首帧记录的 bounds（评估页仅一张地图，单例即可）。
static PICKER_BOUNDS: parking_lot::Mutex<Option<Bounds<Pixels>>> = parking_lot::Mutex::new(None);

/// 已选点十字标记（主图投影位置，落在主图视口内才画）。
fn paint_picked_marker(
    bounds: Bounds<Pixels>,
    picked: Option<(f64, f64)>,
    metrics: &LayoutMetrics,
    window: &mut gpui_kit::Window,
) {
    let Some((lat, lon)) = picked else { return };
    let regions = province::map_regions(bounds, metrics);
    let proj = province::Projection::new(province::MAIN_BOUNDS, regions.main);
    let (x, y) = proj.project_lonlat(lon, lat);
    let m = regions.main;
    let mx = m.origin.x.as_f32();
    let my = m.origin.y.as_f32();
    if x < mx || x > mx + m.size.width.as_f32() || y < my || y > my + m.size.height.as_f32() {
        return;
    }
    let r = 5.0 * metrics.scale();
    let cross = Hsla {
        h: 0.0,
        s: 0.78,
        l: 0.52,
        a: 1.0,
    };
    // 横杆 + 竖杆。
    for (dx, dy, w, h) in [(-r, -0.75, 2.0 * r, 1.5), (-0.75, -r, 1.5, 2.0 * r)] {
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x + dx), px(y + dy)),
                size: size(px(w), px(h)),
            },
            cross,
        ));
    }
}

// ---------------------------------------------------------------------------
// 状态视图
// ---------------------------------------------------------------------------

fn idle_hint(theme: &Theme, metrics: &LayoutMetrics) -> AnyElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .p(metrics.px(24.))
        .text_color(theme.muted_foreground)
        .child(
            div()
                .text_size(metrics.type_body())
                .child("在左侧地图上点击一个位置开始评估"),
        )
        .child(
            div()
                .text_size(metrics.type_label())
                .text_color(theme.muted_foreground.opacity(0.8))
                .child("将拉取 ERA5 再分析数据（默认 3 年窗口，约 2.6 万小时记录）"),
        )
        .into_any_element()
}

fn loading_view(lat: f64, lon: f64, theme: &Theme, metrics: &LayoutMetrics) -> AnyElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .text_color(theme.muted_foreground)
        .child(
            div()
                .text_size(metrics.type_body())
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("正在拉取 {lat:.3}°N, {lon:.3}°E 的 ERA5 数据…")),
        )
        .child(
            div()
                .text_size(metrics.type_label())
                .text_color(theme.muted_foreground.opacity(0.8))
                .child("首次查询约需 5–15 秒"),
        )
        .into_any_element()
}

fn error_view(
    message: &str,
    theme: &Theme,
    metrics: &LayoutMetrics,
    cx: &mut gpui_kit::prelude::Context<crate::app::Viewer>,
) -> AnyElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .text_color(theme.muted_foreground)
        .child(
            div()
                .text_size(metrics.type_body())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.red)
                .child("数据获取失败"),
        )
        .child(
            div()
                .text_size(metrics.type_caption())
                .text_color(theme.muted_foreground)
                .max_w(metrics.px(420.0_f32))
                .child(message.to_string()),
        )
        .child(
            gpui_kit::component::button::Button::new("profiler-retry")
                .label("重试")
                .small()
                .on_click(cx.listener(|viewer, _, window, cx| {
                    if let Some((lat, lon)) = viewer.profiler.state.picked() {
                        viewer.profiler.pick(lat, lon, window, cx);
                    }
                })),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 完成态
// ---------------------------------------------------------------------------

fn profile_view(p: &Profile, theme: &Theme, metrics: &LayoutMetrics) -> AnyElement {
    let mut col = v_flex().w_full().gap_3();

    let cards = [
        (
            "平均风速",
            format!("{:.1} m/s", p.avg_wind_speed),
            "100m 轮毂高度".to_string(),
        ),
        (
            "日均总辐射",
            format!("{:.2} kWh/m²/day", p.avg_solar_kwh),
            "水平面".to_string(),
        ),
        (
            "平均云量",
            format!("{:.0} %", p.avg_cloud_pct),
            format!("{}–{} 年", p.start_year, p.end_year),
        ),
        (
            "海拔 / 坡度",
            format!("{:.0} m / {:.1}°", p.elevation_m, p.slope_deg),
            slope_note(p.slope_deg),
        ),
    ];
    let mut row = h_flex().w_full().gap_3().flex_wrap();
    for (title, value, note) in cards {
        row = row.child(stat_card(theme, metrics, title, value, &note));
    }
    col = col.child(row);

    col = col.child(yield_card(p, theme, metrics));

    col = col.child(chart_card(
        theme,
        metrics,
        format!(
            "月度对比 · {}–{} 年（每格左柱 风速 m/s，右柱 辐照 kWh/m²/day）",
            p.start_year, p.end_year
        ),
        monthly_chart(p, theme, metrics),
    ));
    col = col.child(chart_card(
        theme,
        metrics,
        "24 小时平均曲线（风速 m/s · 辐照 kWh/m²/day 换算）".to_string(),
        diurnal_chart(p, theme, metrics),
    ));
    col = col.child(chart_card(
        theme,
        metrics,
        "风向玫瑰 · 16 扇区频率 %".to_string(),
        rose_chart(p, theme, metrics),
    ));

    col = col.child(
        div()
            .text_size(metrics.type_caption())
            .text_color(theme.muted_foreground.opacity(0.85))
            .child(format!(
                "数据来源：Open-Meteo ERA5 再分析（9–30 km）· {}–{} 年 · 粗略估算，不构成投资建议",
                p.start_year, p.end_year
            )),
    );
    col.into_any_element()
}

fn slope_note(slope: f64) -> String {
    if slope > 15.0 {
        "⚠ 陡坡红线".to_string()
    } else {
        "5 点 DEM 阵列".to_string()
    }
}

fn stat_card(
    theme: &Theme,
    metrics: &LayoutMetrics,
    title: &str,
    value: String,
    note: &str,
) -> AnyElement {
    v_flex()
        .flex_1()
        .min_w(metrics.px(150.0_f32))
        .gap_1()
        .p(metrics.px(14.))
        .rounded(metrics.radius_lg())
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_sm()
        .child(
            div()
                .text_size(metrics.type_label())
                .text_color(theme.muted_foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_size(metrics.type_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(value),
        )
        .child(
            div()
                .text_size(metrics.type_caption())
                .text_color(theme.muted_foreground.opacity(0.8))
                .child(note.to_string()),
        )
        .into_any_element()
}

fn yield_card(p: &Profile, theme: &Theme, metrics: &LayoutMetrics) -> AnyElement {
    v_flex()
        .w_full()
        .gap_2()
        .p(metrics.px(16.))
        .rounded(metrics.radius_lg())
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_sm()
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_size(metrics.type_body())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child("年发电量粗估"),
                )
                .child(badge(metrics, "toy 模型 · 仅供参考", theme.warning)),
        )
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(stat_card(
                    theme,
                    metrics,
                    "风电（默认 50MW）",
                    format!("{:.0} 万kWh", p.wind_annual_10k_kwh),
                    &format!("密度折损 ×{:.3}", p.density_derating),
                ))
                .child(stat_card(
                    theme,
                    metrics,
                    "光伏（默认 20MW）",
                    format!("{:.0} 万kWh", p.solar_annual_10k_kwh),
                    &format!("PR {:.2}", p.solar_pr),
                )),
        )
        .into_any_element()
}

fn chart_card(
    theme: &Theme,
    metrics: &LayoutMetrics,
    title: String,
    body: AnyElement,
) -> AnyElement {
    v_flex()
        .w_full()
        .gap_2()
        .p(metrics.px(16.))
        .rounded(metrics.radius_lg())
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_sm()
        .child(
            div()
                .text_size(metrics.type_body())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(title),
        )
        .child(body)
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Canvas 图表
// ---------------------------------------------------------------------------

const CHART_H: f32 = 180.0;

fn chart_canvas(
    metrics: &LayoutMetrics,
    paint: impl Fn(Bounds<Pixels>, &mut PaintCtx) + Send + 'static,
) -> AnyElement {
    div()
        .w_full()
        .h(metrics.px(CHART_H))
        .rounded(metrics.radius())
        .overflow_hidden()
        .child(
            canvas(
                move |_b, _w, _cx| {},
                move |bounds, _, window, _cx| {
                    paint(bounds, &mut PaintCtx { window });
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// 绘制上下文：Theme 含 Rc 字段不可 Send，绘制时只用 Copy 的颜色与标量。
struct PaintCtx<'a> {
    window: &'a mut gpui_kit::Window,
}

impl<'a> PaintCtx<'a> {
    fn window(&mut self) -> &mut gpui_kit::Window {
        self.window
    }
}

/// 绘制所需的 Copy 颜色集（Theme 本体含 Rc 不可跨线程）。
#[derive(Clone, Copy)]
struct ChartColors {
    axis: Hsla,
    wind: Hsla,
    solar: Hsla,
}

impl ChartColors {
    fn from_theme(theme: &Theme) -> Self {
        Self {
            axis: theme.border,
            wind: wind_color(),
            solar: solar_color(),
        }
    }
}

/// 绘制所需的 Copy 标量集。
#[derive(Clone, Copy)]
struct ChartScales {
    scale: f32,
}

fn monthly_chart(p: &Profile, theme: &Theme, metrics: &LayoutMetrics) -> AnyElement {
    let wind = p.wind_monthly;
    let solar = p.solar_monthly;
    let colors = ChartColors::from_theme(theme);
    let scales = ChartScales { scale: metrics.scale() };
    let plot = chart_canvas(metrics, move |bounds, ctx| {
        paint_monthly(bounds, &wind, &solar, colors, scales, &mut *ctx)
    });
    // 12 月份标签 overlay：沿绘图区横向排布（canvas 宽度约 260px 时左轴 30px）。
    let mut labels = div().absolute().inset_0();
    for (i, m) in profiler::MONTHS.iter().enumerate() {
        let x_frac = 30.0_f32 / 260.0 + (1.0 - 30.0 / 260.0 - 0.03) * (i as f32 + 0.5) / 12.0;
        labels = labels.child(
            div()
                .absolute()
                .left(relative(x_frac))
                .bottom(relative(0.02))
                .text_size(metrics.px(8.5_f32))
                .text_color(theme.muted_foreground)
                .child(*m),
        );
    }
    div()
        .relative()
        .w_full()
        .h(metrics.px(CHART_H))
        .child(plot)
        .child(labels)
        .into_any_element()
}

fn diurnal_chart(p: &Profile, theme: &Theme, metrics: &LayoutMetrics) -> AnyElement {
    let wind = p.wind_diurnal;
    let solar = p.solar_diurnal;
    let colors = ChartColors::from_theme(theme);
    let scales = ChartScales { scale: metrics.scale() };
    chart_canvas(metrics, move |bounds, ctx| {
        paint_diurnal(bounds, &wind, &solar, colors, scales, ctx)
    })
}

fn rose_chart(p: &Profile, theme: &Theme, metrics: &LayoutMetrics) -> AnyElement {
    let rose = p.wind_rose;
    let colors = ChartColors::from_theme(theme);
    let scales = ChartScales { scale: metrics.scale() };
    let plot = chart_canvas(metrics, move |bounds, ctx| {
        paint_rose(bounds, &rose, colors, scales, ctx)
    });
    // 16 方位标签 overlay：N 在正上，顺时针；相对定位由容器 100% 尺寸近似。
    let mut labels = div().absolute().inset_0();
    for sector in 0..16 {
        let ang = sector as f32 * 22.5_f32.to_radians() - std::f32::consts::FRAC_PI_2;
        labels = labels.child(
            div()
                .absolute()
                .left(relative(0.5 + 0.46 * ang.cos()))
                .top(relative(0.5 + 0.46 * ang.sin()))
                .text_size(metrics.px(9.0_f32))
                .text_color(theme.muted_foreground)
                .child(ROSE_LABELS[sector]),
        );
    }
    div()
        .relative()
        .w_full()
        .h(metrics.px(CHART_H))
        .child(plot)
        .child(labels)
        .into_any_element()
}

// 绘制原语 -------------------------------------------------------------------

/// 画一个轴对齐矩形。
fn rect(window: &mut gpui_kit::Window, x: f32, y: f32, w: f32, h: f32, color: Hsla) {
    window.paint_quad(fill(
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w.max(0.0)), px(h.max(0.0))),
        },
        color,
    ));
}

/// 两点间线段（用旋转矩形近似：把线拆成多段阶梯，段长 = max(|dx|,|dy|) 分辨率足够）。
fn line(window: &mut gpui_kit::Window, x1: f32, y1: f32, x2: f32, y2: f32, color: Hsla, width: f32) {
    let steps = ((x2 - x1).abs().max((y2 - y1).abs()) / 2.0).ceil().max(1.0) as usize;
    let dx = (x2 - x1) / steps as f32;
    let dy = (y2 - y1) / steps as f32;
    let mut x = x1;
    let mut y = y1;
    for _ in 0..steps {
        let nx = x + dx;
        let ny = y + dy;
        let (rx, ry) = ((x + nx) * 0.5, (y + ny) * 0.5);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(rx - width * 0.5), px(ry - width * 0.5)),
                size: size(px(width), px(width)),
            },
            color,
        ));
        x = nx;
        y = ny;
    }
}

fn wind_color() -> Hsla {
    province::map_palette::selected("wind")
}

fn solar_color() -> Hsla {
    province::map_palette::selected("solar")
}

// 月度双柱图 -----------------------------------------------------------------

fn paint_monthly(
    bounds: Bounds<Pixels>,
    wind: &[f64; 12],
    solar: &[f64; 12],
    colors: ChartColors,
    scales: ChartScales,
    ctx: &mut PaintCtx,
) {
    if bounds.size.width.as_f32() < 60.0 {
        return;
    }
    let window = ctx.window();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let pad_l = 30.0 * scales.scale;
    let pad_b = 6.0 * scales.scale;
    let axis = colors.axis;
    let plot_w = w - pad_l - 8.0;
    let half = (h - pad_b) / 2.0;
    let wind_max = wind.iter().cloned().fold(0.0_f64, f64::max).max(0.001);
    let solar_max = solar.iter().cloned().fold(0.0_f64, f64::max).max(0.001);
    let slot = plot_w / 12.0;
    let bar_w = slot * 0.30;
    let x0 = bounds.origin.x.as_f32();
    let y0 = bounds.origin.y.as_f32();
    let top = y0 + half - 2.0; // 风速半区基线（中轴）
    let bottom = y0 + 2.0 * half + 2.0; // 辐照半区基线

    // 轴。
    rect(window, x0 + pad_l, y0, 1.0, 2.0 * half + 4.0, axis);
    rect(window, x0 + pad_l, top, plot_w, 1.0, axis.opacity(0.55));
    rect(window, x0 + pad_l, bottom, plot_w, 1.0, axis);

    for i in 0..12 {
        let cx = x0 + pad_l + slot * (i as f32 + 0.5);
        // 风速：从中轴向上。
        let wh = (wind[i] / wind_max) as f32 * (half - 4.0);
        rect(window, cx - bar_w - 1.0, top - wh, bar_w, wh, colors.wind);
        // 辐照：从中轴向下。
        let sh = (solar[i] / solar_max) as f32 * (half - 4.0);
        rect(window, cx + 1.0, top + 1.0, bar_w, sh, colors.solar);
    }
}

// 24 小时双折线 ---------------------------------------------------------------

fn paint_diurnal(
    bounds: Bounds<Pixels>,
    wind: &[f64; 24],
    solar: &[f64; 24],
    colors: ChartColors,
    scales: ChartScales,
    ctx: &mut PaintCtx,
) {
    if bounds.size.width.as_f32() < 60.0 {
        return;
    }
    let window = ctx.window();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let pad_l = 30.0 * scales.scale;
    let pad_b = 6.0 * scales.scale;
    let pad_t = 6.0 * scales.scale;
    let axis = colors.axis;
    let plot_w = w - pad_l - 8.0;
    let plot_h = h - pad_b - pad_t;
    let x0 = bounds.origin.x.as_f32() + pad_l;
    let y0 = bounds.origin.y.as_f32() + pad_t;
    let combined_max = wind
        .iter()
        .chain(solar.iter())
        .cloned()
        .fold(0.0_f64, f64::max)
        .max(0.001);

    // 轴。
    rect(window, x0, y0, 1.0, plot_h, axis);
    rect(window, x0, y0 + plot_h, plot_w, 1.0, axis);

    let mut polyline = |data: &[f64; 24], color: Hsla| {
        let mut prev: Option<(f32, f32)> = None;
        for (i, v) in data.iter().enumerate() {
            let x = x0 + plot_w * i as f32 / 23.0;
            let y = y0 + plot_h - (*v / combined_max) as f32 * plot_h;
            if let Some((lx, ly)) = prev {
                line(window, lx, ly, x, y, color, 1.6);
            }
            prev = Some((x, y));
        }
    };
    polyline(wind, colors.wind);
    polyline(solar, colors.solar);
}

// 风向玫瑰 -------------------------------------------------------------------


const ROSE_LABELS: [&str; 16] = [
    "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW",
    "NNW",
];

fn paint_rose(
    bounds: Bounds<Pixels>,
    rose: &[f64; 16],
    colors: ChartColors,
    scales: ChartScales,
    ctx: &mut PaintCtx,
) {
    if bounds.size.width.as_f32() < 60.0 {
        return;
    }
    let window = ctx.window();
    let cx = bounds.origin.x.as_f32() + bounds.size.width.as_f32() * 0.5;
    let cy = bounds.origin.y.as_f32() + bounds.size.height.as_f32() * 0.5;
    let r_max = (bounds.size.width.as_f32().min(bounds.size.height.as_f32())) * 0.5
        - 14.0 * scales.scale;
    let r_max = r_max.max(10.0);
    let freq_max = rose.iter().cloned().fold(0.0_f64, f64::max).max(0.001);
    let color = colors.wind;

    // 参考圈：3 档圆圈（折线近似）。
    for frac in [0.33_f32, 0.66, 1.0] {
        let r = r_max * frac;
        let mut prev: Option<(f32, f32)> = None;
        for k in 0..=48 {
            let ang = std::f32::consts::TAU * k as f32 / 48.0;
            let (x, y) = (cx + r * ang.cos(), cy + r * ang.sin());
            if let Some((lx, ly)) = prev {
                line(window, lx, ly, x, y, colors.axis.opacity(0.5), 1.0);
            }
            prev = Some((x, y));
        }
    }

    // 16 扇区填充：每扇区一个三角扇路径（中心 + 弧上 7 点）。
    let seg_per_sector = 6;
    let half_span = 11.25_f32.to_radians();
    for sector in 0..16 {
        let freq = rose[sector];
        if freq <= 0.0 {
            continue;
        }
        let r = (freq / freq_max) as f32 * r_max;
        let center_angle = sector as f32 * 22.5_f32.to_radians();
        let mut builder = PathBuilder::fill();
        builder.move_to(point(px(cx), px(cy)));
        for k in 0..=seg_per_sector {
            let ang = ang_of(center_angle, half_span, k, seg_per_sector);
            let vx = cx + r * ang.cos();
            let vy = cy + r * ang.sin();
            builder.line_to(point(px(vx), px(vy)));
        }
        builder.close();
        if let Ok(path) = builder.build() {
            window.paint_path(path, color.opacity(0.78));
        }
    }

    // 方位标签用 overlay div 渲染（见 rose_chart），canvas 内不绘制文本。
}

/// 扇区 k 采样点角度（扇区中心 ± 11.25°）。
fn ang_of(center: f32, half: f32, k: usize, n: usize) -> f32 {
    center - half + 2.0 * half * k as f32 / n as f32
}
