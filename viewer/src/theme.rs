//! 明 / 暗两套主题色板。
//!
//! 品牌色保持不变：靛蓝主色（hue 0.6159）与阈值红 `#c52c32`；
//! 暗色不是简单反色——背景用深蓝灰、卡片表面（`popover`）比画布
//! 亮一档、主色与语义色提亮保证对比度。界面层级约定：
//! `background` 是画布，`popover` 是卡片表面，`muted` 是卡内嵌块。

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{hsla, px, rgb, App};

/// 把指定明暗色板 + 字体设置应用到全局主题并刷新窗口。
///
/// 设置 `mode` 会加载 gpui-kit 注册的默认主题并覆盖颜色，因此先切
/// mode、再在第二次 update 里写我们的色板（见 `Theme::update` 文档）。
pub fn apply(cx: &mut App, dark: bool, font_family: &str, font_size: f32) {
    Theme::update(cx, |theme| {
        theme.mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
    });
    let family = font_family.to_string();
    Theme::update(cx, |theme| {
        if dark {
            dark_palette(theme);
        } else {
            light_palette(theme);
        }
        let scale = crate::layout::scale_for_font_size(font_size);
        theme.radius = px(crate::layout::RADIUS * scale);
        theme.radius_lg = px(crate::layout::RADIUS_LG * scale);
        theme.font_family = family.into();
        theme.font_size = px(font_size);
    });
}

fn light_palette(theme: &mut Theme) {
    let white = hsla(0., 0., 1., 1.);
    let accent = hsla(0.6159, 0.725, 0.50, 1.);
    let accent_hover = hsla(0.6159, 0.725, 0.45, 1.);
    let accent_active = hsla(0.6159, 0.725, 0.40, 1.);
    let fg = hsla(0.62, 0.26, 0.13, 1.);
    let muted_fg = hsla(0.61, 0.12, 0.40, 1.);
    let canvas = hsla(0.61, 0.24, 0.948, 1.);
    let muted = hsla(0.61, 0.22, 0.942, 1.);
    let border = hsla(0.61, 0.16, 0.86, 1.);
    let red: gpui_kit::Hsla = rgb(0xc52c32).into();
    let green = hsla(0.36, 0.55, 0.32, 1.);

    let c = &mut theme.colors;
    c.background = canvas;
    c.foreground = fg;
    c.popover = white;
    c.popover_foreground = fg;
    c.muted = muted;
    c.muted_foreground = muted_fg;
    c.border = border;
    c.input = hsla(0.61, 0.22, 0.82, 1.);
    c.primary = accent;
    c.primary_hover = accent_hover;
    c.primary_active = accent_active;
    c.primary_foreground = white;
    c.accent = accent;
    c.accent_foreground = white;
    c.ring = accent;
    c.link = accent;
    c.link_hover = accent_hover;
    c.link_active = accent_active;
    c.selection = accent.opacity(0.18);
    c.list_active = accent.opacity(0.12);
    c.list_hover = accent.opacity(0.06);
    c.red = red;
    c.danger = red;
    c.danger_foreground = white;
    c.green = green;
    c.success = green;
    c.success_foreground = white;
    c.secondary = hsla(0.61, 0.28, 0.94, 1.);
    c.secondary_hover = hsla(0.61, 0.28, 0.915, 1.);
    c.secondary_active = hsla(0.61, 0.28, 0.89, 1.);
    c.secondary_foreground = hsla(0.62, 0.22, 0.20, 1.);
    c.tab_bar = hsla(0.61, 0.28, 0.93, 1.);
    c.tab_bar_segmented = hsla(0.61, 0.28, 0.93, 1.);
    c.tab = hsla(0., 0., 0., 0.);
    c.tab_active = white;
    c.tab_active_foreground = accent_active;
    c.tab_foreground = muted_fg;
    c.sidebar = hsla(0.61, 0.22, 0.968, 1.);
    c.sidebar_foreground = hsla(0.62, 0.22, 0.20, 1.);
    c.sidebar_accent = accent.opacity(0.10);
    c.sidebar_accent_foreground = hsla(0.6159, 0.65, 0.38, 1.);
    c.sidebar_border = border;
    c.title_bar = white;
    c.title_bar_border = border;
    c.status_bar = white;
    c.status_bar_border = border;
}

fn dark_palette(theme: &mut Theme) {
    let canvas = hsla(0.62, 0.32, 0.075, 1.);
    let card = hsla(0.62, 0.22, 0.148, 1.);
    let fg = hsla(0.61, 0.18, 0.94, 1.);
    let muted_fg = hsla(0.61, 0.12, 0.70, 1.);
    let muted = hsla(0.62, 0.18, 0.205, 1.);
    let border = hsla(0.62, 0.16, 0.28, 1.);
    let accent = hsla(0.6159, 0.80, 0.68, 1.);
    let accent_hover = hsla(0.6159, 0.82, 0.72, 1.);
    let accent_active = hsla(0.6159, 0.84, 0.76, 1.);
    let on_accent = hsla(0.62, 0.32, 0.12, 1.);
    // 阈值红在暗底上提亮，色相与品牌红一致。
    let red = hsla(0.995, 0.72, 0.68, 1.);
    let green = hsla(0.36, 0.50, 0.58, 1.);

    let c = &mut theme.colors;
    c.background = canvas;
    c.foreground = fg;
    c.popover = card;
    c.popover_foreground = fg;
    c.muted = muted;
    c.muted_foreground = muted_fg;
    c.border = border;
    c.input = hsla(0.62, 0.18, 0.30, 1.);
    c.primary = accent;
    c.primary_hover = accent_hover;
    c.primary_active = accent_active;
    c.primary_foreground = on_accent;
    c.accent = accent;
    c.accent_foreground = on_accent;
    c.ring = accent;
    c.link = accent;
    c.link_hover = accent_hover;
    c.link_active = accent_active;
    c.selection = accent.opacity(0.30);
    c.list_active = accent.opacity(0.20);
    c.list_hover = accent.opacity(0.10);
    c.red = red;
    c.danger = red;
    c.danger_foreground = on_accent;
    c.green = green;
    c.success = green;
    c.success_foreground = on_accent;
    c.secondary = hsla(0.62, 0.20, 0.20, 1.);
    c.secondary_hover = hsla(0.62, 0.20, 0.24, 1.);
    c.secondary_active = hsla(0.62, 0.20, 0.28, 1.);
    c.secondary_foreground = hsla(0.61, 0.18, 0.86, 1.);
    c.tab_bar = hsla(0.62, 0.22, 0.16, 1.);
    c.tab_bar_segmented = hsla(0.62, 0.22, 0.16, 1.);
    c.tab = hsla(0., 0., 0., 0.);
    c.tab_active = hsla(0.62, 0.24, 0.23, 1.);
    c.tab_active_foreground = accent_active;
    c.tab_foreground = muted_fg;
    c.sidebar = hsla(0.62, 0.28, 0.095, 1.);
    c.sidebar_foreground = hsla(0.61, 0.18, 0.86, 1.);
    c.sidebar_accent = accent.opacity(0.16);
    c.sidebar_accent_foreground = accent_active;
    c.sidebar_border = border;
    c.title_bar = card;
    c.title_bar_border = border;
    c.status_bar = card;
    c.status_bar_border = border;
}
