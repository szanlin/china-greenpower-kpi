//! 全应用共享的布局尺度。
//!
//! 基准窗口为 1440×900、基准字号 16px。字号变化时所有显式几何与字体
//! 一起按 `font_size / 16` 缩放；窗口变窄时地图卡片与搜索框按可用宽度
//! 收敛，宽屏下正文仍保持居中的编辑栏宽度。

use gpui_kit::{px, Pixels, Size};

/// 基准字号（px）。
pub const BASE_FONT_SIZE: f32 = 16.0;
/// 默认侧栏宽度（基准 px）。
pub const SIDEBAR_WIDTH: f32 = 240.0;
/// 侧栏拖拽范围（基准 px）。
pub const SIDEBAR_MIN: f32 = 200.0;
pub const SIDEBAR_MAX: f32 = 340.0;
/// 搜索框（基准 px）。高度与中号输入框 / 按钮对齐。
pub const SEARCH_WIDTH: f32 = 300.0;
pub const SEARCH_HEIGHT: f32 = 32.0;
/// 中号控件高度（按钮、输入框，基准 px）。
pub const CONTROL_HEIGHT: f32 = 32.0;
/// 地图信息图卡片（基准 px）。
pub const MAP_CARD_WIDTH: f32 = 360.0;
pub const MAP_CARD_MIN_WIDTH: f32 = 256.0;
/// 评估页省份选点地图（基准 px）：无侧栏全宽布局，宽度约占内容区四成。
pub const PROFILE_MAP_WIDTH: f32 = 560.0;
pub const PROFILE_MAP_MIN_WIDTH: f32 = 380.0;
pub const PROFILE_MAP_HEIGHT: f32 = 420.0;
/// 右上指标核心区最小期望宽度（基准 px）。
pub const CORE_MIN_WIDTH: f32 = 340.0;
/// 正文居中栏最大宽度（基准 px）。
pub const CONTENT_MAX_WIDTH: f32 = 1160.0;
/// 内容区与行内边距（基准 px）。
pub const CONTENT_PADDING: f32 = 20.0;
/// 标题栏高度（基准 px），容纳品牌双行与中号图标按钮。
pub const TITLE_BAR_HEIGHT: f32 = 44.0;
/// 状态栏高度（基准 px）。
pub const STATUS_BAR_HEIGHT: f32 = 28.0;
/// 圆角（基准 px）。
pub const RADIUS: f32 = 8.0;
pub const RADIUS_LG: f32 = 12.0;
/// 类型尺度（基准 px，随设置字号缩放）。
pub const TYPE_TITLE: f32 = 20.0;
pub const TYPE_HEADING: f32 = 15.0;
pub const TYPE_BODY: f32 = 14.0;
pub const TYPE_LABEL: f32 = 12.0;
pub const TYPE_CAPTION: f32 = 12.0;
/// 设置面板尺寸（基准 px）。
pub const SETTINGS_TOP_GAP: f32 = 8.0;
pub const SETTINGS_RIGHT: f32 = 16.0;
pub const SETTINGS_WIDTH: f32 = 336.0;
pub const SETTINGS_MAX_HEIGHT: f32 = 480.0;
pub const SETTINGS_FONT_LIST_HEIGHT: f32 = 240.0;
pub const SETTINGS_FONT_ROW_HEIGHT: f32 = 32.0;
pub const SETTINGS_FONT_INPUT_HEIGHT: f32 = 32.0;
/// 字体虚拟列表行宽（仅用于测量，基准 px）。
pub const FONT_ROW_WIDTH: f32 = 280.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutMetrics {
    viewport_width: f32,
    viewport_height: f32,
    font_size: f32,
    scale: f32,
}

/// 字号到布局尺度的唯一换算（基准 16px）。
pub fn scale_for_font_size(font_size: f32) -> f32 {
    if font_size.is_finite() && font_size > 0.0 {
        (font_size / BASE_FONT_SIZE).clamp(0.5, 2.0)
    } else {
        1.0
    }
}

impl LayoutMetrics {
    pub fn new(window: &gpui_kit::Window, theme: &gpui_kit::component::theme::Theme) -> Self {
        Self::from_viewport(window.viewport_size(), theme.font_size.as_f32())
    }

    pub fn from_viewport(viewport: Size<Pixels>, font_size: f32) -> Self {
        Self {
            viewport_width: viewport.width.as_f32(),
            viewport_height: viewport.height.as_f32(),
            font_size: font_size.max(1.0),
            scale: scale_for_font_size(font_size),
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// 显式 px 几何 / 文字统一按字号缩放。
    pub fn px(&self, base: f32) -> Pixels {
        px(base * self.scale)
    }

    pub fn title_bar_height(&self) -> Pixels {
        self.px(TITLE_BAR_HEIGHT)
    }

    pub fn status_bar_height(&self) -> Pixels {
        self.px(STATUS_BAR_HEIGHT)
    }

    pub fn control_height(&self) -> Pixels {
        self.px(CONTROL_HEIGHT)
    }

    pub fn radius(&self) -> Pixels {
        self.px(RADIUS)
    }

    pub fn radius_lg(&self) -> Pixels {
        self.px(RADIUS_LG)
    }

    pub fn type_title(&self) -> Pixels {
        self.px(TYPE_TITLE)
    }

    pub fn type_heading(&self) -> Pixels {
        self.px(TYPE_HEADING)
    }

    pub fn type_body(&self) -> Pixels {
        self.px(TYPE_BODY)
    }

    pub fn type_label(&self) -> Pixels {
        self.px(TYPE_LABEL)
    }

    pub fn type_caption(&self) -> Pixels {
        self.px(TYPE_CAPTION)
    }

    pub fn sidebar_width(&self) -> Pixels {
        self.px(SIDEBAR_WIDTH)
    }

    pub fn sidebar_min(&self) -> Pixels {
        self.px(SIDEBAR_MIN)
    }

    pub fn sidebar_max(&self) -> Pixels {
        self.px(SIDEBAR_MAX)
    }

    pub fn search_height(&self) -> Pixels {
        self.px(SEARCH_HEIGHT)
    }

    /// 搜索框随右侧内容宽度收敛，窄窗口下给能源 Tab 留出空间。
    pub fn search_width(&self) -> Pixels {
        let right_inner =
            (self.viewport_width - SIDEBAR_WIDTH * self.scale - 2.0 * CONTENT_PADDING * self.scale)
                .max(0.0);
        let cap = (right_inner - 200.0 * self.scale).max(160.0 * self.scale);
        px((SEARCH_WIDTH * self.scale).min(cap))
    }

    pub fn content_max_width(&self) -> Pixels {
        self.px(CONTENT_MAX_WIDTH)
    }

    /// 按默认侧栏估算内容区可用宽度（不含内容区内边距）。
    pub fn content_available_width(&self) -> f32 {
        (self.viewport_width - SIDEBAR_WIDTH * self.scale - 2.0 * CONTENT_PADDING * self.scale)
            .max(0.0)
    }

    /// 地图卡片在默认 1440 宽下为 360px；窄窗口下收缩，避免挤掉指标核心区。
    pub fn map_card_width(&self) -> Pixels {
        let available = self.content_available_width();
        let preferred = MAP_CARD_WIDTH * self.scale;
        let floor = MAP_CARD_MIN_WIDTH * self.scale;
        let gap = 24.0 * self.scale;
        let core_floor = CORE_MIN_WIDTH * self.scale;
        let cap = (available - core_floor - gap).max(floor);
        px(preferred.min(cap))
    }

    /// 评估页选点地图宽度：无侧栏，按整窗可用宽度收缩，下限兜底。
    pub fn profile_map_width(&self) -> Pixels {
        let available = self.viewport_width - 2.0 * CONTENT_PADDING * self.scale;
        let preferred = PROFILE_MAP_WIDTH * self.scale;
        let floor = PROFILE_MAP_MIN_WIDTH * self.scale;
        px(preferred.min(available.max(floor)))
    }

    /// 评估页选点地图高度。
    pub fn profile_map_height(&self) -> Pixels {
        self.px(PROFILE_MAP_HEIGHT)
    }

    pub fn settings_top(&self) -> Pixels {
        self.px(TITLE_BAR_HEIGHT + SETTINGS_TOP_GAP)
    }

    pub fn settings_right(&self) -> Pixels {
        self.px(SETTINGS_RIGHT)
    }

    pub fn settings_width(&self) -> Pixels {
        self.px(SETTINGS_WIDTH)
    }

    pub fn settings_max_height(&self) -> Pixels {
        self.px(SETTINGS_MAX_HEIGHT)
    }

    pub fn settings_font_list_height(&self) -> Pixels {
        self.px(SETTINGS_FONT_LIST_HEIGHT)
    }

    pub fn settings_font_input_height(&self) -> Pixels {
        self.px(SETTINGS_FONT_INPUT_HEIGHT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn metrics(width: f32, height: f32, font: f32) -> LayoutMetrics {
        LayoutMetrics::from_viewport(size(px(width), px(height)), font)
    }

    #[test]
    fn default_window_matches_layout_contract() {
        let m = metrics(1440.0, 900.0, 16.0);
        assert_eq!(m.scale(), 1.0);
        assert_eq!(m.sidebar_width(), px(240.0));
        assert_eq!(m.search_width(), px(300.0));
        assert_eq!(m.content_max_width(), px(1160.0));
        assert_eq!(m.map_card_width(), px(360.0));
    }

    #[test]
    fn font_size_scales_explicit_geometry_coherently() {
        let small = metrics(1440.0, 900.0, 12.0);
        let large = metrics(1440.0, 900.0, 20.0);
        assert_eq!(small.scale(), 0.75);
        assert_eq!(large.scale(), 1.25);
        assert_eq!(small.sidebar_width(), px(180.0));
        assert_eq!(large.sidebar_width(), px(300.0));
        assert_eq!(small.map_card_width(), px(270.0));
        assert_eq!(large.map_card_width(), px(450.0));
        assert_eq!(small.search_height(), px(24.0));
        assert_eq!(large.search_height(), px(40.0));
        assert_eq!(small.title_bar_height(), px(33.0));
        assert_eq!(large.title_bar_height(), px(55.0));
        assert_eq!(small.control_height(), px(24.0));
        assert_eq!(large.control_height(), px(40.0));
    }

    #[test]
    fn narrow_window_shrinks_card_and_search_without_shrinking_scale() {
        let m = metrics(900.0, 640.0, 16.0);
        assert_eq!(m.scale(), 1.0);
        assert!(m.map_card_width().as_f32() < 360.0);
        assert!(m.map_card_width().as_f32() >= 256.0);
        assert!(m.search_width().as_f32() <= 300.0);
    }
}
