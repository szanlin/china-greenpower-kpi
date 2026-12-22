//! WSPViewer：双细则考核指标查看器（gpui-kit + SQLite）。
//!
//! 布局：顶部标题栏（品牌标 + `WSPViewer`）→ 左侧当前能源地区侧栏 / 右侧
//! 光伏·风电能源 Tab 行（右端搜索框，`Ctrl+K` 聚焦、`Esc` 清空）+ 场景 tab +
//! 指标列表 + 指标详情卡（阈值面板 / 元信息 / 考核方式 / 免考条件 / 引用来源）
//! → 底部状态栏。
//!
//! 用法：`WSPViewer [--db <rules.db>]`，缺省 `rules.db`（当前目录）。
//!
//! 模块：
//! - [`model`]：只读 SQLite 查询；
//! - [`html`]：考核值/考核方式 HTML 的阈值语义解析；
//! - [`app`]：窗口状态、导航与整体布局；
//! - [`detail`]：指标详情卡渲染。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod detail;
mod html;
mod model;
mod province;
mod settings;

use gpui_kit::component::theme::Theme;
use gpui_kit::prelude::*;
use gpui_kit::{WindowBounds, WindowOptions, hsla, px, size};

use model::Store;

fn main() {
    let db_path = parse_db_path(std::env::args().skip(1));

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);

            // 启动加载外观设置；已保存字体不存在时回退系统默认并写回。
            let mut saved = settings::AppSettings::load();
            let mut missing_font: Option<String> = None;
            if saved.font_family != settings::SYSTEM_FONT {
                let fonts = cx.text_system().all_font_names();
                if !fonts.iter().any(|f| f == &saved.font_family) {
                    missing_font = Some(saved.font_family.clone());
                    saved.font_family = settings::SYSTEM_FONT.to_string();
                    saved.save();
                }
            }

            // 冷调蓝灰主题 + 靛蓝主色 + 圆角 6（对比度见 specs.md §9）。
            Theme::update(cx, |theme| {
                let white = hsla(0., 0., 1., 1.);
                let accent = hsla(0.6159, 0.725, 0.529, 1.); // 靛蓝
                let accent_hover = hsla(0.6159, 0.725, 0.47, 1.);
                let accent_active = hsla(0.6159, 0.725, 0.42, 1.);
                let fg = hsla(0.62, 0.24, 0.14, 1.);
                let muted_fg = hsla(0.61, 0.14, 0.40, 1.);
                let muted = hsla(0.61, 0.30, 0.965, 1.);
                let border = hsla(0.61, 0.22, 0.90, 1.);
                let surface = hsla(0.61, 0.30, 0.975, 1.);

                // 底色与文字
                theme.colors.background = white;
                theme.colors.foreground = fg;
                theme.colors.muted = muted;
                theme.colors.muted_foreground = muted_fg;
                theme.colors.border = border;
                theme.colors.input = hsla(0.61, 0.22, 0.84, 1.);

                // 主色
                theme.colors.primary = accent;
                theme.colors.primary_hover = accent_hover;
                theme.colors.primary_active = accent_active;
                theme.colors.primary_foreground = white;
                theme.colors.accent = accent;
                theme.colors.accent_foreground = white;
                theme.colors.ring = accent;
                theme.colors.link = accent;
                theme.colors.link_hover = accent_hover;
                theme.colors.link_active = accent_active;
                theme.colors.selection = hsla(0.6159, 0.725, 0.529, 0.18);
                theme.colors.list_active = hsla(0.6159, 0.725, 0.529, 0.12);

                // 次级表面（Tag / segmented 轨道）
                theme.colors.secondary = hsla(0.61, 0.28, 0.95, 1.);
                theme.colors.secondary_hover = hsla(0.61, 0.28, 0.92, 1.);
                theme.colors.secondary_active = hsla(0.61, 0.28, 0.88, 1.);
                theme.colors.secondary_foreground = hsla(0.62, 0.22, 0.20, 1.);

                // Tab
                theme.colors.tab_bar = hsla(0.61, 0.30, 0.95, 1.);
                theme.colors.tab_bar_segmented = hsla(0.61, 0.30, 0.95, 1.);
                theme.colors.tab_active = white;
                theme.colors.tab_active_foreground = accent_active;
                theme.colors.tab_foreground = hsla(0.61, 0.14, 0.38, 1.);

                // 侧栏 / 标题栏 / 状态栏
                theme.colors.sidebar = surface;
                theme.colors.sidebar_foreground = hsla(0.62, 0.22, 0.20, 1.);
                theme.colors.sidebar_accent = hsla(0.6159, 0.725, 0.529, 0.10);
                theme.colors.sidebar_accent_foreground = hsla(0.6159, 0.65, 0.40, 1.);
                theme.colors.sidebar_border = border;
                theme.colors.title_bar = surface;
                theme.colors.title_bar_border = border;
                theme.colors.status_bar = surface;
                theme.colors.status_bar_border = border;

                theme.radius = px(6.);
                theme.font_family = saved.font_family.clone().into();
                theme.font_size = px(saved.font_size);
            });

            let store = match Store::open(std::path::Path::new(&db_path)) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("打开数据库失败: {err}");
                    return;
                }
            };

            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1440.), px(900.)), cx)),
                app_id: Some("WSPViewer".to_string()),
                icon: load_window_icon(),
                ..gpui_kit::component::TitleBar::window_options()
            };
            gpui_kit::open_window(opts, cx, |window, cx| {
                window.set_window_title("WSPViewer");
                window.set_app_id("WSPViewer");
                cx.new(|cx| app::Viewer::new(store, saved, missing_font, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

/// X11 窗口图标（`_NET_WM_ICON`）；Windows 由嵌入资源 ID 1 提供。
fn load_window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    image::load_from_memory(include_bytes!("../assets/app-icon.png"))
        .ok()
        .map(|img| std::sync::Arc::new(img.to_rgba8()))
}

/// 解析数据路径：`--db <path>`、`--db=<path>`，否则取第一个位置参数，缺省 `rules.db`。
fn parse_db_path(args: impl IntoIterator<Item = String>) -> String {
    let mut args = args.into_iter();
    let mut positional: Option<String> = None;
    while let Some(arg) = args.next() {
        if arg == "--db" {
            if let Some(path) = args.next() {
                return path;
            }
        } else if let Some(path) = arg.strip_prefix("--db=") {
            if !path.is_empty() {
                return path.to_string();
            }
        } else if positional.is_none() && !arg.starts_with('-') {
            positional = Some(arg);
        }
    }
    positional.unwrap_or_else(|| "rules.db".to_string())
}

#[cfg(test)]
mod tests {
    use super::parse_db_path;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn db_flag_variants_and_fallback() {
        assert_eq!(parse_db_path(args(&["--db", "a.db"])), "a.db");
        assert_eq!(parse_db_path(args(&["--db=b.db"])), "b.db");
        assert_eq!(parse_db_path(args(&["c.db"])), "c.db");
        assert_eq!(parse_db_path(args(&[])), "rules.db");
        assert_eq!(parse_db_path(args(&["--db"])), "rules.db");
        assert_eq!(parse_db_path(args(&["--verbose", "d.db"])), "d.db");
        assert_eq!(parse_db_path(args(&["--db", "e.db", "f.db"])), "e.db");
    }
}
