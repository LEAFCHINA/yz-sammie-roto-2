# YZ Sammie roto 2 — Technical Architecture & Frozen Protocol Contract (v1.0)

This document is the **single source of truth** shared by the Rust native effect plug-in (`plugin/`), the persistent local Python HTTP daemon (`worker/`), the Interactive Roto Studio web UI (`worker/sr2_worker/static/`), and the installers/CI packaging scripts (`scripts/`, `.github/`).

Every identifier, path, JSON schema, HTTP route, parameter ID, UTF-8 label, flag bit, and pixel-compositing rule in this specification is **frozen** for `v0.1.0`.

---

## 1. Product Identity, Binaries & PiPL Metadata

| Property | Value | Notes |
| --- | --- | --- |
| Display Name | `YZ Sammie roto 2` | Shown in Effect Controls and Effects menu |
| Menu Category | `YZ Tools` | **Case-sensitive** in BAE (capital `T`, matches `YZ Depth pro2`) |
| Match Name | `YZ_SammieRoto2` | 14 bytes ASCII (`<= 31` bytes AE/BAE limit) |
| Entry Symbol | `EffectMain` | Single `#[unsafe(no_mangle)] pub unsafe extern "C" fn` wrapped in `catch_unwind` |
| Version | `0.1.0` (Release build `1`) | Packed AE version: `pack_ae_version(0, 1, 0, 3, 1)` = `0x0000_8601` (`34305`) |
| License | `GPL-3.0` | Matches upstream `Zarxrax/Sammie-Roto-2` and `tenetmotion/Samosa` |
| Windows Binary | `YZSammieRoto2.aex` | Built from Rust `cdylib` `sammie_roto_2.dll` (`edition = "2024"`, `after-effects-sys = "=0.4.0"`) |
| Windows Install Dir | `%LOCALAPPDATA%\BAE\Plug-ins\YZSammieRoto2\YZSammieRoto2.aex` | Shared BAE plug-ins dir (on `C:`; installer removes legacy `SammieRoto2\SammieRoto2.aex` first) |
| macOS Bundle | `YZSammieRoto2.plugin` | `Contents/MacOS/YZSammieRoto2`, `Contents/Resources/YZSammieRoto2.rsrc`, `Contents/PkgInfo` (`eFKTFXTC`), `CFBundleIdentifier` = `tools.yz.sammie-roto-2` (zero `com.adobe.*`) |
| macOS Install Dir | `~/Library/Application Support/BAE/Plug-ins/YZSammieRoto2/YZSammieRoto2.plugin` | Ad-hoc signed, no hardened runtime |

### PiPL & `PF_Cmd_GLOBAL_SETUP` Flags (MUST match identically in `build.rs`, `macos_pipl.rs`, `lib.rs`)

- **`OUT_FLAGS` (`0x0200_0120`)**:
  - `PF_OutFlag_I_DO_DIALOG` (`0x0000_0020`) — enables header `Options...` / `选项...` button (opens Help & Models dialog).
  - `PF_OutFlag_DISPLAY_ERROR_MESSAGE` (`0x0000_0100`) — allows `out_data.return_msg`.
  - `PF_OutFlag_DEEP_COLOR_AWARE` (`0x0200_0000`) — 16bpc support.
  - **MUST OMIT** `PF_OutFlag_SEND_DO_DIALOG` (`0x80`) — Options dialog NEVER auto-opens on apply.
  - **MUST OMIT** `PF_OutFlag_NON_PARAM_VARY` — use `GuidMixInPtr` instead so BAE preserves frame caching when masks have not changed.
- **`OUT_FLAGS2` (`0x00A0_1400`)**:
  - `PF_OutFlag2_SUPPORTS_SMART_RENDER` (`0x0000_0400`)
  - `PF_OutFlag2_FLOAT_COLOR_AWARE` (`0x0000_1000`)
  - `PF_OutFlag2_I_MIX_GUID_DEPENDENCIES` (`0x0020_0000`) — required by BAE (`bae-aex-runner/src/host.rs`) for `extra.cb.GuidMixInPtr` to be active.
  - `PF_OutFlag2_SUPPORTS_GET_FLATTENED_SEQUENCE_DATA` (`0x0080_0000`) — allows BAE to snapshot `sequence_data` cleanly without destroying the live handle.
  - **MUST UNSET (`0`)** `PF_OutFlag2_SUPPORTS_THREADED_RENDERING` (`0x0800_0000`) — single runner per effect instance, zero races.
- **PiPL `eSVR`**: Windows `(13, 29)` little-endian; macOS `(13, 0)` big-endian, `ma64` Pascal string `EffectMain`, no 2-byte reserved prefix on macOS.

---

## 2. Directories & On-Disk Runtime Layout

All runtime data, virtualenvs, sessions, and model weights live outside the repository under `<base_dir>`:

- **Environment override**: `YZ_SR2_DATA_DIR` (if non-empty, overrides `<base_dir>`).
- **Windows default**: `%LOCALAPPDATA%\BAE\YZSammieRoto2\` (always on `C:`; reuses legacy `%LOCALAPPDATA%\BAE\SammieRoto2\` if it already contains `config.json`, `models/`, or `runtime/`)
- **macOS default**: `~/Library/Application Support/BAE/YZSammieRoto2/` (reuses legacy `SammieRoto2/` if populated)
- **Linux fallback**: `$XDG_DATA_HOME/BAE/YZSammieRoto2/` or `~/.local/share/BAE/YZSammieRoto2/` (reuses legacy `SammieRoto2/` if populated)

Additional optional overrides (env var > `config.json` > default):
- `YZ_SR2_WORKER_DIR` → path to `worker/` (containing `start_worker.pyw` / `start_worker.py` and `sr2_worker/`)
- `YZ_SR2_RUNTIME_DIR` → default `<base_dir>/runtime/Sammie-Roto-2/`
- `YZ_SR2_MODELS_DIR` → default `<base_dir>/models/`
- `YZ_SR2_SESSIONS_DIR` → default `<base_dir>/sessions/`
- `YZ_SR2_LANG` → force `zh` or `en` (same i18n precedence chain as `YZ Depth pro2`: `YZ_SR2_LANG` → BAE `preferences.json` `appearance.language` → `BAE_LANG`/`LC_ALL`/`LC_MESSAGES`/`LANG` → `PFAppSuite5::PF_AppGetLanguage` (`zh` only) → OS locale)

```text
<base_dir>/
  config.json                       # Written by installer & consent/settings updates
  daemon.json                       # Atomic discovery file written by live HTTP daemon
  daemon.lock                       # POSIX flock file (macOS/Linux; never unlinked)
  plugin.log                        # Rust .aex diagnostic log
  daemon.log                        # Python daemon diagnostic log
  runtime/
    Sammie-Roto-2/                  # Extracted pinned Zarxrax/Sammie-Roto-2 v2.5.1
      .venv/                        # Single clean Python 3.12 uv venv (cu130/cu126/macos/cpu)
      checkpoints -> <models_dir>   # Windows directory junction (mklink /J) or POSIX symlink
      checkpoints_dist/             # Original small config JSONs & 1x_binary_mask_smooth.pth
      sammie/ sam2/ matanyone/ videomama/ minimax_remover/ propainterx/ ...
  models/                           # Canonical external checkpoints directory (survives runtime updates)
    1x_binary_mask_smooth.pth       # Seeded from checkpoints_dist/
    sam2.1_hiera_base_plus.pt       # Downloaded on demand (MD5 verified)
    sam2.1_hiera_large.pt
    efficienttam_s_512x512.pt
    sam2.1_anime_v1.pt
    matanyone.pth
    matanyone2.pth
    minimax/
      scheduler/scheduler_config.json
      transformer/{config.json, diffusion_pytorch_model.safetensors}
      vae/{config.json, diffusion_pytorch_model.safetensors}
    videomama/
      model_index.json
      scheduler/scheduler_config.json
      unet/{config.json, diffusion_pytorch_model.safetensors}
      vae/{config.json, diffusion_pytorch_model.fp16.safetensors}
    propainterx/
      ProPainter.pth
      recurrent_flow_completion.pth
      memfof/{config.json, model.safetensors}
  frames_cache/
    <session_id>/
      frames/%05d.png               # Heavy temporary decoded source frames (NEVER placed inside project folders!)
  exports/
    <session_id>/                   # Default export dir when project is unsaved
  sessions/
    <session_id>/                   # Lightweight temp storage when project is unsaved (migrates on save)
      host_context.json             # Written atomically by .aex on Open Studio / Sync
      session_state.json            # Written atomically by daemon on every state/mask change
      session_settings.conf         # Sammie-Roto-2 SessionSettings JSON
      points.json                   # Sammie-Roto-2 points list
      masks/%05d/<object_id>.png    # Raw SAM2 / EfficientTAM / Anime uint8 grayscale masks
      masks_clean/%05d/<oid>.png    # Optional baked masks when holes/dots/border_fix/grow/antialias active
      masks_backup/                 # Pre-dedupe backup of masks/
      matting/%05d/<object_id>.png  # Raw MatAnyone / MatAnyone2 / VideoMaMa uint8 soft alpha mattes
      matting_clean/%05d/<oid>.png  # Optional baked mattes when matany_grow != 0 or matany_gamma != 1.0
      removal/%05d.png              # MiniMax-Remover / ProPainterX uint8 RGB inpainted frames
```

When the host project is saved (`AEGP_GetProjectPath` returns non-empty `<project_path>`):
- **Lightweight portable results** (`storage_mode: "project"`) live at `<project_dir>/YZ_SammieRoto2/<session_id>/` (containing `session_state.json`, `host_context.json`, `points.json`, `session_settings.conf`, `masks/`, `masks_clean/`, `masks_backup/`, `matting/`, `matting_clean/`, `removal/` — **never** `frames/` or junctions).
- **Heavy decoded source frames** always stay under local `<base_dir>/frames_cache/<session_id>/frames/` (legacy `<storage_dir>/frames/` is read-only fallback for pre-existing sessions).
- **Default export directory** (`default_export_dir`): `<project_dir>/YZ_SammieRoto2_Exports/` when saved, else `<base_dir>/exports/<session_id>/`.
- **Unsaved → saved migration**: When a session already exists in `<base_dir>/sessions/<session_id>/` and a later `attach` supplies a saved `project` `storage_dir`, lightweight artifacts are migrated into `<project_dir>/YZ_SammieRoto2/<session_id>/` and any legacy `frames/` migrate into `frames_cache/<session_id>/frames/`.
- **Plug-in multi-candidate lookup priority**: (1) live AEGP `<live_project_dir>/YZ_SammieRoto2/<sid>` if `session_state.json` exists, (2) `seq.storage_dir` if `session_state.json` exists, (3) `<base_dir>/sessions/<sid>`.

### `config.json` Schema

```json
{
  "version": 1,
  "worker_dir": "C:\\path\\to\\worker",
  "runtime_dir": "C:\\Users\\...\\AppData\\Local\\BAE\\YZSammieRoto2\\runtime\\Sammie-Roto-2",
  "models_dir": "C:\\Users\\...\\AppData\\Local\\BAE\\YZSammieRoto2\\models",
  "sessions_dir": "C:\\Users\\...\\AppData\\Local\\BAE\\YZSammieRoto2\\sessions",
  "backend": "cu130",
  "accepted_nc_licenses": {
    "s-lab-1.0": false,
    "cc-by-nc-4.0": false,
    "stability-community": false
  }
}
```
(All fields optional when reading; defaults fill missing entries.)

### `daemon.json` Schema

Written atomically (`daemon.json.tmp.<pid>` → flush → `os.replace`) after binding `127.0.0.1:0` and acquiring the single-instance lock:

```json
{
  "version": 1,
  "pid": 12345,
  "host": "127.0.0.1",
  "port": 54321,
  "token": "0123456789abcdef0123456789abcdef",
  "started_at": "2026-12-31T10:00:00Z",
  "worker_dir": "...",
  "runtime_dir": "...",
  "models_dir": "...",
  "sessions_dir": "...",
  "backend": "cu130",
  "mock": false
}
```

---

## 3. `sequence_data`, AEGP Footage Discovery & Cache Invalidation

### 3.1 `sequence_data` Binary Wire Format (Flat Self-Contained `PF_Handle`)

Allocated via `in_data.utils.host_new_handle` (or `PF_HandleSuite1::host_new_handle`) and accessed via `host_lock_handle` / `host_unlock_handle` / `host_get_handle_size` / `host_dispose_handle`.

Layout (little-endian, flat & pointer-free so flatten == byte copy):

| Offset | Size | Description |
| --- | --- | --- |
| `0` | 8 B | Magic ASCII `b"YZSR2SEQ"` |
| `8` | 4 B | Format version `u32` LE (`1`) |
| `12` | 4 B | JSON payload length `N` (`u32` LE, `<= 65536`) |
| `16` | `N` B | UTF-8 JSON of `SequenceState` |

`SequenceState` JSON:
```json
{
  "session_id": "sr2-a1b2c3d4e5f60708",
  "source_path": "",
  "source_is_sequence": false,
  "source_num_files": 0,
  "source_width": 0,
  "source_height": 0,
  "source_fps": 0.0,
  "comp_fps": 0.0,
  "layer_in_sec": 0.0,
  "layer_duration_sec": 0.0,
  "layer_offset_sec": 0.0,
  "layer_stretch_num": 1,
  "layer_stretch_den": 1,
  "discovered": false,
  "studio_opened_seq": 0,
  "project_path": "",
  "project_dir": "",
  "storage_dir": "",
  "storage_mode": "temp",
  "default_export_dir": ""
}
```
(All additive fields use `#[serde(default)]` for backward compatibility with older flattened `YZSR2SEQ` handles.)

Lifecycle commands:
- `PF_Cmd_SEQUENCE_SETUP`: generate fresh `session_id` (`sr2-<16 lowercase hex chars>`, regex `^[a-z0-9_-]{4,64}$`), run best-effort AEGP discovery, allocate flat `PF_Handle`, assign `out_data.sequence_data`, store snapshot in process-local `Mutex<HashMap<String, SequenceState>>`.
- `PF_Cmd_SEQUENCE_RESETUP`: parse `in_data.sequence_data`; if valid `YZSR2SEQ` v1, preserve `session_id` and fields (reconnecting saved `.bae` projects directly to existing `sessions/<session_id>/` on disk!). If invalid/null, allocate a new `SequenceState`. Allocate a fresh handle for `out_data.sequence_data` (or copy).
- `PF_Cmd_GET_FLATTENED_SEQUENCE_DATA`: merge latest process-local `SequenceState` for `session_id` (if present), allocate a **new** `PF_Handle` with serialized `YZSR2SEQ` bytes, assign `out_data.sequence_data` (do NOT dispose `in_data.sequence_data`).
- `PF_Cmd_SEQUENCE_FLATTEN`: fallback for non-`GET_FLATTENED` hosts — ensure `out_data.sequence_data` holds flat `YZSR2SEQ` bytes.
- `PF_Cmd_SEQUENCE_SETDOWN`: if `!in_data.sequence_data.is_null()`, dispose via `host_dispose_handle` and set `out_data.sequence_data = null`.

### 3.2 AEGP Source Footage Discovery (Verified Live in BAE `bae-aex-runner`)

All suites acquired via `in_data.pica_basicP.AcquireSuite` and ALWAYS released via `ReleaseSuite`. Every call is strictly best-effort and non-fatal (returns `None` on precomp, solid, text, shape, or hosts without AEGP).

1. `kAEGPPFInterfaceSuite` v`kAEGPPFInterfaceSuiteVersion1` (`1`) → `AEGP_PFInterfaceSuite1::AEGP_GetEffectLayer(in_data.effect_ref, &mut layer_h)`
2. `kAEGPLayerSuite` v`kAEGPLayerSuiteVersion9` (`15`, fallback `Version8` = `14`) →
   - `AEGP_GetLayerSourceItem(layer_h, &mut item_h)`
   - `AEGP_GetLayerInPoint(layer_h, AEGP_LTimeMode_LayerTime, &mut in_pt)` → `in_pt.value as f64 / in_pt.scale.max(1) as f64`
   - `AEGP_GetLayerDuration(layer_h, AEGP_LTimeMode_LayerTime, &mut dur)` → `dur.value as f64 / dur.scale.max(1) as f64`
   - `AEGP_GetLayerOffset(layer_h, &mut offset)` → `offset.value as f64 / offset.scale.max(1) as f64`
   - `AEGP_GetLayerStretch(layer_h, &mut stretch)` → `(stretch.num, stretch.den)`
   - `AEGP_GetLayerParentComp(layer_h, &mut comp_h)`
3. `kAEGPCompSuite` v`kAEGPCompSuiteVersion12` (`26`, fallback `Version11` = `25`) →
   - `AEGP_GetCompFramerate(comp_h, &mut comp_fps)`
4. `kAEGPItemSuite` v`kAEGPItemSuiteVersion9` (`14`) →
   - `AEGP_GetItemType(item_h, &mut item_type)` (only query footage path if `item_type == AEGP_ItemType_FOOTAGE`)
   - `AEGP_GetItemDimensions(item_h, &mut width, &mut height)`
5. `kAEGPFootageSuite` v`kAEGPFootageSuiteVersion5` (`11`) →
   - `AEGP_GetMainFootageFromItem(item_h, &mut footage_h)`
   - `AEGP_GetFootageNumFiles(footage_h, &mut num_main_files, &mut files_per_frame)` (`source_is_sequence = num_main_files > 1`)
   - `AEGP_GetFootagePath(footage_h, 0, 0, &mut path_mem_h)`
   - `AEGP_GetFootageInterpretation(item_h, 0, &mut interp)` → `source_fps = if interp.conform_fpsF > 0.0 { interp.conform_fpsF } else { interp.native_fpsF }`
   - `AEGP_DisposeFootage(footage_h)`
6. `kAEGPMemorySuite` v`kAEGPMemorySuiteVersion1` (`1`) →
   - ONLY when `AEGP_GetFootagePath` returned `A_Err_NONE` and `!path_mem_h.is_null()`:
   - `AEGP_LockMemHandle(path_mem_h, &mut ptr)` + `AEGP_GetMemHandleSize(path_mem_h, &mut byte_size)` → decode native-endian UTF-16 (`u16`) units up to first NUL (`0u16`) → `AEGP_UnlockMemHandle` → `AEGP_FreeMemHandle`.
7. `AEGP_ProjSuite` (`AEGP_GetProjectByIndex(0, &mut proj_h)` → `AEGP_GetProjectPath(proj_h, &mut path_mem_h)`):
   - Discovers saved host project path (`""` when unsaved) to compute `project_dir`, `storage_dir`, `storage_mode` (`"project"` | `"temp"`), and `default_export_dir`. Decoded and freed via `AEGP_MemorySuite1` with the same `err == A_Err_NONE && !mem_h.is_null()` guard.

**When discovery runs**:
- Attempted during `PF_Cmd_SEQUENCE_SETUP` and refreshed during `PF_Cmd_SMART_PRE_RENDER` (when `!cached.discovered || cached.source_path.is_empty()`), saving into the process-local `HashMap<String, SequenceState>` (NEVER mutating `in_data.sequence_data` handle inside `SMART_PRE_RENDER`).
- On `PARAM_OPEN_STUDIO` (`USER_CHANGED_PARAM`), merge the freshest cached `SequenceState` (and try AEGP discovery once more if empty), write `<sessions_dir>/<session_id>/host_context.json` atomically, and launch/attach Studio.
- If `source_path` is empty (precomp, solid, generated layer, or `bae-aex-runner try`), `host_context.json` sets `"source_missing_reason": "non_footage_layer"`, and Studio displays a prominent manual **Browse Video / Image Sequence...** picker.

### 3.3 `GuidMixInPtr` Cache Invalidation (During `PF_Cmd_SMART_PRE_RENDER`)

During `PF_Cmd_SMART_PRE_RENDER`, the plug-in reads lightweight metadata (cached via file `mtime` + `len` check, zero heavy I/O) from `<sessions_dir>/<session_id>/session_state.json`:
- Extracts `(session_id, revision, state_mtime_ns, session_frame_idx, mask_file_mtime_ns)`.
- Serializes a deterministic byte slice (e.g. `blake3` 32-byte digest of `(session_id, revision, state_mtime_ns, mask_file_mtime_ns)`) and calls:
  ```rust
  (cb.GuidMixInPtr)(in_data.effect_ref, digest.len() as ae::A_u_long, digest.as_ptr().cast())
  ```
- Result:
  - Scrubbing unchanged frames gets **100% BAE frame cache hits**.
  - Whenever Studio modifies points, runs tracking/dedupe/matting/removal, or applies cleanup, the daemon atomically increments `session_state.json`'s `revision` → BAE immediately sees a new GUID hash and re-renders affected frames cleanly!
  - Clicking **Sync Results** (Param #2) also clears the plug-in's in-process 16-frame LRU cache and sets `out_data.out_flags |= PF_OutFlag_FORCE_RERENDER`.

---

## 4. `session_state.json`, `host_context.json` & Frame-Index Mapping

### 4.1 `host_context.json` (Written by `.aex`, Read by Daemon)

```json
{
  "schema_version": 1,
  "session_id": "sr2-a1b2c3d4e5f60708",
  "source_path": "D:\\Footage\\shot01.mp4",
  "source_is_sequence": false,
  "source_num_files": 1,
  "source_width": 1920,
  "source_height": 1080,
  "source_fps": 24.0,
  "comp_fps": 24.0,
  "layer_in_sec": 0.0,
  "layer_duration_sec": 5.0,
  "layer_offset_sec": 0.0,
  "layer_stretch": 1.0,
  "current_frame": 0,
  "lang": "zh",
  "source_missing_reason": null,
  "project_path": "D:\\Projects\\Demo\\demo.bae",
  "project_dir": "D:\\Projects\\Demo",
  "storage_dir": "D:\\Projects\\Demo\\YZ_SammieRoto2\\sr2-a1b2c3d4e5f60708",
  "storage_mode": "project",
  "default_export_dir": "D:\\Projects\\Demo\\YZ_SammieRoto2_Exports",
  "updated_at": 1798710000
}
```

### 4.2 `session_state.json` (Written Atomically by Daemon, Read by `.aex` & Studio)

```json
{
  "schema_version": 1,
  "session_id": "sr2-a1b2c3d4e5f60708",
  "revision": 7,
  "updated_at": "2026-12-31T10:00:00Z",
  "source": {
    "path": "D:\\Footage\\shot01.mp4",
    "is_sequence": false,
    "width": 1920,
    "height": 1080,
    "fps": 24.0,
    "total_frames": 120,
    "source_start_frame": 0,
    "layer_in_sec": 0.0,
    "layer_duration_sec": 5.0,
    "layer_offset_sec": 0.0,
    "layer_stretch": 1.0,
    "comp_fps": 24.0
  },
  "status": {
    "loaded": true,
    "has_masks": true,
    "has_masks_clean": false,
    "has_matting": true,
    "has_matting_clean": false,
    "has_removal": false,
    "is_propagated": true,
    "is_deduplicated": false,
    "is_matted": true,
    "is_removed": false,
    "matany_combined": false
  },
  "objects": [
    {"id": 0, "name": "Object 0", "color": [128, 0, 0], "point_count": 3}
  ],
  "active_object_id": 0,
  "in_point": 0,
  "out_point": 119,
  "sam_model": "Base",
  "matting_model": "MatAnyone2",
  "removal_method": "MiniMax-Remover",
  "cleanup": {
    "holes": 0,
    "dots": 0,
    "border_fix": 0,
    "grow": 0,
    "antialias": false,
    "matany_grow": 0,
    "matany_gamma": 1.0
  },
  "settings": {
    "matany_res": 1080,
    "matany_overlap": 2,
    "matany_chunk": 16,
    "matany_combined": false,
    "inpaint_grow": 5,
    "minimax_steps": 6,
    "minimax_resolution": 480,
    "minimax_vae_tiling": false,
    "propainterx_resolution": 480,
    "bgcolor": [0, 255, 0]
  }
}
```
All Rust deserialization structs MUST use `#[serde(default)]` on optional fields so additive future fields never break parsing.

### 4.3 Exact Frame-Index Mapping Formula

Given AE/BAE `in_data` (`current_time`, `time_step`, `time_scale`), loaded `session_state.json`, and `params.frame_offset`:

```text
layer_time_sec   = current_time as f64 / max(time_scale, 1) as f64
effective_fps    = if state.source.fps > 0.0 {
                       state.source.fps
                   } else {
                       max(time_scale, 1) as f64 / max(time_step, 1) as f64
                   }
source_frame_idx = round(layer_time_sec * effective_fps) as i64
session_frame    = source_frame_idx - state.source.source_start_frame + params.frame_offset as i64
```

- When `source_start_frame == 0` and `frame_offset == 0`, `session_frame == source_frame_idx`.
- When a trimmed layer starts at `layer_in_sec = 2.0 s` (`48` frames at `24 fps`) and the daemon decoded the trimmed span with `source_start_frame = 48`, AE/BAE evaluates the layer's first comp frame at `current_time = 2.0 s` → `source_frame_idx = 48` → `session_frame = 0` → reads `00000.png`!
- **Pass-through safety rule**:
  - If `session_state.json` does not exist OR `!state.status.loaded` OR (for Cutout/Matte/Overlay: `!state.status.has_masks && !state.status.has_matting`): **pass through source pixels unmodified** (a freshly applied effect NEVER turns the layer black!).
  - If `Output Mode == Object Removal` and `removal/%05d.png` does not exist for `session_frame`: **pass through source pixels unmodified**.
  - Otherwise (session has masks/matting, but `session_frame < 0` or `session_frame >= total_frames` or no mask file for that specific frame/object): treat mask as `0.0` (transparent in Cutout, black in Matte, un-tinted source in Overlay).

### 4.4 Mask File Resolution Order (Rust `.aex`)

Given `session_frame` (`f = format!("{session_frame:05}")`) and `params.mask_source`:
- `Auto`: prefer matting if `state.status.has_matting` (`matting_clean/{f}` → `matting/{f}`), else segmentation (`masks_clean/{f}` → `masks/{f}`).
  - Specifically, for frame `f`: try `matting_clean/{f}` (if `has_matting_clean`), then `matting/{f}`, then `masks_clean/{f}` (if `has_masks_clean`), then `masks/{f}`.
- `MattingOnly`: try `matting_clean/{f}` (if `has_matting_clean`), then `matting/{f}`.
- `SegmentationOnly`: try `masks_clean/{f}` (if `has_masks_clean`), then `masks/{f}`.

Object selection within the chosen frame directory:
- `params.object_id == -1` (**All Objects**): read every `*.png` file in that frame directory and combine via per-pixel `max` (in combined matting mode, `0.png` is the combined matte).
- `params.object_id >= 0`: read `<object_id>.png` (fallback to `0.png` ONLY if `matany_combined == true` and directory is `matting/` or `matting_clean/`).

---

## 5. `.aex` Parameter Table & Real-Time Post-Processing

### 5.1 Stable Parameter IDs (`TOTAL_PARAMS = 13`, Param `0` = Input Layer, `1..=12` = Controls)

Every EN and ZH parameter name MUST be **`<= 31` UTF-8 bytes** (verified by unit test in `i18n.rs`).

| ID | Const | Type | Flags | Default / Range | EN Name (bytes) | ZH Name (bytes) | EN Choices / Button / Checkbox Label | ZH Choices / Button / Checkbox Label |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `1` | `PARAM_OPEN_STUDIO` | `BUTTON` | `SUPERVISE \| CANNOT_TIME_VARY` | — | `Roto Studio` (11B) | `抠像工作台` (15B) | `Open Roto Studio...` | `打开抠像工作台...` |
| `2` | `PARAM_REFRESH` | `BUTTON` | `SUPERVISE \| CANNOT_TIME_VARY` | — | `Sync Results` (12B) | `同步结果` (12B) | `Refresh from Studio` | `从工作台刷新` |
| `3` | `PARAM_OUTPUT_MODE` | `POPUP` | `CANNOT_TIME_VARY` | `1` (`1..=4`) | `Output Mode` (11B) | `输出模式` (12B) | `Cutout (RGBA)\|Alpha Matte (Gray)\|Overlay Preview\|Object Removal` | `抠像输出 (RGBA)\|透明通道遮罩 (黑白)\|红膜叠加预览\|物体消除画面` |
| `4` | `PARAM_MASK_SOURCE` | `POPUP` | `CANNOT_TIME_VARY` | `1` (`1..=3`) | `Mask Source` (11B) | `遮罩来源` (12B) | `Auto (Matting > Seg)\|Matting Only\|Segmentation Only` | `自动 (精细抠像优先)\|仅精细抠像 (Matting)\|仅分割遮罩 (SAM2)` |
| `5` | `PARAM_OBJECT_ID` | `SLIDER` | `CANNOT_TIME_VARY` | `-1` (`-1..=15`) | `Object ID (-1=All)` (18B) | `对象编号 (-1=全部)` (24B) | — | — |
| `6` | `PARAM_FEATHER` | `FLOAT_SLIDER` | `0` | `0.0` (`0..=100`, slider `0..=30`, prec `1`) | `Feather (px)` (12B) | `边缘羽化 (px)` (17B) | — | — |
| `7` | `PARAM_CHOKE` | `FLOAT_SLIDER` | `0` | `0.0` (`-50..=50`, slider `-20..=20`, prec `1`) | `Choke / Grow (px)` (17B) | `边缘收缩/扩张` (19B) | — | — |
| `8` | `PARAM_EDGE_CONTRAST` | `FLOAT_SLIDER` | `0` | `1.0` (`0.1..=5.0`, slider `0.2..=3.0`, prec `2`) | `Edge Contrast` (13B) | `边缘对比度` (15B) | — | — |
| `9` | `PARAM_INVERT` | `CHECKBOX` | `0` | `false` | `Invert Matte` (12B) | `反相遮罩` (12B) | `Invert` | `反转选区` |
| `10` | `PARAM_OVERLAY_OPACITY` | `FLOAT_SLIDER` | `0` | `50.0` (`0..=100`, slider `0..=100`, prec `0`) | `Overlay Opacity %` (17B) | `预览透明度 (%)` (19B) | — | — |
| `11` | `PARAM_FRAME_OFFSET` | `SLIDER` | `CANNOT_TIME_VARY` | `0` (`-10000..=10000`, slider `-100..=100`) | `Frame Offset` (12B) | `帧偏移` (9B) | — | — |
| `12` | `PARAM_HELP_MODELS` | `BUTTON` | `SUPERVISE \| CANNOT_TIME_VARY` | — | `Help & Models` (13B) | `帮助与模型` (15B) | `Version & Downloads...` | `版本与模型管理...` |

### 5.2 Real-Time Rust Post-Processing Math (8bpc / 16bpc / 32f Straight ARGB)

1. **Decoding & Resampling**:
   - Decode 8-bit PNG masks via pure-Rust `png` crate into `Vec<f32>` normalized to `[0.0, 1.0]`.
   - If `(mask_w, mask_h) != (layer_w, layer_h)`, bilinearly resample to `(layer_w, layer_h)`.
   - Cache raw decoded masks and removal RGB frames in a **16-entry LRU cache** keyed by `(session_id, revision, mask_source, object_id, session_frame, layer_w, layer_h, is_removal)`.
2. **Matte Refinement Pipeline** (strictly in this order):
   - **Choke / Grow (`choke_px`)**: if `|choke_px| > 0.01`, separable 2-pass monotonic-deque morphological dilation (`> 0`: max) or erosion (`< 0`: min) with integer radius `r = floor(|choke_px|)` and fractional linear blend with `r + 1` when `|choke_px| - r > 0.01`.
   - **Feather (`feather_px`)**: if `feather_px > 0.01`, 3-pass separable O(1) running-sum box blur approximating Gaussian blur (`radius = max(1, round(feather_px * 0.5))` per pass, fractional blend for smooth sub-pixel animation), clamp-to-edge boundaries, clamped to `[0.0, 1.0]`.
   - **Edge Contrast (`edge_contrast`)**: if `|edge_contrast - 1.0| > 1e-4`, `m = ((m - 0.5) * edge_contrast + 0.5).clamp(0.0, 1.0)`.
   - **Invert (`invert`)**: if `invert`, `m = 1.0 - m`.
3. **Output Compositing** (handles ROI `origin_x`/`origin_y` alignment and padded/negative `rowbytes`; AE 8bpc `0..=255`, 16bpc `0..=32768`, 32f unclamped HDR straight ARGB):
   - **Mode 1 `Cutout (RGBA)`**: `out.RGB = in.RGB` (bit-exact HDR preservation in 32f, NEVER clamp RGB!), `out.A = in.A * m`.
   - **Mode 2 `Alpha Matte (Gray)`**: `out.R = out.G = out.B = m`, `out.A = full_alpha` (`255` / `32768` / `1.0`).
   - **Mode 3 `Overlay Preview`**: `blend = m * (overlay_opacity / 100.0).clamp(0.0, 1.0)`, `tint = (1.0, 0.12, 0.18)`, `out.RGB = in.RGB * (1.0 - blend) + tint * blend`, `out.A = in.A`.
   - **Mode 4 `Object Removal`**: read `removal/%05d.png` (8-bit sRGB RGB), bilinearly resize if needed; for `BitDepth::Float32`, apply exact `srgb_to_linear` to RGB so it composites accurately in linear 32f; `out.A = in.A`. If missing, pass through source pixels unmodified.

### 5.3 Win32 Native UI Dialogs (`plugin/src/ui.rs`, pure `windows-sys`)

1. **Help & Models Dialog** (opened by `PF_Cmd_DO_DIALOG` or Param #12 `Help & Models`):
   - Bilingual ZH / EN (escape `&&` in Win32 static labels!).
   - Shows: version (`0.1.0`), daemon & GPU/VRAM status (via fast 300 ms `GET /health`), pinned `Sammie-Roto-2 v2.5.1` runtime status (installed / not installed), status & size of all 13 models in `models_dir`, local `models/` and `sessions/` paths, non-commercial license summary, and buttons: **Open Roto Studio**, **Open Models Folder**, **Copy Info**, **Close**.
2. **Setup / Startup Notice Dialog** (shown if `Open Roto Studio` is clicked when daemon venv is missing or fails to start):
   - Explains clearly how to run `scripts/install.ps1` (or `install.sh` on macOS) and offers a button to copy the exact command or open the plugin folder.
3. **Studio Window Launch (Windows & macOS)**:
   - URL: `http://127.0.0.1:<port>/studio?session=<session_id>&token=<token>&lang=<zh|en>`
   - Windows: prefer standalone borderless app window via Edge (`msedge.exe --app=<url> --window-size=1360,860`) or Chrome (`chrome.exe --app=<url> --window-size=1360,860`) launched via `CreateProcessW` (`bInheritHandles = 0`), falling back to `ShellExecuteW("open", url)` in default browser!
   - macOS: `open -a "Google Chrome" --args --app=<url>` or `open -a "Microsoft Edge" --args --app=<url>`, falling back to `open <url>`.

---

## 6. Persistent Local HTTP Daemon & Complete REST API

### 6.1 Lifecycle, Single-Instance Lock & Authentication

- **Server**: Python stdlib `http.server.ThreadingHTTPServer` bound strictly to `127.0.0.1:<port>` (`--port 0` default ephemeral).
- **Single-instance lock**:
  - Windows: named mutex `Local\BAE_SammieRoto2_Daemon_v1` (overridable via `--mutex-name`).
  - macOS/POSIX: `fcntl.flock(LOCK_EX | LOCK_NB)` on `<base_dir>/daemon.lock` (overridable via `--lock-file`; never unlinked).
  - Second launch exits immediately with exit code `0` without overwriting `daemon.json`.
- **Detached Auto-Spawn (CRITICAL — prevents `bae-aex-runner` exit hangs!)**:
  - Windows: Win32 `CreateProcessW` with zeroed `STARTUPINFOW`, `bInheritHandles = 0`, `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP` invoking `<venv>\Scripts\pythonw.exe <worker_dir>\start_worker.pyw`.
  - macOS: `Command::spawn` with `pre_exec` calling `setsid()` + `fcntl(fd, F_SETFD, FD_CLOEXEC)` for `fd in 3..1024`, invoking `<venv>/bin/python3 <worker_dir>/start_worker.py`.
- **CLI args for `start_worker.py` / `start_worker.pyw`**:
  `--data-dir <path>`, `--runtime-dir <path>`, `--models-dir <path>`, `--sessions-dir <path>`, `--state-file <path>`, `--mutex-name <name>`, `--lock-file <path>`, `--port <u16>` (default `0`), `--idle-timeout <sec>` (default `3600`, `0` disables), `--device auto|cuda|mps|cpu` (default `auto`), `--mock` (deterministic lightweight engine without PyTorch/weights for automated CI & tests!).
- **Authentication**:
  - Every `/api/*` and `/shutdown` request MUST provide the 32-char hex token from `daemon.json` via header `X-YZSR-Token: <token>` OR query parameter `?token=<token>`.
  - Verified with `hmac.compare_digest`. Failure returns HTTP `401` `{"ok": false, "error": "unauthorized"}`.
  - `GET /studio`, `GET /static/*`, and `GET /health` are accessible without a token (when `/health` is unauthenticated, omit sensitive local file paths; when valid `X-YZSR-Token` is sent, include full paths and status).
  - **No wildcard CORS**: Studio is served from the same `http://127.0.0.1:<port>` origin.
- **Idle timeout**: Resets on every request and while any job is `running`. Studio sends `POST /api/heartbeat` every `30 s` while open.
- **Error response envelope**: All error responses return JSON `{"ok": false, "error": "<message>", "code": "<optional_machine_code>"}` with appropriate HTTP status (`400`, `401`, `403`, `404`, `409`, `500`).

### 6.2 HTTP Endpoints Specification

#### A. UI, Health & Lifecycle

| Method & Path | Auth | Request / Query | Response (`200 OK`) |
| --- | --- | --- | --- |
| `GET /studio` | No | `?session=<sid>&token=<tok>&lang=<zh\|en>` | `text/html; charset=utf-8` (`static/index.html`) |
| `GET /static/<relpath>` | No | — | Static asset (strict canonical path containment; `404` on traversal) |
| `GET /health` | Optional | — | `{"ok":true,"service":"yz-sammie-roto-2","version":"0.1.0","sammie_version":"2.5.1","pid":123,"runtime_ready":true,"mock":false,"device":"cuda","gpu_name":"...","vram_free_mb":0,"vram_total_mb":0,"busy":false,"active_job_id":null}` (plus `models_dir`/`sessions_dir`/`runtime_dir` if authenticated) |
| `POST /api/heartbeat` | Yes | `{}` | `{"ok":true}` |
| `POST /shutdown` | Yes | `{}` | `{"ok":true}` then exits cleanly removing `daemon.json` if PID matches |

#### B. Sessions, Source Loading & Frame Preview

| Method & Path | Auth | Request Body / Query | Response |
| --- | --- | --- | --- |
| `GET /api/sessions` | Yes | — | `{"ok":true,"sessions":[{session_id,source_path,total_frames,revision,updated_at,has_masks,has_matting,has_removal,storage_mode,storage_dir,frames_cache_dir,project_path,project_dir,default_export_dir}]}` |
| `POST /api/session/attach` | Yes | `{"session_id":"sr2-...","host_context":{...}?,"project_path":"...","project_dir":"...","storage_dir":"...","storage_mode":"project\|temp","default_export_dir":"..."}` | `200`: `{"ok":true,"session":{...},"points":[...],"host_context":{...},"active_job":null\|{...}}` (migrates unsaved `temp` session into `project` `storage_dir` when applicable) |
| `GET /api/session/state` | Yes | `?session_id=<sid>` | `200`: `{"ok":true,"session":{...},"points":[...],"host_context":{...},"active_job":null\|{...},"storage_mode":...,"storage_dir":...,"frames_cache_dir":...,"project_path":...,"project_dir":...,"default_export_dir":...}` |
| `POST /api/session/apply_and_return` | Yes | `{"session_id":"sr2-..."}` | `200`: `{"ok":true,"session_id":"...","revision":N,"storage_mode":"project\|temp","storage_dir":"...","focused_host":bool}` (flushes state, bumps `revision` if results exist, best-effort focuses host window) |
| `POST /api/session/browse_file` | Yes | `{"mode":"file"\|"folder","title":"..."}` | `200`: `{"ok":true,"path":"..."\|null,"cancelled":bool}` (native OS picker) |
| `POST /api/session/load` | Yes | `{"session_id":"...","source_path":"...","use_layer_trim":true,"start_frame":null,"end_frame":null,"force_reload":false}` | `202`: `{"ok":true,"job":{...}}` (deduplicates concurrent active `load` jobs when `!force_reload`; emits `preview_ready:true` as soon as `frames/00000.png` is written) |
| `GET /api/session/frame` | Yes | `?session_id=<sid>&frame=<n>&view=<view>&object_id=<-1\|n>&show_masks=<0\|1>&show_outlines=<0\|1>&max_dim=<0\|px>&token=<tok>` | `200 image/png` (`Cache-Control: no-store`). `view` ∈ `{source, seg_edit, seg_matte, seg_cutout, seg_bgcolor, matting_matte, matting_cutout, matting_bgcolor, removal}` |

#### C. Interactive Points, Objects & Settings

| Method & Path | Auth | Request Body | Response |
| --- | --- | --- | --- |
| `POST /api/session/points/add` | Yes | `{"session_id":"...","frame":0,"object_id":0,"positive":true,"x":640,"y":360,"auto_download":false}` | `200`: `{"ok":true,"point":{...},"points":[...],"objects":[...],"revision":8}` or `409` `{"ok":false,"code":"model_not_downloaded","missing_models":["Base"],"error":"..."}` |
| `POST /api/session/points/remove` | Yes | `{"session_id":"...","frame":0,"object_id":0,"x":640,"y":360}` | `200`: `{"ok":true,"points":[...],"objects":[...],"revision":9}` |
| `POST /api/session/points/undo` | Yes | `{"session_id":"..."}` | `200`: `{"ok":true,"removed":{...}\|null,"points":[...],"objects":[...],"revision":10}` |
| `POST /api/session/points/clear` | Yes | `{"session_id":"...","scope":"frame"\|"object"\|"all","frame":0,"object_id":0}` | `200`: `{"ok":true,"points":[...],"objects":[...],"revision":11}` |
| `POST /api/session/objects/rename` | Yes | `{"session_id":"...","object_id":0,"name":"Actor"}` | `200`: `{"ok":true,"objects":[...],"revision":12}` |
| `POST /api/session/settings` | Yes | Partial settings dict (`session_id`, `sam_model`, `matting_model`, `matany_*`, `removal_method`, `inpaint_grow`, `minimax_*`, `propainterx_resolution`, `holes`, `dots`, `border_fix`, `grow`, `antialias`, `in_point`, `out_point`, `bgcolor`, `active_object_id`) | `200`: `{"ok":true,"session":{...}}` |
| `POST /api/session/cleanup/apply` | Yes | `{"session_id":"..."}` | `202`: `{"ok":true,"job":{...}}` (bakes `masks_clean/` & `matting_clean/` or clears them when all cleanup params are neutral, then bumps `revision`) |

#### D. AI Pipeline Jobs & Optional Export

| Method & Path | Auth | Request Body | Response |
| --- | --- | --- | --- |
| `POST /api/session/track` | Yes | `{"session_id":"...","direction":"full"\|"forward"\|"backward"\|"step_forward"\|"step_backward","current_frame":0,"sam_model":"Base"}` | `202`: `{"ok":true,"job":{...}}` (or `409` `model_not_downloaded`) |
| `POST /api/session/tracking/clear` | Yes | `{"session_id":"...","keep_points":true}` | `200`: `{"ok":true,"session":{...}}` |
| `POST /api/session/dedupe` | Yes | `{"session_id":"...","sensitivity":1.0}` | `202`: `{"ok":true,"job":{...}}` |
| `POST /api/session/dedupe/undo` | Yes | `{"session_id":"..."}` | `200`: `{"ok":true,"session":{...}}` |
| `POST /api/session/matting` | Yes | `{"session_id":"...","matting_model":"MatAnyone2"\|"MatAnyone"\|"VideoMaMa","combined":false,"res":1080,"overlap":2,"chunk":16,"accept_nc_license":false}` | `202`: `{"ok":true,"job":{...}}`, or `403` `license_consent_required`, or `409` `model_not_downloaded` |
| `POST /api/session/matting/clear` | Yes | `{"session_id":"..."}` | `200`: `{"ok":true,"session":{...}}` |
| `POST /api/session/removal` | Yes | `{"session_id":"...","removal_method":"MiniMax-Remover"\|"ProPainterX","inpaint_grow":5,"minimax_steps":6,"minimax_resolution":480,"minimax_vae_tiling":false,"propainterx_resolution":480,"accept_nc_license":false}` | `202`: `{"ok":true,"job":{...}}`, or `403` `license_consent_required`, or `409` `model_not_downloaded` |
| `POST /api/session/removal/clear` | Yes | `{"session_id":"..."}` | `200`: `{"ok":true,"session":{...}}` |
| `POST /api/session/export` | Yes | `{"session_id":"...","output_dir":"...","output_type":"matting_matte"\|"matting_alpha"\|"seg_matte"\|"seg_alpha"\|"removal","format":"png_seq"\|"exr_seq"\|"prores4444"\|"mp4","object_id":-1,"filename_prefix":"..."}` | `202`: `{"ok":true,"job":{...}}` (when `output_dir` is empty/omitted, defaults to `host_context.default_export_dir`) |

#### E. Model Catalog, License Consent & Jobs

| Method & Path | Auth | Request Body / Query | Response |
| --- | --- | --- | --- |
| `GET /api/models` | Yes | — | `200`: `{"ok":true,"models_dir":"...","accepted_nc_licenses":{...},"models":[{key,group,display_name,filename,rel_path,url,md5,size_bytes,license,license_id,non_commercial,nc_accepted,downloaded,disk_bytes}]}` |
| `POST /api/models/consent` | Yes | `{"license_ids":["s-lab-1.0","cc-by-nc-4.0","stability-community"],"accepted":true}` | `200`: `{"ok":true,"accepted_nc_licenses":{...}}` |
| `POST /api/models/download` | Yes | `{"keys":["Base"],"accept_nc_license":false}` | `202`: `{"ok":true,"job":{...}}` or `403` `license_consent_required` (includes `required_licenses`) |
| `POST /api/models/delete` | Yes | `{"key":"Large"}` | `200`: `{"ok":true,"deleted":true}` |
| `GET /api/job` | Yes | `?id=<job_id>` | `200`: `{"ok":true,"job":{id,kind,session_id,status,stage,progress,message,downloaded_bytes,total_bytes,speed_bps,current_frame,total_frames,error,result,started_at,finished_at}}` |
| `GET /api/jobs` | Yes | `?session_id=<optional>` | `200`: `{"ok":true,"jobs":[...]}` |
| `POST /api/job/cancel` | Yes | `{"id":"job-..."}` | `200`: `{"ok":true,"cancelling":true}` |

---

## 7. Verified `Zarxrax/Sammie-Roto-2 v2.5.1` Headless Adapter Notes

Verified directly against commit `2db86bfb35e64ca9658faf11bf4aafe0db3d3878` (`v2.5.1`):

### 7.1 Pinned Archive & Single `uv` Venv Setup

- **Zip URL**: `https://github.com/Zarxrax/Sammie-Roto-2/releases/download/v2.5.1/Sammie-Roto.zip`
- **Zip Size**: `7,116,934` bytes
- **Zip SHA-256**: `c921688a755581b7b3b12bd27894f082ea344b2bd39f8002f03bd23bed207cbd`
- **Archive top-level folder**: `Sammie-Roto-2/` (extract contents into `<base_dir>/runtime/Sammie-Roto-2/`).
- **Python constraint** (`pyproject.toml`): `requires-python = ">=3.12,<3.13"`.
- **Single unified `uv` venv commands** (run inside `<runtime_dir>`):
  - Windows modern RTX (including RTX 5090 D `sm_120`): `uv sync --frozen --python 3.12 --extra cu130` (`torch==2.11.0+cu130`, `torchvision==0.26.0+cu130`)
  - Windows older NVIDIA GTX/Pascal: `uv sync --frozen --python 3.12 --extra cu126`
  - macOS Apple Silicon: `uv sync --frozen --python 3.12 --extra macos` (`torch==2.14.0`, `torchvision==0.29.0`)
  - CPU fallback: `uv sync --frozen --python 3.12 --extra cpu`
- **Checkpoints junction**: Move extracted `checkpoints/` → `checkpoints_dist/`, copy small config JSONs + `1x_binary_mask_smooth.pth` into `<models_dir>/` (without overwriting existing files), and link `<runtime_dir>/checkpoints` → `<models_dir>` (Windows `cmd /c mklink /J`, POSIX `os.symlink`). Run engine with `os.chdir(runtime_dir)` so all upstream `"./checkpoints/..."` paths resolve transparently into `<models_dir>`!

### 7.2 Verified `v2.5.1` Module APIs & Breaking Deltas from `v2.4.0`

1. **`sammie/sammie.py` (`SamManager`)**:
   - Models (`sam_model`): `"Base"` (`sam2.1_hiera_base_plus.pt`), `"Large"` (`sam2.1_hiera_large.pt`), `"Efficient"` (`efficienttam_s_512x512.pt`), `"Anime"` (`sam2.1_anime_v1.pt` — **NEW in v2.5.1**, uses `sam2.1_hiera_b+.yaml`).
   - Methods: `load_segmentation_model(model=None, parent_window=None)`, `unload_segmentation_model()`, `offload_model_to_cpu()`, `load_model_to_device()`, `initialize_predictor()`, `segment_image(frame_number, object_id, input_points, input_labels)`, `preview_point(...)`, `replay_points(points_list)`, `track_objects(parent_window)`, `track_forward(parent_window, current_frame)`, `track_backward(parent_window, current_frame)`, `track_one_frame_forward(parent_window, current_frame)`, `track_one_frame_backward(parent_window, current_frame)`, `clear_tracking()`.
   - Also provides `read_image(path)` (EXR + ACES2065-1 / ACEScg tone-mapped to sRGB uint8 BGR!), `detect_image_sequence(image_path)`, `get_sequence_start_frame(files)`, `load_smoothing_model()`, `run_smoothing_model`.
2. **`sammie/matting.py` (`MatAnyManager`, `VideoMaMaManager`, `create_matting_manager`)**:
   - `matany_model` values: `"MatAnyone2"` (default), `"MatAnyone"`, `"VideoMaMa"`.
   - `MatAnyManager`: `load_matting_model(load_to_cpu=False, parent_window=None)`, `run_matting(points_list, parent_window, combined=False)`, `unload_matting_model()`, `clear_matting()`.
   - `VideoMaMaManager`: **QUIRK / BUG WORKAROUND**: `VideoMaMaManager` inherits `MattingManager.__init__` which does NOT initialize `self.pipeline = None`! Always set `mgr.pipeline = None` right after instantiation before ever calling `unload_matting_model()`.
3. **`sammie/removal.py` (`RemovalManager`)**:
   - **BREAKING CHANGE in `v2.5.1`**: `run_object_removal_cv` **WAS REMOVED**! Do NOT reference it.
   - Supported `removal_method` values: `"MiniMax-Remover"` (`load_minimax_model`, `run_object_removal_minimax(points, parent_window=None)`, `unload_minimax_model`) and `"ProPainterX"` (**NEW in v2.5.1**: `load_propainterx_model`, `run_object_removal_propainterx(points, parent_window=None)`, `unload_propainterx_model`).
4. **`sammie/duplicate_frame_handler.py`**:
   - Rewritten in `v2.5.1`: `replace_similar_matte_frames(parent_window, sensitivity=1.0, result_info=None, comparison_log=None)`, `restore_backup_mattes(mask_dir, backup_dir)`.
   - Keeps module-level `frames_dir`, `mask_dir`, `backup_dir` globals that MUST be updated on every session switch!
5. **Headless Qt Monkey-Patches & Thread Safety**:
   - Replace `QProgressDialog`, `QApplication`, `QMessageBox` in `sammie.sammie`, `sammie.matting`, `sammie.removal`, `sammie.duplicate_frame_handler` with headless shims bound to thread-local active `Job` state (methods needed: `setValue`, `setLabelText`, `setRange`, `maximum`, `setWindowTitle`, `setWindowModality`, `setAutoClose`, `setAutoReset`, `setMinimumDuration`, `setCancelButton`, `show`, `close`, `wasCanceled`).
   - Pass a `HeadlessParentWindow` exposing `.frame_slider.setValue(idx)` updating `job.current_frame`.
   - Replace `ensure_models` in `sammie.model_downloader`, `sammie.sammie`, `sammie.matting`, `sammie.removal` with our headless streaming downloader (supports progress, speed EMA, cancel-on-abort, MD5 check, atomic `.part` rename, and NC consent gate).
   - Run all GPU / Sammie engine mutations on a **single serialized GPU lock / dedicated worker thread** so `sammie.core.{temp_dir,frames_dir,mask_dir,backup_dir,matting_dir,removal_dir,VideoInfo}`, `sammie.settings_manager._settings_manager`, `sammie.duplicate_frame_handler.*`, and PyTorch's thread-local `torch.autocast` NEVER race across sessions or HTTP threads!
   - **Windows Unicode Path Guard**: `cv2.imread`/`cv2.imwrite` fail on non-ASCII Windows paths; `sr2_worker`'s own image readers/writers MUST use `np.fromfile` + `cv2.imdecode` / `cv2.imencode` + `tofile` (or `PIL`/`av`)!

### 7.3 Complete `MODEL_REGISTRY` Catalog (`v2.5.1` — All 13 Models)

| Key | Group | Filename | Relative Path (under `models_dir`) | Exact Size (B) | MD5 | License ID | NC Gate | URL |
| --- | --- | --- | --- | ---: | --- | --- | --- | --- |
| `Base` | `segmentation` | `sam2.1_hiera_base_plus.pt` | `sam2.1_hiera_base_plus.pt` | `323606802` | `ec7bd7d23d280d5e3cfa45984c02eda5` | `apache-2.0` | `false` | `https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_base_plus.pt` |
| `Large` | `segmentation` | `sam2.1_hiera_large.pt` | `sam2.1_hiera_large.pt` | `898083611` | `2b30654b6112c42a115563c638d238d9` | `apache-2.0` | `false` | `https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_large.pt` |
| `Efficient` | `segmentation` | `efficienttam_s_512x512.pt` | `efficienttam_s_512x512.pt` | `136379145` | `962e151a9dca3b75d8228a16e5264010` | `apache-2.0` | `false` | `https://huggingface.co/yunyangx/efficient-track-anything/resolve/main/efficienttam_s_512x512.pt` |
| `Anime` | `segmentation` | `sam2.1_anime_v1.pt` | `sam2.1_anime_v1.pt` | `323641305` | `ff092cd76b19e127ec021d3e28e08170` | `apache-2.0` | `false` | `https://huggingface.co/Zarxrax/SAM2Anime/resolve/main/sam2.1_anime_v1.pt` |
| `matanyone` | `matting` | `matanyone.pth` | `matanyone.pth` | `141429992` | `a50eeaa149a37509feb45e3d6b06f41d` | `s-lab-1.0` | `true` | `https://github.com/pq-yang/MatAnyone/releases/download/v1.0.0/matanyone.pth` |
| `matanyone2` | `matting` | `matanyone2.pth` | `matanyone2.pth` | `141429115` | `b1d3cfbb7596ecf3b88391198427ca95` | `s-lab-1.0` | `true` | `https://github.com/pq-yang/MatAnyone2/releases/download/v1.0.0/matanyone2.pth` |
| `videomama` | `matting` | `diffusion_pytorch_model.safetensors` | `videomama/unet/diffusion_pytorch_model.safetensors` | `6098728544` | `c8d457d4d5eb90f274bd441df60c8e47` | `cc-by-nc-4.0` | `true` | `https://huggingface.co/SammyLim/VideoMaMa/resolve/main/unet/diffusion_pytorch_model.safetensors` |
| `svd_vae` | `matting` | `diffusion_pytorch_model.fp16.safetensors` | `videomama/vae/diffusion_pytorch_model.fp16.safetensors` | `195531910` | `46a0af9a794fb405221988a7e2b1396b` | `stability-community` | `true` | `https://huggingface.co/stabilityai/stable-video-diffusion-img2vid-xt/resolve/main/vae/diffusion_pytorch_model.fp16.safetensors` |
| `minimax_transformer` | `removal` | `diffusion_pytorch_model.safetensors` | `minimax/transformer/diffusion_pytorch_model.safetensors` | `2254157576` | `183c7a631e831f73f8da64c5c4d83e2f` | `cc-by-nc-4.0` | `true` | `https://huggingface.co/zibojia/minimax-remover/resolve/main/transformer/diffusion_pytorch_model.safetensors` |
| `minimax_vae` | `removal` | `diffusion_pytorch_model.safetensors` | `minimax/vae/diffusion_pytorch_model.safetensors` | `507591892` | `3f80444947443d8f36c0ed2497c20c8d` | `cc-by-nc-4.0` | `true` | `https://huggingface.co/zibojia/minimax-remover/resolve/main/vae/diffusion_pytorch_model.safetensors` |
| `propainter` | `removal` | `ProPainter.pth` | `propainterx/ProPainter.pth` | `157780510` | `83e3941395917f6c1943dcf2f7655454` | `s-lab-1.0` | `true` | `https://github.com/sczhou/ProPainter/releases/download/v0.1.0/ProPainter.pth` |
| `flow_completion` | `removal` | `recurrent_flow_completion.pth` | `propainterx/recurrent_flow_completion.pth` | `20348681` | `2879dbdd08fa50c656ff3ff1659dd660` | `s-lab-1.0` | `true` | `https://github.com/sczhou/ProPainter/releases/download/v0.1.0/recurrent_flow_completion.pth` |
| `memfof` | `removal` | `model.safetensors` | `propainterx/memfof/model.safetensors` | `303172564` | `17ca039b45c73b392ab77e3053fde7db` | `bsd-3-clause` | `false` | `https://huggingface.co/egorchistov/optical-flow-MEMFOF-Tartan-T-TSKH/resolve/main/model.safetensors` |

Model bundles triggered automatically by action:
- Segmentation: `[sam_model]` (`Base`, `Large`, `Efficient`, or `Anime`)
- Matting `MatAnyone`: `["matanyone"]` (requires `s-lab-1.0` consent)
- Matting `MatAnyone2`: `["matanyone2"]` (requires `s-lab-1.0` consent)
- Matting `VideoMaMa`: `["videomama", "svd_vae"]` (requires `cc-by-nc-4.0` + `stability-community` consent)
- Removal `MiniMax-Remover`: `["minimax_transformer", "minimax_vae"]` (requires `cc-by-nc-4.0` consent)
- Removal `ProPainterX`: `["propainter", "flow_completion", "memfof"]` (requires `s-lab-1.0` consent)

---

## 8. File Ownership Map for Parallel Build Workers

No two workers may edit the same file. Every worker builds strictly against this `protocol.md`:

| Worker | Owned Paths | Must NOT Touch | Key Deliverables |
| --- | --- | --- | --- |
| `rust-plugin` | `plugin/**` | `worker/`, `scripts/`, root docs | Rust `cdylib` (`YZSammieRoto2.aex` / `YZSammieRoto2.plugin`), Windows LE PiPL (`build.rs`), macOS BE Carbon `.rsrc` (`macos_pipl.rs` + `bin/gen_macos_rsrc.rs`), 12 params + i18n (`params.rs`, `i18n.rs`), `sequence_data` + AEGP discovery (`aegp.rs`, `session.rs`), `GuidMixInPtr` + real-time 8/16/32f HDR mask reader & postprocess (`render.rs`, `postprocess.rs`), daemon auto-spawn & HTTP client (`daemon.rs`), Edge/Chrome `--app=` launcher + Win32 Help/Models dialog (`ui.rs`), `examples/preview_dialogs.rs`, unit tests |
| `py-worker` | `worker/start_worker.py`, `worker/start_worker.pyw`, `worker/sr2_worker/*.py`, `worker/tests/**` | `worker/sr2_worker/static/`, `plugin/`, root docs | Persistent HTTP daemon (`daemon.py`), single-instance lock & config (`config.py`), model catalog + streaming MD5 downloader + NC consent (`models.py`), session state & disk layout + Unicode-safe PNG/PyAV frame I/O (`sessions.py`), Sammie-Roto-2 `v2.5.1` headless adapter & `--mock` engine (`engine.py`), native OS file picker (`browse.py`), full `pytest` suite (`tests/test_daemon.py`) |
| `studio-ui` | `worker/sr2_worker/static/**` (`index.html`, `app.css`, `app.js`, `i18n.js`) | `worker/sr2_worker/*.py`, `plugin/`, root docs | Dark VFX-grade bilingual (ZH/EN) Interactive Roto Studio web app (zero external CDN dependencies, works offline!): HTML5 Canvas viewer with zoom/pan, left-click `+` / right-click `-` point prompts, multi-object palette, timeline scrubber + In/Out markers + playback, view mode switcher, Tracking / Dedupe / Matting / Object Removal / Cleanup / Optional Export panels, live job progress & cancel bar, Model Manager drawer with explicit NC license consent modal, manual file picker fallback for precomp layers, `POST /api/heartbeat` |
| `packaging` (post-build / integration) | `scripts/**`, `.github/**`, `README.md`, `docs/**` | `plugin/src/`, `worker/sr2_worker/` | `scripts/install.ps1` (downloads pinned `Sammie-Roto.zip` v2.5.1, verifies SHA-256, sets up single `uv` Py 3.12 venv on `C:`, links `checkpoints` → `models`, removes legacy `SammieRoto2\SammieRoto2.aex`, installs `YZSammieRoto2.aex`, writes `config.json`), `scripts/install.sh`, `scripts/package_release.ps1` (path remap + `/DEBUG:NONE` + binary leak scan), `scripts/package_macos.sh`, `.github/workflows/build-macos.yml`, `README.md` |
