//! `host_context.json` atomic writer, mtime-cached `session_state.json` reader,
//! frame-index mapping, `GuidMixInPtr` digest builder, mask/removal resolver,
//! and LRU-cached pure-Rust PNG reader.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::aegp::SequenceState;
use crate::i18n::Lang;
use crate::log;
use crate::params::{MaskSource, OutputMode, Params};

pub const MASK_LRU_CAPACITY: usize = 16;

#[derive(Clone, Debug, Serialize)]
pub struct HostContext {
    pub schema_version: u32,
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
    pub layer_stretch: f64,
    pub current_frame: i64,
    pub lang: String,
    pub source_missing_reason: Option<String>,
    pub project_path: String,
    pub project_dir: String,
    pub storage_dir: String,
    pub storage_mode: String,
    pub default_export_dir: String,
    pub updated_at: u64,
}

impl HostContext {
    pub fn from_sequence(seq: &SequenceState, current_frame: i64, lang: Lang) -> Self {
        let missing = if seq.source_path.trim().is_empty() {
            Some("non_footage_layer".to_owned())
        } else {
            None
        };
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let storage_dir = if seq.storage_dir.trim().is_empty() {
            log::session_dir(&seq.session_id)
                .to_string_lossy()
                .into_owned()
        } else {
            seq.storage_dir.clone()
        };
        let storage_mode = if seq.storage_mode.trim().is_empty() {
            "temp".to_owned()
        } else {
            seq.storage_mode.clone()
        };
        Self {
            schema_version: 1,
            session_id: seq.session_id.clone(),
            source_path: seq.source_path.clone(),
            source_is_sequence: seq.source_is_sequence,
            source_num_files: seq.source_num_files,
            source_width: seq.source_width,
            source_height: seq.source_height,
            source_fps: seq.source_fps,
            comp_fps: seq.comp_fps,
            layer_in_sec: seq.layer_in_sec,
            layer_duration_sec: seq.layer_duration_sec,
            layer_offset_sec: seq.layer_offset_sec,
            layer_stretch: seq.layer_stretch_ratio(),
            current_frame: current_frame.max(0),
            lang: lang.as_code().to_owned(),
            source_missing_reason: missing,
            project_path: seq.project_path.clone(),
            project_dir: seq.project_dir.clone(),
            storage_dir,
            storage_mode,
            default_export_dir: seq.default_export_dir.clone(),
            updated_at: ts,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SessionSource {
    pub path: String,
    pub is_sequence: bool,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub total_frames: i64,
    pub source_start_frame: i64,
    pub layer_in_sec: f64,
    pub layer_duration_sec: f64,
    pub layer_offset_sec: f64,
    pub layer_stretch: f64,
    pub comp_fps: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SessionStatus {
    pub loaded: bool,
    pub has_masks: bool,
    pub has_masks_clean: bool,
    pub has_matting: bool,
    pub has_matting_clean: bool,
    pub has_removal: bool,
    pub is_propagated: bool,
    pub is_deduplicated: bool,
    pub is_matted: bool,
    pub is_removed: bool,
    pub matany_combined: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub schema_version: u32,
    pub session_id: String,
    pub revision: u64,
    pub updated_at: String,
    pub source: SessionSource,
    pub status: SessionStatus,
}

#[derive(Clone, Debug)]
pub struct LoadedSessionState {
    pub state: SessionState,
    pub mtime_ns: u128,
    pub file_len: u64,
}

struct CachedMeta {
    path: PathBuf,
    loaded: Option<LoadedSessionState>,
}

fn meta_cache() -> &'static Mutex<Option<CachedMeta>> {
    static CACHE: OnceLock<Mutex<Option<CachedMeta>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((mtime_ns, meta.len()))
}

/// Resolves the portable session directory for reading `session_state.json`
/// and lightweight result outputs (`masks/`, `matting/`, `removal/`):
/// 1. Live AEGP `<live_project_dir>/YZ_SammieRoto2/<session_id>` (if `session_state.json` exists)
/// 2. Stored `<stored_storage_dir>` (if `session_state.json` exists)
/// 3. Fallback `<fallback_sessions_dir>/<session_id>`
pub fn resolve_session_dir(
    session_id: &str,
    live_project_dir: &str,
    stored_storage_dir: &str,
    fallback_sessions_dir: &Path,
) -> PathBuf {
    if !live_project_dir.trim().is_empty() {
        let candidate = Path::new(live_project_dir.trim())
            .join("YZ_SammieRoto2")
            .join(session_id);
        if candidate.join("session_state.json").is_file() {
            return candidate;
        }
    }
    if !stored_storage_dir.trim().is_empty() {
        let candidate = PathBuf::from(stored_storage_dir.trim());
        if candidate.join("session_state.json").is_file() {
            return candidate;
        }
    }
    fallback_sessions_dir.join(session_id)
}

pub fn resolve_active_session_dir(seq: &SequenceState, live_project_dir: &str) -> PathBuf {
    let fallback = log::resolve_sessions_dir();
    resolve_session_dir(
        &seq.session_id,
        live_project_dir,
        &seq.storage_dir,
        &fallback,
    )
}

pub fn write_host_context_atomic(ctx: &HostContext) -> Result<PathBuf, String> {
    let base = if ctx.storage_dir.trim().is_empty() {
        log::session_dir(&ctx.session_id)
    } else {
        PathBuf::from(ctx.storage_dir.trim())
    };
    let path = base.join("host_context.json");
    let json = serde_json::to_vec_pretty(ctx).map_err(|e| format!("encode host_context: {e}"))?;
    log::write_file_atomic(&path, &json).map_err(|e| format!("write host_context.json: {e}"))?;
    Ok(path)
}

pub fn invalidate_caches() {
    *meta_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
    asset_lru()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// Reads `session_state.json` from `session_root`, caching by `(path, mtime_ns, len)`.
pub fn load_session_state_in_dir(session_root: &Path) -> Option<LoadedSessionState> {
    let path = session_root.join("session_state.json");
    load_session_state_from_path(&path)
}

/// Reads `session_state.json` from `<sessions_dir>/<session_id>/`, caching by
/// `(path, mtime_ns, len)` so unchanged frames incur only a single `stat()`.
pub fn load_session_state(session_id: &str) -> Option<LoadedSessionState> {
    let path = log::session_dir(session_id).join("session_state.json");
    load_session_state_from_path(&path)
}

pub fn load_session_state_from_path(path: &Path) -> Option<LoadedSessionState> {
    let (mtime_ns, file_len) = file_stamp(path)?;
    {
        let guard = meta_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.as_ref()
            && entry.path == path
            && let Some(loaded) = &entry.loaded
            && loaded.mtime_ns == mtime_ns
            && loaded.file_len == file_len
        {
            return Some(loaded.clone());
        }
    }
    let bytes = fs::read(path).ok()?;
    let state: SessionState = serde_json::from_slice(&bytes).ok()?;
    let loaded = LoadedSessionState {
        state,
        mtime_ns,
        file_len,
    };
    *meta_cache().lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedMeta {
        path: path.to_path_buf(),
        loaded: Some(loaded.clone()),
    });
    Some(loaded)
}

/// Exact frame-index mapping formula from `protocol.md` section 4.3.
pub fn compute_session_frame(
    current_time: i32,
    time_step: i32,
    time_scale: u32,
    source_fps: f64,
    source_start_frame: i64,
    frame_offset: i32,
) -> i64 {
    let scale = f64::from(time_scale.max(1));
    let layer_time_sec = f64::from(current_time) / scale;
    let effective_fps = if source_fps.is_finite() && source_fps > 0.0 {
        source_fps
    } else {
        scale / f64::from(time_step.max(1))
    };
    let source_frame_idx = (layer_time_sec * effective_fps).round() as i64;
    source_frame_idx - source_start_frame + i64::from(frame_offset)
}

/// Resolves the candidate frame directory for mask lookup per `protocol.md` section 4.4.
pub fn resolve_mask_dir(
    session_root: &Path,
    status: &SessionStatus,
    mask_source: MaskSource,
    session_frame: i64,
) -> Option<(PathBuf, bool)> {
    if session_frame < 0 {
        return None;
    }
    let f = format!("{session_frame:05}");
    let mut candidates: Vec<(PathBuf, bool)> = Vec::with_capacity(4);
    match mask_source {
        MaskSource::Auto => {
            if status.has_matting_clean {
                candidates.push((session_root.join("matting_clean").join(&f), true));
            }
            candidates.push((session_root.join("matting").join(&f), true));
            if status.has_masks_clean {
                candidates.push((session_root.join("masks_clean").join(&f), false));
            }
            candidates.push((session_root.join("masks").join(&f), false));
        }
        MaskSource::MattingOnly => {
            if status.has_matting_clean {
                candidates.push((session_root.join("matting_clean").join(&f), true));
            }
            candidates.push((session_root.join("matting").join(&f), true));
        }
        MaskSource::SegmentationOnly => {
            if status.has_masks_clean {
                candidates.push((session_root.join("masks_clean").join(&f), false));
            }
            candidates.push((session_root.join("masks").join(&f), false));
        }
    }
    candidates.into_iter().find(|(dir, _)| dir.is_dir())
}

pub fn resolve_mask_files(
    dir: &Path,
    is_matting_dir: bool,
    matany_combined: bool,
    object_id: i32,
) -> Vec<PathBuf> {
    if object_id < 0 {
        let mut out = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
                {
                    out.push(p);
                }
            }
        }
        out.sort();
        out
    } else {
        let direct = dir.join(format!("{object_id}.png"));
        if direct.is_file() {
            vec![direct]
        } else if matany_combined && is_matting_dir {
            let combined = dir.join("0.png");
            if combined.is_file() {
                vec![combined]
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    }
}

pub fn resolve_removal_file(session_root: &Path, session_frame: i64) -> Option<PathBuf> {
    if session_frame < 0 {
        return None;
    }
    let path = session_root
        .join("removal")
        .join(format!("{session_frame:05}.png"));
    path.is_file().then_some(path)
}

/// Computes a deterministic 32-byte `blake3` digest for `GuidMixInPtr` during
/// `PF_Cmd_SMART_PRE_RENDER`, preserving cache hits when unchanged and forcing
/// instant invalidation whenever `revision` or mask/removal files change.
pub fn compute_guid_digest(
    session_id: &str,
    session_root: &Path,
    loaded: Option<&LoadedSessionState>,
    session_frame: i64,
    params: &Params,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"yz-sr2-guid-v1");
    hasher.update(session_id.as_bytes());
    hasher.update(session_root.to_string_lossy().as_bytes());
    let Some(meta) = loaded else {
        hasher.update(b"no-state");
        return *hasher.finalize().as_bytes();
    };
    hasher.update(&meta.state.revision.to_le_bytes());
    hasher.update(&meta.mtime_ns.to_le_bytes());
    hasher.update(&meta.file_len.to_le_bytes());
    hasher.update(&session_frame.to_le_bytes());
    if params.output_mode == OutputMode::ObjectRemoval {
        if let Some(p) = resolve_removal_file(session_root, session_frame)
            && let Some((m, len)) = file_stamp(&p)
        {
            hasher.update(b"rem");
            hasher.update(&m.to_le_bytes());
            hasher.update(&len.to_le_bytes());
        }
    } else if let Some((dir, is_mat)) = resolve_mask_dir(
        session_root,
        &meta.state.status,
        params.mask_source,
        session_frame,
    ) {
        for p in resolve_mask_files(
            &dir,
            is_mat,
            meta.state.status.matany_combined,
            params.object_id,
        ) {
            if let Some((m, len)) = file_stamp(&p) {
                hasher.update(p.to_string_lossy().as_bytes());
                hasher.update(&m.to_le_bytes());
                hasher.update(&len.to_le_bytes());
            }
        }
    }
    *hasher.finalize().as_bytes()
}

// ---------------------------------------------------------------------------
// Pure-Rust PNG decoding & 16-entry LRU cache
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DecodedMask {
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct DecodedRgb {
    pub width: u32,
    pub height: u32,
    /// Tightly packed sRGB RGB `f32` in `[0.0, 1.0]`.
    pub rgb: Vec<f32>,
}

#[derive(Clone, Debug)]
pub enum CachedAsset {
    Mask(DecodedMask),
    Removal(DecodedRgb),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetCacheKey {
    pub session_id: String,
    pub revision: u64,
    pub mask_source: u8,
    pub object_id: i32,
    pub session_frame: i64,
    pub layer_w: u32,
    pub layer_h: u32,
    pub is_removal: bool,
}

pub struct AssetLruCache {
    capacity: usize,
    entries: VecDeque<(AssetCacheKey, CachedAsset)>,
}

impl AssetLruCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    pub fn get(&mut self, key: &AssetCacheKey) -> Option<CachedAsset> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        let val = entry.1.clone();
        self.entries.push_back(entry);
        Some(val)
    }

    pub fn insert(&mut self, key: AssetCacheKey, val: CachedAsset) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((key, val));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

fn asset_lru() -> &'static Mutex<AssetLruCache> {
    static CACHE: OnceLock<Mutex<AssetLruCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(AssetLruCache::new(MASK_LRU_CAPACITY)))
}

/// Decodes a PNG file into a normalized grayscale alpha plane (`[0.0, 1.0]`).
pub fn decode_png_mask(path: &Path) -> Result<DecodedMask, String> {
    let file = File::open(path).map_err(|e| format!("open mask `{}`: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("read PNG info `{}`: {e}", path.display()))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG buffer size overflow".to_owned())?;
    let mut buf = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode PNG `{}`: {e}", path.display()))?;
    let w = info.width;
    let h = info.height;
    let count = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| "PNG pixel count overflow".to_owned())?;
    let data = &buf[..info.buffer_size()];
    let mut alpha = vec![0.0f32; count];

    match (info.color_type, info.bit_depth) {
        (png::ColorType::Grayscale, png::BitDepth::Eight) => {
            for (dst, &v) in alpha.iter_mut().zip(data.iter()) {
                *dst = f32::from(v) / 255.0;
            }
        }
        (png::ColorType::Grayscale, png::BitDepth::Sixteen) => {
            for (dst, px) in alpha.iter_mut().zip(data.as_chunks::<2>().0) {
                *dst = f32::from(u16::from_be_bytes([px[0], px[1]])) / 65535.0;
            }
        }
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Eight) => {
            for (dst, px) in alpha.iter_mut().zip(data.as_chunks::<2>().0) {
                *dst = f32::from(px[0]) / 255.0;
            }
        }
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Sixteen) => {
            for (dst, px) in alpha.iter_mut().zip(data.as_chunks::<4>().0) {
                *dst = f32::from(u16::from_be_bytes([px[0], px[1]])) / 65535.0;
            }
        }
        (png::ColorType::Rgb, png::BitDepth::Eight) => {
            for (dst, px) in alpha.iter_mut().zip(data.as_chunks::<3>().0) {
                *dst = f32::from(px[0].max(px[1]).max(px[2])) / 255.0;
            }
        }
        (png::ColorType::Rgb, png::BitDepth::Sixteen) => {
            for (dst, px) in alpha.iter_mut().zip(data.as_chunks::<6>().0) {
                let r = u16::from_be_bytes([px[0], px[1]]);
                let g = u16::from_be_bytes([px[2], px[3]]);
                let b = u16::from_be_bytes([px[4], px[5]]);
                *dst = f32::from(r.max(g).max(b)) / 65535.0;
            }
        }
        (png::ColorType::Rgba, png::BitDepth::Eight) => {
            for (dst, px) in alpha.iter_mut().zip(data.as_chunks::<4>().0) {
                *dst = f32::from(px[0].max(px[1]).max(px[2])) / 255.0;
            }
        }
        (png::ColorType::Rgba, png::BitDepth::Sixteen) => {
            for (dst, px) in alpha.iter_mut().zip(data.as_chunks::<8>().0) {
                let r = u16::from_be_bytes([px[0], px[1]]);
                let g = u16::from_be_bytes([px[2], px[3]]);
                let b = u16::from_be_bytes([px[4], px[5]]);
                *dst = f32::from(r.max(g).max(b)) / 65535.0;
            }
        }
        other => return Err(format!("unsupported mask PNG format: {other:?}")),
    }

    Ok(DecodedMask {
        width: w,
        height: h,
        alpha,
    })
}

/// Decodes a PNG file into tightly packed sRGB RGB `f32` in `[0.0, 1.0]`.
pub fn decode_png_rgb(path: &Path) -> Result<DecodedRgb, String> {
    let file = File::open(path).map_err(|e| format!("open removal `{}`: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("read PNG info `{}`: {e}", path.display()))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG buffer size overflow".to_owned())?;
    let mut buf = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode PNG `{}`: {e}", path.display()))?;
    let w = info.width;
    let h = info.height;
    let count = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| "PNG pixel count overflow".to_owned())?;
    let data = &buf[..info.buffer_size()];
    let mut rgb = vec![0.0f32; count * 3];

    match info.color_type {
        png::ColorType::Rgb => {
            for (dst, px) in rgb
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(data.as_chunks::<3>().0)
            {
                dst[0] = f32::from(px[0]) / 255.0;
                dst[1] = f32::from(px[1]) / 255.0;
                dst[2] = f32::from(px[2]) / 255.0;
            }
        }
        png::ColorType::Rgba => {
            for (dst, px) in rgb
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(data.as_chunks::<4>().0)
            {
                dst[0] = f32::from(px[0]) / 255.0;
                dst[1] = f32::from(px[1]) / 255.0;
                dst[2] = f32::from(px[2]) / 255.0;
            }
        }
        png::ColorType::Grayscale => {
            for (dst, &v) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(data.iter()) {
                let g = f32::from(v) / 255.0;
                dst[0] = g;
                dst[1] = g;
                dst[2] = g;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for (dst, px) in rgb
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(data.as_chunks::<2>().0)
            {
                let g = f32::from(px[0]) / 255.0;
                dst[0] = g;
                dst[1] = g;
                dst[2] = g;
            }
        }
        other => return Err(format!("unsupported removal PNG format: {other:?}")),
    }

    Ok(DecodedRgb {
        width: w,
        height: h,
        rgb,
    })
}

/// Bilinearly resizes a single-channel plane from `(src_w, src_h)` to `(dst_w, dst_h)`.
pub fn resize_mask_bilinear(
    src: &[f32],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<f32> {
    if src_w == dst_w && src_h == dst_h {
        return src.to_vec();
    }
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return vec![0.0; (dst_w as usize) * (dst_h as usize)];
    }
    let mut dst = vec![0.0f32; (dst_w as usize) * (dst_h as usize)];
    let sx_scale = src_w as f32 / dst_w as f32;
    let sy_scale = src_h as f32 / dst_h as f32;
    let max_x = (src_w - 1) as f32;
    let max_y = (src_h - 1) as f32;

    for y in 0..dst_h {
        let fy = ((y as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, max_y);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let ty = fy - y0 as f32;
        let row0 = (y0 * src_w) as usize;
        let row1 = (y1 * src_w) as usize;
        let dst_row = (y * dst_w) as usize;
        for x in 0..dst_w {
            let fx = ((x as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, max_x);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let tx = fx - x0 as f32;
            let v00 = src[row0 + x0 as usize];
            let v10 = src[row0 + x1 as usize];
            let v01 = src[row1 + x0 as usize];
            let v11 = src[row1 + x1 as usize];
            let top = v00 + (v10 - v00) * tx;
            let bot = v01 + (v11 - v01) * tx;
            dst[dst_row + x as usize] = top + (bot - top) * ty;
        }
    }
    dst
}

/// Bilinearly resizes a tightly packed RGB plane from `(src_w, src_h)` to `(dst_w, dst_h)`.
pub fn resize_rgb_bilinear(
    src: &[f32],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<f32> {
    if src_w == dst_w && src_h == dst_h {
        return src.to_vec();
    }
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return vec![0.0; (dst_w as usize) * (dst_h as usize) * 3];
    }
    let mut dst = vec![0.0f32; (dst_w as usize) * (dst_h as usize) * 3];
    let sx_scale = src_w as f32 / dst_w as f32;
    let sy_scale = src_h as f32 / dst_h as f32;
    let max_x = (src_w - 1) as f32;
    let max_y = (src_h - 1) as f32;

    for y in 0..dst_h {
        let fy = ((y as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, max_y);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let ty = fy - y0 as f32;
        let row0 = (y0 * src_w) as usize * 3;
        let row1 = (y1 * src_w) as usize * 3;
        let dst_row = (y * dst_w) as usize * 3;
        for x in 0..dst_w {
            let fx = ((x as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, max_x);
            let x0 = fx.floor() as u32 * 3;
            let x1 = (fx.floor() as u32 + 1).min(src_w - 1) * 3;
            let tx = fx - fx.floor();
            let d = dst_row + x as usize * 3;
            for c in 0..3 {
                let v00 = src[row0 + x0 as usize + c];
                let v10 = src[row0 + x1 as usize + c];
                let v01 = src[row1 + x0 as usize + c];
                let v11 = src[row1 + x1 as usize + c];
                let top = v00 + (v10 - v00) * tx;
                let bot = v01 + (v11 - v01) * tx;
                dst[d + c] = top + (bot - top) * ty;
            }
        }
    }
    dst
}

/// Resolution result for a render frame, enforcing `protocol.md` section 4.3 pass-through rules.
pub enum FrameAsset {
    PassThrough,
    Mask(Vec<f32>),
    Removal(Vec<f32>),
}

/// Loads (with LRU caching) the mask plane or removal RGB frame for the current render call.
pub fn fetch_frame_asset(
    session_id: &str,
    session_root: &Path,
    state: Option<&SessionState>,
    session_frame: i64,
    layer_w: u32,
    layer_h: u32,
    params: &Params,
) -> FrameAsset {
    let Some(st) = state else {
        return FrameAsset::PassThrough;
    };
    if !st.status.loaded {
        return FrameAsset::PassThrough;
    }

    if params.output_mode.is_removal() {
        if !st.status.has_removal {
            return FrameAsset::PassThrough;
        }
        let key = AssetCacheKey {
            session_id: session_id.to_owned(),
            revision: st.revision,
            mask_source: 0,
            object_id: 0,
            session_frame,
            layer_w,
            layer_h,
            is_removal: true,
        };
        if let Some(CachedAsset::Removal(r)) = asset_lru()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return FrameAsset::Removal(r.rgb);
        }
        let Some(path) = resolve_removal_file(session_root, session_frame) else {
            return FrameAsset::PassThrough;
        };
        match decode_png_rgb(&path) {
            Ok(decoded) => {
                let rgb = resize_rgb_bilinear(
                    &decoded.rgb,
                    decoded.width,
                    decoded.height,
                    layer_w,
                    layer_h,
                );
                asset_lru()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(
                        key,
                        CachedAsset::Removal(DecodedRgb {
                            width: layer_w,
                            height: layer_h,
                            rgb: rgb.clone(),
                        }),
                    );
                FrameAsset::Removal(rgb)
            }
            Err(err) => {
                log::log_line(&format!("removal PNG error (pass-through): {err}"));
                FrameAsset::PassThrough
            }
        }
    } else {
        if !st.status.has_masks && !st.status.has_matting {
            return FrameAsset::PassThrough;
        }
        let total = st.source.total_frames;
        if session_frame < 0 || (total > 0 && session_frame >= total) {
            return FrameAsset::Mask(vec![0.0; (layer_w as usize) * (layer_h as usize)]);
        }
        let key = AssetCacheKey {
            session_id: session_id.to_owned(),
            revision: st.revision,
            mask_source: params.mask_source.cache_tag(),
            object_id: params.object_id,
            session_frame,
            layer_w,
            layer_h,
            is_removal: false,
        };
        if let Some(CachedAsset::Mask(m)) = asset_lru()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return FrameAsset::Mask(m.alpha);
        }
        let Some((dir, is_mat)) =
            resolve_mask_dir(session_root, &st.status, params.mask_source, session_frame)
        else {
            return FrameAsset::Mask(vec![0.0; (layer_w as usize) * (layer_h as usize)]);
        };
        let files = resolve_mask_files(&dir, is_mat, st.status.matany_combined, params.object_id);
        if files.is_empty() {
            return FrameAsset::Mask(vec![0.0; (layer_w as usize) * (layer_h as usize)]);
        }
        let mut combined: Option<Vec<f32>> = None;
        for f in files {
            match decode_png_mask(&f) {
                Ok(decoded) => {
                    let plane = resize_mask_bilinear(
                        &decoded.alpha,
                        decoded.width,
                        decoded.height,
                        layer_w,
                        layer_h,
                    );
                    if let Some(acc) = combined.as_mut() {
                        for (a, p) in acc.iter_mut().zip(plane.iter()) {
                            if *p > *a {
                                *a = *p;
                            }
                        }
                    } else {
                        combined = Some(plane);
                    }
                }
                Err(err) => {
                    log::log_line(&format!("mask PNG error: {err}"));
                }
            }
        }
        let alpha = combined.unwrap_or_else(|| vec![0.0; (layer_w as usize) * (layer_h as usize)]);
        asset_lru()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                key,
                CachedAsset::Mask(DecodedMask {
                    width: layer_w,
                    height: layer_h,
                    alpha: alpha.clone(),
                }),
            );
        FrameAsset::Mask(alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufWriter;

    fn write_test_png(path: &Path, width: u32, height: u32, color: png::ColorType, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = File::create(path).unwrap();
        let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(bytes).unwrap();
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("yz_sr2_test_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn frame_index_mapping_handles_trim_and_offset() {
        // 24 fps, layer starts at 2.0s (48 frames), trimmed decode starts at 48.
        let f = compute_session_frame(48, 1, 24, 24.0, 48, 0);
        assert_eq!(f, 0);
        // Frame offset +3 shifts lookup forward by 3 frames.
        assert_eq!(compute_session_frame(48, 1, 24, 24.0, 48, 3), 3);
        // Falls back to host frame rate when source_fps == 0.
        assert_eq!(compute_session_frame(100, 10, 300, 0.0, 0, -2), 8);
    }

    #[test]
    fn png_mask_combine_and_passthrough_rules() {
        let root = temp_dir("mask_lru");
        // Write two object masks at frame 0: obj 0 covers left half, obj 1 covers right half.
        write_test_png(
            &root.join("masks").join("00000").join("0.png"),
            2,
            1,
            png::ColorType::Grayscale,
            &[255, 0],
        );
        write_test_png(
            &root.join("masks").join("00000").join("1.png"),
            2,
            1,
            png::ColorType::Grayscale,
            &[0, 128],
        );

        let st = SessionState {
            revision: 3,
            source: SessionSource {
                total_frames: 5,
                ..SessionSource::default()
            },
            status: SessionStatus {
                loaded: true,
                has_masks: true,
                ..SessionStatus::default()
            },
            ..SessionState::default()
        };

        // Missing state -> PassThrough (freshly applied effect never blacks out layer).
        assert!(matches!(
            fetch_frame_asset("t1", &root, None, 0, 2, 1, &Params::default()),
            FrameAsset::PassThrough
        ));

        // All objects (-1) combines via per-pixel max.
        match fetch_frame_asset("t1", &root, Some(&st), 0, 2, 1, &Params::default()) {
            FrameAsset::Mask(m) => {
                assert!((m[0] - 1.0).abs() < 1e-3);
                assert!((m[1] - 128.0 / 255.0).abs() < 1e-3);
            }
            _ => panic!("expected Mask"),
        }

        // Single object filter (object_id = 0).
        let p0 = Params {
            object_id: 0,
            ..Params::default()
        };
        match fetch_frame_asset("t1", &root, Some(&st), 0, 2, 1, &p0) {
            FrameAsset::Mask(m) => {
                assert!((m[0] - 1.0).abs() < 1e-3);
                assert!((m[1] - 0.0).abs() < 1e-3);
            }
            _ => panic!("expected Mask"),
        }

        // Out-of-range frame with active masks -> transparent 0.0 mask.
        match fetch_frame_asset("t1", &root, Some(&st), 99, 2, 1, &Params::default()) {
            FrameAsset::Mask(m) => assert_eq!(m, vec![0.0, 0.0]),
            _ => panic!("expected empty Mask"),
        }

        // Object removal without removal PNG -> PassThrough.
        let pr = Params {
            output_mode: OutputMode::ObjectRemoval,
            ..Params::default()
        };
        assert!(matches!(
            fetch_frame_asset("t1", &root, Some(&st), 0, 2, 1, &pr),
            FrameAsset::PassThrough
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn asset_lru_evicts_oldest() {
        let mut cache = AssetLruCache::new(2);
        let mk = |f| AssetCacheKey {
            session_id: "s".into(),
            revision: 1,
            mask_source: 0,
            object_id: -1,
            session_frame: f,
            layer_w: 1,
            layer_h: 1,
            is_removal: false,
        };
        let dummy = CachedAsset::Mask(DecodedMask {
            width: 1,
            height: 1,
            alpha: vec![0.5],
        });
        cache.insert(mk(0), dummy.clone());
        cache.insert(mk(1), dummy.clone());
        let _ = cache.get(&mk(0)); // touch 0
        cache.insert(mk(2), dummy);
        assert!(cache.get(&mk(0)).is_some());
        assert!(cache.get(&mk(1)).is_none());
        assert!(cache.get(&mk(2)).is_some());
    }

    #[test]
    fn session_state_tolerates_missing_and_extra_fields() {
        let dir = temp_dir("state_serde");
        let p = dir.join("session_state.json");
        fs::write(
            &p,
            r#"{"session_id":"sr2-abcd1234","revision":42,"future_field":true,"status":{"loaded":true}}"#,
        )
        .unwrap();
        let loaded = load_session_state_from_path(&p).unwrap();
        assert_eq!(loaded.state.revision, 42);
        assert!(loaded.state.status.loaded);
        assert!(!loaded.state.status.has_masks);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_session_dir_portability_and_continuity() {
        let root = temp_dir("portable_resolve");
        let sid = "sr2-port0001";
        let moved_proj = root.join("moved_proj");
        let moved_dir = moved_proj.join("YZ_SammieRoto2").join(sid);
        let stale_dir = root.join("old_proj").join("YZ_SammieRoto2").join(sid);
        let fallback_root = root.join("fallback_sessions");
        let fallback_dir = fallback_root.join(sid);

        // No session_state.json anywhere -> fallback temp sessions dir.
        assert_eq!(
            resolve_session_dir(
                sid,
                &moved_proj.to_string_lossy(),
                &stale_dir.to_string_lossy(),
                &fallback_root
            ),
            fallback_dir
        );

        // Unsaved -> saved continuity: stale/stored storage_dir exists while live project dir doesn't.
        fs::create_dir_all(&stale_dir).unwrap();
        fs::write(stale_dir.join("session_state.json"), "{}").unwrap();
        assert_eq!(
            resolve_session_dir(
                sid,
                &moved_proj.to_string_lossy(),
                &stale_dir.to_string_lossy(),
                &fallback_root
            ),
            stale_dir
        );

        // Moved project folder: live AEGP project_dir wins over stale seq.storage_dir.
        fs::create_dir_all(&moved_dir).unwrap();
        fs::write(moved_dir.join("session_state.json"), "{}").unwrap();
        assert_eq!(
            resolve_session_dir(
                sid,
                &moved_proj.to_string_lossy(),
                &stale_dir.to_string_lossy(),
                &fallback_root
            ),
            moved_dir
        );

        let _ = fs::remove_dir_all(&root);
    }
}
