//! Single-instance HTTP daemon discovery, detached auto-spawn (Windows
//! `CreateProcessW` with `bInheritHandles = 0`; macOS `setsid` + `FD_CLOEXEC`),
//! lightweight localhost HTTP/1.1 client with `X-YZSR-Token` auth, and
//! Interactive Roto Studio app-window launcher.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::i18n::Lang;
use crate::log;
use crate::session::HostContext;
use crate::ui::StartupProgressWindow;

const STARTUP_WAIT: Duration = Duration::from_secs(25);
const SPAWN_COOLDOWN: Duration = Duration::from_secs(4);
const READ_POLL: Duration = Duration::from_millis(250);
const MAX_HTTP_BODY_BYTES: usize = 8 * 1024 * 1024;

fn last_spawn_failure() -> &'static Mutex<Option<(Instant, String)>> {
    static STATE: OnceLock<Mutex<Option<(Instant, String)>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(None))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct DaemonState {
    pub version: u32,
    pub pid: u32,
    pub host: String,
    pub port: u16,
    pub token: String,
    pub worker_dir: Option<String>,
    pub runtime_dir: Option<String>,
    pub models_dir: Option<String>,
    pub sessions_dir: Option<String>,
    pub backend: Option<String>,
    pub mock: bool,
}

impl Default for DaemonState {
    fn default() -> Self {
        Self {
            version: 0,
            pid: 0,
            host: "127.0.0.1".to_owned(),
            port: 0,
            token: String::new(),
            worker_dir: None,
            runtime_dir: None,
            models_dir: None,
            sessions_dir: None,
            backend: None,
            mock: false,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct HealthReply {
    pub ok: bool,
    pub service: String,
    pub version: String,
    pub sammie_version: String,
    pub pid: u32,
    pub runtime_ready: bool,
    pub mock: bool,
    pub device: String,
    pub gpu_name: String,
    pub vram_free_mb: u64,
    pub vram_total_mb: u64,
    pub busy: bool,
    pub active_job_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DaemonSummary {
    pub device: String,
    pub gpu_name: String,
    pub vram_free_mb: u64,
    pub vram_total_mb: u64,
    pub runtime_ready: bool,
    pub busy: bool,
    pub sammie_version: String,
    pub mock: bool,
}

#[derive(Clone, Debug)]
pub struct WorkerLaunchSpec {
    pub worker_dir: PathBuf,
    pub python_exe: PathBuf,
    pub script_path: PathBuf,
    pub data_dir: Option<PathBuf>,
    pub runtime_dir: PathBuf,
    pub models_dir: PathBuf,
    pub sessions_dir: PathBuf,
}

fn daemon_json_path() -> Option<PathBuf> {
    log::app_data_dir().map(|d| d.join("daemon.json"))
}

pub fn read_daemon_state() -> Option<DaemonState> {
    let path = daemon_json_path()?;
    let bytes = fs::read(path).ok()?;
    let state: DaemonState = serde_json::from_slice(&bytes).ok()?;
    if state.port == 0 || state.token.is_empty() {
        return None;
    }
    Some(state)
}

#[cfg(windows)]
fn dll_dir() -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };

    let mut module: HMODULE = std::ptr::null_mut();
    let anchor = dll_dir as *const () as *const u16;
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            anchor,
            &mut module,
        )
    };
    if ok == 0 || module.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let path = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    path.parent().map(PathBuf::from)
}

#[cfg(target_os = "macos")]
fn dll_dir() -> Option<PathBuf> {
    use std::ffi::{CStr, c_void};

    let mut info = libc::Dl_info {
        dli_fname: std::ptr::null(),
        dli_fbase: std::ptr::null_mut(),
        dli_sname: std::ptr::null(),
        dli_saddr: std::ptr::null_mut(),
    };
    let anchor = dll_dir as *const () as *const c_void;
    if unsafe { libc::dladdr(anchor, &mut info) } == 0 || info.dli_fname.is_null() {
        return None;
    }
    let fname = unsafe { CStr::from_ptr(info.dli_fname) }.to_str().ok()?;
    Path::new(fname).parent().map(PathBuf::from)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn dll_dir() -> Option<PathBuf> {
    None
}

fn find_worker_script(dir: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let pyw = dir.join("start_worker.pyw");
        if pyw.is_file() {
            return Some(pyw);
        }
        let py = dir.join("start_worker.py");
        if py.is_file() {
            return Some(py);
        }
        None
    }
    #[cfg(not(windows))]
    {
        let py = dir.join("start_worker.py");
        if py.is_file() {
            return Some(py);
        }
        None
    }
}

fn find_python_in_venv(root: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let pyw = root.join(".venv").join("Scripts").join("pythonw.exe");
        if pyw.is_file() {
            return Some(pyw);
        }
        let py = root.join(".venv").join("Scripts").join("python.exe");
        if py.is_file() {
            return Some(py);
        }
        None
    }
    #[cfg(not(windows))]
    {
        let py3 = root.join(".venv").join("bin").join("python3");
        if py3.is_file() {
            return Some(py3);
        }
        let py = root.join(".venv").join("bin").join("python");
        if py.is_file() {
            return Some(py);
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PythonEnvStatus {
    Ready {
        python_exe: PathBuf,
        worker_dir: PathBuf,
    },
    Missing {
        worker_dir: Option<PathBuf>,
        reason: String,
    },
}

fn worker_candidates() -> Vec<PathBuf> {
    let cfg = crate::log::read_config();
    let mut candidates = Vec::new();
    if let Some(env_dir) = std::env::var_os("YZ_SR2_WORKER_DIR").filter(|s| !s.is_empty()) {
        candidates.push(PathBuf::from(env_dir));
    }
    if let Some(dir) = cfg
        .as_ref()
        .and_then(|c| c.worker_dir.as_ref())
        .filter(|s| !s.trim().is_empty())
    {
        candidates.push(PathBuf::from(dir));
    }
    if let Some(here) = dll_dir() {
        candidates.push(here.join("worker"));
        if let Some(parent) = here.parent() {
            candidates.push(parent.join("worker"));
            if let Some(gp) = parent.parent() {
                candidates.push(gp.join("worker"));
                if let Some(ggp) = gp.parent() {
                    candidates.push(ggp.join("worker"));
                }
            }
        }
    }
    candidates
}

fn missing_env_reason(has_worker: bool) -> String {
    if has_worker {
        if cfg!(target_os = "macos") {
            "worker scripts found, but isolated Python 3.12 .venv is missing; run Install.command"
                .into()
        } else {
            "worker scripts found, but isolated Python 3.12 .venv is missing; run Install.bat"
                .into()
        }
    } else if cfg!(target_os = "macos") {
        "worker scripts and isolated Python 3.12 .venv not found; run Install.command".into()
    } else {
        "worker scripts and isolated Python 3.12 .venv not found; run Install.bat".into()
    }
}

/// Probes candidate worker directories and `runtime_dir` for a valid worker
/// script and an isolated Python `.venv` (`<runtime_dir>/.venv` or `<worker_dir>/.venv`).
pub fn probe_python_env_with(worker_dirs: &[PathBuf], runtime_dir: &Path) -> PythonEnvStatus {
    let mut first_worker_with_script: Option<PathBuf> = None;
    for wdir in worker_dirs {
        if find_worker_script(wdir).is_none() {
            continue;
        }
        if first_worker_with_script.is_none() {
            first_worker_with_script = Some(wdir.clone());
        }
        if let Some(python_exe) =
            find_python_in_venv(runtime_dir).or_else(|| find_python_in_venv(wdir))
        {
            return PythonEnvStatus::Ready {
                python_exe,
                worker_dir: wdir.clone(),
            };
        }
    }
    let has_worker = first_worker_with_script.is_some();
    PythonEnvStatus::Missing {
        worker_dir: first_worker_with_script,
        reason: missing_env_reason(has_worker),
    }
}

/// Live check for the isolated Python worker environment.
pub fn probe_python_env() -> PythonEnvStatus {
    let candidates = worker_candidates();
    let runtime_dir = log::resolve_runtime_dir();
    probe_python_env_with(&candidates, &runtime_dir)
}

pub fn locate_worker_launch() -> Result<WorkerLaunchSpec, String> {
    let runtime_dir = log::resolve_runtime_dir();
    let models_dir = log::resolve_models_dir();
    let sessions_dir = log::resolve_sessions_dir();
    let data_dir = log::app_data_dir();
    let candidates = worker_candidates();

    match probe_python_env_with(&candidates, &runtime_dir) {
        PythonEnvStatus::Ready {
            python_exe,
            worker_dir,
        } => {
            let script_path =
                find_worker_script(&worker_dir).ok_or_else(|| missing_env_reason(false))?;
            Ok(WorkerLaunchSpec {
                worker_dir,
                python_exe,
                script_path,
                data_dir,
                runtime_dir,
                models_dir,
                sessions_dir,
            })
        }
        PythonEnvStatus::Missing { reason, .. } => Err(reason),
    }
}

// ---------------------------------------------------------------------------
// Lightweight HTTP/1.1 localhost client
// ---------------------------------------------------------------------------

pub fn busy_pulse(ms: u64) {
    if ms == 0 {
        return;
    }
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        std::hint::spin_loop();
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn decode_chunked_body(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let Some(rel_end) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Err("incomplete HTTP chunk size".into());
        };
        let line = std::str::from_utf8(&raw[pos..pos + rel_end])
            .map_err(|_| "invalid HTTP chunk size UTF-8")?;
        let hex_part = line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex_part, 16)
            .map_err(|_| format!("invalid HTTP chunk size `{hex_part}`"))?;
        pos += rel_end + 2;
        if chunk_len == 0 {
            break;
        }
        let end = pos
            .checked_add(chunk_len)
            .ok_or_else(|| "chunk size overflow".to_owned())?;
        if raw.len() < end + 2 {
            return Err("truncated HTTP chunk body".into());
        }
        if out.len() + chunk_len > MAX_HTTP_BODY_BYTES {
            return Err("HTTP chunked body exceeded limit".into());
        }
        out.extend_from_slice(&raw[pos..end]);
        pos = end + 2;
    }
    Ok(out)
}

pub fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let hdr_end = find_header_end(raw).ok_or_else(|| "incomplete HTTP headers".to_owned())?;
    let hdr_str =
        std::str::from_utf8(&raw[..hdr_end]).map_err(|_| "invalid HTTP header encoding")?;
    let mut lines = hdr_str.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "empty HTTP response".to_owned())?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("invalid HTTP status line: {status_line}"))?;

    let mut is_chunked = false;
    let mut content_len: Option<usize> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            } else if key == "content-length" {
                content_len = val.parse().ok();
            }
        }
    }
    let body_raw = &raw[hdr_end..];
    let body = if is_chunked {
        decode_chunked_body(body_raw)?
    } else if let Some(len) = content_len {
        let take = len.min(body_raw.len());
        body_raw[..take].to_vec()
    } else {
        body_raw.to_vec()
    };
    Ok((status, body))
}

#[allow(clippy::too_many_arguments)]
fn http_request(
    state: &DaemonState,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    connect_timeout: Duration,
    total_timeout: Duration,
    pulse_ms: u64,
    abort_check: &mut dyn FnMut() -> bool,
) -> Result<(u16, Vec<u8>), String> {
    let addr: SocketAddr = format!("{}:{}", state.host, state.port)
        .parse()
        .map_err(|e| format!("invalid daemon address: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout)
        .map_err(|e| format!("connect daemon failed: {e}"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(READ_POLL));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let payload = body.unwrap_or(&[]);
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}:{}\r\nX-YZSR-Token: {}\r\nConnection: close\r\n",
        state.host, state.port, state.token
    );
    if body.is_some() {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .and_then(|()| {
            if !payload.is_empty() {
                stream.write_all(payload)
            } else {
                Ok(())
            }
        })
        .and_then(|()| stream.flush())
        .map_err(|e| format!("HTTP write failed: {e}"))?;

    let deadline = Instant::now() + total_timeout;
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    loop {
        if abort_check() {
            return Err("cancelled".into());
        }
        if Instant::now() >= deadline {
            return Err("HTTP request timed out".into());
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if raw.len() + n > MAX_HTTP_BODY_BYTES + 65_536 {
                    return Err("HTTP response exceeded limit".into());
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                busy_pulse(pulse_ms);
            }
            Err(e) => return Err(format!("HTTP read failed: {e}")),
        }
    }
    parse_http_response(&raw)
}

fn health_reply(state: &DaemonState, connect_timeout: Duration) -> Option<HealthReply> {
    let mut never = || false;
    let (status, body) = http_request(
        state,
        "GET",
        "/health",
        None,
        connect_timeout,
        Duration::from_millis(900),
        0,
        &mut never,
    )
    .ok()?;
    if status != 200 {
        return None;
    }
    let reply: HealthReply = serde_json::from_slice(&body).ok()?;
    reply.ok.then_some(reply)
}

/// Fast non-spawning health check for the Help & Models modal dialog (300 ms connect timeout).
pub fn quick_ping_summary() -> Option<DaemonSummary> {
    let state = read_daemon_state()?;
    let h = health_reply(&state, Duration::from_millis(300))?;
    let default_dev = if cfg!(target_os = "macos") {
        "mps"
    } else {
        "cuda"
    };
    Some(DaemonSummary {
        device: if h.device.is_empty() {
            default_dev.to_owned()
        } else {
            h.device
        },
        gpu_name: h.gpu_name,
        vram_free_mb: h.vram_free_mb,
        vram_total_mb: h.vram_total_mb,
        runtime_ready: h.runtime_ready,
        busy: h.busy,
        sammie_version: h.sammie_version,
        mock: h.mock,
    })
}

pub fn attach_session(
    state: &DaemonState,
    ctx: &HostContext,
    abort_check: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    let payload = serde_json::json!({
        "session_id": ctx.session_id,
        "project_path": ctx.project_path,
        "project_dir": ctx.project_dir,
        "storage_dir": ctx.storage_dir,
        "storage_mode": ctx.storage_mode,
        "default_export_dir": ctx.default_export_dir,
        "host_context": ctx,
    });
    let bytes = serde_json::to_vec(&payload).map_err(|e| format!("encode attach: {e}"))?;
    let (status, body) = http_request(
        state,
        "POST",
        "/api/session/attach",
        Some(&bytes),
        Duration::from_secs(3),
        Duration::from_secs(10),
        8,
        abort_check,
    )?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&body);
        Err(format!("attach failed (HTTP {status}): {msg}"))
    }
}

pub fn studio_url(state: &DaemonState, session_id: &str, lang: Lang) -> String {
    format!(
        "http://{}:{}/studio?session={}&token={}&lang={}",
        state.host,
        state.port,
        session_id,
        state.token,
        lang.as_code()
    )
}

// ---------------------------------------------------------------------------
// Detached Process Spawning (zero inherited handles)
// ---------------------------------------------------------------------------

#[cfg(windows)]
pub fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '"')) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

#[cfg(windows)]
struct SpawnedProcess {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl SpawnedProcess {
    fn try_wait(&mut self) -> Option<u32> {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};

        let waited = unsafe { WaitForSingleObject(self.handle, 0) };
        if waited != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(self.handle, &mut code) } != 0 {
            Some(code)
        } else {
            Some(1)
        }
    }
}

#[cfg(windows)]
impl Drop for SpawnedProcess {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
fn spawn_detached_win(
    exe: &Path,
    args: &[String],
    cwd: Option<&Path>,
    no_window: bool,
) -> Result<SpawnedProcess, String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION,
        STARTUPINFOW,
    };

    let mut cmd_parts = Vec::with_capacity(1 + args.len());
    cmd_parts.push(quote_win_arg(&exe.to_string_lossy()));
    for a in args {
        cmd_parts.push(quote_win_arg(a));
    }
    let cmdline = cmd_parts.join(" ");

    let app_w: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut cmd_w: Vec<u16> = cmdline.encode_utf16().chain(std::iter::once(0)).collect();
    let cwd_w: Option<Vec<u16>> = cwd.map(|c| {
        c.to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    });

    // Zeroed STARTUPINFOW with dwFlags = 0 and bInheritHandles = 0 guarantees
    // zero leaked parent pipes (preventing bae-aex-runner hangs on exit).
    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    let flags = if no_window {
        CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
    } else {
        CREATE_NEW_PROCESS_GROUP
    };
    let ok = unsafe {
        CreateProcessW(
            app_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0, // FALSE: never inherit parent handles
            flags,
            std::ptr::null(),
            cwd_w.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            &si,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(format!(
            "CreateProcessW failed for `{}`: {}",
            exe.display(),
            io::Error::last_os_error()
        ));
    }
    if !pi.hThread.is_null() {
        unsafe { CloseHandle(pi.hThread) };
    }
    Ok(SpawnedProcess {
        handle: pi.hProcess,
    })
}

#[cfg(windows)]
fn spawn_worker(spec: &WorkerLaunchSpec) -> Result<SpawnedProcess, String> {
    let mut args = vec![spec.script_path.to_string_lossy().into_owned()];
    if let Some(data_dir) = &spec.data_dir {
        args.push("--data-dir".to_owned());
        args.push(data_dir.to_string_lossy().into_owned());
    }
    args.push("--runtime-dir".to_owned());
    args.push(spec.runtime_dir.to_string_lossy().into_owned());
    args.push("--models-dir".to_owned());
    args.push(spec.models_dir.to_string_lossy().into_owned());
    args.push("--sessions-dir".to_owned());
    args.push(spec.sessions_dir.to_string_lossy().into_owned());

    log::log_line(&format!(
        "spawning daemon (no inherited handles): {} {:?}",
        spec.python_exe.display(),
        args
    ));
    spawn_detached_win(&spec.python_exe, &args, Some(&spec.worker_dir), true)
}

#[cfg(target_os = "macos")]
struct SpawnedProcess {
    child: std::process::Child,
}

#[cfg(target_os = "macos")]
impl SpawnedProcess {
    fn try_wait(&mut self) -> Option<u32> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(1) as u32),
            _ => None,
        }
    }
}

#[cfg(target_os = "macos")]
fn spawn_worker(spec: &WorkerLaunchSpec) -> Result<SpawnedProcess, String> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut cmd = Command::new(&spec.python_exe);
    cmd.arg(&spec.script_path)
        .current_dir(&spec.worker_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(data_dir) = &spec.data_dir {
        cmd.arg("--data-dir").arg(data_dir);
    }
    cmd.arg("--runtime-dir")
        .arg(&spec.runtime_dir)
        .arg("--models-dir")
        .arg(&spec.models_dir)
        .arg("--sessions-dir")
        .arg(&spec.sessions_dir);

    log::log_line(&format!(
        "spawning macOS daemon (detached, FD_CLOEXEC): {} {}",
        spec.python_exe.display(),
        spec.script_path.display()
    ));

    unsafe {
        cmd.pre_exec(|| {
            let _ = libc::setsid();
            for fd in 3..1024 {
                let _ = libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            Ok(())
        });
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("spawn `{}` failed: {e}", spec.python_exe.display()))?;
    Ok(SpawnedProcess { child })
}

#[cfg(not(any(windows, target_os = "macos")))]
struct SpawnedProcess;

#[cfg(not(any(windows, target_os = "macos")))]
impl SpawnedProcess {
    fn try_wait(&mut self) -> Option<u32> {
        None
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn spawn_worker(_spec: &WorkerLaunchSpec) -> Result<SpawnedProcess, String> {
    Err("worker auto-spawn is only supported on Windows and macOS".into())
}

pub enum EnsureError {
    MissingRuntime(String),
    Cancelled,
    Failed(String),
}

/// Ensures the local single-instance daemon is running, displaying a modeless
/// progress window with a Cancel button while spawning and waiting.
pub fn ensure_daemon(
    lang: Lang,
    show_progress: bool,
    abort_check: &mut dyn FnMut() -> bool,
) -> Result<DaemonState, EnsureError> {
    if let Some(state) = read_daemon_state()
        && health_reply(&state, Duration::from_millis(400)).is_some()
    {
        *last_spawn_failure()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        return Ok(state);
    }

    let spec = match locate_worker_launch() {
        Ok(s) => s,
        Err(e) => return Err(EnsureError::MissingRuntime(e)),
    };

    if let Some((at, msg)) = last_spawn_failure()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        && at.elapsed() < SPAWN_COOLDOWN
    {
        return Err(EnsureError::Failed(msg));
    }

    let progress = if show_progress {
        Some(StartupProgressWindow::open(lang, None))
    } else {
        None
    };

    let mut child = match spawn_worker(&spec) {
        Ok(c) => c,
        Err(e) => {
            *last_spawn_failure()
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), e.clone()));
            return Err(EnsureError::Failed(e));
        }
    };

    let deadline = Instant::now() + STARTUP_WAIT;
    let started = Instant::now();
    while Instant::now() < deadline {
        if abort_check()
            || progress
                .as_ref()
                .is_some_and(StartupProgressWindow::is_cancelled)
        {
            return Err(EnsureError::Cancelled);
        }
        if let Some(state) = read_daemon_state()
            && health_reply(&state, Duration::from_millis(400)).is_some()
        {
            *last_spawn_failure()
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            return Ok(state);
        }
        // Exit code 0 means another instance already holds the single-instance lock.
        if let Some(code) = child.try_wait()
            && code != 0
        {
            let msg = format!("YZ Sammie roto 2 daemon exited with code {code}");
            *last_spawn_failure()
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), msg.clone()));
            return Err(EnsureError::Failed(msg));
        }
        if let Some(p) = &progress {
            let elapsed = started.elapsed().as_secs_f32();
            let pct = ((elapsed / 12.0) * 90.0).clamp(5.0, 95.0) as i32;
            p.update(pct, elapsed);
        }
        busy_pulse(8);
        std::thread::sleep(Duration::from_millis(250));
    }

    let msg = "timed out waiting for YZ Sammie roto 2 daemon".to_owned();
    *last_spawn_failure()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), msg.clone()));
    Err(EnsureError::Failed(msg))
}

// ---------------------------------------------------------------------------
// Studio Window Launcher (Edge / Chrome --app= with browser fallback)
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn browser_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
            out.push(
                base.join("Microsoft")
                    .join("Edge")
                    .join("Application")
                    .join("msedge.exe"),
            );
            out.push(
                base.join("Google")
                    .join("Chrome")
                    .join("Application")
                    .join("chrome.exe"),
            );
        }
    }
    out
}

pub fn launch_studio_window(url: &str) -> Result<(), String> {
    log::log_line(&format!("launching Studio window: {url}"));
    #[cfg(windows)]
    {
        for exe in browser_candidates() {
            if exe.is_file() {
                let args = vec![format!("--app={url}"), "--window-size=1360,860".to_owned()];
                if spawn_detached_win(&exe, &args, None, false).is_ok() {
                    return Ok(());
                }
            }
        }
        // Fallback: system default browser.
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

        let op: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let tgt: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                tgt.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOW,
            )
        } as isize;
        if rc > 32 {
            Ok(())
        } else {
            Err(format!("ShellExecuteW failed (code {rc})"))
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;

        for app in ["Microsoft Edge", "Google Chrome"] {
            if Command::new("open")
                .args(["-a", app, "--args", &format!("--app={url}")])
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
        Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("open failed: {e}"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = url;
        Err("browser launch not supported on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_parser_handles_content_length_and_chunked() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
        let (st, body) = parse_http_response(plain).unwrap();
        assert_eq!(st, 200);
        assert_eq!(body, br#"{"ok":true}"#);

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{\"ok\"\r\n6\r\n:true}\r\n0\r\n\r\n";
        let (st2, body2) = parse_http_response(chunked).unwrap();
        assert_eq!(st2, 200);
        assert_eq!(body2, br#"{"ok":true}"#);
    }

    #[test]
    fn studio_url_contains_session_token_and_lang() {
        let d = DaemonState {
            host: "127.0.0.1".into(),
            port: 54321,
            token: "abc123".into(),
            ..DaemonState::default()
        };
        assert_eq!(
            studio_url(&d, "sr2-0011223344556677", Lang::ZhCn),
            "http://127.0.0.1:54321/studio?session=sr2-0011223344556677&token=abc123&lang=zh"
        );
    }

    #[cfg(windows)]
    #[test]
    fn win_arg_quoting_handles_spaces_and_quotes() {
        assert_eq!(quote_win_arg("simple"), "simple");
        assert_eq!(quote_win_arg("a b"), "\"a b\"");
        assert_eq!(quote_win_arg(r#"a"b\"#), r#""a\"b\\""#);
    }

    #[test]
    fn probe_python_env_checks_runtime_and_worker_venvs() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("yz_sr2_probe_env_{stamp}"));
        let wdir = root.join("worker");
        let rdir = root.join("runtime");
        fs::create_dir_all(&wdir).unwrap();
        fs::create_dir_all(&rdir).unwrap();

        // Missing worker script & venv.
        assert!(matches!(
            probe_python_env_with(std::slice::from_ref(&wdir), &rdir),
            PythonEnvStatus::Missing {
                worker_dir: None,
                ..
            }
        ));

        // Worker script present, venv still missing.
        #[cfg(windows)]
        let script = wdir.join("start_worker.pyw");
        #[cfg(not(windows))]
        let script = wdir.join("start_worker.py");
        fs::write(&script, "# stub").unwrap();
        assert!(matches!(
            probe_python_env_with(std::slice::from_ref(&wdir), &rdir),
            PythonEnvStatus::Missing {
                worker_dir: Some(_),
                ..
            }
        ));

        // Managed worker/.venv satisfies probe.
        #[cfg(windows)]
        let worker_py = wdir.join(".venv").join("Scripts").join("pythonw.exe");
        #[cfg(not(windows))]
        let worker_py = wdir.join(".venv").join("bin").join("python3");
        fs::create_dir_all(worker_py.parent().unwrap()).unwrap();
        fs::write(&worker_py, b"").unwrap();
        match probe_python_env_with(std::slice::from_ref(&wdir), &rdir) {
            PythonEnvStatus::Ready { python_exe, .. } => assert_eq!(python_exe, worker_py),
            other => panic!("expected Ready from worker/.venv, got {other:?}"),
        }

        // runtime/.venv takes precedence over worker/.venv.
        #[cfg(windows)]
        let runtime_py = rdir.join(".venv").join("Scripts").join("pythonw.exe");
        #[cfg(not(windows))]
        let runtime_py = rdir.join(".venv").join("bin").join("python3");
        fs::create_dir_all(runtime_py.parent().unwrap()).unwrap();
        fs::write(&runtime_py, b"").unwrap();
        match probe_python_env_with(&[wdir], &rdir) {
            PythonEnvStatus::Ready { python_exe, .. } => assert_eq!(python_exe, runtime_py),
            other => panic!("expected Ready from runtime/.venv, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&root);
    }
}
