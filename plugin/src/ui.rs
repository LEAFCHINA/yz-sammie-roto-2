//! Native Win32 bilingual UI dialogs (pure `windows-sys`, zero extra crates)
//! plus macOS `osascript` fallback:
//! 1. Modal Help & Models Dialog (version, daemon/GPU status, 13-model status,
//!    paths, URLs, GPL-3.0 & non-commercial disclaimer, Open Studio / Open Models /
//!    Open URL / Copy Info / Close). Never auto-opens on apply.
//! 2. Modeless Daemon Startup Progress Window with working Cancel button.
//! 3. Modal Setup Notice Dialog when the worker runtime / venv is missing.

use std::path::Path;
#[cfg(any(windows, target_os = "macos"))]
use std::sync::atomic::{AtomicBool, Ordering};

use crate::daemon::{self, PythonEnvStatus};
use crate::i18n::Lang;
use crate::log;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingEnvAction {
    OpenHelp,
    Close,
}

fn installer_entry_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Install.command"
    } else {
        "Install.bat"
    }
}

pub fn format_python_env_line(status: &PythonEnvStatus, lang: Lang) -> String {
    let installer = installer_entry_name();
    match (status, lang) {
        (PythonEnvStatus::Ready { python_exe, .. }, Lang::ZhCn) => {
            format!("Python 环境：已就绪 ({})", python_exe.display())
        }
        (PythonEnvStatus::Ready { python_exe, .. }, Lang::En) => {
            format!("Python Env: Ready ({})", python_exe.display())
        }
        (PythonEnvStatus::Missing { .. }, Lang::ZhCn) => {
            format!("Python 环境：未安装（请运行 {installer}）")
        }
        (PythonEnvStatus::Missing { .. }, Lang::En) => {
            format!("Python Env: Not installed (run {installer})")
        }
    }
}

fn missing_env_body(lang: Lang, has_worker: bool) -> String {
    let installer = installer_entry_name();
    match (lang, has_worker) {
        (Lang::ZhCn, true) => format!(
            "检测到工作台脚本已存在，但隔离的 Python 3.12 运行环境尚未安装。\r\n\r\n请先关闭 BAE，然后双击发布包中的 {installer} 完成一键安装。\r\n安装使用独立隔离环境，不会修改系统全局 Python，也不会预下载大模型权重。"
        ),
        (Lang::ZhCn, false) => format!(
            "尚未检测到工作台脚本和隔离的 Python 3.12 运行环境（可能仅手动复制了插件文件）。\r\n\r\n请先关闭 BAE，然后双击发布包中的 {installer} 完成一键安装。\r\n安装使用独立隔离环境，不会修改系统全局 Python，也不会预下载大模型权重。"
        ),
        (Lang::En, true) => format!(
            "Worker scripts were found, but the isolated Python 3.12 runtime is not installed yet.\r\n\r\nClose BAE, then double-click {installer} from the release package to complete setup.\r\nThis uses an isolated environment -- it never modifies system Python or pre-downloads model weights."
        ),
        (Lang::En, false) => format!(
            "Worker scripts and the isolated Python 3.12 runtime were not found (only the plug-in binary may have been copied).\r\n\r\nClose BAE, then double-click {installer} from the release package to complete setup.\r\nThis uses an isolated environment -- it never modifies system Python or pre-downloads model weights."
        ),
    }
}

pub const VERSION_STR: &str = env!("CARGO_PKG_VERSION");
pub const SAMMIE_VERSION_STR: &str = "2.5.1";
pub const REPO_URL: &str = "https://github.com/LEAFCHINA/yz-sammie-roto-2";
pub const UPSTREAM_SAMMIE_URL: &str = "https://github.com/Zarxrax/Sammie-Roto-2";
pub const UPSTREAM_SAMOSA_URL: &str = "https://github.com/tenetmotion/Samosa";

pub struct ModelCatalogEntry {
    pub key: &'static str,
    pub group: &'static str,
    pub rel_path: &'static str,
    pub size_bytes: u64,
    pub license: &'static str,
    pub non_commercial: bool,
    pub url: &'static str,
}

/// Complete 13-model catalog matching `protocol.md` section 7.3 verbatim.
pub const MODEL_CATALOG: [ModelCatalogEntry; 13] = [
    ModelCatalogEntry {
        key: "Base",
        group: "Seg",
        rel_path: "sam2.1_hiera_base_plus.pt",
        size_bytes: 323_606_802,
        license: "Apache-2.0",
        non_commercial: false,
        url: "https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_base_plus.pt",
    },
    ModelCatalogEntry {
        key: "Large",
        group: "Seg",
        rel_path: "sam2.1_hiera_large.pt",
        size_bytes: 898_083_611,
        license: "Apache-2.0",
        non_commercial: false,
        url: "https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_large.pt",
    },
    ModelCatalogEntry {
        key: "Efficient",
        group: "Seg",
        rel_path: "efficienttam_s_512x512.pt",
        size_bytes: 136_379_145,
        license: "Apache-2.0",
        non_commercial: false,
        url: "https://huggingface.co/yunyangx/efficient-track-anything/resolve/main/efficienttam_s_512x512.pt",
    },
    ModelCatalogEntry {
        key: "Anime",
        group: "Seg",
        rel_path: "sam2.1_anime_v1.pt",
        size_bytes: 323_641_305,
        license: "Apache-2.0",
        non_commercial: false,
        url: "https://huggingface.co/Zarxrax/SAM2Anime/resolve/main/sam2.1_anime_v1.pt",
    },
    ModelCatalogEntry {
        key: "matanyone",
        group: "Matting",
        rel_path: "matanyone.pth",
        size_bytes: 141_429_992,
        license: "S-Lab 1.0 (NC)",
        non_commercial: true,
        url: "https://github.com/pq-yang/MatAnyone/releases/download/v1.0.0/matanyone.pth",
    },
    ModelCatalogEntry {
        key: "matanyone2",
        group: "Matting",
        rel_path: "matanyone2.pth",
        size_bytes: 141_429_115,
        license: "S-Lab 1.0 (NC)",
        non_commercial: true,
        url: "https://github.com/pq-yang/MatAnyone2/releases/download/v1.0.0/matanyone2.pth",
    },
    ModelCatalogEntry {
        key: "videomama",
        group: "Matting",
        rel_path: "videomama/unet/diffusion_pytorch_model.safetensors",
        size_bytes: 6_098_728_544,
        license: "CC BY-NC 4.0 (NC)",
        non_commercial: true,
        url: "https://huggingface.co/SammyLim/VideoMaMa/resolve/main/unet/diffusion_pytorch_model.safetensors",
    },
    ModelCatalogEntry {
        key: "svd_vae",
        group: "Matting",
        rel_path: "videomama/vae/diffusion_pytorch_model.fp16.safetensors",
        size_bytes: 195_531_910,
        license: "Stability AI (NC)",
        non_commercial: true,
        url: "https://huggingface.co/stabilityai/stable-video-diffusion-img2vid-xt/resolve/main/vae/diffusion_pytorch_model.fp16.safetensors",
    },
    ModelCatalogEntry {
        key: "minimax_transformer",
        group: "Removal",
        rel_path: "minimax/transformer/diffusion_pytorch_model.safetensors",
        size_bytes: 2_254_157_576,
        license: "CC BY-NC 4.0 (NC)",
        non_commercial: true,
        url: "https://huggingface.co/zibojia/minimax-remover/resolve/main/transformer/diffusion_pytorch_model.safetensors",
    },
    ModelCatalogEntry {
        key: "minimax_vae",
        group: "Removal",
        rel_path: "minimax/vae/diffusion_pytorch_model.safetensors",
        size_bytes: 507_591_892,
        license: "CC BY-NC 4.0 (NC)",
        non_commercial: true,
        url: "https://huggingface.co/zibojia/minimax-remover/resolve/main/vae/diffusion_pytorch_model.safetensors",
    },
    ModelCatalogEntry {
        key: "propainter",
        group: "Removal",
        rel_path: "propainterx/ProPainter.pth",
        size_bytes: 157_780_510,
        license: "S-Lab 1.0 (NC)",
        non_commercial: true,
        url: "https://github.com/sczhou/ProPainter/releases/download/v0.1.0/ProPainter.pth",
    },
    ModelCatalogEntry {
        key: "flow_completion",
        group: "Removal",
        rel_path: "propainterx/recurrent_flow_completion.pth",
        size_bytes: 20_348_681,
        license: "S-Lab 1.0 (NC)",
        non_commercial: true,
        url: "https://github.com/sczhou/ProPainter/releases/download/v0.1.0/recurrent_flow_completion.pth",
    },
    ModelCatalogEntry {
        key: "memfof",
        group: "Removal",
        rel_path: "propainterx/memfof/model.safetensors",
        size_bytes: 303_172_564,
        license: "BSD-3-Clause",
        non_commercial: false,
        url: "https://huggingface.co/egorchistov/optical-flow-MEMFOF-Tartan-T-TSKH/resolve/main/model.safetensors",
    },
];

fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= 1024.0 {
        format!("{:.0} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn build_models_status_text(models_dir: &Path, lang: Lang) -> String {
    let mut out = String::new();
    for m in &MODEL_CATALOG {
        let p = models_dir.join(m.rel_path);
        let status = match std::fs::metadata(&p) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => match lang {
                Lang::ZhCn => format!("[已安装 {}]", format_bytes(meta.len())),
                Lang::En => format!("[Installed {}]", format_bytes(meta.len())),
            },
            _ => match lang {
                Lang::ZhCn => format!("[未下载 {}]", format_bytes(m.size_bytes)),
                Lang::En => format!("[Missing {}]", format_bytes(m.size_bytes)),
            },
        };
        out.push_str(&format!(
            "{:<7} {:<20} {:<19} {status}\r\n",
            m.group, m.key, m.license,
        ));
    }
    out
}

fn build_info_text(
    models_dir: &Path,
    sessions_dir: &Path,
    runtime_dir: &Path,
    lang: Lang,
) -> String {
    let mut lines = Vec::new();
    let rt_ok = log::is_runtime_installed(runtime_dir);
    match lang {
        Lang::ZhCn => {
            lines.push("【项目与上游鸣谢】".to_owned());
            lines.push(format!("本插件仓库: {REPO_URL}"));
            lines.push(format!(
                "Sammie-Roto-2 (v{SAMMIE_VERSION_STR}): {UPSTREAM_SAMMIE_URL}"
            ));
            lines.push(format!("Samosa: {UPSTREAM_SAMOSA_URL}"));
            lines.push(String::new());
            lines.push(format!(
                "Sammie-Roto-2 运行时: {}",
                if rt_ok { "已就绪" } else { "未安装" }
            ));
            lines.push(format!("模型目录: {}", models_dir.display()));
            lines.push(format!("会话目录: {}", sessions_dir.display()));
            lines.push(format!("运行时目录: {}", runtime_dir.display()));
            lines.push(String::new());
            lines.push("【13 个模型直链（可交由工作台按需下载或手动放置）】".to_owned());
            for m in &MODEL_CATALOG {
                lines.push(format!("{} ({}): {}", m.key, m.rel_path, m.url));
            }
            lines.push(String::new());
            lines.push("【开源许可与非商业声明】".to_owned());
            lines.push(
                "本插件与后端代码采用 GPL-3.0 开源许可。标记 NC 的模型权重受各自上游非商业协议（S-Lab 1.0 / CC BY-NC 4.0 / Stability AI Community）约束，仅限非商业研究与个人学习使用；请在抠像工作台模型管理中按需下载并确认许可。"
                    .to_owned(),
            );
        }
        Lang::En => {
            lines.push("[Project & Upstream Credits]".to_owned());
            lines.push(format!("Repository: {REPO_URL}"));
            lines.push(format!(
                "Sammie-Roto-2 (v{SAMMIE_VERSION_STR}): {UPSTREAM_SAMMIE_URL}"
            ));
            lines.push(format!("Samosa: {UPSTREAM_SAMOSA_URL}"));
            lines.push(String::new());
            lines.push(format!(
                "Sammie-Roto-2 Runtime: {}",
                if rt_ok { "Ready" } else { "Not installed" }
            ));
            lines.push(format!("Models Dir: {}", models_dir.display()));
            lines.push(format!("Sessions Dir: {}", sessions_dir.display()));
            lines.push(format!("Runtime Dir: {}", runtime_dir.display()));
            lines.push(String::new());
            lines.push(
                "[13 Model Direct URLs (download via Roto Studio or place manually)]".to_owned(),
            );
            for m in &MODEL_CATALOG {
                lines.push(format!("{} ({}): {}", m.key, m.rel_path, m.url));
            }
            lines.push(String::new());
            lines.push("[License & Non-Commercial Notice]".to_owned());
            lines.push(
                "This plug-in and daemon are licensed under GPL-3.0. Weights marked NC are governed by upstream non-commercial licenses (S-Lab 1.0 / CC BY-NC 4.0 / Stability AI Community) for non-commercial use only."
                    .to_owned(),
            );
        }
    }
    lines.join("\r\n")
}

fn install_command_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "./scripts/install.sh --setup-worker"
    } else {
        r"powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -SetupWorker"
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::ptr;
    use std::sync::{Arc, Mutex, Once, mpsc};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{GlobalFree, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        COLOR_BTNFACE, CreateFontW, DEFAULT_CHARSET, DeleteObject, FW_BOLD, FW_NORMAL, GetDC,
        GetDeviceCaps, HBRUSH, HFONT, HGDIOBJ, LOGPIXELSY, ReleaseDC, UpdateWindow,
    };
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
    use windows_sys::Win32::UI::Controls::{
        ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETPOS, PBM_SETRANGE32,
        PROGRESS_CLASSW,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GWLP_USERDATA,
        GetMessageW, GetSystemMetrics, GetWindowLongPtrW, IDC_ARROW, LoadCursorW, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW,
        SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
        TranslateMessage, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_KEYDOWN, WM_SETFONT,
        WM_TIMER, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_TOPMOST, WS_OVERLAPPED,
        WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };

    const SS_LEFT: u32 = 0x0000_0000;
    const SS_NOPREFIX: u32 = 0x0000_0080;
    const SS_PATHELLIPSIS: u32 = 0x0000_8000;
    const PBS_SMOOTH: u32 = 0x01;
    const VK_ESCAPE: usize = 0x1B;

    const WM_APP_UPDATE: u32 = WM_APP + 1;
    const WM_APP_CLOSE: u32 = WM_APP + 2;
    const TIMER_AUTO_CLOSE: usize = 9101;
    const TIMER_WATCHDOG: usize = 9102;

    const ID_CANCEL: isize = 1001;
    const ID_OPEN_STUDIO: isize = 2001;
    const ID_OPEN_DIR: isize = 2002;
    const ID_OPEN_URL: isize = 2003;
    const ID_COPY_INFO: isize = 2004;
    const ID_CLOSE: isize = 2005;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn scale(val: i32, dpi: u32) -> i32 {
        (val as i64 * dpi as i64 / 96) as i32
    }

    fn system_dpi() -> u32 {
        unsafe {
            let dc = GetDC(ptr::null_mut());
            if dc.is_null() {
                return 96;
            }
            let dpi = GetDeviceCaps(dc, LOGPIXELSY as i32).max(96) as u32;
            ReleaseDC(ptr::null_mut(), dc);
            dpi
        }
    }

    fn window_dpi(hwnd: HWND) -> u32 {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi >= 96 { dpi } else { system_dpi() }
    }

    fn make_font(lang: Lang, dpi: u32, pt: i32, bold: bool) -> HFONT {
        let face = match lang {
            Lang::ZhCn => wide("Microsoft YaHei UI"),
            Lang::En => wide("Segoe UI"),
        };
        let height = -((pt * dpi as i32) / 72);
        let weight = if bold {
            FW_BOLD as i32
        } else {
            FW_NORMAL as i32
        };
        unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                0,
                0,
                face.as_ptr(),
            )
        }
    }

    fn set_font(hwnd: HWND, font: HFONT) {
        if !font.is_null() {
            unsafe {
                SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
            }
        }
    }

    fn set_text(hwnd: HWND, text: &str) {
        let w = wide(text);
        unsafe {
            SetWindowTextW(hwnd, w.as_ptr());
        }
    }

    fn init_common_controls() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let icc = INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_PROGRESS_CLASS,
            };
            unsafe {
                InitCommonControlsEx(&icc);
            }
        });
    }

    fn copy_to_clipboard(hwnd: HWND, text: &str) -> bool {
        let utf16 = wide(text);
        let byte_len = utf16.len() * 2;
        unsafe {
            if OpenClipboard(hwnd) == 0 {
                return false;
            }
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                CloseClipboard();
                return false;
            }
            let ptr = GlobalLock(hmem).cast::<u8>();
            if ptr.is_null() {
                let _ = GlobalFree(hmem);
                CloseClipboard();
                return false;
            }
            ptr::copy_nonoverlapping(utf16.as_ptr().cast::<u8>(), ptr, byte_len);
            GlobalUnlock(hmem);
            let ok = !SetClipboardData(CF_UNICODETEXT as u32, hmem).is_null();
            if !ok {
                let _ = GlobalFree(hmem);
            }
            CloseClipboard();
            ok
        }
    }

    fn shell_open(target: &str) {
        let op = wide("open");
        let tgt = wide(target);
        unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                op.as_ptr(),
                tgt.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOW,
            );
        }
    }

    fn center_rect(w: i32, h: i32) -> (i32, i32) {
        unsafe {
            let sw = GetSystemMetrics(SM_CXSCREEN);
            let sh = GetSystemMetrics(SM_CYSCREEN);
            (((sw - w) / 2).max(0), ((sh - h) / 2).max(0))
        }
    }

    fn create_child(
        class: &str,
        text: &str,
        style: u32,
        rect: (i32, i32, i32, i32),
        parent: HWND,
        id: isize,
        hinst: HINSTANCE,
    ) -> HWND {
        let cls = wide(class);
        let txt = wide(text);
        unsafe {
            CreateWindowExW(
                0,
                cls.as_ptr(),
                txt.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                parent,
                id as *mut c_void,
                hinst,
                ptr::null(),
            )
        }
    }

    // ------------------------------------------------------------------
    // Modeless Daemon Startup Progress Window
    // ------------------------------------------------------------------

    struct StartupState {
        lang: Lang,
        pct: Arc<Mutex<(i32, f32)>>,
        cancelled: Arc<AtomicBool>,
        hwnd_bar: HWND,
        hwnd_status: HWND,
        hwnd_cancel: HWND,
        font_normal: HFONT,
        font_bold: HFONT,
    }

    unsafe fn apply_startup_state(st: &StartupState) {
        let (pct, elapsed) = *st.pct.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            SendMessageW(
                st.hwnd_bar,
                PBM_SETPOS,
                (pct.clamp(0, 100) * 10) as WPARAM,
                0,
            );
        }
        let txt = match st.lang {
            Lang::ZhCn => format!("正在启动本地 Python HTTP 守护进程... ({elapsed:.1} 秒)"),
            Lang::En => format!("Starting local Python HTTP daemon... ({elapsed:.1} s)"),
        };
        set_text(st.hwnd_status, &txt);
    }

    unsafe extern "system" fn startup_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let st_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StartupState;
            match msg {
                WM_APP_UPDATE => {
                    if let Some(st) = st_ptr.as_ref() {
                        apply_startup_state(st);
                    }
                    0
                }
                WM_APP_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_COMMAND => {
                    if (wparam & 0xFFFF) as isize == ID_CANCEL
                        && let Some(st) = st_ptr.as_ref()
                    {
                        st.cancelled.store(true, Ordering::Release);
                        let lbl = match st.lang {
                            Lang::ZhCn => "正在取消...",
                            Lang::En => "Cancelling...",
                        };
                        set_text(st.hwnd_cancel, lbl);
                        EnableWindow(st.hwnd_cancel, 0);
                    }
                    0
                }
                WM_CLOSE => {
                    if let Some(st) = st_ptr.as_ref() {
                        st.cancelled.store(true, Ordering::Release);
                    }
                    DestroyWindow(hwnd);
                    0
                }
                WM_TIMER if wparam == TIMER_AUTO_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    if let Some(st) = st_ptr.as_ref() {
                        for f in [st.font_normal, st.font_bold] {
                            if !f.is_null() {
                                DeleteObject(f as HGDIOBJ);
                            }
                        }
                    }
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    fn register_startup_class(hinst: HINSTANCE) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let cls = wide("YZSammieRoto2StartupWnd");
            unsafe {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(startup_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: ptr::null_mut(),
                    hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
                    hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
                    lpszMenuName: ptr::null(),
                    lpszClassName: cls.as_ptr(),
                    hIconSm: ptr::null_mut(),
                };
                RegisterClassExW(&wc);
            }
        });
    }

    pub struct StartupProgressWindow {
        hwnd: isize,
        pct: Arc<Mutex<(i32, f32)>>,
        cancelled: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl StartupProgressWindow {
        pub fn open(lang: Lang, auto_close_ms: Option<u64>) -> Self {
            init_common_controls();
            let pct = Arc::new(Mutex::new((10i32, 0.0f32)));
            let cancelled = Arc::new(AtomicBool::new(false));
            let pct_bg = Arc::clone(&pct);
            let cancel_bg = Arc::clone(&cancelled);
            let (tx, rx) = mpsc::sync_channel::<isize>(1);

            let thread = std::thread::Builder::new()
                .name("yz-sr2-startup".into())
                .spawn(move || unsafe {
                    let hinst = GetModuleHandleW(ptr::null());
                    register_startup_class(hinst);
                    let dpi = system_dpi();
                    let cw = scale(480, dpi);
                    let ch = scale(146, dpi);
                    let (x, y) = center_rect(cw, ch);
                    let cls = wide("YZSammieRoto2StartupWnd");
                    let title = match lang {
                        Lang::ZhCn => wide("YZ Sammie roto 2 — 启动工作台"),
                        Lang::En => wide("YZ Sammie roto 2 — Starting Studio"),
                    };
                    let hwnd = CreateWindowExW(
                        WS_EX_TOPMOST,
                        cls.as_ptr(),
                        title.as_ptr(),
                        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
                        x,
                        y,
                        cw + scale(16, dpi),
                        ch + scale(39, dpi),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        hinst,
                        ptr::null(),
                    );
                    if hwnd.is_null() {
                        let _ = tx.send(0);
                        return;
                    }
                    let dpi = window_dpi(hwnd);
                    let cw = scale(480, dpi);
                    let ch = scale(146, dpi);
                    let (x, y) = center_rect(cw, ch);
                    SetWindowPos(
                        hwnd,
                        ptr::null_mut(),
                        x,
                        y,
                        cw + scale(16, dpi),
                        ch + scale(39, dpi),
                        0,
                    );
                    let font_normal = make_font(lang, dpi, 9, false);
                    let font_bold = make_font(lang, dpi, 10, true);
                    let pad = scale(18, dpi);
                    let inner_w = cw - pad * 2;

                    // Static label uses `&&` (without SS_NOPREFIX) so Win32 displays a crisp single `&`.
                    let head_txt = match lang {
                        Lang::ZhCn => "正在准备抠像工作台与模型服务...",
                        Lang::En => "Preparing Roto Studio && Model Service...",
                    };
                    let head = create_child(
                        "STATIC",
                        head_txt,
                        SS_LEFT,
                        (pad, scale(14, dpi), inner_w, scale(22, dpi)),
                        hwnd,
                        0,
                        hinst,
                    );
                    set_font(head, font_bold);

                    let bar = CreateWindowExW(
                        0,
                        PROGRESS_CLASSW,
                        ptr::null(),
                        WS_CHILD | WS_VISIBLE | PBS_SMOOTH,
                        pad,
                        scale(44, dpi),
                        inner_w,
                        scale(20, dpi),
                        hwnd,
                        ptr::null_mut(),
                        hinst,
                        ptr::null(),
                    );
                    SendMessageW(bar, PBM_SETRANGE32, 0, 1000);

                    let status = create_child(
                        "STATIC",
                        "",
                        SS_LEFT | SS_NOPREFIX,
                        (pad, scale(72, dpi), inner_w, scale(20, dpi)),
                        hwnd,
                        0,
                        hinst,
                    );
                    set_font(status, font_normal);

                    let cancel_txt = match lang {
                        Lang::ZhCn => "取消",
                        Lang::En => "Cancel",
                    };
                    let btn_w = scale(96, dpi);
                    let btn_h = scale(28, dpi);
                    let btn = create_child(
                        "BUTTON",
                        cancel_txt,
                        BS_PUSHBUTTON as u32 | WS_TABSTOP,
                        (cw - pad - btn_w, scale(104, dpi), btn_w, btn_h),
                        hwnd,
                        ID_CANCEL,
                        hinst,
                    );
                    set_font(btn, font_normal);

                    let mut st = Box::new(StartupState {
                        lang,
                        pct: pct_bg,
                        cancelled: cancel_bg,
                        hwnd_bar: bar,
                        hwnd_status: status,
                        hwnd_cancel: btn,
                        font_normal,
                        font_bold,
                    });
                    apply_startup_state(&st);
                    SetWindowLongPtrW(
                        hwnd,
                        GWLP_USERDATA,
                        std::ptr::from_mut(st.as_mut()) as isize,
                    );
                    ShowWindow(hwnd, SW_SHOW);
                    UpdateWindow(hwnd);
                    if let Some(ms) = auto_close_ms {
                        SetTimer(hwnd, TIMER_AUTO_CLOSE, ms as u32, None);
                    }
                    let _ = tx.send(hwnd as isize);

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    drop(st);
                })
                .ok();

            let hwnd = rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0);
            Self {
                hwnd,
                pct,
                cancelled,
                thread,
            }
        }

        pub fn update(&self, pct: i32, elapsed_sec: f32) {
            *self.pct.lock().unwrap_or_else(|e| e.into_inner()) = (pct, elapsed_sec);
            if self.hwnd != 0 {
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_APP_UPDATE, 0, 0);
                }
            }
        }

        pub fn is_cancelled(&self) -> bool {
            self.cancelled.load(Ordering::Acquire)
        }

        pub fn join(mut self) {
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    impl Drop for StartupProgressWindow {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_APP_CLOSE, 0, 0);
                }
                self.hwnd = 0;
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    // ------------------------------------------------------------------
    // Modal Help & Models Dialog
    // ------------------------------------------------------------------

    struct HelpDialogState {
        lang: Lang,
        models_dir: PathBuf,
        info_text: String,
        hwnd_copy: HWND,
        font_normal: HFONT,
        font_bold: HFONT,
        font_title: HFONT,
        font_mono: HFONT,
    }

    unsafe extern "system" fn help_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let st_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HelpDialogState;
            match msg {
                WM_COMMAND => {
                    let id = (wparam & 0xFFFF) as isize;
                    if let Some(st) = st_ptr.as_ref() {
                        match id {
                            ID_OPEN_STUDIO => {
                                let mut never = || false;
                                match daemon::ensure_daemon(st.lang, true, &mut never) {
                                    Ok(d) => {
                                        let url = daemon::studio_url(&d, "sr2-default", st.lang);
                                        let _ = daemon::launch_studio_window(&url);
                                    }
                                    Err(daemon::EnsureError::MissingRuntime(err)) => {
                                        show_setup_notice_dialog_with_timeout(st.lang, &err, None);
                                    }
                                    Err(daemon::EnsureError::Cancelled) => {}
                                    Err(daemon::EnsureError::Failed(err)) => {
                                        log::log_line(&format!(
                                            "open studio from help failed: {err}"
                                        ));
                                    }
                                }
                            }
                            ID_OPEN_DIR => {
                                let _ = std::fs::create_dir_all(&st.models_dir);
                                shell_open(&st.models_dir.to_string_lossy());
                            }
                            ID_OPEN_URL => {
                                shell_open(REPO_URL);
                            }
                            ID_COPY_INFO => {
                                let copied = copy_to_clipboard(hwnd, &st.info_text);
                                let lbl = match (st.lang, copied) {
                                    (Lang::ZhCn, true) => "已复制",
                                    (Lang::En, true) => "Copied!",
                                    (Lang::ZhCn, false) => "复制失败",
                                    (Lang::En, false) => "Failed",
                                };
                                set_text(st.hwnd_copy, lbl);
                            }
                            ID_CLOSE => {
                                DestroyWindow(hwnd);
                            }
                            _ => {}
                        }
                    }
                    0
                }
                WM_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_TIMER if wparam == TIMER_AUTO_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    if let Some(st) = st_ptr.as_ref() {
                        for f in [st.font_normal, st.font_bold, st.font_title, st.font_mono] {
                            if !f.is_null() {
                                DeleteObject(f as HGDIOBJ);
                            }
                        }
                    }
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    fn register_help_class(hinst: HINSTANCE) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let cls = wide("YZSammieRoto2HelpWnd");
            unsafe {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(help_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: ptr::null_mut(),
                    hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
                    hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
                    lpszMenuName: ptr::null(),
                    lpszClassName: cls.as_ptr(),
                    hIconSm: ptr::null_mut(),
                };
                RegisterClassExW(&wc);
            }
        });
    }

    pub fn show_help_dialog_with_timeout(lang: Lang, auto_close_ms: Option<u64>) {
        let models_dir = log::resolve_models_dir();
        let sessions_dir = log::resolve_sessions_dir();
        let runtime_dir = log::resolve_runtime_dir();
        let rt_ok = log::is_runtime_installed(&runtime_dir);

        let status_summary = match daemon::quick_ping_summary() {
            Some(s) => {
                let gpu = if s.gpu_name.is_empty() {
                    s.device.clone()
                } else {
                    format!("{} ({})", s.gpu_name, s.device)
                };
                match lang {
                    Lang::ZhCn => format!(
                        "守护进程: 运行中  |  设备: {gpu}  |  显存: {} / {} MB  |  运行时: {}",
                        s.vram_free_mb,
                        s.vram_total_mb,
                        if s.runtime_ready {
                            "就绪"
                        } else {
                            "未就绪"
                        }
                    ),
                    Lang::En => format!(
                        "Daemon: Running  |  Device: {gpu}  |  VRAM: {} / {} MB  |  Runtime: {}",
                        s.vram_free_mb,
                        s.vram_total_mb,
                        if s.runtime_ready { "Ready" } else { "Missing" }
                    ),
                }
            }
            None => match lang {
                Lang::ZhCn => format!(
                    "守护进程: 未启动（点击打开工作台时自动启动）  |  运行时 v{SAMMIE_VERSION_STR}: {}",
                    if rt_ok { "已安装" } else { "未安装" }
                ),
                Lang::En => format!(
                    "Daemon: Idle (auto-starts on Open Studio)  |  Runtime v{SAMMIE_VERSION_STR}: {}",
                    if rt_ok { "Installed" } else { "Not installed" }
                ),
            },
        };
        let models_status = build_models_status_text(&models_dir, lang);
        let env_line = format_python_env_line(&daemon::probe_python_env(), lang);
        let info_text = build_info_text(&models_dir, &sessions_dir, &runtime_dir, lang);

        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            register_help_class(hinst);
            let dpi = system_dpi();
            let cw = scale(740, dpi);
            let ch = scale(628, dpi);
            let (x, y) = center_rect(cw, ch);
            let cls = wide("YZSammieRoto2HelpWnd");
            let title = match lang {
                Lang::ZhCn => wide("YZ Sammie roto 2 — 帮助与模型管理"),
                Lang::En => wide("YZ Sammie roto 2 — Help & Models"),
            };
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST,
                cls.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
                x,
                y,
                cw + scale(16, dpi),
                ch + scale(39, dpi),
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            let dpi = window_dpi(hwnd);
            let cw = scale(740, dpi);
            let ch = scale(628, dpi);
            let (x, y) = center_rect(cw, ch);
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                x,
                y,
                cw + scale(16, dpi),
                ch + scale(39, dpi),
                0,
            );

            let font_normal = make_font(lang, dpi, 9, false);
            let font_bold = make_font(lang, dpi, 9, true);
            let font_title = make_font(lang, dpi, 14, true);
            let font_mono = {
                let face = wide("Consolas");
                CreateFontW(
                    -((9 * dpi as i32) / 72),
                    0,
                    0,
                    0,
                    FW_NORMAL as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    0,
                    0,
                    face.as_ptr(),
                )
            };

            let pad = scale(18, dpi);
            let inner_w = cw - pad * 2;
            let mut cur_y = scale(14, dpi);

            let title_lbl = create_child(
                "STATIC",
                &format!("YZ Sammie roto 2  v{VERSION_STR}"),
                SS_LEFT | SS_NOPREFIX,
                (pad, cur_y, inner_w, scale(28, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(title_lbl, font_title);
            cur_y += scale(28, dpi);

            // Escaped `&&` (no SS_NOPREFIX) renders cleanly as a single `&` in Win32 STATIC controls.
            let sub_txt = match lang {
                Lang::ZhCn => {
                    "YZ Tools  ·  GPL-3.0 开源许可  ·  Sammie-Roto-2 v2.5.1（部分权重仅限非商业使用）"
                }
                Lang::En => {
                    "YZ Tools  ·  GPL-3.0 License  ·  Sammie-Roto-2 v2.5.1 (NC Weights && Non-Commercial Notice)"
                }
            };
            let sub_lbl = create_child(
                "STATIC",
                sub_txt,
                SS_LEFT,
                (pad, cur_y, inner_w, scale(20, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(sub_lbl, font_normal);
            cur_y += scale(24, dpi);

            let status_lbl = create_child(
                "STATIC",
                &status_summary,
                SS_LEFT | SS_NOPREFIX,
                (pad, cur_y, inner_w, scale(24, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(status_lbl, font_normal);
            cur_y += scale(24, dpi);

            let env_lbl = create_child(
                "STATIC",
                &env_line,
                SS_LEFT | SS_NOPREFIX | SS_PATHELLIPSIS,
                (pad, cur_y, inner_w - scale(4, dpi), scale(22, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(env_lbl, font_normal);
            cur_y += scale(28, dpi);

            let dir_hdr_txt = match lang {
                Lang::ZhCn => "模型目录（models/）：",
                Lang::En => "Models Directory (models/):",
            };
            let dir_hdr = create_child(
                "STATIC",
                dir_hdr_txt,
                SS_LEFT | SS_NOPREFIX,
                (pad, cur_y, inner_w, scale(18, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(dir_hdr, font_bold);
            cur_y += scale(20, dpi);

            let dir_edit = create_child(
                "EDIT",
                &models_dir.to_string_lossy(),
                WS_BORDER | WS_TABSTOP | ES_READONLY as u32 | ES_AUTOHSCROLL as u32,
                (pad, cur_y, inner_w, scale(24, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(dir_edit, font_normal);
            cur_y += scale(30, dpi);

            let inv_hdr_txt = match lang {
                Lang::ZhCn => "13 个模型安装状态（Seg / Matting / Removal）：",
                Lang::En => "13-Model Status (Seg / Matting / Removal):",
            };
            let inv_hdr = create_child(
                "STATIC",
                inv_hdr_txt,
                SS_LEFT | SS_NOPREFIX,
                (pad, cur_y, inner_w, scale(18, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(inv_hdr, font_bold);
            cur_y += scale(20, dpi);

            let inv_edit = create_child(
                "EDIT",
                &models_status,
                WS_BORDER
                    | WS_VSCROLL
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOVSCROLL as u32,
                (pad, cur_y, inner_w, scale(178, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(inv_edit, font_mono);
            cur_y += scale(186, dpi);

            let info_hdr_txt = match lang {
                Lang::ZhCn => "下载地址、路径与许可说明（可选中复制）：",
                Lang::En => "URLs, Paths && License Notice (selectable):",
            };
            let info_hdr = create_child(
                "STATIC",
                info_hdr_txt,
                SS_LEFT,
                (pad, cur_y, inner_w, scale(18, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(info_hdr, font_bold);
            cur_y += scale(20, dpi);

            let btn_h = scale(32, dpi);
            let info_h = (ch - cur_y - btn_h - scale(26, dpi)).max(scale(110, dpi));
            let info_edit = create_child(
                "EDIT",
                &info_text,
                WS_BORDER
                    | WS_VSCROLL
                    | WS_TABSTOP
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOVSCROLL as u32,
                (pad, cur_y, inner_w, info_h),
                hwnd,
                0,
                hinst,
            );
            set_font(info_edit, font_normal);

            let btn_y = ch - btn_h - scale(14, dpi);
            let gap = scale(8, dpi);
            let (open_st, open_dir, open_url, copy_lbl, close_lbl) = match lang {
                Lang::ZhCn => (
                    "打开工作台",
                    "打开模型目录",
                    "打开项目页",
                    "复制信息",
                    "关闭",
                ),
                Lang::En => (
                    "Open Studio",
                    "Open Models",
                    "Open URL",
                    "Copy Info",
                    "Close",
                ),
            };
            let mut bx = pad;
            let b_st = create_child(
                "BUTTON",
                open_st,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                (bx, btn_y, scale(118, dpi), btn_h),
                hwnd,
                ID_OPEN_STUDIO,
                hinst,
            );
            bx += scale(118, dpi) + gap;
            let b_dir = create_child(
                "BUTTON",
                open_dir,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                (bx, btn_y, scale(126, dpi), btn_h),
                hwnd,
                ID_OPEN_DIR,
                hinst,
            );
            bx += scale(126, dpi) + gap;
            let b_url = create_child(
                "BUTTON",
                open_url,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                (bx, btn_y, scale(112, dpi), btn_h),
                hwnd,
                ID_OPEN_URL,
                hinst,
            );
            bx += scale(112, dpi) + gap;
            let b_copy = create_child(
                "BUTTON",
                copy_lbl,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                (bx, btn_y, scale(108, dpi), btn_h),
                hwnd,
                ID_COPY_INFO,
                hinst,
            );
            let b_close = create_child(
                "BUTTON",
                close_lbl,
                BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
                (cw - pad - scale(96, dpi), btn_y, scale(96, dpi), btn_h),
                hwnd,
                ID_CLOSE,
                hinst,
            );
            for b in [b_st, b_dir, b_url, b_copy, b_close] {
                set_font(b, font_normal);
            }

            let mut state = Box::new(HelpDialogState {
                lang,
                models_dir,
                info_text,
                hwnd_copy: b_copy,
                font_normal,
                font_bold,
                font_title,
                font_mono,
            });
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                std::ptr::from_mut(state.as_mut()) as isize,
            );
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            if let Some(ms) = auto_close_ms {
                SetTimer(hwnd, TIMER_AUTO_CLOSE, ms as u32, None);
            }

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE {
                    DestroyWindow(hwnd);
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            drop(state);
        }
    }

    // ------------------------------------------------------------------
    // Modal Setup Notice Dialog (missing worker / venv)
    // ------------------------------------------------------------------

    struct SetupState {
        lang: Lang,
        cmd_text: String,
        hwnd_copy: HWND,
        font_normal: HFONT,
        font_bold: HFONT,
        font_mono: HFONT,
    }

    unsafe extern "system" fn setup_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let st_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupState;
            match msg {
                WM_COMMAND => {
                    let id = (wparam & 0xFFFF) as isize;
                    if let Some(st) = st_ptr.as_ref() {
                        match id {
                            ID_COPY_INFO => {
                                let ok = copy_to_clipboard(hwnd, &st.cmd_text);
                                let lbl = match (st.lang, ok) {
                                    (Lang::ZhCn, true) => "已复制命令",
                                    (Lang::En, true) => "Copied!",
                                    (Lang::ZhCn, false) => "复制失败",
                                    (Lang::En, false) => "Failed",
                                };
                                set_text(st.hwnd_copy, lbl);
                            }
                            ID_OPEN_DIR => {
                                let d = log::resolve_models_dir();
                                let _ = std::fs::create_dir_all(&d);
                                shell_open(&d.to_string_lossy());
                            }
                            ID_CLOSE => {
                                DestroyWindow(hwnd);
                            }
                            _ => {}
                        }
                    }
                    0
                }
                WM_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_TIMER if wparam == TIMER_AUTO_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    if let Some(st) = st_ptr.as_ref() {
                        for f in [st.font_normal, st.font_bold, st.font_mono] {
                            if !f.is_null() {
                                DeleteObject(f as HGDIOBJ);
                            }
                        }
                    }
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    fn register_setup_class(hinst: HINSTANCE) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let cls = wide("YZSammieRoto2SetupWnd");
            unsafe {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(setup_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: ptr::null_mut(),
                    hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
                    hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
                    lpszMenuName: ptr::null(),
                    lpszClassName: cls.as_ptr(),
                    hIconSm: ptr::null_mut(),
                };
                RegisterClassExW(&wc);
            }
        });
    }

    pub fn show_setup_notice_dialog_with_timeout(
        lang: Lang,
        reason: &str,
        auto_close_ms: Option<u64>,
    ) {
        let cmd = install_command_hint().to_owned();
        let body = match lang {
            Lang::ZhCn => format!(
                "未检测到 YZ Sammie roto 2 的 Python 3.12 工作台环境。\r\n详情: {reason}\r\n\r\n请在项目根目录运行以下命令完成安装："
            ),
            Lang::En => format!(
                "YZ Sammie roto 2 Python 3.12 worker environment was not found.\r\nDetails: {reason}\r\n\r\nRun this command from the repository root to set up:"
            ),
        };
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            register_setup_class(hinst);
            let dpi = system_dpi();
            let cw = scale(580, dpi);
            let ch = scale(210, dpi);
            let (x, y) = center_rect(cw, ch);
            let cls = wide("YZSammieRoto2SetupWnd");
            let title = match lang {
                Lang::ZhCn => wide("YZ Sammie roto 2 — 需要安装运行时"),
                Lang::En => wide("YZ Sammie roto 2 — Runtime Setup Required"),
            };
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST,
                cls.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
                x,
                y,
                cw + scale(16, dpi),
                ch + scale(39, dpi),
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            let font_normal = make_font(lang, dpi, 9, false);
            let font_bold = make_font(lang, dpi, 10, true);
            let font_mono = {
                let face = wide("Consolas");
                CreateFontW(
                    -((9 * dpi as i32) / 72),
                    0,
                    0,
                    0,
                    FW_NORMAL as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    0,
                    0,
                    face.as_ptr(),
                )
            };
            let pad = scale(18, dpi);
            let inner_w = cw - pad * 2;
            let lbl = create_child(
                "STATIC",
                &body,
                SS_LEFT | SS_NOPREFIX,
                (pad, scale(16, dpi), inner_w, scale(76, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(lbl, font_normal);

            let cmd_edit = create_child(
                "EDIT",
                &cmd,
                WS_BORDER | WS_TABSTOP | ES_READONLY as u32 | ES_AUTOHSCROLL as u32,
                (pad, scale(102, dpi), inner_w, scale(28, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(cmd_edit, font_mono);

            let btn_y = ch - scale(46, dpi);
            let btn_h = scale(30, dpi);
            let (copy_lbl, open_lbl, close_lbl) = match lang {
                Lang::ZhCn => ("复制安装命令", "打开模型目录", "关闭"),
                Lang::En => ("Copy Command", "Open Models", "Close"),
            };
            let b_copy = create_child(
                "BUTTON",
                copy_lbl,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                (pad, btn_y, scale(136, dpi), btn_h),
                hwnd,
                ID_COPY_INFO,
                hinst,
            );
            let b_dir = create_child(
                "BUTTON",
                open_lbl,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                (pad + scale(146, dpi), btn_y, scale(126, dpi), btn_h),
                hwnd,
                ID_OPEN_DIR,
                hinst,
            );
            let b_close = create_child(
                "BUTTON",
                close_lbl,
                BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
                (cw - pad - scale(96, dpi), btn_y, scale(96, dpi), btn_h),
                hwnd,
                ID_CLOSE,
                hinst,
            );
            for b in [b_copy, b_dir, b_close] {
                set_font(b, font_normal);
            }

            let mut st = Box::new(SetupState {
                lang,
                cmd_text: cmd,
                hwnd_copy: b_copy,
                font_normal,
                font_bold,
                font_mono,
            });
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                std::ptr::from_mut(st.as_mut()) as isize,
            );
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            if let Some(ms) = auto_close_ms {
                SetTimer(hwnd, TIMER_AUTO_CLOSE, ms as u32, None);
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE {
                    DestroyWindow(hwnd);
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            drop(st);
        }
    }

    // ------------------------------------------------------------------
    // Modal Missing Python Environment Guidance Dialog (watchdog-safe)
    // ------------------------------------------------------------------

    struct MissingEnvState {
        action: MissingEnvAction,
        font_normal: HFONT,
        font_bold: HFONT,
    }

    unsafe extern "system" fn missing_env_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let st_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MissingEnvState;
            match msg {
                WM_COMMAND => {
                    let id = (wparam & 0xFFFF) as isize;
                    if let Some(st) = st_ptr.as_mut() {
                        match id {
                            ID_OPEN_DIR => {
                                st.action = MissingEnvAction::OpenHelp;
                                DestroyWindow(hwnd);
                            }
                            ID_CLOSE => {
                                st.action = MissingEnvAction::Close;
                                DestroyWindow(hwnd);
                            }
                            _ => {}
                        }
                    }
                    0
                }
                WM_CLOSE => {
                    if let Some(st) = st_ptr.as_mut() {
                        st.action = MissingEnvAction::Close;
                    }
                    DestroyWindow(hwnd);
                    0
                }
                WM_TIMER if wparam == TIMER_WATCHDOG => {
                    // Keep BAE's 30 s idle-CPU watchdog satisfied while waiting for user input.
                    daemon::busy_pulse(6);
                    0
                }
                WM_TIMER if wparam == TIMER_AUTO_CLOSE => {
                    if let Some(st) = st_ptr.as_mut() {
                        st.action = MissingEnvAction::Close;
                    }
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    if let Some(st) = st_ptr.as_ref() {
                        for f in [st.font_normal, st.font_bold] {
                            if !f.is_null() {
                                DeleteObject(f as HGDIOBJ);
                            }
                        }
                    }
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    fn register_missing_env_class(hinst: HINSTANCE) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let cls = wide("YZSammieRoto2MissingEnvWnd");
            unsafe {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(missing_env_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: ptr::null_mut(),
                    hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
                    hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
                    lpszMenuName: ptr::null(),
                    lpszClassName: cls.as_ptr(),
                    hIconSm: ptr::null_mut(),
                };
                RegisterClassExW(&wc);
            }
        });
    }

    pub fn show_missing_env_dialog_with_timeout(
        lang: Lang,
        has_worker: bool,
        auto_close_ms: Option<u64>,
    ) -> MissingEnvAction {
        let heading_txt = match lang {
            Lang::ZhCn => "尚未安装插件所需的 Python 运行环境",
            Lang::En => "Python Runtime Not Installed",
        };
        let body_txt = missing_env_body(lang, has_worker);

        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            register_missing_env_class(hinst);
            let dpi = system_dpi();
            let cw = scale(560, dpi);
            let ch = scale(214, dpi);
            let (x, y) = center_rect(cw, ch);
            let cls = wide("YZSammieRoto2MissingEnvWnd");
            let title = match lang {
                Lang::ZhCn => wide("YZ Sammie roto 2 — 需要安装运行环境"),
                Lang::En => wide("YZ Sammie roto 2 — Python Runtime Required"),
            };
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST,
                cls.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
                x,
                y,
                cw + scale(16, dpi),
                ch + scale(39, dpi),
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                return MissingEnvAction::Close;
            }
            let dpi = window_dpi(hwnd);
            let cw = scale(560, dpi);
            let ch = scale(214, dpi);
            let (x, y) = center_rect(cw, ch);
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                x,
                y,
                cw + scale(16, dpi),
                ch + scale(39, dpi),
                0,
            );

            let font_normal = make_font(lang, dpi, 9, false);
            let font_bold = make_font(lang, dpi, 10, true);
            let pad = scale(20, dpi);
            let inner_w = cw - pad * 2;

            let head = create_child(
                "STATIC",
                heading_txt,
                SS_LEFT | SS_NOPREFIX,
                (pad, scale(16, dpi), inner_w, scale(24, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(head, font_bold);

            let body = create_child(
                "STATIC",
                &body_txt,
                SS_LEFT | SS_NOPREFIX,
                (pad, scale(48, dpi), inner_w, scale(104, dpi)),
                hwnd,
                0,
                hinst,
            );
            set_font(body, font_normal);

            // Button text escapes `&&` (no SS_NOPREFIX) so Win32 renders crisp `&` with no underline.
            let (help_lbl, close_lbl) = match lang {
                Lang::ZhCn => ("打开帮助与模型", "关闭"),
                Lang::En => ("Open Help && Models", "Close"),
            };
            let btn_h = scale(32, dpi);
            let btn_y = ch - btn_h - scale(16, dpi);
            let close_w = scale(96, dpi);
            let help_w = scale(162, dpi);
            let gap = scale(10, dpi);

            let b_help = create_child(
                "BUTTON",
                help_lbl,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                (cw - pad - close_w - gap - help_w, btn_y, help_w, btn_h),
                hwnd,
                ID_OPEN_DIR,
                hinst,
            );
            let b_close = create_child(
                "BUTTON",
                close_lbl,
                BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
                (cw - pad - close_w, btn_y, close_w, btn_h),
                hwnd,
                ID_CLOSE,
                hinst,
            );
            set_font(b_help, font_normal);
            set_font(b_close, font_normal);

            let mut st = Box::new(MissingEnvState {
                action: MissingEnvAction::Close,
                font_normal,
                font_bold,
            });
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                std::ptr::from_mut(st.as_mut()) as isize,
            );
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            SetTimer(hwnd, TIMER_WATCHDOG, 500, None);
            if let Some(ms) = auto_close_ms {
                SetTimer(hwnd, TIMER_AUTO_CLOSE, ms as u32, None);
            }

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE {
                    st.action = MissingEnvAction::Close;
                    DestroyWindow(hwnd);
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            st.action
        }
    }
}

#[cfg(windows)]
pub use win::{
    StartupProgressWindow, show_help_dialog_with_timeout, show_missing_env_dialog_with_timeout,
    show_setup_notice_dialog_with_timeout,
};

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn applescript_quote(input: &str) -> String {
        let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
        normalized
            .split('\n')
            .map(|seg| format!("\"{}\"", seg.replace('\\', "\\\\").replace('"', "\\\"")))
            .collect::<Vec<_>>()
            .join(" & linefeed & ")
    }

    fn run_osascript(script: &str) -> Option<String> {
        let mut child = Command::new("osascript")
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(script.as_bytes());
        }
        let out = child.wait_with_output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    pub struct StartupProgressWindow {
        cancelled: AtomicBool,
    }

    impl StartupProgressWindow {
        pub fn open(lang: Lang, _auto_close_ms: Option<u64>) -> Self {
            let title = match lang {
                Lang::ZhCn => "YZ Sammie roto 2",
                Lang::En => "YZ Sammie roto 2",
            };
            let body = match lang {
                Lang::ZhCn => "正在启动抠像工作台守护进程...",
                Lang::En => "Starting Roto Studio daemon...",
            };
            let script = format!(
                "display notification {} with title {}\n",
                applescript_quote(body),
                applescript_quote(title)
            );
            std::thread::spawn(move || {
                let _ = run_osascript(&script);
            });
            Self {
                cancelled: AtomicBool::new(false),
            }
        }

        pub fn update(&self, _pct: i32, _elapsed_sec: f32) {}

        pub fn is_cancelled(&self) -> bool {
            self.cancelled.load(Ordering::Acquire)
        }
    }

    pub fn show_help_dialog(lang: Lang) {
        let models_dir = log::resolve_models_dir();
        let sessions_dir = log::resolve_sessions_dir();
        let runtime_dir = log::resolve_runtime_dir();
        let env_line = format_python_env_line(&daemon::probe_python_env(), lang);
        let status = build_models_status_text(&models_dir, lang).replace("\r\n", "\n");
        let info =
            build_info_text(&models_dir, &sessions_dir, &runtime_dir, lang).replace("\r\n", "\n");
        let title = match lang {
            Lang::ZhCn => format!("YZ Sammie roto 2 v{VERSION_STR} -- 帮助与模型"),
            Lang::En => format!("YZ Sammie roto 2 v{VERSION_STR} -- Help & Models"),
        };
        let body = format!("{env_line}\n\n{status}\n{info}");
        let (b_open, b_copy, b_close) = match lang {
            Lang::ZhCn => ("打开模型目录", "复制信息", "关闭"),
            Lang::En => ("Open Models", "Copy Info", "Close"),
        };
        let script = format!(
            "display dialog {} with title {} buttons {{{}, {}, {}}} default button {} cancel button {}\n",
            applescript_quote(&body),
            applescript_quote(&title),
            applescript_quote(b_open),
            applescript_quote(b_copy),
            applescript_quote(b_close),
            applescript_quote(b_close),
            applescript_quote(b_close),
        );
        let Some(reply) = run_osascript(&script) else {
            return;
        };
        if reply.contains(b_open) {
            let _ = std::fs::create_dir_all(&models_dir);
            let _ = Command::new("open").arg(&models_dir).spawn();
        } else if reply.contains(b_copy)
            && let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(info.as_bytes());
            }
            let _ = child.wait();
        }
    }

    pub fn show_setup_notice_dialog(lang: Lang, reason: &str) {
        let cmd = install_command_hint();
        let title = match lang {
            Lang::ZhCn => "YZ Sammie roto 2 -- 需要安装运行时",
            Lang::En => "YZ Sammie roto 2 -- Runtime Setup Required",
        };
        let body = format!("{reason}\n\n{cmd}");
        let script = format!(
            "display dialog {} with title {} buttons {{\"OK\"}} default button \"OK\"\n",
            applescript_quote(&body),
            applescript_quote(title),
        );
        let _ = run_osascript(&script);
    }

    pub fn show_missing_env_dialog(lang: Lang, has_worker: bool) -> MissingEnvAction {
        use std::io::Read;
        use std::time::{Duration, Instant};

        let title = match lang {
            Lang::ZhCn => "YZ Sammie roto 2 -- 需要安装运行环境",
            Lang::En => "YZ Sammie roto 2 -- Python Runtime Required",
        };
        let body = missing_env_body(lang, has_worker).replace("\r\n", "\n");
        let (b_help, b_close) = match lang {
            Lang::ZhCn => ("打开帮助与模型", "关闭"),
            Lang::En => ("Open Help & Models", "Close"),
        };
        let script = format!(
            "display dialog {} with title {} buttons {{{}, {}}} default button {} cancel button {}\n",
            applescript_quote(&body),
            applescript_quote(title),
            applescript_quote(b_help),
            applescript_quote(b_close),
            applescript_quote(b_close),
            applescript_quote(b_close),
        );
        let Ok(mut child) = Command::new("osascript")
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return MissingEnvAction::Close;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(script.as_bytes());
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return MissingEnvAction::Close;
                    }
                    let mut out = String::new();
                    if let Some(mut stdout) = child.stdout.take() {
                        let _ = stdout.read_to_string(&mut out);
                    }
                    return if out.contains(b_help) {
                        MissingEnvAction::OpenHelp
                    } else {
                        MissingEnvAction::Close
                    };
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return MissingEnvAction::Close;
                    }
                    daemon::busy_pulse(6);
                    std::thread::sleep(Duration::from_millis(120));
                }
                Err(_) => return MissingEnvAction::Close,
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::StartupProgressWindow;

pub fn show_help_dialog(lang: Lang) {
    #[cfg(windows)]
    win::show_help_dialog_with_timeout(lang, None);
    #[cfg(target_os = "macos")]
    mac::show_help_dialog(lang);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = lang;
}

pub fn show_missing_env_dialog(lang: Lang, has_worker: bool) -> MissingEnvAction {
    #[cfg(windows)]
    {
        win::show_missing_env_dialog_with_timeout(lang, has_worker, None)
    }
    #[cfg(target_os = "macos")]
    {
        mac::show_missing_env_dialog(lang, has_worker)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (lang, has_worker);
        MissingEnvAction::Close
    }
}

pub fn show_setup_notice_dialog(lang: Lang, reason: &str) {
    #[cfg(windows)]
    win::show_setup_notice_dialog_with_timeout(lang, reason, None);
    #[cfg(target_os = "macos")]
    mac::show_setup_notice_dialog(lang, reason);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (lang, reason);
}

#[cfg(not(any(windows, target_os = "macos")))]
pub struct StartupProgressWindow;

#[cfg(not(any(windows, target_os = "macos")))]
impl StartupProgressWindow {
    pub fn open(_lang: Lang, _auto_close_ms: Option<u64>) -> Self {
        Self
    }
    pub fn update(&self, _pct: i32, _elapsed_sec: f32) {}
    pub fn is_cancelled(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_catalog_has_all_13_models_and_unique_keys() {
        assert_eq!(MODEL_CATALOG.len(), 13);
        let mut keys = std::collections::HashSet::new();
        for m in &MODEL_CATALOG {
            assert!(keys.insert(m.key), "duplicate model key {}", m.key);
            assert!(m.size_bytes > 0);
            assert!(m.url.starts_with("https://"));
        }
        let nc_count = MODEL_CATALOG.iter().filter(|m| m.non_commercial).count();
        assert_eq!(nc_count, 8, "expected 8 NC-gated models per protocol.md");
    }

    #[test]
    fn models_status_text_has_no_duplicate_nc_and_aligns_columns() {
        let missing_dir = Path::new("nonexistent_yz_sr2_models_dir");
        for lang in [Lang::ZhCn, Lang::En] {
            let text = build_models_status_text(missing_dir, lang);
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines.len(), 13);
            let mut status_cols = Vec::new();
            for line in lines {
                assert!(!line.contains("NC) NC"), "duplicate NC suffix: {line}");
                assert!(!line.contains("NC NC"), "duplicate NC suffix: {line}");
                let col = line
                    .find('[')
                    .unwrap_or_else(|| panic!("missing status bracket: {line}"));
                status_cols.push(col);
            }
            assert!(
                status_cols.iter().all(|&c| c == status_cols[0]),
                "misaligned status columns: {status_cols:?}"
            );
        }
    }

    #[test]
    fn format_python_env_line_covers_ready_and_missing_bilingual() {
        let ready = PythonEnvStatus::Ready {
            python_exe: Path::new("env/python").to_path_buf(),
            worker_dir: Path::new("worker").to_path_buf(),
        };
        let missing = PythonEnvStatus::Missing {
            worker_dir: None,
            reason: "missing".into(),
        };
        let r_zh = format_python_env_line(&ready, Lang::ZhCn);
        let r_en = format_python_env_line(&ready, Lang::En);
        let m_zh = format_python_env_line(&missing, Lang::ZhCn);
        let m_en = format_python_env_line(&missing, Lang::En);
        let installer = installer_entry_name();
        assert!(r_zh.starts_with("Python 环境：已就绪 ("));
        assert!(r_en.starts_with("Python Env: Ready ("));
        assert!(m_zh.contains("Python 环境：未安装") && m_zh.contains(installer));
        assert!(m_en.contains("Python Env: Not installed") && m_en.contains(installer));
    }
}
