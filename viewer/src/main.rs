//! WSPViewer：双细则考核指标查看器（gpui-kit + SQLite）。
//!
//! 布局：顶部标题栏（品牌标 + `WSPViewer`）→ 左侧当前能源地区侧栏 / 右侧
//! 光伏·风电能源 Tab 行（右端搜索框，`Ctrl+K` 聚焦、`Esc` 清空）+ 场景 tab +
//! 指标列表 + 指标详情卡（阈值面板 / 元信息 / 考核方式 / 免考条件 / 引用来源）
//! → 底部状态栏。
//!
//! 用法：`WSPViewer [--db <rules.db>]`；未指定时依次查找当前目录、可执行文件
//! 同目录、`data/` 子目录及系统数据目录中的 `rules.db`。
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
mod layout;
mod model;
mod province;
mod settings;

use gpui_kit::component::theme::Theme;
use gpui_kit::prelude::*;
use gpui_kit::{hsla, px, rgb, size, WindowBounds, WindowOptions};

use model::Store;

use std::path::{Path, PathBuf};

fn main() {
    let request = parse_db_request(std::env::args().skip(1));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let db_path = match resolve_db_path(request, &cwd, exe_dir.as_deref()) {
        Ok(path) => path,
        Err(err) => {
            report_startup_error(&err);
            return;
        }
    };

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

                // 语义状态色：阈值红（#c52c32）与 danger 保持同一来源。
                theme.colors.red = rgb(0xc52c32).into();
                theme.colors.danger = rgb(0xc52c32).into();
                theme.colors.danger_foreground = white;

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

            let store = match Store::open(&db_path) {
                Ok(s) => s,
                Err(err) => {
                    report_startup_error(&format!(
                        "打开数据库失败: {}\n路径: {}",
                        err,
                        db_path.display()
                    ));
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

/// 数据路径请求：显式指定时严格使用，否则搜索默认位置。
#[derive(Debug, Clone, PartialEq, Eq)]
enum DbRequest {
    Explicit(PathBuf),
    Default,
}

/// 解析参数：`--db <path>`、`--db=<path>`，否则取第一个位置参数。
fn parse_db_request(args: impl IntoIterator<Item = String>) -> DbRequest {
    let mut args = args.into_iter();
    let mut positional: Option<String> = None;
    while let Some(arg) = args.next() {
        if arg == "--db" {
            if let Some(path) = args.next() {
                return DbRequest::Explicit(PathBuf::from(path));
            }
        } else if let Some(path) = arg.strip_prefix("--db=") {
            if !path.is_empty() {
                return DbRequest::Explicit(PathBuf::from(path));
            }
        } else if positional.is_none() && !arg.starts_with('-') {
            positional = Some(arg);
        }
    }
    match positional {
        Some(path) => DbRequest::Explicit(PathBuf::from(path)),
        None => DbRequest::Default,
    }
}

/// 未显式指定 `--db` 时的候选路径，按优先级排列。
fn default_db_candidates(cwd: &Path, exe_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = vec![cwd.join("rules.db")];
    if let Some(dir) = exe_dir {
        candidates.push(dir.join("rules.db"));
        candidates.push(dir.join("data").join("rules.db"));
    }
    #[cfg(target_os = "linux")]
    {
        candidates.push(PathBuf::from("/usr/share/wspviewer/rules.db"));
        candidates.push(PathBuf::from("/usr/lib/wspviewer/rules.db"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(program_data) = std::env::var_os("PROGRAMDATA") {
            candidates.push(
                PathBuf::from(program_data)
                    .join("WSPViewer")
                    .join("rules.db"),
            );
        }
    }
    candidates
}

fn resolve_db_path(
    request: DbRequest,
    cwd: &Path,
    exe_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    match request {
        DbRequest::Explicit(path) => Ok(path),
        DbRequest::Default => {
            let candidates = default_db_candidates(cwd, exe_dir);
            if let Some(found) = candidates.iter().find(|p| p.is_file()) {
                return Ok(found.clone());
            }
            let searched = candidates
                .iter()
                .map(|p| format!("  - {}", p.display()))
                .collect::<Vec<_>>()
                .join("\n");
            Err(format!(
                "未找到 rules.db。请使用 --db <路径> 指定数据库，或将其放到以下任一位置：\n{searched}"
            ))
        }
    }
}

/// 启动失败提示：Windows GUI 子系统下没有控制台，需要原生对话框。
#[cfg(target_os = "windows")]
fn report_startup_error(message: &str) {
    eprintln!("{message}");
    let title: Vec<u16> = "WSPViewer"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let body: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            utype: u32,
        ) -> i32;
    }
    // MB_OK | MB_ICONERROR
    unsafe {
        MessageBoxW(std::ptr::null_mut(), body.as_ptr(), title.as_ptr(), 0x10);
    }
}

#[cfg(not(target_os = "windows"))]
fn report_startup_error(message: &str) {
    eprintln!("{message}");
}

#[cfg(test)]
mod tests {
    use super::{default_db_candidates, parse_db_request, resolve_db_path, DbRequest};
    use std::path::{Path, PathBuf};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn explicit(path: &str) -> DbRequest {
        DbRequest::Explicit(PathBuf::from(path))
    }

    #[test]
    fn db_flag_variants_and_explicit_positional() {
        assert_eq!(parse_db_request(args(&["--db", "a.db"])), explicit("a.db"));
        assert_eq!(parse_db_request(args(&["--db=b.db"])), explicit("b.db"));
        assert_eq!(parse_db_request(args(&["c.db"])), explicit("c.db"));
        assert_eq!(parse_db_request(args(&[])), DbRequest::Default);
        assert_eq!(parse_db_request(args(&["--db"])), DbRequest::Default);
        assert_eq!(
            parse_db_request(args(&["--verbose", "d.db"])),
            explicit("d.db")
        );
        assert_eq!(
            parse_db_request(args(&["--db", "e.db", "f.db"])),
            explicit("e.db")
        );
    }

    #[test]
    fn default_candidates_prioritize_cwd_then_executable() {
        let candidates = default_db_candidates(Path::new("/work"), Some(Path::new("/opt/app")));
        assert_eq!(candidates[0], PathBuf::from("/work/rules.db"));
        assert_eq!(candidates[1], PathBuf::from("/opt/app/rules.db"));
        assert_eq!(candidates[2], PathBuf::from("/opt/app/data/rules.db"));
    }

    #[test]
    fn explicit_path_is_not_resolved() {
        let resolved = resolve_db_path(explicit("missing.db"), Path::new("/work"), None);
        assert_eq!(resolved.unwrap(), PathBuf::from("missing.db"));
    }

    #[test]
    fn default_missing_reports_searched_candidates() {
        // Resolve with a synthetic cwd and executable directory that do not contain rules.db.
        let cwd = Path::new("/tmp/wspviewer-test-no-db");
        let resolved = resolve_db_path(
            DbRequest::Default,
            cwd,
            Some(Path::new("/tmp/wspviewer-test-no-app")),
        );
        let err = resolved.expect_err("no rules.db should exist in synthetic dirs");
        assert!(err.contains("--db"));
        assert!(err.contains("/tmp/wspviewer-test-no-db/rules.db"));
    }
}
