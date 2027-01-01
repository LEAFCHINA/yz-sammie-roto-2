//! Flat `YZSR2SEQ` `sequence_data` serialization, process-local state cache,
//! and safe best-effort AEGP footage path & layer timing discovery.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use after_effects_sys as ae;
use serde::{Deserialize, Serialize};

use crate::log;

pub const SEQ_MAGIC: &[u8; 8] = b"YZSR2SEQ";
pub const SEQ_VERSION: u32 = 1;
pub const MAX_SEQ_JSON_BYTES: usize = 65_536;
pub const SEQ_HEADER_BYTES: usize = 16;

static NEXT_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SequenceState {
    pub session_id: String,
    pub source_path: String,
    pub source_is_sequence: bool,
    pub source_num_files: i32,
    pub source_width: i32,
    pub source_height: i32,
    pub source_fps: f64,
    pub comp_fps: f64,
    pub layer_in_sec: f64,
    pub layer_duration_sec: f64,
    pub layer_offset_sec: f64,
    pub layer_stretch_num: i32,
    pub layer_stretch_den: i32,
    pub discovered: bool,
    pub studio_opened_seq: u64,
    pub project_path: String,
    pub project_dir: String,
    pub storage_dir: String,
    pub storage_mode: String,
    pub default_export_dir: String,
}

impl Default for SequenceState {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            source_path: String::new(),
            source_is_sequence: false,
            source_num_files: 0,
            source_width: 0,
            source_height: 0,
            source_fps: 0.0,
            comp_fps: 0.0,
            layer_in_sec: 0.0,
            layer_duration_sec: 0.0,
            layer_offset_sec: 0.0,
            layer_stretch_num: 1,
            layer_stretch_den: 1,
            discovered: false,
            studio_opened_seq: 0,
            project_path: String::new(),
            project_dir: String::new(),
            storage_dir: String::new(),
            storage_mode: "temp".to_owned(),
            default_export_dir: String::new(),
        }
    }
}

pub fn project_dir_from_path(project_path: &str) -> Option<String> {
    let trimmed = project_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = std::path::Path::new(trimmed);
    let parent = p.parent()?;
    if parent.as_os_str().is_empty() {
        return None;
    }
    Some(parent.to_string_lossy().into_owned())
}

/// Derives `project_path`, `project_dir`, `storage_dir`, `storage_mode`, and
/// `default_export_dir` for `state` given the host `project_path` (`""` = unsaved).
pub fn apply_storage_paths(
    state: &mut SequenceState,
    project_path: &str,
    data_dir: Option<&std::path::Path>,
) {
    let trimmed = project_path.trim();
    if let Some(proj_dir) = project_dir_from_path(trimmed) {
        let proj_root = std::path::Path::new(&proj_dir);
        state.project_path = trimmed.to_owned();
        state.storage_mode = "project".to_owned();
        state.storage_dir = proj_root
            .join("YZ_SammieRoto2")
            .join(&state.session_id)
            .to_string_lossy()
            .into_owned();
        state.default_export_dir = proj_root
            .join("YZ_SammieRoto2_Exports")
            .to_string_lossy()
            .into_owned();
        state.project_dir = proj_dir;
    } else {
        state.project_path.clear();
        state.project_dir.clear();
        state.storage_mode = "temp".to_owned();
        let sessions_dir = match data_dir {
            Some(base) => base.join("sessions"),
            None => log::resolve_sessions_dir(),
        };
        let exports_dir = match data_dir {
            Some(base) => base.join("exports"),
            None => log::app_data_dir()
                .map(|d| d.join("exports"))
                .unwrap_or_else(|| std::path::PathBuf::from("exports")),
        };
        state.storage_dir = sessions_dir
            .join(&state.session_id)
            .to_string_lossy()
            .into_owned();
        state.default_export_dir = exports_dir
            .join(&state.session_id)
            .to_string_lossy()
            .into_owned();
    }
}

impl SequenceState {
    pub fn new_with_fresh_session(salt: usize) -> Self {
        Self {
            session_id: generate_session_id(salt),
            ..Self::default()
        }
    }

    pub fn layer_stretch_ratio(&self) -> f64 {
        if self.layer_stretch_den == 0 {
            1.0
        } else {
            f64::from(self.layer_stretch_num) / f64::from(self.layer_stretch_den)
        }
    }
}

fn state_cache() -> &'static Mutex<HashMap<String, SequenceState>> {
    static CACHE: OnceLock<Mutex<HashMap<String, SequenceState>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_valid_session_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (4..=64).contains(&bytes.len())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
}

pub fn generate_session_id(salt: usize) -> String {
    let seq = NEXT_SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"yz-sammie-roto-2-session");
    hasher.update(&pid.to_le_bytes());
    hasher.update(&seq.to_le_bytes());
    hasher.update(&nanos.to_le_bytes());
    hasher.update(&(salt as u64).to_le_bytes());
    let digest = hasher.finalize();
    let bytes = digest.as_bytes();
    let mut out = String::with_capacity(20);
    out.push_str("sr2-");
    for b in &bytes[..8] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn encode_sequence_state(state: &SequenceState) -> Result<Vec<u8>, String> {
    let json = serde_json::to_vec(state).map_err(|e| format!("encode sequence state: {e}"))?;
    if json.len() > MAX_SEQ_JSON_BYTES {
        return Err(format!(
            "sequence state JSON {} bytes exceeds {MAX_SEQ_JSON_BYTES} limit",
            json.len()
        ));
    }
    let mut out = Vec::with_capacity(SEQ_HEADER_BYTES + json.len());
    out.extend_from_slice(SEQ_MAGIC);
    out.extend_from_slice(&SEQ_VERSION.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    Ok(out)
}

pub fn decode_sequence_state(bytes: &[u8]) -> Option<SequenceState> {
    if bytes.len() < SEQ_HEADER_BYTES {
        return None;
    }
    if &bytes[..8] != SEQ_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if version != SEQ_VERSION {
        return None;
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
    if json_len == 0 || json_len > MAX_SEQ_JSON_BYTES {
        return None;
    }
    let end = SEQ_HEADER_BYTES.checked_add(json_len)?;
    if bytes.len() < end {
        return None;
    }
    let state: SequenceState = serde_json::from_slice(&bytes[SEQ_HEADER_BYTES..end]).ok()?;
    if !is_valid_session_id(&state.session_id) {
        return None;
    }
    Some(state)
}

/// Decodes native-endian UTF-16 byte slice up to the first NUL (`0u16`) unit.
pub fn decode_utf16_nul_bytes(raw: &[u8]) -> String {
    let mut units = Vec::with_capacity(raw.len() / 2);
    for chunk in raw.as_chunks::<2>().0 {
        let u = u16::from_ne_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

pub fn cache_put(state: &SequenceState) {
    if !is_valid_session_id(&state.session_id) {
        return;
    }
    state_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(state.session_id.clone(), state.clone());
}

pub fn cache_get(session_id: &str) -> Option<SequenceState> {
    state_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(session_id)
        .cloned()
}

pub fn fallback_session_id(in_data: &ae::PF_InData) -> String {
    if !in_data.sequence_data.is_null() {
        format!("sr2-seq-{:x}", in_data.sequence_data as usize)
    } else if !in_data.effect_ref.is_null() {
        format!("sr2-ref-{:x}", in_data.effect_ref as usize)
    } else {
        "sr2-default".to_owned()
    }
}

// ---------------------------------------------------------------------------
// Host PF_Handle helpers (prefer PF_HandleSuite1, fallback to in_data.utils)
// ---------------------------------------------------------------------------

struct HandleOps {
    new_handle: Option<unsafe extern "C" fn(ae::A_HandleSize) -> ae::PF_Handle>,
    lock_handle: Option<unsafe extern "C" fn(ae::PF_Handle) -> *mut c_void>,
    unlock_handle: Option<unsafe extern "C" fn(ae::PF_Handle)>,
    dispose_handle: Option<unsafe extern "C" fn(ae::PF_Handle)>,
    get_size: Option<unsafe extern "C" fn(ae::PF_Handle) -> ae::A_HandleSize>,
    basic: *mut ae::SPBasicSuite,
    acquired: bool,
}

impl HandleOps {
    unsafe fn acquire(in_data: &ae::PF_InData) -> Self {
        let mut ops = Self {
            new_handle: None,
            lock_handle: None,
            unlock_handle: None,
            dispose_handle: None,
            get_size: None,
            basic: in_data.pica_basicP,
            acquired: false,
        };
        if !in_data.pica_basicP.is_null()
            && let Some(basic) = unsafe { in_data.pica_basicP.as_ref() }
            && let Some(acq) = basic.AcquireSuite
        {
            let mut ptr: *const c_void = ptr::null();
            let err = unsafe {
                acq(
                    ae::kPFHandleSuite.as_ptr().cast(),
                    ae::kPFHandleSuiteVersion1 as i32,
                    &mut ptr,
                )
            };
            if err == 0
                && !ptr.is_null()
                && let Some(s) = unsafe { ptr.cast::<ae::PF_HandleSuite1>().as_ref() }
            {
                ops.new_handle = s.host_new_handle;
                ops.lock_handle = s.host_lock_handle;
                ops.unlock_handle = s.host_unlock_handle;
                ops.dispose_handle = s.host_dispose_handle;
                ops.get_size = s.host_get_handle_size;
                ops.acquired = true;
                return ops;
            }
        }
        if !in_data.utils.is_null()
            && let Some(u) = unsafe { in_data.utils.as_ref() }
        {
            ops.new_handle = u.host_new_handle;
            ops.lock_handle = u.host_lock_handle;
            ops.unlock_handle = u.host_unlock_handle;
            ops.dispose_handle = u.host_dispose_handle;
            ops.get_size = u.host_get_handle_size;
        }
        ops
    }
}

impl Drop for HandleOps {
    fn drop(&mut self) {
        if self.acquired
            && !self.basic.is_null()
            && let Some(basic) = unsafe { self.basic.as_ref() }
            && let Some(release) = basic.ReleaseSuite
        {
            unsafe {
                let _ = release(
                    ae::kPFHandleSuite.as_ptr().cast(),
                    ae::kPFHandleSuiteVersion1 as i32,
                );
            }
        }
    }
}

/// Reads and parses `sequence_data` without mutating the handle.
///
/// # Safety
/// `in_data` must be a valid host `PF_InData`.
pub unsafe fn read_sequence_handle(
    in_data: &ae::PF_InData,
    handle: ae::PF_Handle,
) -> Option<SequenceState> {
    if handle.is_null() {
        return None;
    }
    let ops = unsafe { HandleOps::acquire(in_data) };
    let (Some(get_size), Some(lock), Some(unlock)) =
        (ops.get_size, ops.lock_handle, ops.unlock_handle)
    else {
        return None;
    };
    let size = unsafe { get_size(handle) } as usize;
    if !(SEQ_HEADER_BYTES..=SEQ_HEADER_BYTES + MAX_SEQ_JSON_BYTES).contains(&size) {
        return None;
    }
    let ptr = unsafe { lock(handle) };
    if ptr.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) };
    let parsed = decode_sequence_state(slice);
    unsafe { unlock(handle) };
    parsed
}

/// Allocates a new flat `YZSR2SEQ` `PF_Handle` containing `state`.
///
/// # Safety
/// `in_data` must be a valid host `PF_InData`.
pub unsafe fn alloc_sequence_handle(
    in_data: &ae::PF_InData,
    state: &SequenceState,
) -> Option<ae::PF_Handle> {
    let bytes = encode_sequence_state(state).ok()?;
    let ops = unsafe { HandleOps::acquire(in_data) };
    let (Some(new_h), Some(lock), Some(unlock)) =
        (ops.new_handle, ops.lock_handle, ops.unlock_handle)
    else {
        return None;
    };
    let handle = unsafe { new_h(bytes.len() as ae::A_HandleSize) };
    if handle.is_null() {
        return None;
    }
    let ptr = unsafe { lock(handle) };
    if ptr.is_null() {
        if let Some(dispose) = ops.dispose_handle {
            unsafe { dispose(handle) };
        }
        return None;
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
        unlock(handle);
    }
    Some(handle)
}

/// Disposes a `PF_Handle` cleanly if non-null.
///
/// # Safety
/// `handle` must be owned by this effect instance or null.
pub unsafe fn dispose_sequence_handle(in_data: &ae::PF_InData, handle: ae::PF_Handle) {
    if handle.is_null() {
        return;
    }
    let ops = unsafe { HandleOps::acquire(in_data) };
    if let Some(dispose) = ops.dispose_handle {
        unsafe { dispose(handle) };
    }
}

/// Resolves the live `SequenceState` for the current command without ever mutating
/// `in_data.sequence_data`. Prefers the process-local cache when it holds fresher
/// AEGP discovery data.
///
/// # Safety
/// `in_data` must be a valid host `PF_InData`.
pub unsafe fn read_effective_sequence_state(in_data: &ae::PF_InData) -> SequenceState {
    if let Some(from_handle) = unsafe { read_sequence_handle(in_data, in_data.sequence_data) } {
        if let Some(cached) = cache_get(&from_handle.session_id) {
            let cached_newer_seq = cached.studio_opened_seq > from_handle.studio_opened_seq;
            let same_seq_ok = cached.studio_opened_seq == from_handle.studio_opened_seq
                && (cached.discovered
                    || !cached.source_path.is_empty()
                    || (!from_handle.discovered && from_handle.source_path.is_empty()));
            if cached_newer_seq || same_seq_ok {
                return cached;
            }
        }
        cache_put(&from_handle);
        return from_handle;
    }
    let sid = fallback_session_id(in_data);
    cache_get(&sid).unwrap_or(SequenceState {
        session_id: sid,
        ..SequenceState::default()
    })
}

/// Caches `state` and replaces `out_data.sequence_data` with a newly allocated
/// flat `YZSR2SEQ` handle so hosts such as BAE persist `STATE_ATTR` when
/// comparing `GET_FLATTENED_SEQUENCE_DATA` before and after `USER_CHANGED_PARAM`.
///
/// # Safety
/// Must only be called from commands allowed to replace `out_data.sequence_data`
/// (never from `PF_Cmd_SMART_PRE_RENDER`).
pub unsafe fn persist_sequence_state(
    in_data: &ae::PF_InData,
    out_data: &mut ae::PF_OutData,
    state: &SequenceState,
) {
    cache_put(state);
    if let Some(h) = unsafe { alloc_sequence_handle(in_data, state) } {
        if !in_data.sequence_data.is_null() && h != in_data.sequence_data {
            unsafe { dispose_sequence_handle(in_data, in_data.sequence_data) };
        }
        out_data.sequence_data = h;
    }
}

/// Refreshes AEGP metadata if not yet discovered and stores it in the process-local
/// cache (never mutates `in_data.sequence_data`).
///
/// # Safety
/// `in_data` must be a valid host `PF_InData`.
pub unsafe fn ensure_discovered_in_cache(in_data: &ae::PF_InData) -> SequenceState {
    let mut state = unsafe { read_effective_sequence_state(in_data) };
    let mut dirty = false;
    if !state.discovered || state.source_path.is_empty() {
        unsafe {
            discover_aegp_metadata(in_data, &mut state);
        }
        dirty = true;
    }
    if let Some(live_proj) = unsafe { discover_project_path(in_data) } {
        if let Some(live_dir) = project_dir_from_path(&live_proj)
            && state.project_dir != live_dir
        {
            state.project_path = live_proj;
            state.project_dir = live_dir;
            dirty = true;
        }
    } else if state.storage_dir.is_empty() {
        apply_storage_paths(&mut state, "", None);
        dirty = true;
    }
    if dirty {
        cache_put(&state);
    }
    state
}

/// Refreshes project path and recomputes portable storage & export directories
/// (called on `SEQUENCE_SETUP` and `Open Roto Studio`).
///
/// # Safety
/// `in_data` must be a valid host `PF_InData`.
pub unsafe fn refresh_project_storage(in_data: &ae::PF_InData, state: &mut SequenceState) {
    let proj_path = unsafe { discover_project_path(in_data) }.unwrap_or_default();
    apply_storage_paths(state, &proj_path, None);
}

// ---------------------------------------------------------------------------
// Sequence lifecycle handlers
// ---------------------------------------------------------------------------

/// # Safety
/// Called only during `PF_Cmd_SEQUENCE_SETUP`.
pub unsafe fn handle_sequence_setup(
    in_data: &ae::PF_InData,
    out_data: &mut ae::PF_OutData,
) -> ae::PF_Err {
    let mut state = SequenceState::new_with_fresh_session(in_data.effect_ref as usize);
    unsafe {
        discover_aegp_metadata(in_data, &mut state);
        refresh_project_storage(in_data, &mut state);
    }
    cache_put(&state);
    if let Some(h) = unsafe { alloc_sequence_handle(in_data, &state) } {
        out_data.sequence_data = h;
    }
    log::log_line(&format!(
        "SEQUENCE_SETUP session={} src='{}' {}x{} fps={:.3}",
        state.session_id,
        state.source_path,
        state.source_width,
        state.source_height,
        state.source_fps
    ));
    ae::PF_Err_NONE as ae::PF_Err
}

/// # Safety
/// Called only during `PF_Cmd_SEQUENCE_RESETUP`.
pub unsafe fn handle_sequence_resetup(
    in_data: &ae::PF_InData,
    out_data: &mut ae::PF_OutData,
) -> ae::PF_Err {
    let mut state = unsafe { read_sequence_handle(in_data, in_data.sequence_data) }
        .unwrap_or_else(|| SequenceState::new_with_fresh_session(in_data.effect_ref as usize));
    if !state.discovered || state.source_path.is_empty() {
        unsafe { discover_aegp_metadata(in_data, &mut state) };
    }
    if let Some(live_proj) = unsafe { discover_project_path(in_data) } {
        if let Some(live_dir) = project_dir_from_path(&live_proj) {
            state.project_path = live_proj;
            state.project_dir = live_dir;
        }
    } else if state.storage_dir.is_empty() {
        apply_storage_paths(&mut state, "", None);
    }
    cache_put(&state);
    if let Some(h) = unsafe { alloc_sequence_handle(in_data, &state) } {
        if !in_data.sequence_data.is_null() && h != in_data.sequence_data {
            unsafe { dispose_sequence_handle(in_data, in_data.sequence_data) };
        }
        out_data.sequence_data = h;
    }
    log::log_line(&format!(
        "SEQUENCE_RESETUP session={} src='{}' studio_seq={}",
        state.session_id, state.source_path, state.studio_opened_seq
    ));
    ae::PF_Err_NONE as ae::PF_Err
}

/// # Safety
/// Called only during `PF_Cmd_GET_FLATTENED_SEQUENCE_DATA`.
/// MUST NOT dispose `in_data.sequence_data`.
pub unsafe fn handle_get_flattened_sequence_data(
    in_data: &ae::PF_InData,
    out_data: &mut ae::PF_OutData,
) -> ae::PF_Err {
    let state = unsafe { read_effective_sequence_state(in_data) };
    cache_put(&state);
    if let Some(h) = unsafe { alloc_sequence_handle(in_data, &state) } {
        out_data.sequence_data = h;
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// # Safety
/// Called only during `PF_Cmd_SEQUENCE_FLATTEN`.
pub unsafe fn handle_sequence_flatten(
    in_data: &ae::PF_InData,
    out_data: &mut ae::PF_OutData,
) -> ae::PF_Err {
    let state = unsafe { read_effective_sequence_state(in_data) };
    cache_put(&state);
    if let Some(h) = unsafe { alloc_sequence_handle(in_data, &state) } {
        if !in_data.sequence_data.is_null() {
            unsafe { dispose_sequence_handle(in_data, in_data.sequence_data) };
        }
        out_data.sequence_data = h;
    } else {
        out_data.sequence_data = in_data.sequence_data;
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// # Safety
/// Called only during `PF_Cmd_SEQUENCE_SETDOWN`.
pub unsafe fn handle_sequence_setdown(
    in_data: &ae::PF_InData,
    out_data: &mut ae::PF_OutData,
) -> ae::PF_Err {
    if !in_data.sequence_data.is_null() {
        unsafe { dispose_sequence_handle(in_data, in_data.sequence_data) };
    }
    out_data.sequence_data = ptr::null_mut();
    ae::PF_Err_NONE as ae::PF_Err
}

// ---------------------------------------------------------------------------
// Safe RAII PICA suite guard & AEGP footage discovery
// ---------------------------------------------------------------------------

struct SuiteGuard<'a, T> {
    basic: &'a ae::SPBasicSuite,
    name: &'static [u8],
    version: i32,
    ptr: *const T,
}

impl<'a, T> SuiteGuard<'a, T> {
    unsafe fn acquire(
        basic: &'a ae::SPBasicSuite,
        name: &'static [u8],
        version: i32,
    ) -> Option<Self> {
        let acq = basic.AcquireSuite?;
        let mut raw: *const c_void = ptr::null();
        let err = unsafe { acq(name.as_ptr().cast(), version, &mut raw) };
        if err != 0 || raw.is_null() {
            return None;
        }
        Some(Self {
            basic,
            name,
            version,
            ptr: raw.cast::<T>(),
        })
    }

    fn get(&self) -> Option<&T> {
        unsafe { self.ptr.as_ref() }
    }
}

impl<T> Drop for SuiteGuard<'_, T> {
    fn drop(&mut self) {
        if let Some(release) = self.basic.ReleaseSuite {
            unsafe {
                let _ = release(self.name.as_ptr().cast(), self.version);
            }
        }
    }
}

fn time_to_sec(t: ae::A_Time) -> f64 {
    f64::from(t.value) / f64::from(t.scale.max(1))
}

/// Safely extracts native UTF-16 path from an `AEGP_MemHandle` returned by
/// `AEGP_GetFootagePath`, then unlocks and frees it.
unsafe fn take_aegp_utf16_path(
    mem_suite: &ae::AEGP_MemorySuite1,
    mem_h: ae::AEGP_MemHandle,
) -> Option<String> {
    if mem_h.is_null() {
        return None;
    }
    let (Some(lock), Some(unlock), Some(get_size), Some(free)) = (
        mem_suite.AEGP_LockMemHandle,
        mem_suite.AEGP_UnlockMemHandle,
        mem_suite.AEGP_GetMemHandleSize,
        mem_suite.AEGP_FreeMemHandle,
    ) else {
        return None;
    };
    let mut size: ae::AEGP_MemSize = 0;
    let size_err = unsafe { get_size(mem_h, &mut size) };
    let mut ptr: *mut c_void = ptr::null_mut();
    let lock_err = unsafe { lock(mem_h, &mut ptr) };
    let path = if size_err == ae::A_Err_NONE as ae::A_Err
        && lock_err == ae::A_Err_NONE as ae::A_Err
        && !ptr.is_null()
        && size >= 2
    {
        let byte_len = (size as usize).min(64 * 1024);
        let raw = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), byte_len) };
        let s = decode_utf16_nul_bytes(raw);
        if s.is_empty() { None } else { Some(s) }
    } else {
        None
    };
    if lock_err == ae::A_Err_NONE as ae::A_Err {
        unsafe {
            let _ = unlock(mem_h);
        }
    }
    unsafe {
        let _ = free(mem_h);
    }
    path
}

macro_rules! read_layer_timing {
    ($layer_suite:expr, $layer_h:expr, $state:expr) => {{
        let mut in_pt: ae::A_Time = unsafe { std::mem::zeroed() };
        if let Some(f) = $layer_suite.AEGP_GetLayerInPoint
            && unsafe { f($layer_h, ae::AEGP_LTimeMode_LayerTime as _, &mut in_pt) }
                == ae::A_Err_NONE as ae::A_Err
        {
            $state.layer_in_sec = time_to_sec(in_pt);
        }
        let mut dur: ae::A_Time = unsafe { std::mem::zeroed() };
        if let Some(f) = $layer_suite.AEGP_GetLayerDuration
            && unsafe { f($layer_h, ae::AEGP_LTimeMode_LayerTime as _, &mut dur) }
                == ae::A_Err_NONE as ae::A_Err
        {
            $state.layer_duration_sec = time_to_sec(dur);
        }
        let mut offset: ae::A_Time = unsafe { std::mem::zeroed() };
        if let Some(f) = $layer_suite.AEGP_GetLayerOffset
            && unsafe { f($layer_h, &mut offset) } == ae::A_Err_NONE as ae::A_Err
        {
            $state.layer_offset_sec = time_to_sec(offset);
        }
        let mut stretch: ae::A_Ratio = unsafe { std::mem::zeroed() };
        if let Some(f) = $layer_suite.AEGP_GetLayerStretch
            && unsafe { f($layer_h, &mut stretch) } == ae::A_Err_NONE as ae::A_Err
            && stretch.den != 0
        {
            $state.layer_stretch_num = stretch.num;
            $state.layer_stretch_den = stretch.den as i32;
        }
    }};
}

/// Safely queries the active project file path via `AEGP_ProjSuite6`.
/// Returns `None` if unsaved or if the host does not expose `AEGP_ProjSuite6`.
///
/// # Safety
/// `in_data` must be a valid host `PF_InData`.
pub unsafe fn discover_project_path(in_data: &ae::PF_InData) -> Option<String> {
    if in_data.pica_basicP.is_null() {
        return None;
    }
    let basic = unsafe { in_data.pica_basicP.as_ref()? };
    let proj_guard = unsafe {
        SuiteGuard::<ae::AEGP_ProjSuite6>::acquire(
            basic,
            ae::kAEGPProjSuite,
            ae::kAEGPProjSuiteVersion6 as i32,
        )?
    };
    let ps = proj_guard.get()?;
    let get_by_index = ps.AEGP_GetProjectByIndex?;
    let get_path = ps.AEGP_GetProjectPath?;
    let mut proj_h: ae::AEGP_ProjectH = ptr::null_mut();
    if unsafe { get_by_index(0, &mut proj_h) } != ae::A_Err_NONE as ae::A_Err || proj_h.is_null() {
        return None;
    }
    let mem_guard = unsafe {
        SuiteGuard::<ae::AEGP_MemorySuite1>::acquire(
            basic,
            ae::kAEGPMemorySuite,
            ae::kAEGPMemorySuiteVersion1 as i32,
        )?
    };
    let mem_suite = mem_guard.get()?;
    let mut path_mem_h: ae::AEGP_MemHandle = ptr::null_mut();
    let err = unsafe { get_path(proj_h, &mut path_mem_h) };
    if err == ae::A_Err_NONE as ae::A_Err && !path_mem_h.is_null() {
        unsafe { take_aegp_utf16_path(mem_suite, path_mem_h) }
    } else {
        None
    }
}

/// Best-effort AEGP discovery for layer source path, dimensions, timing, and FPS.
/// Non-fatal on solids, precomps, text/shape layers, or hosts without AEGP suites.
///
/// # Safety
/// `in_data` must be a valid host `PF_InData`.
pub unsafe fn discover_aegp_metadata(in_data: &ae::PF_InData, state: &mut SequenceState) {
    if in_data.pica_basicP.is_null() || in_data.effect_ref.is_null() {
        return;
    }
    let Some(basic) = (unsafe { in_data.pica_basicP.as_ref() }) else {
        return;
    };

    // 1. Effect layer
    let Some(pf_iface) = (unsafe {
        SuiteGuard::<ae::AEGP_PFInterfaceSuite1>::acquire(
            basic,
            ae::kAEGPPFInterfaceSuite,
            ae::kAEGPPFInterfaceSuiteVersion1 as i32,
        )
    }) else {
        return;
    };
    let mut layer_h: ae::AEGP_LayerH = ptr::null_mut();
    let Some(get_effect_layer) = pf_iface.get().and_then(|s| s.AEGP_GetEffectLayer) else {
        return;
    };
    if unsafe { get_effect_layer(in_data.effect_ref, &mut layer_h) } != ae::A_Err_NONE as ae::A_Err
        || layer_h.is_null()
    {
        return;
    }

    // 2. Layer suite v9 (fallback v8)
    let mut item_h: ae::AEGP_ItemH = ptr::null_mut();
    let mut comp_h: ae::AEGP_CompH = ptr::null_mut();
    if let Some(layer9) = unsafe {
        SuiteGuard::<ae::AEGP_LayerSuite9>::acquire(
            basic,
            ae::kAEGPLayerSuite,
            ae::kAEGPLayerSuiteVersion9 as i32,
        )
    } && let Some(ls) = layer9.get()
    {
        if let Some(f) = ls.AEGP_GetLayerSourceItem {
            unsafe {
                let _ = f(layer_h, &mut item_h);
            }
        }
        if let Some(f) = ls.AEGP_GetLayerParentComp {
            unsafe {
                let _ = f(layer_h, &mut comp_h);
            }
        }
        read_layer_timing!(ls, layer_h, state);
    } else if let Some(layer8) = unsafe {
        SuiteGuard::<ae::AEGP_LayerSuite8>::acquire(
            basic,
            ae::kAEGPLayerSuite,
            ae::kAEGPLayerSuiteVersion8 as i32,
        )
    } && let Some(ls) = layer8.get()
    {
        if let Some(f) = ls.AEGP_GetLayerSourceItem {
            unsafe {
                let _ = f(layer_h, &mut item_h);
            }
        }
        if let Some(f) = ls.AEGP_GetLayerParentComp {
            unsafe {
                let _ = f(layer_h, &mut comp_h);
            }
        }
        read_layer_timing!(ls, layer_h, state);
    } else {
        return;
    }

    // Mark discovered once layer timing has been queried (even for non-footage layers,
    // so we don't spam AEGP calls on every frame when there's no footage source).
    state.discovered = true;

    // 3. Comp framerate v12 (fallback v11)
    if !comp_h.is_null() {
        let mut comp_fps: f64 = 0.0;
        if let Some(comp12) = unsafe {
            SuiteGuard::<ae::AEGP_CompSuite12>::acquire(
                basic,
                ae::kAEGPCompSuite,
                ae::kAEGPCompSuiteVersion12 as i32,
            )
        } && let Some(f) = comp12.get().and_then(|s| s.AEGP_GetCompFramerate)
        {
            if unsafe { f(comp_h, &mut comp_fps) } == ae::A_Err_NONE as ae::A_Err
                && comp_fps.is_finite()
                && comp_fps > 0.0
            {
                state.comp_fps = comp_fps;
            }
        } else if let Some(comp11) = unsafe {
            SuiteGuard::<ae::AEGP_CompSuite11>::acquire(
                basic,
                ae::kAEGPCompSuite,
                ae::kAEGPCompSuiteVersion11 as i32,
            )
        } && let Some(f) = comp11.get().and_then(|s| s.AEGP_GetCompFramerate)
            && unsafe { f(comp_h, &mut comp_fps) } == ae::A_Err_NONE as ae::A_Err
            && comp_fps.is_finite()
            && comp_fps > 0.0
        {
            state.comp_fps = comp_fps;
        }
    }

    if item_h.is_null() {
        return;
    }

    // 4. Item type & dimensions
    let Some(item_guard) = (unsafe {
        SuiteGuard::<ae::AEGP_ItemSuite9>::acquire(
            basic,
            ae::kAEGPItemSuite,
            ae::kAEGPItemSuiteVersion9 as i32,
        )
    }) else {
        return;
    };
    let Some(item_suite) = item_guard.get() else {
        return;
    };
    let mut item_type: ae::AEGP_ItemType = 0;
    if let Some(f) = item_suite.AEGP_GetItemType
        && unsafe { f(item_h, &mut item_type) } != ae::A_Err_NONE as ae::A_Err
    {
        return;
    }
    let mut w: ae::A_long = 0;
    let mut h: ae::A_long = 0;
    if let Some(f) = item_suite.AEGP_GetItemDimensions
        && unsafe { f(item_h, &mut w, &mut h) } == ae::A_Err_NONE as ae::A_Err
        && w > 0
        && h > 0
    {
        state.source_width = w;
        state.source_height = h;
    }
    if item_type != ae::AEGP_ItemType_FOOTAGE as ae::AEGP_ItemType {
        return;
    }

    // 5. Footage path, sequence count & FPS
    let Some(footage_guard) = (unsafe {
        SuiteGuard::<ae::AEGP_FootageSuite5>::acquire(
            basic,
            ae::kAEGPFootageSuite,
            ae::kAEGPFootageSuiteVersion5 as i32,
        )
    }) else {
        return;
    };
    let Some(fs) = footage_guard.get() else {
        return;
    };
    let Some(get_main) = fs.AEGP_GetMainFootageFromItem else {
        return;
    };
    let mut footage_h: ae::AEGP_FootageH = ptr::null_mut();
    if unsafe { get_main(item_h, &mut footage_h) } != ae::A_Err_NONE as ae::A_Err
        || footage_h.is_null()
    {
        return;
    }

    if let Some(f) = fs.AEGP_GetFootageNumFiles {
        let mut num_main: ae::A_long = 0;
        let mut files_per_frame: ae::A_long = 0;
        if unsafe { f(footage_h, &mut num_main, &mut files_per_frame) }
            == ae::A_Err_NONE as ae::A_Err
        {
            state.source_num_files = num_main.max(0);
            state.source_is_sequence = num_main > 1;
        }
    }

    if let Some(get_interp) = fs.AEGP_GetFootageInterpretation {
        let mut interp: ae::AEGP_FootageInterp = unsafe { std::mem::zeroed() };
        if unsafe { get_interp(item_h, 0, &mut interp) } == ae::A_Err_NONE as ae::A_Err {
            let fps = if interp.conform_fpsF.is_finite() && interp.conform_fpsF > 0.0 {
                interp.conform_fpsF
            } else {
                interp.native_fpsF
            };
            if fps.is_finite() && fps > 0.0 {
                state.source_fps = fps;
            }
        }
    }

    if let Some(get_path) = fs.AEGP_GetFootagePath
        && let Some(mem_guard) = (unsafe {
            SuiteGuard::<ae::AEGP_MemorySuite1>::acquire(
                basic,
                ae::kAEGPMemorySuite,
                ae::kAEGPMemorySuiteVersion1 as i32,
            )
        })
        && let Some(mem_suite) = mem_guard.get()
    {
        let mut path_mem_h: ae::AEGP_MemHandle = ptr::null_mut();
        let err = unsafe { get_path(footage_h, 0, 0, &mut path_mem_h) };
        if err == ae::A_Err_NONE as ae::A_Err
            && !path_mem_h.is_null()
            && let Some(path) = unsafe { take_aegp_utf16_path(mem_suite, path_mem_h) }
        {
            state.source_path = path;
        }
    }

    if let Some(dispose) = fs.AEGP_DisposeFootage {
        unsafe {
            let _ = dispose(footage_h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_wire_format_roundtrip_and_guards() {
        let st = SequenceState {
            session_id: "sr2-0123456789abcdef".into(),
            source_path: "footage/shot01.mp4".into(),
            source_is_sequence: false,
            source_num_files: 1,
            source_width: 1920,
            source_height: 1080,
            source_fps: 24.0,
            comp_fps: 24.0,
            layer_in_sec: 2.0,
            layer_duration_sec: 5.0,
            layer_offset_sec: 0.0,
            layer_stretch_num: 100,
            layer_stretch_den: 100,
            discovered: true,
            studio_opened_seq: 0,
            project_path: r"D:\films\demo.bae".into(),
            project_dir: r"D:\films".into(),
            storage_dir: r"D:\films\YZ_SammieRoto2\sr2-0123456789abcdef".into(),
            storage_mode: "project".into(),
            default_export_dir: r"D:\films\YZ_SammieRoto2_Exports".into(),
        };
        let enc = encode_sequence_state(&st).unwrap();
        assert_eq!(&enc[..8], b"YZSR2SEQ");
        assert_eq!(u32::from_le_bytes(enc[8..12].try_into().unwrap()), 1);
        let dec = decode_sequence_state(&enc).unwrap();
        assert_eq!(dec, st);

        // Corrupt magic / version / truncated / oversize payload must return None.
        let mut bad_magic = enc.clone();
        bad_magic[0] = b'X';
        assert!(decode_sequence_state(&bad_magic).is_none());

        let mut bad_ver = enc.clone();
        bad_ver[8] = 2;
        assert!(decode_sequence_state(&bad_ver).is_none());

        assert!(decode_sequence_state(&enc[..enc.len() - 1]).is_none());
        assert!(decode_sequence_state(&enc[..8]).is_none());

        let mut huge_len = vec![0u8; SEQ_HEADER_BYTES];
        huge_len[..8].copy_from_slice(SEQ_MAGIC);
        huge_len[8..12].copy_from_slice(&1u32.to_le_bytes());
        huge_len[12..16].copy_from_slice(&((MAX_SEQ_JSON_BYTES as u32) + 1).to_le_bytes());
        assert!(decode_sequence_state(&huge_len).is_none());
    }

    #[test]
    fn session_id_generation_and_validation() {
        let a = generate_session_id(0x10);
        let b = generate_session_id(0x10);
        assert_ne!(a, b);
        assert!(a.starts_with("sr2-"));
        assert_eq!(a.len(), 20);
        assert!(is_valid_session_id(&a));
        assert!(!is_valid_session_id("abc"));
        assert!(!is_valid_session_id("BAD/PATH"));
        assert!(!is_valid_session_id("../escape"));
    }

    #[test]
    fn decode_utf16_nul_handles_unicode_and_odd_tail() {
        let s = "素材/shot_01.mp4";
        let mut raw = Vec::new();
        for u in s.encode_utf16().chain([0u16, b'X' as u16]) {
            raw.extend_from_slice(&u.to_ne_bytes());
        }
        raw.push(0xAA); // odd trailing byte safely ignored
        assert_eq!(decode_utf16_nul_bytes(&raw), s);
    }

    #[test]
    fn studio_opened_seq_changes_wire_bytes_and_cache_wins_for_precomps() {
        unsafe extern "C" fn test_lock(h: ae::PF_Handle) -> *mut c_void {
            unsafe { (*(h.cast::<Vec<u8>>())).as_mut_ptr().cast() }
        }
        unsafe extern "C" fn test_unlock(_h: ae::PF_Handle) {}
        unsafe extern "C" fn test_size(h: ae::PF_Handle) -> ae::A_HandleSize {
            unsafe { (*(h.cast::<Vec<u8>>())).len() as ae::A_HandleSize }
        }

        let sid = "sr2-persisttest0001";
        let base = SequenceState {
            session_id: sid.into(),
            source_path: String::new(), // simulates precomp / solid layer
            discovered: false,
            studio_opened_seq: 0,
            ..SequenceState::default()
        };
        let mut bumped = base.clone();
        bumped.studio_opened_seq = 1;

        let b0 = encode_sequence_state(&base).unwrap();
        let b1 = encode_sequence_state(&bumped).unwrap();
        assert_ne!(
            b0, b1,
            "bumping studio_opened_seq must change YZSR2SEQ bytes"
        );

        // Cache holds bumped state (studio_opened_seq=1, empty source_path);
        // handle still holds stale studio_opened_seq=0 bytes.
        cache_put(&bumped);
        let mut handle_bytes = b0;
        let mut utils: ae::_PF_UtilCallbacks = unsafe { std::mem::zeroed() };
        utils.host_lock_handle = Some(test_lock);
        utils.host_unlock_handle = Some(test_unlock);
        utils.host_get_handle_size = Some(test_size);
        let mut in_data: ae::PF_InData = unsafe { std::mem::zeroed() };
        in_data.utils = &mut utils;
        in_data.sequence_data = (&mut handle_bytes as *mut Vec<u8>).cast();

        let effective = unsafe { read_effective_sequence_state(&in_data) };
        assert_eq!(effective.session_id, sid);
        assert_eq!(effective.studio_opened_seq, 1);
        assert!(effective.source_path.is_empty());

        // Also ensure a legacy YZSR2SEQ payload without studio_opened_seq defaults to 0.
        let legacy_json = br#"{"session_id":"sr2-legacy00000001","source_path":""}"#;
        let mut legacy = Vec::new();
        legacy.extend_from_slice(SEQ_MAGIC);
        legacy.extend_from_slice(&SEQ_VERSION.to_le_bytes());
        legacy.extend_from_slice(&(legacy_json.len() as u32).to_le_bytes());
        legacy.extend_from_slice(legacy_json);
        let parsed = decode_sequence_state(&legacy).unwrap();
        assert_eq!(parsed.studio_opened_seq, 0);
        assert_eq!(parsed.storage_mode, "temp");
        assert!(parsed.project_path.is_empty());
        assert!(parsed.storage_dir.is_empty());
    }

    #[test]
    fn apply_storage_paths_saved_vs_unsaved_project() {
        let base = std::path::Path::new("portable_data_root");
        let mut st = SequenceState {
            session_id: "sr2-projtest000001".into(),
            ..SequenceState::default()
        };

        apply_storage_paths(&mut st, "", Some(base));
        assert_eq!(st.storage_mode, "temp");
        assert!(st.project_path.is_empty());
        assert!(st.project_dir.is_empty());
        assert_eq!(
            std::path::PathBuf::from(&st.storage_dir),
            base.join("sessions").join("sr2-projtest000001")
        );
        assert_eq!(
            std::path::PathBuf::from(&st.default_export_dir),
            base.join("exports").join("sr2-projtest000001")
        );

        let proj_file = base.join("shots").join("ep01.bae");
        let proj_str = proj_file.to_string_lossy().into_owned();
        apply_storage_paths(&mut st, &proj_str, Some(base));
        assert_eq!(st.storage_mode, "project");
        assert_eq!(st.project_path, proj_str);
        assert_eq!(
            std::path::PathBuf::from(&st.project_dir),
            base.join("shots")
        );
        assert_eq!(
            std::path::PathBuf::from(&st.storage_dir),
            base.join("shots")
                .join("YZ_SammieRoto2")
                .join("sr2-projtest000001")
        );
        assert_eq!(
            std::path::PathBuf::from(&st.default_export_dir),
            base.join("shots").join("YZ_SammieRoto2_Exports")
        );
    }
}
