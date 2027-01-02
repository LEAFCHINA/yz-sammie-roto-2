//! YZ Sammie roto 2 (`YZ Tools`) effect plug-in (`YZSammieRoto2.aex` / `YZSammieRoto2.plugin`).
//! Clean-room Rust implementation built on `after-effects-sys = "=0.4.0"`,
//! strictly conforming to `protocol.md` v1.0.

#![allow(clippy::unnecessary_cast)]

pub mod aegp;
pub mod compositor;
pub mod daemon;
pub mod i18n;
pub mod log;
pub mod macos_pipl;
pub mod params;
pub mod session;
pub mod ui;

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use after_effects_sys as ae;

use crate::compositor::BitDepth;
use crate::params::{PARAM_HELP_MODELS, PARAM_OPEN_STUDIO, PARAM_REFRESH, Params};
use crate::session::FrameAsset;

pub(crate) const fn pack_ae_version(
    major: u32,
    minor: u32,
    bug: u32,
    stage: u32,
    build: u32,
) -> u32 {
    (major << 19) | (minor << 15) | (bug << 11) | (stage << 9) | build
}

// Must match plugin/build.rs, plugin/src/macos_pipl.rs, and protocol.md section 1 identically!
pub const EFFECT_VERSION: u32 = pack_ae_version(0, 1, 1, 3, 1); // 0x0000_8E01

// PF_OutFlag_I_DO_DIALOG (0x20)
// | PF_OutFlag_DISPLAY_ERROR_MESSAGE (0x100)
// | PF_OutFlag_DEEP_COLOR_AWARE (0x0200_0000).
// PF_OutFlag_SEND_DO_DIALOG (0x80) and PF_OutFlag_NON_PARAM_VARY are intentionally OMITTED.
pub const OUT_FLAGS: ae::PF_OutFlags = 0x0200_0120 as ae::PF_OutFlags;

// PF_OutFlag2_SUPPORTS_SMART_RENDER (0x0400)
// | PF_OutFlag2_FLOAT_COLOR_AWARE (0x1000)
// | PF_OutFlag2_I_MIX_GUID_DEPENDENCIES (0x0020_0000)
// | PF_OutFlag2_SUPPORTS_GET_FLATTENED_SEQUENCE_DATA (0x0080_0000).
// PF_OutFlag2_SUPPORTS_THREADED_RENDERING (0x0800_0000) is intentionally UNSET (0).
pub const OUT_FLAGS2: ae::PF_OutFlags2 = 0x00A0_1400 as ae::PF_OutFlags2;

const CHECKOUT_ID_INPUT: ae::A_long = 1;
static MISSING_ENV_PROMPTED: AtomicBool = AtomicBool::new(false);

const SUPPRESS_PROMPT_ENV_VARS: [&str; 4] = [
    "CI",
    "GITHUB_ACTIONS",
    "YZ_SR2_NO_PROMPT",
    "BAE_AEX_NO_PROMPT",
];

pub fn is_prompt_suppressed_by_env() -> bool {
    SUPPRESS_PROMPT_ENV_VARS
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
}

/// Returns `true` exactly once per process session (until reset by `Sync Results`)
/// when the Python environment is missing and prompts are not suppressed.
pub fn should_prompt_missing_env(
    env_ready: bool,
    env_suppressed: bool,
    prompted: &AtomicBool,
) -> bool {
    if env_ready || env_suppressed {
        return false;
    }
    !prompted.swap(true, Ordering::SeqCst)
}

fn write_return_msg(out_data: &mut ae::PF_OutData, msg: &str) {
    let bytes = msg.as_bytes();
    let n = bytes.len().min(out_data.return_msg.len() - 1);
    for (i, &b) in bytes[..n].iter().enumerate() {
        out_data.return_msg[i] = b as ae::A_char;
    }
    out_data.return_msg[n] = 0;
}

unsafe fn check_abort(in_data: &ae::PF_InData) -> bool {
    if let Some(abort_fn) = in_data.inter.abort {
        unsafe { abort_fn(in_data.effect_ref) != 0 }
    } else {
        false
    }
}

unsafe fn render_into(
    in_data: &ae::PF_InData,
    input: *const ae::PF_EffectWorld,
    output: *mut ae::PF_EffectWorld,
    depth: BitDepth,
    params: &Params,
) -> ae::PF_Err {
    let Some(out_w) = (unsafe { output.as_mut() }) else {
        return ae::PF_Err_NONE as ae::PF_Err;
    };
    if out_w.data.is_null() || out_w.width <= 0 || out_w.height <= 0 {
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let Some(in_w) = (unsafe { input.as_ref() }) else {
        let row_bytes_used = out_w.width as usize * depth.bpp();
        for y in 0..out_w.height as usize {
            let row = unsafe {
                out_w
                    .data
                    .cast::<u8>()
                    .offset(y as isize * out_w.rowbytes as isize)
            };
            unsafe { std::ptr::write_bytes(row, 0, row_bytes_used) };
        }
        return ae::PF_Err_NONE as ae::PF_Err;
    };

    let in_width = in_w.width.max(0) as u32;
    let in_height = in_w.height.max(0) as u32;
    let out_width = out_w.width.max(0) as u32;
    let out_height = out_w.height.max(0) as u32;
    if in_width == 0 || in_height == 0 || in_w.data.is_null() {
        return ae::PF_Err_NONE as ae::PF_Err;
    }

    if let daemon::PythonEnvStatus::Missing { worker_dir, reason } = daemon::probe_python_env() {
        if should_prompt_missing_env(false, is_prompt_suppressed_by_env(), &MISSING_ENV_PROMPTED) {
            log::log_line(&format!(
                "missing python env on render (prompting once): {reason}"
            ));
            let lang = i18n::detect_language(in_data.pica_basicP);
            if ui::show_missing_env_dialog(lang, worker_dir.is_some())
                == ui::MissingEnvAction::OpenHelp
            {
                ui::show_help_dialog(lang);
            }
        }
        unsafe {
            compositor::copy_passthrough(
                in_w.data.cast::<u8>(),
                in_w.rowbytes as isize,
                in_width,
                in_height,
                [in_w.origin_x, in_w.origin_y],
                out_w.data.cast::<u8>(),
                out_w.rowbytes as isize,
                out_width,
                out_height,
                [out_w.origin_x, out_w.origin_y],
                depth,
            );
        }
        return ae::PF_Err_NONE as ae::PF_Err;
    }

    let seq = unsafe { aegp::read_effective_sequence_state(in_data) };
    let live_proj_dir = unsafe { aegp::discover_project_path(in_data) }
        .and_then(|p| aegp::project_dir_from_path(&p))
        .unwrap_or_else(|| seq.project_dir.clone());
    let session_root = session::resolve_active_session_dir(&seq, &live_proj_dir);
    let loaded = session::load_session_state_in_dir(&session_root);
    let source_fps = loaded
        .as_ref()
        .map(|l| l.state.source.fps)
        .filter(|&f| f > 0.0)
        .unwrap_or(seq.source_fps);
    let source_start = loaded
        .as_ref()
        .map(|l| l.state.source.source_start_frame)
        .unwrap_or(0);
    let session_frame = session::compute_session_frame(
        in_data.current_time,
        in_data.time_step,
        in_data.time_scale,
        source_fps,
        source_start,
        params.frame_offset,
    );
    let asset = session::fetch_frame_asset(
        &seq.session_id,
        &session_root,
        loaded.as_ref().map(|l| &l.state),
        session_frame,
        in_width,
        in_height,
        params,
    );

    match asset {
        FrameAsset::PassThrough => unsafe {
            compositor::copy_passthrough(
                in_w.data.cast::<u8>(),
                in_w.rowbytes as isize,
                in_width,
                in_height,
                [in_w.origin_x, in_w.origin_y],
                out_w.data.cast::<u8>(),
                out_w.rowbytes as isize,
                out_width,
                out_height,
                [out_w.origin_x, out_w.origin_y],
                depth,
            );
        },
        FrameAsset::Mask(raw_mask) => {
            let refined = compositor::refine_mask(&raw_mask, in_width, in_height, params);
            unsafe {
                compositor::composite_mask_output(
                    &refined,
                    in_width,
                    in_height,
                    params,
                    depth,
                    in_w.data.cast::<u8>(),
                    in_w.rowbytes as isize,
                    [in_w.origin_x, in_w.origin_y],
                    out_w.data.cast::<u8>(),
                    out_w.rowbytes as isize,
                    [out_w.origin_x, out_w.origin_y],
                    out_width,
                    out_height,
                );
            }
        }
        FrameAsset::Removal(rgb) => unsafe {
            compositor::composite_removal_output(
                &rgb,
                in_width,
                in_height,
                depth,
                in_w.data.cast::<u8>(),
                in_w.rowbytes as isize,
                [in_w.origin_x, in_w.origin_y],
                out_w.data.cast::<u8>(),
                out_w.rowbytes as isize,
                [out_w.origin_x, out_w.origin_y],
                out_width,
                out_height,
            );
        },
    }
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe fn handle_pre_render(in_data: &ae::PF_InData, extra_ptr: *mut c_void) -> ae::PF_Err {
    let Some(extra) = (unsafe { extra_ptr.cast::<ae::PF_PreRenderExtra>().as_mut() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let (Some(input), Some(output), Some(cb)) = (
        unsafe { extra.input.as_ref() },
        unsafe { extra.output.as_mut() },
        unsafe { extra.cb.as_ref() },
    ) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let Some(checkout_layer) = cb.checkout_layer else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };

    // Refresh AEGP discovery in the process-local cache ONLY (never mutate sequence_data here).
    let seq = unsafe { aegp::ensure_discovered_in_cache(in_data) };
    let params = unsafe { params::checkout_all_params(in_data) };
    let session_root = session::resolve_active_session_dir(&seq, &seq.project_dir);
    let loaded = session::load_session_state_in_dir(&session_root);
    let source_fps = loaded
        .as_ref()
        .map(|l| l.state.source.fps)
        .filter(|&f| f > 0.0)
        .unwrap_or(seq.source_fps);
    let source_start = loaded
        .as_ref()
        .map(|l| l.state.source.source_start_frame)
        .unwrap_or(0);
    let session_frame = session::compute_session_frame(
        in_data.current_time,
        in_data.time_step,
        in_data.time_scale,
        source_fps,
        source_start,
        params.frame_offset,
    );

    if let Some(mix_guid) = cb.GuidMixInPtr {
        let digest = session::compute_guid_digest(
            &seq.session_id,
            &session_root,
            loaded.as_ref(),
            session_frame,
            &params,
        );
        unsafe {
            let _ = mix_guid(
                in_data.effect_ref,
                digest.len() as ae::A_u_long,
                digest.as_ptr().cast_mut().cast(),
            );
        }
    }

    let req = input.output_request;
    let mut res: ae::PF_CheckoutResult = unsafe { std::mem::zeroed() };
    let err = unsafe {
        checkout_layer(
            in_data.effect_ref,
            0,
            CHECKOUT_ID_INPUT,
            &req,
            in_data.current_time,
            in_data.time_step,
            in_data.time_scale,
            &mut res,
        )
    };
    if err != ae::PF_Err_NONE as ae::PF_Err {
        return err;
    }

    output.max_result_rect = res.max_result_rect;
    let out_req = input.output_request.rect;
    output.result_rect = ae::PF_LRect {
        left: res.result_rect.left.max(out_req.left),
        top: res.result_rect.top.max(out_req.top),
        right: res.result_rect.right.min(out_req.right),
        bottom: res.result_rect.bottom.min(out_req.bottom),
    };
    if output.result_rect.right < output.result_rect.left {
        output.result_rect.right = output.result_rect.left;
    }
    if output.result_rect.bottom < output.result_rect.top {
        output.result_rect.bottom = output.result_rect.top;
    }
    output.solid = 0;
    output.flags = 0;
    output.pre_render_data = CHECKOUT_ID_INPUT as usize as *mut c_void;
    output.delete_pre_render_data_func = None;
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe fn handle_smart_render(in_data: &ae::PF_InData, extra_ptr: *mut c_void) -> ae::PF_Err {
    let Some(extra) = (unsafe { extra_ptr.cast::<ae::PF_SmartRenderExtra>().as_mut() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let (Some(input), Some(cb)) = (unsafe { extra.input.as_ref() }, unsafe {
        extra.cb.as_ref()
    }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let (Some(checkout_pixels), Some(checkin_pixels), Some(checkout_output)) = (
        cb.checkout_layer_pixels,
        cb.checkin_layer_pixels,
        cb.checkout_output,
    ) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };

    let mut out_world: *mut ae::PF_EffectWorld = std::ptr::null_mut();
    let err = unsafe { checkout_output(in_data.effect_ref, &mut out_world) };
    if err != ae::PF_Err_NONE as ae::PF_Err {
        return err;
    }

    let mut in_world: *mut ae::PF_EffectWorld = std::ptr::null_mut();
    let in_err = unsafe { checkout_pixels(in_data.effect_ref, CHECKOUT_ID_INPUT, &mut in_world) };
    let depth = BitDepth::from_smart_bitdepth(input.bitdepth);
    let params = unsafe { params::checkout_all_params(in_data) };

    let render_err = if in_err == ae::PF_Err_NONE as ae::PF_Err {
        unsafe { render_into(in_data, in_world, out_world, depth, &params) }
    } else {
        unsafe { render_into(in_data, std::ptr::null(), out_world, depth, &params) }
    };

    if in_err == ae::PF_Err_NONE as ae::PF_Err {
        unsafe {
            let _ = checkin_pixels(in_data.effect_ref, CHECKOUT_ID_INPUT);
        }
    }
    render_err
}

unsafe fn handle_open_studio(in_data: &ae::PF_InData, out_data: &mut ae::PF_OutData) {
    let lang = i18n::detect_language(in_data.pica_basicP);
    let mut seq = unsafe { aegp::ensure_discovered_in_cache(in_data) };
    unsafe { aegp::refresh_project_storage(in_data, &mut seq) };
    // Incrementing studio_opened_seq guarantees GET_FLATTENED_SEQUENCE_DATA bytes
    // change relative to before USER_CHANGED_PARAM so BAE persists STATE_ATTR.
    seq.studio_opened_seq = seq.studio_opened_seq.saturating_add(1);
    unsafe { aegp::persist_sequence_state(in_data, out_data, &seq) };
    out_data.out_flags |= ae::PF_OutFlag_FORCE_RERENDER as ae::PF_OutFlags;

    let current_frame = session::compute_session_frame(
        in_data.current_time,
        in_data.time_step,
        in_data.time_scale,
        seq.source_fps,
        0,
        0,
    );
    let ctx = session::HostContext::from_sequence(&seq, current_frame, lang);
    log::log_line(&format!(
        "OPEN_STUDIO session={} studio_seq={} mode={} storage='{}' proj='{}' export='{}' src='{}' frame={}",
        seq.session_id,
        seq.studio_opened_seq,
        seq.storage_mode,
        seq.storage_dir,
        seq.project_path,
        seq.default_export_dir,
        seq.source_path,
        current_frame
    ));
    if let Err(err) = session::write_host_context_atomic(&ctx) {
        log::log_line(&format!("write host_context.json failed: {err}"));
    }

    if let daemon::PythonEnvStatus::Missing { worker_dir, reason } = daemon::probe_python_env() {
        log::log_line(&format!("open studio missing python env: {reason}"));
        if is_prompt_suppressed_by_env() {
            write_return_msg(out_data, &format!("YZ Sammie roto 2: {reason}"));
        } else if ui::show_missing_env_dialog(lang, worker_dir.is_some())
            == ui::MissingEnvAction::OpenHelp
        {
            ui::show_help_dialog(lang);
        }
        return;
    }

    let mut abort_cb = || unsafe { check_abort(in_data) };
    match daemon::ensure_daemon(lang, true, &mut abort_cb) {
        Ok(d) => {
            if let Err(err) = daemon::attach_session(&d, &ctx, &mut abort_cb) {
                log::log_line(&format!("attach session warning: {err}"));
            }
            let url = daemon::studio_url(&d, &seq.session_id, lang);
            if let Err(err) = daemon::launch_studio_window(&url) {
                log::log_line(&format!("launch studio failed: {err}"));
                write_return_msg(out_data, &format!("YZ Sammie roto 2: {err}"));
            }
        }
        Err(daemon::EnsureError::MissingRuntime(err)) => {
            log::log_line(&format!("runtime missing: {err}"));
            ui::show_setup_notice_dialog(lang, &err);
        }
        Err(daemon::EnsureError::Cancelled) => {
            log::log_line("daemon startup cancelled by user");
        }
        Err(daemon::EnsureError::Failed(err)) => {
            log::log_line(&format!("daemon startup failed: {err}"));
            write_return_msg(out_data, &format!("YZ Sammie roto 2: {err}"));
        }
    }
}

unsafe fn handle_sync_results(in_data: &ae::PF_InData, out_data: &mut ae::PF_OutData) {
    MISSING_ENV_PROMPTED.store(false, Ordering::SeqCst);
    session::invalidate_caches();
    let mut seq = unsafe { aegp::read_effective_sequence_state(in_data) };
    if seq.studio_opened_seq == 0 {
        seq.studio_opened_seq = 1;
        unsafe { aegp::persist_sequence_state(in_data, out_data, &seq) };
    }
    out_data.out_flags |= ae::PF_OutFlag_FORCE_RERENDER as ae::PF_OutFlags;
    log::log_line(&format!(
        "SYNC_RESULTS session={} studio_seq={} caches cleared",
        seq.session_id, seq.studio_opened_seq
    ));
}

unsafe fn dispatch(
    cmd: ae::PF_Cmd,
    in_data_ptr: *mut ae::PF_InData,
    out_data_ptr: *mut ae::PF_OutData,
    params: ae::PF_ParamList,
    output: *mut ae::PF_LayerDef,
    extra: *mut c_void,
) -> ae::PF_Err {
    let (Some(in_data), Some(out_data)) = (unsafe { in_data_ptr.as_ref() }, unsafe {
        out_data_ptr.as_mut()
    }) else {
        return ae::PF_Err_NONE as ae::PF_Err;
    };

    match cmd as u32 {
        c if c == ae::PF_Cmd_ABOUT as u32 => {
            write_return_msg(
                out_data,
                concat!(
                    "YZ Sammie roto 2 v",
                    env!("CARGO_PKG_VERSION"),
                    " (YZ Tools)\rInteractive AI rotoscoping, matting & object removal.\rLicense: GPL-3.0 (based on Sammie-Roto-2 v2.5.1 & Samosa). Some model weights are non-commercial."
                ),
            );
            ae::PF_Err_NONE as ae::PF_Err
        }
        c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
            out_data.my_version = EFFECT_VERSION;
            out_data.out_flags = OUT_FLAGS;
            out_data.out_flags2 = OUT_FLAGS2;
            ae::PF_Err_NONE as ae::PF_Err
        }
        c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
            let lang = i18n::detect_language(in_data.pica_basicP);
            unsafe { params::setup_params(in_data, out_data, lang) }
        }
        c if c == ae::PF_Cmd_DO_DIALOG as u32 => {
            let lang = i18n::detect_language(in_data.pica_basicP);
            ui::show_help_dialog(lang);
            ae::PF_Err_NONE as ae::PF_Err
        }
        c if c == ae::PF_Cmd_SEQUENCE_SETUP as u32 => unsafe {
            aegp::handle_sequence_setup(in_data, out_data)
        },
        c if c == ae::PF_Cmd_SEQUENCE_RESETUP as u32 => unsafe {
            aegp::handle_sequence_resetup(in_data, out_data)
        },
        c if c == ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as u32 => unsafe {
            aegp::handle_get_flattened_sequence_data(in_data, out_data)
        },
        c if c == ae::PF_Cmd_SEQUENCE_FLATTEN as u32 => unsafe {
            aegp::handle_sequence_flatten(in_data, out_data)
        },
        c if c == ae::PF_Cmd_SEQUENCE_SETDOWN as u32 => unsafe {
            aegp::handle_sequence_setdown(in_data, out_data)
        },
        c if c == ae::PF_Cmd_USER_CHANGED_PARAM as u32 => {
            if let Some(u) = unsafe { extra.cast::<ae::PF_UserChangedParamExtra>().as_ref() } {
                if u.param_index == PARAM_OPEN_STUDIO {
                    unsafe { handle_open_studio(in_data, out_data) };
                } else if u.param_index == PARAM_REFRESH {
                    unsafe { handle_sync_results(in_data, out_data) };
                } else if u.param_index == PARAM_HELP_MODELS {
                    let lang = i18n::detect_language(in_data.pica_basicP);
                    ui::show_help_dialog(lang);
                }
            }
            ae::PF_Err_NONE as ae::PF_Err
        }
        c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => unsafe {
            handle_pre_render(in_data, extra)
        },
        c if c == ae::PF_Cmd_SMART_RENDER as u32 => unsafe { handle_smart_render(in_data, extra) },
        c if c == ae::PF_Cmd_RENDER as u32 => {
            let input_ptr = if params.is_null() {
                std::ptr::null()
            } else if let Some(p0) = unsafe { (*params).as_ref() } {
                unsafe { &p0.u.ld as *const ae::PF_LayerDef }
            } else {
                std::ptr::null()
            };
            let depth = if let Some(in_w) = unsafe { input_ptr.as_ref() } {
                BitDepth::from_world_flags(in_w.world_flags)
            } else {
                BitDepth::Eight
            };
            let p = unsafe { params::read_params_from_list(params) };
            unsafe { render_into(in_data, input_ptr, output, depth, &p) }
        }
        _ => ae::PF_Err_NONE as ae::PF_Err,
    }
}

/// Single exported effect entry point for BAE and compatible hosts.
///
/// # Safety
/// Called by the host with valid pointers for `cmd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn EffectMain(
    cmd: ae::PF_Cmd,
    in_data: *mut ae::PF_InData,
    out_data: *mut ae::PF_OutData,
    params: ae::PF_ParamList,
    output: *mut ae::PF_LayerDef,
    extra: *mut c_void,
) -> ae::PF_Err {
    match catch_unwind(AssertUnwindSafe(|| unsafe {
        dispatch(cmd, in_data, out_data, params, output, extra)
    })) {
        Ok(err) => err,
        Err(_) => {
            log::log_line("caught panic at EffectMain FFI boundary");
            if let Some(o) = unsafe { out_data.as_mut() } {
                write_return_msg(o, "YZ Sammie roto 2: internal error (panic caught)");
            }
            ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_prompt_missing_env_fires_once_respects_guards_and_resets() {
        let prompted = AtomicBool::new(false);
        assert!(!should_prompt_missing_env(true, false, &prompted));
        assert!(!should_prompt_missing_env(false, true, &prompted));
        assert!(
            !prompted.load(Ordering::SeqCst),
            "guards must not consume prompt slot"
        );

        assert!(should_prompt_missing_env(false, false, &prompted));
        assert!(!should_prompt_missing_env(false, false, &prompted));

        prompted.store(false, Ordering::SeqCst);
        assert!(should_prompt_missing_env(false, false, &prompted));
    }
}
