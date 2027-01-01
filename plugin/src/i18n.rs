//! Automatic Chinese / English localization matching BAE's UI language.
//! Precedence:
//! 1. `YZ_SR2_LANG` or `YZ_SAMMIEROTO2_LANG` env override (`zh` / `en`)
//! 2. BAE preferences (`appearance.language`)
//! 3. `BAE_LANG` -> `LC_ALL` -> `LC_MESSAGES` -> `LANG`
//! 4. Host `PFAppSuite5::PF_AppGetLanguage` (`zh` only; BAE effects report `en_US`)
//! 5. OS locale (`GetUserDefaultLocaleName` on Windows, `AppleLanguages` on macOS)

use std::ffi::CStr;
use std::fs;
use std::path::PathBuf;

use after_effects_sys as ae;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    ZhCn,
    En,
}

impl Lang {
    pub fn as_code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh",
            Self::En => "en",
        }
    }

    pub fn parse_tag(tag: &str) -> Option<Self> {
        let low = tag.trim().to_ascii_lowercase();
        if low.starts_with("zh") {
            Some(Self::ZhCn)
        } else if low.starts_with("en") {
            Some(Self::En)
        } else {
            None
        }
    }
}

pub struct ParamStrings {
    pub open_studio_name: &'static str,
    pub open_studio_label: &'static CStr,
    pub refresh_name: &'static str,
    pub refresh_label: &'static CStr,
    pub output_mode_name: &'static str,
    pub output_mode_choices: &'static CStr,
    pub mask_source_name: &'static str,
    pub mask_source_choices: &'static CStr,
    pub object_id_name: &'static str,
    pub feather_name: &'static str,
    pub choke_name: &'static str,
    pub edge_contrast_name: &'static str,
    pub invert_name: &'static str,
    pub invert_label: &'static CStr,
    pub overlay_opacity_name: &'static str,
    pub frame_offset_name: &'static str,
    pub help_models_name: &'static str,
    pub help_models_label: &'static CStr,
}

impl ParamStrings {
    pub fn for_lang(lang: Lang) -> &'static Self {
        static ZH: ParamStrings = ParamStrings {
            open_studio_name: "抠像工作台",
            open_studio_label: c"打开抠像工作台...",
            refresh_name: "同步结果",
            refresh_label: c"从工作台刷新",
            output_mode_name: "输出模式",
            output_mode_choices: c"抠像输出 (RGBA)|透明通道遮罩 (黑白)|红膜叠加预览|物体消除画面",
            mask_source_name: "遮罩来源",
            mask_source_choices: c"自动 (精细抠像优先)|仅精细抠像 (Matting)|仅分割遮罩 (SAM2)",
            object_id_name: "对象编号 (-1=全部)",
            feather_name: "边缘羽化 (px)",
            choke_name: "边缘收缩/扩张",
            edge_contrast_name: "边缘对比度",
            invert_name: "反相遮罩",
            invert_label: c"反转选区",
            overlay_opacity_name: "预览透明度 (%)",
            frame_offset_name: "帧偏移",
            help_models_name: "帮助与模型",
            help_models_label: c"版本与模型管理...",
        };
        static EN: ParamStrings = ParamStrings {
            open_studio_name: "Roto Studio",
            open_studio_label: c"Open Roto Studio...",
            refresh_name: "Sync Results",
            refresh_label: c"Refresh from Studio",
            output_mode_name: "Output Mode",
            output_mode_choices: c"Cutout (RGBA)|Alpha Matte (Gray)|Overlay Preview|Object Removal",
            mask_source_name: "Mask Source",
            mask_source_choices: c"Auto (Matting > Seg)|Matting Only|Segmentation Only",
            object_id_name: "Object ID (-1=All)",
            feather_name: "Feather (px)",
            choke_name: "Choke / Grow (px)",
            edge_contrast_name: "Edge Contrast",
            invert_name: "Invert Matte",
            invert_label: c"Invert",
            overlay_opacity_name: "Overlay Opacity %",
            frame_offset_name: "Frame Offset",
            help_models_name: "Help & Models",
            help_models_label: c"Version & Downloads...",
        };
        match lang {
            Lang::ZhCn => &ZH,
            Lang::En => &EN,
        }
    }

    pub fn all_names(&self) -> [&'static str; 12] {
        [
            self.open_studio_name,
            self.refresh_name,
            self.output_mode_name,
            self.mask_source_name,
            self.object_id_name,
            self.feather_name,
            self.choke_name,
            self.edge_contrast_name,
            self.invert_name,
            self.overlay_opacity_name,
            self.frame_offset_name,
            self.help_models_name,
        ]
    }
}

fn bae_prefs_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("BAE").join("preferences.json"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(PathBuf::from).map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("BAE")
                .join("preferences.json")
        })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

fn read_bae_pref_language() -> Option<Lang> {
    let path = bae_prefs_path()?;
    let bytes = fs::read(path).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let lang = json
        .get("appearance")
        .and_then(|a| a.get("language"))
        .and_then(|v| v.as_str())?;
    if lang.eq_ignore_ascii_case("system") {
        None
    } else {
        Lang::parse_tag(lang)
    }
}

fn read_host_app_language(basic: *mut ae::SPBasicSuite) -> Option<Lang> {
    if basic.is_null() {
        return None;
    }
    // SAFETY: Standard PICA AcquireSuite / ReleaseSuite protocol.
    unsafe {
        let suite_ref = basic.as_ref()?;
        let acquire = suite_ref.AcquireSuite?;
        let mut ptr: *const std::ffi::c_void = std::ptr::null();
        let err = acquire(
            ae::kPFAppSuite.as_ptr().cast(),
            ae::kPFAppSuiteVersion5 as i32,
            &mut ptr,
        );
        if err != 0 || ptr.is_null() {
            return None;
        }
        let app = ptr.cast::<ae::PFAppSuite5>().as_ref();
        let mut buf = [0 as ae::A_char; 16];
        let lang = app
            .and_then(|s| s.PF_AppGetLanguage)
            .filter(|f| f(buf.as_mut_ptr()) == 0)
            .and_then(|_| CStr::from_ptr(buf.as_ptr()).to_str().ok())
            .and_then(Lang::parse_tag);
        if let Some(release) = suite_ref.ReleaseSuite {
            let _ = release(
                ae::kPFAppSuite.as_ptr().cast(),
                ae::kPFAppSuiteVersion5 as i32,
            );
        }
        // Only treat "zh" as decisive because BAE effects report "en_US".
        lang.filter(|l| *l == Lang::ZhCn)
    }
}

#[cfg(target_os = "macos")]
fn read_system_locale() -> Lang {
    let Ok(out) = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
    else {
        return Lang::En;
    };
    if !out.status.success() {
        return Lang::En;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line
            .trim()
            .trim_matches(|c| matches!(c, '(' | ')' | ',' | '"'));
        if trimmed.is_empty() {
            continue;
        }
        if let Some(lang) = Lang::parse_tag(trimmed) {
            return lang;
        }
        break;
    }
    Lang::En
}

#[cfg(windows)]
fn read_system_locale() -> Lang {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;

    let mut buf = [0u16; 85];
    // SAFETY: Valid UTF-16 buffer and length passed to GetUserDefaultLocaleName.
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len > 1 {
        let name = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
        if let Some(lang) = Lang::parse_tag(&name) {
            return lang;
        }
    }
    Lang::En
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read_system_locale() -> Lang {
    Lang::En
}

pub fn detect_language(pica_basic: *mut ae::SPBasicSuite) -> Lang {
    for key in ["YZ_SR2_LANG", "YZ_SAMMIEROTO2_LANG"] {
        if let Ok(val) = std::env::var(key)
            && let Some(lang) = Lang::parse_tag(&val)
        {
            return lang;
        }
    }
    if let Some(lang) = read_bae_pref_language() {
        return lang;
    }
    for key in ["BAE_LANG", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key)
            && let Some(lang) = Lang::parse_tag(&val)
        {
            return lang;
        }
    }
    if let Some(lang) = read_host_app_language(pica_basic) {
        return lang;
    }
    read_system_locale()
}

pub fn detect_language_no_host() -> Lang {
    detect_language(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_param_names_fit_within_31_utf8_bytes() {
        for lang in [Lang::ZhCn, Lang::En] {
            let names = ParamStrings::for_lang(lang).all_names();
            assert_eq!(names.len(), 12);
            for (idx, name) in names.iter().enumerate() {
                assert!(
                    name.len() <= 31,
                    "{lang:?} param #{} `{name}` is {} bytes (> 31)",
                    idx + 1,
                    name.len()
                );
                assert!(!name.contains('\0'));
            }
        }
    }

    #[test]
    fn exact_param_name_byte_lengths_match_protocol() {
        let en = ParamStrings::for_lang(Lang::En).all_names();
        let zh = ParamStrings::for_lang(Lang::ZhCn).all_names();
        assert_eq!(
            en.map(str::len),
            [11, 12, 11, 11, 18, 12, 17, 13, 12, 17, 12, 13]
        );
        assert_eq!(
            zh.map(str::len),
            [15, 12, 12, 12, 24, 17, 19, 15, 12, 19, 9, 15]
        );
    }

    #[test]
    fn parse_tag_recognizes_zh_and_en() {
        assert_eq!(Lang::parse_tag("zh-CN"), Some(Lang::ZhCn));
        assert_eq!(Lang::parse_tag("zh_TW.UTF-8"), Some(Lang::ZhCn));
        assert_eq!(Lang::parse_tag("en"), Some(Lang::En));
        assert_eq!(Lang::parse_tag("en_US"), Some(Lang::En));
        assert_eq!(Lang::parse_tag("system"), None);
    }
}
