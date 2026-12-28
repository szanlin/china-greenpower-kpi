//! 省份地图资产（`assets/provinces.bin`）解码、区域适用省份解析与信息图卡片。
//!
//! 地图来自仓库根 `geo_province.geojson` 的离线简化：34 个省级行政区
//! MultiPolygon 按 0.0125°（1/80°）量化、Douglas–Peucker 简化；主图保留
//! 面积 ≥0.0005°² 且大部分位于 17.5°N 以北的 139 个多边形，南海诸岛
//! 259 个低纬多边形与 21 条南海界线单独保存在 inset 数据中。
//! 二进制布局（小端）见 `decode()`。

use gpui_kit::component::{h_flex, theme::Theme, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, div, fill, point, px, size, AnyElement, Bounds, ContentMask, FontWeight, Hsla, Path,
    PathBuilder, Pixels, Window,
};

use crate::layout::LayoutMetrics;
use crate::model::Region;

/// 资产生成时使用的量化步长（1/80°）。
const QUANT: f32 = 0.0125;
/// 资产生成时东经减去的偏移（5000 × 0.0125° = 62.5°E）。
/// 存储值为 `round(lon / QUANT) - ORIGIN_X_Q`；纬度直接存 `round(lat / QUANT)`。
const ORIGIN_X_Q: f32 = 5000.0;

/// 主图经纬度窗口：覆盖大陆、海南、台湾及近海。
pub(crate) const MAIN_BOUNDS: (f32, f32, f32, f32) = (73.0, 17.5, 136.0, 54.0);
/// 南海 inset 经纬度窗口。
pub(crate) const SOUTH_BOUNDS: (f32, f32, f32, f32) = (106.0, 2.5, 123.5, 24.0);

/// 地图数据可视化调色板。
///
/// 地图填充色本身是数据可视化语义（适用/不适用/界线），不属于界面 chrome，
/// 因此集中在此处按明暗主题给出两套经审计的取值（见 specs.md §9）：
/// 亮色沿用原浅蓝底，暗色切换为深蓝灰底；其余非地图 UI 一律 `theme.*`。
pub(crate) mod map_palette {
    use gpui_kit::{hsla, Hsla};
    use std::sync::atomic::{AtomicBool, Ordering};

    static DARK: AtomicBool = AtomicBool::new(false);

    fn dark() -> bool {
        DARK.load(Ordering::Relaxed)
    }

    /// 渲染入口按当前主题同步一次明暗状态。地图绘制闭包拿不到主题模式，
    /// 用进程内 hint 传递；值随主题切换更新，与窗口刷新同帧生效。
    pub fn sync_dark_hint(is_dark: bool) {
        DARK.store(is_dark, Ordering::Relaxed);
    }

    /// 能源主色：光伏蓝 / 风电青，明暗各一档（暗色提亮保证对比度）。
    pub fn selected(energy: &str) -> Hsla {
        if energy == "wind" {
            hsla(0.54, 0.68, if dark() { 0.62 } else { 0.50 }, 1.0)
        } else {
            hsla(0.6159, 0.725, if dark() { 0.62 } else { 0.50 }, 1.0)
        }
    }

    pub fn badge(energy: &str) -> Hsla {
        if energy == "wind" {
            hsla(0.54, 0.68, if dark() { 0.58 } else { 0.46 }, 1.0)
        } else {
            hsla(0.6159, 0.725, if dark() { 0.58 } else { 0.50 }, 1.0)
        }
    }
    pub fn unselected_fill() -> Hsla {
        if dark() {
            hsla(0.61, 0.20, 0.26, 1.0)
        } else {
            hsla(0.61, 0.22, 0.91, 1.0)
        }
    }
    pub fn unselected_stroke() -> Hsla {
        if dark() {
            hsla(0.61, 0.20, 0.36, 1.0)
        } else {
            hsla(0.61, 0.24, 0.74, 1.0)
        }
    }
    pub fn boundary() -> Hsla {
        hsla(0.61, 0.25, if dark() { 0.62 } else { 0.50 }, 0.90)
    }
    pub fn canvas_fill() -> Hsla {
        if dark() {
            hsla(0.61, 0.24, 0.17, 1.0)
        } else {
            hsla(0.61, 0.30, 0.975, 1.0)
        }
    }
    pub fn inset_fill() -> Hsla {
        if dark() {
            hsla(0.61, 0.24, 0.20, 1.0)
        } else {
            hsla(0.61, 0.30, 0.99, 1.0)
        }
    }
}

/// 34 个省级行政区全称（与 `geo_province.geojson` 的 `name` 字段一致）。
const PROVINCE_NAMES: [&str; 34] = [
    "河南省",
    "浙江省",
    "海南省",
    "台湾省",
    "甘肃省",
    "湖北省",
    "天津市",
    "内蒙古自治区",
    "广西壮族自治区",
    "江苏省",
    "山东省",
    "北京市",
    "西藏自治区",
    "青海省",
    "重庆市",
    "澳门特别行政区",
    "吉林省",
    "福建省",
    "广东省",
    "上海市",
    "江西省",
    "香港特别行政区",
    "黑龙江省",
    "山西省",
    "云南省",
    "四川省",
    "安徽省",
    "宁夏回族自治区",
    "辽宁省",
    "湖南省",
    "陕西省",
    "河北省",
    "新疆维吾尔自治区",
    "贵州省",
];

#[derive(Clone, Debug)]
pub struct Ring {
    /// 存储量化坐标：东经为 `lon/QUANT - 5000`，北纬为 `lat/QUANT`。
    pub points: Vec<(i16, i16)>,
}

#[derive(Clone, Debug)]
pub struct Polygon {
    /// 第一个 ring 为外环，其余为洞（EvenOdd 填充）。
    pub rings: Vec<Ring>,
}

#[derive(Clone, Debug)]
pub struct Province {
    pub name: String,
    pub main: Vec<Polygon>,
    pub south: Vec<Polygon>,
}

#[derive(Clone, Debug)]
pub struct BorderLine {
    pub points: Vec<(i16, i16)>,
}

#[derive(Clone, Debug)]
pub struct MapData {
    pub provinces: Vec<Province>,
    pub borders: Vec<BorderLine>,
}

/// 解析 `region.applicability` 为省份 feature 全称列表（保持原顺序、去重）。
///
/// 兼容 `内蒙古自治区（蒙西）`、`内蒙古自治区（蒙东）`、`内蒙古自治区蒙西电网范围`
/// 等带括号/限定语写法，统一映射到 `内蒙古自治区`。
pub fn applicable_provinces(applicability: Option<&str>) -> Vec<&'static str> {
    let Some(raw) = applicability else {
        return Vec::new();
    };
    let mut out: Vec<&'static str> = Vec::new();
    for token in raw.split(['、', ',', '，', ';', '；']) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let matched = PROVINCE_NAMES
            .iter()
            .copied()
            .find(|full| token == *full || token.starts_with(*full));
        if let Some(name) = matched {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// 从 `applicability` 拆成显示用标签（保留数据库原始短语，如 内蒙古（蒙西））。
pub fn applicability_labels(applicability: Option<&str>) -> Vec<String> {
    let Some(raw) = applicability else {
        return Vec::new();
    };
    raw.split(['、', ',', '，', ';', '；'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

// ---------------------------------------------------------------------------
// 二进制解码
// ---------------------------------------------------------------------------

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn u16(&mut self) -> Option<u16> {
        let v = u16::from_le_bytes(self.data.get(self.pos..self.pos + 2)?.try_into().ok()?);
        self.pos += 2;
        Some(v)
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let slice = self.data.get(self.pos..self.pos + n)?;
        self.pos += n;
        Some(slice)
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u16()? as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes).ok().map(str::to_string)
    }

    fn polygon(&mut self) -> Option<Polygon> {
        let ring_count = self.u16()? as usize;
        let mut rings = Vec::with_capacity(ring_count);
        for _ in 0..ring_count {
            let point_count = self.u16()? as usize;
            let mut points = Vec::with_capacity(point_count);
            for _ in 0..point_count {
                let x = self.u16()? as i16;
                let y = self.u16()? as i16;
                points.push((x, y));
            }
            rings.push(Ring { points });
        }
        Some(Polygon { rings })
    }
}

pub fn decode(bytes: &[u8]) -> Option<MapData> {
    let mut r = Reader::new(bytes);
    if r.take(4)? != b"WSPM" || r.u16()? != 1 {
        return None;
    }
    let name_count = r.u16()? as usize;
    let mut names = Vec::with_capacity(name_count);
    for _ in 0..name_count {
        names.push(r.string()?);
    }
    let _main_region_count = r.u16()? as usize;
    let _south_region_count = r.u16()? as usize;
    let mut entries = Vec::with_capacity(name_count);
    for _ in 0..name_count {
        let name_index = r.u16()? as usize;
        let main_count = r.u16()? as usize;
        let south_count = r.u16()? as usize;
        entries.push((name_index, main_count, south_count));
    }
    if entries.len() != name_count || names.len() != name_count {
        return None;
    }

    // 文件布局：先按 entry 顺序保存全部主图 polys，再保存全部南海 inset polys。
    let mut main_lists: Vec<Vec<Polygon>> = Vec::with_capacity(name_count);
    for &(_, main_count, _) in &entries {
        let mut polys = Vec::with_capacity(main_count);
        for _ in 0..main_count {
            polys.push(r.polygon()?);
        }
        main_lists.push(polys);
    }
    let mut south_lists: Vec<Vec<Polygon>> = Vec::with_capacity(name_count);
    for &(_, _, south_count) in &entries {
        let mut polys = Vec::with_capacity(south_count);
        for _ in 0..south_count {
            polys.push(r.polygon()?);
        }
        south_lists.push(polys);
    }

    let mut provinces = Vec::with_capacity(name_count);
    for (i, &(name_index, _, _)) in entries.iter().enumerate() {
        let name = names.get(name_index)?.clone();
        provinces.push(Province {
            name,
            main: std::mem::take(&mut main_lists[i]),
            south: std::mem::take(&mut south_lists[i]),
        });
    }

    let border_count = r.u16()? as usize;
    let mut borders = Vec::with_capacity(border_count);
    for _ in 0..border_count {
        let point_count = r.u16()? as usize;
        let mut points = Vec::with_capacity(point_count);
        for _ in 0..point_count {
            let x = r.u16()? as i16;
            let y = r.u16()? as i16;
            points.push((x, y));
        }
        borders.push(BorderLine { points });
    }
    Some(MapData { provinces, borders })
}

/// 内嵌于二进制的省份地图（约 36 KB，替代 1.7 MB 原始 GeoJSON）。
pub fn embedded() -> Option<MapData> {
    decode(include_bytes!("../assets/provinces.bin"))
}

// ---------------------------------------------------------------------------
// 投影
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(crate) struct Projection {
    /// 地理窗口内每度对应的像素数（等经纬投影，按宽度/高度取小者）。
    pub(crate) scale: f32,
    pub(crate) origin_x: f32,
    pub(crate) origin_y: f32,
}

impl Projection {
    pub(crate) fn new(bounds: (f32, f32, f32, f32), viewport: Bounds<Pixels>) -> Self {
        let (min_x, min_y, max_x, max_y) = bounds;
        let span_x = (max_x - min_x).max(0.001);
        let span_y = (max_y - min_y).max(0.001);
        let w = viewport.size.width.as_f32();
        let h = viewport.size.height.as_f32();
        let scale = (w / span_x).min(h / span_y);
        // 地理窗口在视口内居中。
        let used_w = span_x * scale;
        let used_h = span_y * scale;
        let origin_x = viewport.origin.x.as_f32() + (w - used_w) * 0.5 - min_x * scale;
        let origin_y = viewport.origin.y.as_f32() + (h - used_h) * 0.5 + max_y * scale;
        Self {
            scale,
            origin_x,
            origin_y,
        }
    }

    fn project(&self, q: (i16, i16)) -> (f32, f32) {
        let lon = (q.0 as f32 + ORIGIN_X_Q) * QUANT;
        let lat = q.1 as f32 * QUANT;
        let x = self.origin_x + lon * self.scale;
        let y = self.origin_y - lat * self.scale;
        (x, y)
    }

    /// 经纬度 → 屏幕像素（选点标记用）。
    pub(crate) fn project_lonlat(&self, lon: f64, lat: f64) -> (f32, f32) {
        (
            self.origin_x + lon as f32 * self.scale,
            self.origin_y - lat as f32 * self.scale,
        )
    }

    /// 屏幕像素 → 经纬度（等经纬逆变换）。
    fn unproject(&self, x: f32, y: f32) -> (f64, f64) {
        let lon = (x - self.origin_x) / self.scale;
        let lat = (self.origin_y - y) / self.scale;
        (lon as f64, lat as f64)
    }
}

/// 屏幕点击 → 经纬度。主图窗口与南海 inset 各自逆投影；
/// 返回 `None` 表示落在国界外包框之外。
pub fn pick_lonlat(
    canvas_bounds: Bounds<Pixels>,
    pos: (f32, f32),
    metrics: &LayoutMetrics,
) -> Option<(f64, f64)> {
    if canvas_bounds.size.width.as_f32() <= 1.0 || canvas_bounds.size.height.as_f32() <= 1.0 {
        return None;
    }
    // listener 传来的 pos 相对 canvas；map_regions/Projection 均以窗口绝对坐标工作，
    // 与 paint 保持一致，这里统一换算成绝对坐标再做命中与逆投影。
    let (x, y) = (
        pos.0 + canvas_bounds.origin.x.as_f32(),
        pos.1 + canvas_bounds.origin.y.as_f32(),
    );
    let w = canvas_bounds.size.width.as_f32();
    let h = canvas_bounds.size.height.as_f32();
    let (rx, ry) = (pos.0, pos.1);
    if !(0.0..w).contains(&rx) || !(0.0..h).contains(&ry) {
        return None;
    }
    let regions = map_regions(canvas_bounds, metrics);
    let inset = regions.inset;
    let in_inset = x >= inset.origin.x.as_f32()
        && x < inset.origin.x.as_f32() + inset.size.width.as_f32()
        && y >= inset.origin.y.as_f32()
        && y < inset.origin.y.as_f32() + inset.size.height.as_f32();
    let (lon, lat) = if in_inset {
        Projection::new(SOUTH_BOUNDS, inset).unproject(x, y)
    } else {
        Projection::new(MAIN_BOUNDS, regions.main).unproject(x, y)
    };
    if !(-180.0..=180.0).contains(&lon) || !(-90.0..=90.0).contains(&lat) {
        return None;
    }
    Some((lon, lat))
}

/// 点是否在量化多边形集合内（EvenOdd 射线法，坐标同一量化域内比较）。
pub fn point_in_polygons(lon: f64, lat: f64, polygons: &[Polygon]) -> bool {
    // 与存储一致：x 存 round(lon/QUANT) - ORIGIN_X_Q，y 存 round(lat/QUANT)。
    let qx = (lon / QUANT as f64).round() - ORIGIN_X_Q as f64;
    let qy = (lat / QUANT as f64).round();
    let mut inside = false;
    for polygon in polygons {
        for ring in &polygon.rings {
            let pts = &ring.points;
            let n = pts.len();
            if n < 3 {
                continue;
            }
            let mut j = n - 1;
            for i in 0..n {
                let (xi, yi) = (pts[i].0 as f64, pts[i].1 as f64);
                let (xj, yj) = (pts[j].0 as f64, pts[j].1 as f64);
                if (yi > qy) != (yj > qy) && qx < (xj - xi) * (qy - yi) / (yj - yi) + xi {
                    inside = !inside;
                }
                j = i;
            }
        }
    }
    inside
}

/// 点所在省份名（主图 + 南海 inset 一起搜）。
pub fn province_at(map: &MapData, lon: f64, lat: f64) -> Option<String> {
    map.provinces
        .iter()
        .find(|p| point_in_polygons(lon, lat, &p.main) || point_in_polygons(lon, lat, &p.south))
        .map(|p| p.name.clone())
}

// ---------------------------------------------------------------------------
// 地图绘制
// ---------------------------------------------------------------------------

fn build_polygons(projection: Projection, polygons: &[Polygon]) -> Vec<Path> {
    let mut paths = Vec::with_capacity(polygons.len());
    for polygon in polygons {
        let mut builder = PathBuilder::fill();
        for ring in &polygon.rings {
            if ring.points.is_empty() {
                continue;
            }
            for (i, &p) in ring.points.iter().enumerate() {
                let (x, y) = projection.project(p);
                if i == 0 {
                    builder.move_to(point(px(x), px(y)));
                } else {
                    builder.line_to(point(px(x), px(y)));
                }
            }
            builder.close();
        }
        if let Ok(path) = builder.build() {
            paths.push(path);
        }
    }
    paths
}

fn build_borders(projection: Projection, borders: &[BorderLine]) -> Vec<Path> {
    let mut paths = Vec::with_capacity(borders.len());
    for line in borders {
        if line.points.len() < 2 {
            continue;
        }
        // 南海九段线按 inset 缩放后的线宽约 1px。
        let mut builder = PathBuilder::stroke(px((projection.scale * 0.09).clamp(0.55, 1.2)));
        for (i, &p) in line.points.iter().enumerate() {
            let (x, y) = projection.project(p);
            if i == 0 {
                builder.move_to(point(px(x), px(y)));
            } else {
                builder.line_to(point(px(x), px(y)));
            }
        }
        if let Ok(path) = builder.build() {
            paths.push(path);
        }
    }
    paths
}

/// 主图与南海 inset 的互不重叠矩形；主图占左侧全高，inset 固定在右下角。
///
/// `ContentMask` 只能做矩形裁剪，无法从主图矩形中挖洞；因此不把 inset 叠在主图上，
/// 而是为它保留独立右侧列，保证台湾岛及华东大陆不被遮挡。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MapRegions {
    pub main: Bounds<Pixels>,
    pub inset: Bounds<Pixels>,
}

pub(crate) fn map_regions(bounds: Bounds<Pixels>, metrics: &LayoutMetrics) -> MapRegions {
    let scale = metrics.scale();
    let margin = 8.0_f32 * scale;
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();

    let inset_w = (width * 0.20)
        .clamp(64.0 * scale, 96.0 * scale)
        .min((width * 0.35).max(1.0));
    let inset_h = (inset_w * 0.92).min((height - 2.0 * margin).max(1.0));
    let inset = Bounds {
        origin: point(
            px(bounds.origin.x.as_f32() + width - inset_w - margin),
            px(bounds.origin.y.as_f32() + height - inset_h - margin),
        ),
        size: size(px(inset_w), px(inset_h)),
    };

    // 主图占据 inset 左侧的完整高度；两矩形之间保留 2*margin 的间距。
    let main_w = (width - inset_w - 2.0 * margin).max(1.0);
    let main = Bounds {
        origin: bounds.origin,
        size: size(px(main_w), px(height.max(1.0))),
    };
    MapRegions { main, inset }
}

#[cfg(test)]
fn rects_intersect(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let ax0 = a.origin.x.as_f32();
    let ay0 = a.origin.y.as_f32();
    let ax1 = ax0 + a.size.width.as_f32();
    let ay1 = ay0 + a.size.height.as_f32();
    let bx0 = b.origin.x.as_f32();
    let by0 = b.origin.y.as_f32();
    let bx1 = bx0 + b.size.width.as_f32();
    let by1 = by0 + b.size.height.as_f32();
    ax0 < bx1 && ax1 > bx0 && ay0 < by1 && ay1 > by0
}

pub(crate) fn paint_map(
    bounds: Bounds<Pixels>,
    data: &MapData,
    selected: &[&'static str],
    energy: &'static str,
    theme: &Theme,
    metrics: &LayoutMetrics,
    window: &mut Window,
) {
    if bounds.size.width.as_f32() <= 1.0 || bounds.size.height.as_f32() <= 1.0 {
        return;
    }

    let regions = map_regions(bounds, metrics);
    let main_bounds = regions.main;
    let inset_bounds = regions.inset;
    let scale = metrics.scale();

    let main_projection = Projection::new(MAIN_BOUNDS, main_bounds);
    let inset_projection = Projection::new(SOUTH_BOUNDS, inset_bounds);

    let selected_color = map_palette::selected(energy);
    let unselected_fill = map_palette::unselected_fill();
    let unselected_stroke = map_palette::unselected_stroke();
    let selected_fill = selected_color.opacity(0.82);
    let selected_stroke = selected_color;
    let border_color = map_palette::boundary();

    // 画布底 + 主图内容（裁剪到 main_bounds 内）。
    window.paint_quad(fill(bounds, map_palette::canvas_fill()));
    window.with_content_mask(
        Some(ContentMask {
            bounds: main_bounds,
        }),
        |window| {
            paint_grid(
                window,
                main_projection,
                main_bounds,
                MAIN_BOUNDS,
                10.0,
                theme,
                scale,
            );
            // 先画未选中省份，再画选中省份，确保高亮图层在最上方。
            for pass_selected in [false, true] {
                for province in &data.provinces {
                    if province.main.is_empty() {
                        continue;
                    }
                    let is_selected = selected.contains(&province.name.as_str());
                    if is_selected != pass_selected {
                        continue;
                    }
                    let (fill_color, stroke_color) = if is_selected {
                        (selected_fill, selected_stroke)
                    } else {
                        (unselected_fill, unselected_stroke)
                    };
                    for path in build_polygons(main_projection, &province.main) {
                        window.paint_path(path, fill_color);
                    }
                    paint_outlines(
                        window,
                        main_projection,
                        &province.main,
                        stroke_color,
                        0.75 * scale,
                    );
                }
            }
        },
    );

    // 南海诸岛 inset：独立裁剪，避免溢出到主图。
    window.paint_quad(fill(inset_bounds, map_palette::inset_fill()));
    window.with_content_mask(
        Some(ContentMask {
            bounds: inset_bounds,
        }),
        |window| {
            paint_grid(
                window,
                inset_projection,
                inset_bounds,
                SOUTH_BOUNDS,
                5.0,
                theme,
                scale,
            );
            for pass_selected in [false, true] {
                for province in &data.provinces {
                    if province.south.is_empty() {
                        continue;
                    }
                    let is_selected = selected.contains(&province.name.as_str());
                    if is_selected != pass_selected {
                        continue;
                    }
                    let (fill_color, stroke_color) = if is_selected {
                        (selected_fill, selected_stroke)
                    } else {
                        (unselected_fill, unselected_stroke)
                    };
                    for path in build_polygons(inset_projection, &province.south) {
                        window.paint_path(path, fill_color);
                    }
                    paint_outlines(
                        window,
                        inset_projection,
                        &province.south,
                        stroke_color,
                        0.6 * scale,
                    );
                }
            }
            for path in build_borders(inset_projection, &data.borders) {
                window.paint_path(path, border_color);
            }
        },
    );
    // inset 边框。
    let mut frame = PathBuilder::stroke(px(1.0 * scale));
    let ix0 = inset_bounds.origin.x.as_f32();
    let iy0 = inset_bounds.origin.y.as_f32();
    let ix1 = ix0 + inset_bounds.size.width.as_f32();
    let iy1 = iy0 + inset_bounds.size.height.as_f32();
    frame.move_to(point(px(ix0), px(iy0)));
    frame.line_to(point(px(ix1), px(iy0)));
    frame.line_to(point(px(ix1), px(iy1)));
    frame.line_to(point(px(ix0), px(iy1)));
    frame.close();
    if let Ok(path) = frame.build() {
        window.paint_path(path, theme.border);
    }
}

fn paint_grid(
    window: &mut Window,
    projection: Projection,
    bounds: Bounds<Pixels>,
    geo: (f32, f32, f32, f32),
    step: f32,
    theme: &Theme,
    scale: f32,
) {
    let color = theme.border.opacity(0.35);
    let stroke = px(0.6 * scale);
    let (min_x, min_y, max_x, max_y) = geo;
    let mut lon = (min_x / step).ceil() * step;
    while lon <= max_x {
        let x = projection.origin_x + lon * projection.scale;
        let mut builder = PathBuilder::stroke(stroke);
        builder.move_to(point(px(x), px(bounds.origin.y.as_f32())));
        builder.line_to(point(
            px(x),
            px(bounds.origin.y.as_f32() + bounds.size.height.as_f32()),
        ));
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
        lon += step;
    }
    let mut lat = (min_y / step).ceil() * step;
    while lat <= max_y {
        let y = projection.origin_y - lat * projection.scale;
        let mut builder = PathBuilder::stroke(stroke);
        builder.move_to(point(px(bounds.origin.x.as_f32()), px(y)));
        builder.line_to(point(
            px(bounds.origin.x.as_f32() + bounds.size.width.as_f32()),
            px(y),
        ));
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
        lat += step;
    }
}

fn paint_outlines(
    window: &mut Window,
    projection: Projection,
    polygons: &[Polygon],
    color: Hsla,
    width: f32,
) {
    for polygon in polygons {
        for ring in &polygon.rings {
            if ring.points.len() < 2 {
                continue;
            }
            let mut builder = PathBuilder::stroke(px(width));
            for (i, &p) in ring.points.iter().enumerate() {
                let (x, y) = projection.project(p);
                if i == 0 {
                    builder.move_to(point(px(x), px(y)));
                } else {
                    builder.line_to(point(px(x), px(y)));
                }
            }
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
    }
}

/// 省份信息图卡片：地图 + 适用省份标签 + 关键统计。
pub fn infographic_card(
    region: &Region,
    map: &MapData,
    energy: &'static str,
    theme: &Theme,
    metrics: &LayoutMetrics,
) -> AnyElement {
    let selected = applicable_provinces(region.applicability.as_deref());
    let labels = applicability_labels(region.applicability.as_deref());
    let count = selected.len();
    let energy_name = if energy == "wind" { "风电" } else { "光伏" };
    let energy_color = map_palette::badge(energy);

    let mut card = v_flex()
        .w_full()
        .gap_3()
        .p(metrics.px(16.))
        .rounded(metrics.radius_lg())
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_md();

    // 标题行：能源徽标 + 区域名 + 覆盖省份计数（窄栏允许换行）。
    card = card.child(
        h_flex()
            .w_full()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .px(metrics.px(8.))
                    .py(metrics.px(3.))
                    .rounded_full()
                    .bg(energy_color.opacity(0.14))
                    .text_size(metrics.type_label())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(energy_color)
                    .child(energy_name),
            )
            .child(
                div()
                    .text_size(metrics.type_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(format!("{} · 覆盖省份", region.name)),
            )
            .child(
                div()
                    .text_size(metrics.type_caption())
                    .text_color(theme.muted_foreground)
                    .child(format!("共 {count} 个省级行政区")),
            ),
    );

    // 地图主体：主图与 inset 各自占用互不重叠区域；高度随字号缩放。
    let map_height = metrics.px(190.0_f32);
    let map_data = map.clone();
    let selected_owned: Vec<&'static str> = selected.clone();
    let theme_owned = theme.clone();
    let map_metrics = *metrics;
    let map_el = div()
        .w_full()
        .h(map_height)
        .rounded(metrics.radius())
        .overflow_hidden()
        .bg(map_palette::canvas_fill())
        .child(
            canvas(
                move |_bounds, _window, _cx| {},
                move |bounds, _, window, _cx| {
                    paint_map(
                        bounds,
                        &map_data,
                        &selected_owned,
                        energy,
                        &theme_owned,
                        &map_metrics,
                        window,
                    );
                },
            )
            .size_full(),
        );
    card = card.child(map_el);

    // 图例 + 省份标签（窄栏允许换行）。
    let mut legend = h_flex()
        .w_full()
        .items_center()
        .flex_wrap()
        .gap_x_3()
        .gap_y_1();
    legend = legend
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .size(metrics.px(8.))
                        .rounded(metrics.px(2.))
                        .bg(energy_color.opacity(0.86)),
                )
                .child(
                    div()
                        .text_size(metrics.type_caption())
                        .text_color(theme.muted_foreground)
                        .child("适用省份"),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .size(metrics.px(8.))
                        .rounded(metrics.px(2.))
                        .bg(map_palette::unselected_fill())
                        .border_1()
                        .border_color(map_palette::unselected_stroke()),
                )
                .child(
                    div()
                        .text_size(metrics.type_caption())
                        .text_color(theme.muted_foreground)
                        .child("其他省份"),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .w(metrics.px(10.))
                        .h(metrics.px(1.5))
                        .bg(map_palette::boundary()),
                )
                .child(
                    div()
                        .text_size(metrics.type_caption())
                        .text_color(theme.muted_foreground)
                        .child("区域界线（含南海诸岛）"),
                ),
        );
    card = card.child(legend);

    let mut tags = h_flex().flex_wrap().gap_1p5();
    for label in &labels {
        tags = tags.child(
            div()
                .px(metrics.px(8.))
                .py(metrics.px(3.))
                .rounded_full()
                .bg(energy_color.opacity(0.14))
                .text_size(metrics.type_label())
                .text_color(theme.foreground)
                .child(label.clone()),
        );
    }
    if labels.is_empty() {
        tags = tags.child(
            div()
                .text_size(metrics.type_caption())
                .text_color(theme.muted_foreground)
                .child("该区域未配置适用省份清单"),
        );
    }
    card = card.child(tags);

    card.into_any_element()
}

/// 供单元测试使用的简易投影（与画布绘制一致）。
#[cfg(test)]
pub fn project_lonlat(
    bounds: (f32, f32, f32, f32),
    extent: (f32, f32),
    lon: f32,
    lat: f32,
) -> (f32, f32) {
    let viewport = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(extent.0), px(extent.1)),
    };
    let p = Projection::new(bounds, viewport);
    p.project((
        (lon / QUANT).round() as i16 - ORIGIN_X_Q as i16,
        (lat / QUANT).round() as i16,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_embedded_map_has_all_provinces() {
        let map = embedded().expect("embedded map should decode");
        assert_eq!(map.provinces.len(), 34);
        let total_main: usize = map
            .provinces
            .iter()
            .flat_map(|p| p.main.iter())
            .flat_map(|poly| poly.rings.iter())
            .map(|ring| ring.points.len())
            .sum();
        let total_south: usize = map
            .provinces
            .iter()
            .flat_map(|p| p.south.iter())
            .flat_map(|poly| poly.rings.iter())
            .map(|ring| ring.points.len())
            .sum();
        assert!(
            total_main > 5000,
            "main map should keep meaningful detail, got {total_main}"
        );
        assert!(
            total_south > 500,
            "south sea inset should keep detail, got {total_south}"
        );
        assert!(
            !map.borders.is_empty(),
            "nine-dash border lines should be present"
        );
    }

    #[test]
    fn applicability_parses_all_db_forms() {
        let east = applicable_provinces(Some("上海市、江苏省、浙江省、安徽省、福建省"));
        assert_eq!(east, vec!["上海市", "江苏省", "浙江省", "安徽省", "福建省"]);

        let north = applicable_provinces(Some(
            "北京市、天津市、河北省、山西省、山东省、内蒙古自治区（蒙西）",
        ));
        assert_eq!(north.len(), 6);
        assert_eq!(north[5], "内蒙古自治区");

        let mengxi = applicable_provinces(Some("内蒙古自治区蒙西电网范围"));
        assert_eq!(mengxi, vec!["内蒙古自治区"]);

        let mengdong = applicable_provinces(Some("辽宁省、吉林省、黑龙江省、内蒙古自治区（蒙东）"));
        assert_eq!(mengdong.last().copied(), Some("内蒙古自治区"));

        assert!(applicable_provinces(None).is_empty());
        assert!(applicable_provinces(Some("")).is_empty());
    }

    #[test]
    fn map_regions_do_not_overlap_and_keep_inset_visible() {
        for (font, viewport) in [
            (12.0, (1440.0, 900.0)),
            (16.0, (1440.0, 900.0)),
            (20.0, (1440.0, 900.0)),
            (16.0, (900.0, 640.0)),
        ] {
            let m = LayoutMetrics::from_viewport(size(px(viewport.0), px(viewport.1)), font);
            let scale = m.scale();
            for width in [256.0_f32, 328.0, 360.0, 450.0] {
                let card_width = width * scale;
                let height = 190.0 * scale;
                let bounds = Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(card_width), px(height)),
                };
                let regions = map_regions(bounds, &m);
                assert!(!rects_intersect(regions.main, regions.inset));
                let total_w = regions.main.size.width.as_f32();
                let inset = regions.inset;
                assert!(total_w > 0.0);
                assert!(inset.size.width.as_f32() >= 40.0 * scale);
                assert!(inset.size.height.as_f32() >= 40.0 * scale);
                assert!(inset.origin.x.as_f32() > regimes_x(&regions));
                assert!(inset.origin.x.as_f32() + inset.size.width.as_f32() <= card_width + 0.01);
                assert!(inset.origin.y.as_f32() + inset.size.height.as_f32() <= height + 0.01);
                // 主图覆盖台湾/华东所在的经度窗口中心，且不被 inset 遮挡。
                let main_projection = Projection::new(MAIN_BOUNDS, regions.main);
                let (taiwan_x, taiwan_y) = main_projection.project((
                    (121.0 / QUANT).round() as i16 - ORIGIN_X_Q as i16,
                    (23.7 / QUANT).round() as i16,
                ));
                assert!(
                    taiwan_x >= 0.0 && taiwan_x <= total_w,
                    "taiwan x={taiwan_x}"
                );
                assert!(taiwan_y >= 0.0 && taiwan_y <= regions.main.size.height.as_f32());
                assert!(!rects_intersect(
                    Bounds {
                        origin: point(px(taiwan_x), px(taiwan_y)),
                        size: size(px(1.), px(1.)),
                    },
                    inset
                ));
            }
        }
    }

    fn regimes_x(regions: &MapRegions) -> f32 {
        regions.main.origin.x.as_f32() + regions.main.size.width.as_f32()
    }

    #[test]
    fn projection_maps_lonlat_into_viewport() {
        // 河南大致范围 110.3–116.7°E, 31.4–36.4°N，投影后应落在主图视口内。
        let (x, y) = project_lonlat(MAIN_BOUNDS, (800.0, 500.0), 113.0, 34.0);
        assert!(x > 0.0 && x < 800.0, "x={x}");
        assert!(y > 0.0 && y < 500.0, "y={y}");
        // 纬度越高，屏幕 y 越小。
        let (_, y_north) = project_lonlat(MAIN_BOUNDS, (800.0, 500.0), 113.0, 44.0);
        assert!(y_north < y);
    }

    #[test]
    fn map_palette_switches_with_dark_hint() {
        // 亮色基准：未选中填充为浅色。
        map_palette::sync_dark_hint(false);
        let light_fill = map_palette::unselected_fill();
        assert!(light_fill.l > 0.9, "light unselected fill should be light");
        // 暗色：同一取值函数必须显著变暗，且两档主色随明暗提亮。
        map_palette::sync_dark_hint(true);
        let dark_fill = map_palette::unselected_fill();
        assert!(dark_fill.l < 0.4, "dark unselected fill should be dark");
        assert!(dark_fill.l < light_fill.l);
        assert!(map_palette::selected("solar").l > map_palette::unselected_fill().l);
        map_palette::sync_dark_hint(false);
    }

    #[test]
    fn point_in_polygons_hits_capital_misses_ocean() {
        let map = embedded().expect("embedded map");
        // 北京城区约 (116.41E, 39.90N)；黄海中部约 (123.0E, 35.0N) 无省覆盖。
        assert!(map
            .provinces
            .iter()
            .any(|p| point_in_polygons(116.41, 39.90, &p.main)));
        assert!(!map
            .provinces
            .iter()
            .any(|p| point_in_polygons(123.0, 35.0, &p.main)));
    }

    #[test]
    fn province_at_resolves_capital() {
        let map = embedded().expect("embedded map");
        let name = province_at(&map, 116.41, 39.90).expect("Beijing should resolve");
        assert_eq!(name, "北京市");
        assert!(province_at(&map, 0.0, 0.0).is_none());
    }

    #[test]
    fn pick_lonlat_roundtrips_through_projection() {
        // 正向投影上海（121.47,31.23）到画布，再逆投影应回到同一点。
        let m = LayoutMetrics::from_viewport(size(px(1440.0), px(900.0)), 16.0);
        let canvas = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(460.0), px(300.0)),
        };
        let regions = map_regions(canvas, &m);
        let proj = Projection::new(MAIN_BOUNDS, regions.main);
        let (sx, sy) = proj.project((
            (121.47 / QUANT).round() as i16 - ORIGIN_X_Q as i16,
            (31.23 / QUANT).round() as i16,
        ));
        let (lon, lat) = pick_lonlat(canvas, (sx, sy), &m).expect("inside canvas");
        assert!((lon - 121.47).abs() < 0.05, "lon {lon}");
        assert!((lat - 31.23).abs() < 0.05, "lat {lat}");
        // 画布外点击应返回 None（-50px 超出视口）。
        assert!(pick_lonlat(canvas, (canvas.size.width.as_f32() + 50.0, 100.0), &m).is_none());
    }
}
