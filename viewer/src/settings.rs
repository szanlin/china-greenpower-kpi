//! 应用设置持久化（字体 / 字号 / 明暗主题）。
//!
//! 设置保存为独立 JSON 文件（不写只读 `rules.db`）：
//! - Windows：`%APPDATA%/WSPViewer/settings.json`，回退 `%USERPROFILE%/.config/WSPViewer/settings.json`；
//! - 其他平台：`$XDG_CONFIG_HOME/wspviewer/settings.json`，回退 `$HOME/.config/wspviewer/settings.json`。
//!
//! 文件缺失、不可读或 JSON 损坏时静默回退默认值；字号限制在
//! [`MIN_FONT_SIZE`]..=[`MAX_FONT_SIZE`]，非法值回退 [`DEFAULT_FONT_SIZE`]。

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 虚拟系统字体族：由 gpui-kit 解析为平台 UI 字体。
pub const SYSTEM_FONT: &str = ".SystemUIFont";
/// 默认字号（逻辑 px）。
pub const DEFAULT_FONT_SIZE: f32 = 16.0;
/// 最小字号（逻辑 px）。
pub const MIN_FONT_SIZE: f32 = 12.0;
/// 最大字号（逻辑 px）。
pub const MAX_FONT_SIZE: f32 = 20.0;

fn default_font_family() -> String {
    SYSTEM_FONT.to_string()
}

fn default_font_size() -> f32 {
    DEFAULT_FONT_SIZE
}

/// 持久化的外观设置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    /// 字体族名；[`SYSTEM_FONT`] 表示跟随系统 UI 字体。
    #[serde(default = "default_font_family")]
    pub font_family: String,
    /// 基础字号（逻辑 px），同时驱动 rem 文字尺度与显式 px 文字缩放。
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// 是否使用暗色主题；旧配置文件缺失该字段时默认亮色。
    #[serde(default)]
    pub dark_theme: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            font_family: default_font_family(),
            font_size: DEFAULT_FONT_SIZE,
            dark_theme: false,
        }
    }
}

impl AppSettings {
    /// 规范化：空字体回退系统字体；非有限字号回退默认；其余夹取到范围内。
    pub fn normalize(mut self) -> Self {
        let family = self.font_family.trim();
        self.font_family = if family.is_empty() {
            SYSTEM_FONT.to_string()
        } else {
            family.to_string()
        };
        if !self.font_size.is_finite() {
            self.font_size = DEFAULT_FONT_SIZE;
        }
        self.font_size = self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self
    }

    /// 从指定路径加载；缺失/损坏/读失败均回退默认。
    pub fn load_from(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                eprintln!("读取设置失败（{}）: {err}，回退默认", path.display());
                return Self::default();
            }
        };
        match serde_json::from_str::<AppSettings>(&text) {
            Ok(settings) => settings.normalize(),
            Err(err) => {
                eprintln!("解析设置失败（{}）: {err}，回退默认", path.display());
                Self::default()
            }
        }
    }

    /// 从默认配置路径加载。
    pub fn load() -> Self {
        Self::load_from(&config_path())
    }

    /// 保存到指定路径；自动创建父目录。
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let json =
            serde_json::to_vec_pretty(&self.clone().normalize()).map_err(io::Error::other)?;
        fs::write(path, json)
    }

    /// 保存到默认配置路径；失败仅打印日志，不中断交互。
    pub fn save(&self) {
        let path = config_path();
        if let Err(err) = self.save_to(&path) {
            eprintln!("保存设置失败（{}）: {err}", path.display());
        }
    }
}

/// 配置文件路径（按平台约定）。
pub fn config_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = env_nonempty("APPDATA") {
            return PathBuf::from(dir).join("WSPViewer").join("settings.json");
        }
        if let Some(dir) = env_nonempty("USERPROFILE") {
            return PathBuf::from(dir)
                .join(".config")
                .join("WSPViewer")
                .join("settings.json");
        }
        PathBuf::from("settings.json")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(dir) = env_nonempty("XDG_CONFIG_HOME") {
            return PathBuf::from(dir).join("wspviewer").join("settings.json");
        }
        if let Some(dir) = env_nonempty("HOME") {
            return PathBuf::from(dir)
                .join(".config")
                .join("wspviewer")
                .join("settings.json");
        }
        PathBuf::from("settings.json")
    }
}

fn env_nonempty(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key).filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_path(tag: &str) -> PathBuf {
        let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "wspviewer-settings-test-{}-{tag}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir.join("nested").join("settings.json")
    }

    #[test]
    fn missing_file_falls_back_to_default() {
        let path = temp_path("missing");
        assert_eq!(AppSettings::load_from(&path), AppSettings::default());
    }

    #[test]
    fn save_then_load_roundtrip_creates_parent_dir() {
        let path = temp_path("roundtrip");
        let settings = AppSettings {
            font_family: "DejaVu Sans".into(),
            font_size: 18.0,
            dark_theme: true,
        };
        settings.save_to(&path).expect("save");
        assert!(path.exists());
        assert_eq!(AppSettings::load_from(&path), settings);
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn corrupt_json_falls_back_to_default() {
        let path = temp_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{ not valid json !!!").unwrap();
        assert_eq!(AppSettings::load_from(&path), AppSettings::default());
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn font_size_is_clamped_to_range() {
        let high = AppSettings {
            font_family: "Arial".into(),
            font_size: 99.0,
            dark_theme: false,
        }
        .normalize();
        assert_eq!(high.font_size, MAX_FONT_SIZE);

        let low = AppSettings {
            font_family: "Arial".into(),
            font_size: 0.0,
            dark_theme: false,
        }
        .normalize();
        assert_eq!(low.font_size, MIN_FONT_SIZE);
    }

    #[test]
    fn non_finite_font_size_falls_back_to_default() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let s = AppSettings {
                font_family: SYSTEM_FONT.into(),
                font_size: bad,
                dark_theme: false,
            }
            .normalize();
            assert_eq!(s.font_size, DEFAULT_FONT_SIZE);
        }
    }

    #[test]
    fn empty_or_blank_font_family_falls_back_to_system() {
        let s = AppSettings {
            font_family: "   ".into(),
            font_size: 16.0,
            dark_theme: false,
        }
        .normalize();
        assert_eq!(s.font_family, SYSTEM_FONT);
    }

    #[test]
    fn json_with_missing_fields_uses_defaults() {
        let path = temp_path("partial");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{}").unwrap();
        assert_eq!(AppSettings::load_from(&path), AppSettings::default());

        fs::write(&path, b"{\"font_size\": 18}").unwrap();
        let s = AppSettings::load_from(&path);
        assert_eq!(s.font_family, SYSTEM_FONT);
        assert_eq!(s.font_size, 18.0);
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn legacy_json_without_dark_theme_defaults_to_light() {
        let path = temp_path("legacy-theme");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{\"font_family\":\"X\",\"font_size\":16}").unwrap();
        assert!(!AppSettings::load_from(&path).dark_theme);
        fs::write(&path, b"{\"dark_theme\":true}").unwrap();
        assert!(AppSettings::load_from(&path).dark_theme);
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn json_with_out_of_range_size_is_clamped_on_load() {
        let path = temp_path("clamp-load");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{\"font_family\":\"X\",\"font_size\":-5}").unwrap();
        assert_eq!(AppSettings::load_from(&path).font_size, MIN_FONT_SIZE);
        fs::write(&path, b"{\"font_family\":\"X\",\"font_size\":100}").unwrap();
        assert_eq!(AppSettings::load_from(&path).font_size, MAX_FONT_SIZE);
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }
}
