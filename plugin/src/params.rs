//! AE parameter definitions (stable disk IDs 1..=12, `TOTAL_PARAMS = 13`)
//! strictly conforming to `protocol.md` section 5.1.

use std::ffi::CStr;

use after_effects_sys as ae;

use crate::i18n::{Lang, ParamStrings};

pub const PARAM_OPEN_STUDIO: i32 = 1;
pub const PARAM_REFRESH: i32 = 2;
pub const PARAM_OUTPUT_MODE: i32 = 3;
pub const PARAM_MASK_SOURCE: i32 = 4;
pub const PARAM_OBJECT_ID: i32 = 5;
pub const PARAM_FEATHER: i32 = 6;
pub const PARAM_CHOKE: i32 = 7;
pub const PARAM_EDGE_CONTRAST: i32 = 8;
pub const PARAM_INVERT: i32 = 9;
pub const PARAM_OVERLAY_OPACITY: i32 = 10;
pub const PARAM_FRAME_OFFSET: i32 = 11;
pub const PARAM_HELP_MODELS: i32 = 12;

pub const TOTAL_PARAMS: i32 = 13; // param 0 (input layer) + 1..=12

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputMode {
    Cutout,
    AlphaMatte,
    OverlayPreview,
    ObjectRemoval,
}

impl OutputMode {
    pub fn from_popup(v: i32) -> Self {
        match v {
            2 => Self::AlphaMatte,
            3 => Self::OverlayPreview,
            4 => Self::ObjectRemoval,
            _ => Self::Cutout,
        }
    }

    pub fn is_removal(self) -> bool {
        self == Self::ObjectRemoval
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaskSource {
    Auto,
    MattingOnly,
    SegmentationOnly,
}

impl MaskSource {
    pub fn from_popup(v: i32) -> Self {
        match v {
            2 => Self::MattingOnly,
            3 => Self::SegmentationOnly,
            _ => Self::Auto,
        }
    }

    pub fn cache_tag(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::MattingOnly => 1,
            Self::SegmentationOnly => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub output_mode: OutputMode,
    pub mask_source: MaskSource,
    pub object_id: i32,
    pub feather_px: f32,
    pub choke_px: f32,
    pub edge_contrast: f32,
    pub invert: bool,
    pub overlay_opacity: f32,
    pub frame_offset: i32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            output_mode: OutputMode::Cutout,
            mask_source: MaskSource::Auto,
            object_id: -1,
            feather_px: 0.0,
            choke_px: 0.0,
            edge_contrast: 1.0,
            invert: false,
            overlay_opacity: 50.0,
            frame_offset: 0,
        }
    }
}

fn set_name(dst: &mut [ae::A_char; 32], name: &str) {
    let bytes = name.as_bytes();
    debug_assert!(
        bytes.len() <= 31,
        "param name `{name}` exceeds 31 UTF-8 bytes"
    );
    let n = bytes.len().min(31);
    for (i, &b) in bytes[..n].iter().enumerate() {
        dst[i] = b as ae::A_char;
    }
    dst[n] = 0;
}

unsafe fn add_popup(
    in_data: &ae::PF_InData,
    id: i32,
    name: &str,
    num_choices: i16,
    default_1based: i16,
    choices: &'static CStr,
    flags: ae::PF_ParamFlags,
) -> ae::PF_Err {
    // SAFETY: Caller guarantees valid in_data with add_param during PARAMS_SETUP.
    unsafe {
        let mut def: ae::PF_ParamDef = std::mem::zeroed();
        def.uu.id = id;
        def.param_type = ae::PF_Param_POPUP as _;
        set_name(&mut def.name_do_not_use_directly, name);
        def.flags = flags;
        def.u.pd.num_choices = num_choices;
        def.u.pd.dephault = default_1based;
        def.u.pd.value = default_1based as _;
        def.u.pd.u.namesptr = choices.as_ptr();
        in_data.inter.add_param.expect("add_param")(in_data.effect_ref, -1, &mut def)
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn add_int_slider(
    in_data: &ae::PF_InData,
    id: i32,
    name: &str,
    valid_min: i32,
    valid_max: i32,
    slider_min: i32,
    slider_max: i32,
    default: i32,
    flags: ae::PF_ParamFlags,
) -> ae::PF_Err {
    // SAFETY: Caller guarantees valid in_data during PARAMS_SETUP.
    unsafe {
        let mut def: ae::PF_ParamDef = std::mem::zeroed();
        def.uu.id = id;
        def.param_type = ae::PF_Param_SLIDER as _;
        set_name(&mut def.name_do_not_use_directly, name);
        def.flags = flags;
        def.u.sd.valid_min = valid_min;
        def.u.sd.valid_max = valid_max;
        def.u.sd.slider_min = slider_min;
        def.u.sd.slider_max = slider_max;
        def.u.sd.dephault = default;
        def.u.sd.value = default;
        in_data.inter.add_param.expect("add_param")(in_data.effect_ref, -1, &mut def)
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn add_float_slider(
    in_data: &ae::PF_InData,
    id: i32,
    name: &str,
    valid_min: f32,
    valid_max: f32,
    slider_min: f32,
    slider_max: f32,
    default: f32,
    precision: i16,
    flags: ae::PF_ParamFlags,
) -> ae::PF_Err {
    // SAFETY: Caller guarantees valid in_data during PARAMS_SETUP.
    unsafe {
        let mut def: ae::PF_ParamDef = std::mem::zeroed();
        def.uu.id = id;
        def.param_type = ae::PF_Param_FLOAT_SLIDER as _;
        set_name(&mut def.name_do_not_use_directly, name);
        def.flags = flags;
        def.u.fs_d.valid_min = valid_min;
        def.u.fs_d.valid_max = valid_max;
        def.u.fs_d.slider_min = slider_min;
        def.u.fs_d.slider_max = slider_max;
        def.u.fs_d.dephault = default;
        def.u.fs_d.value = f64::from(default);
        def.u.fs_d.precision = precision;
        def.u.fs_d.display_flags = ae::PF_ValueDisplayFlag_NONE as _;
        def.u.fs_d.fs_flags = ae::PF_FSliderFlag_NONE as _;
        def.u.fs_d.curve_tolerance = 0.0;
        in_data.inter.add_param.expect("add_param")(in_data.effect_ref, -1, &mut def)
    }
}

unsafe fn add_checkbox(
    in_data: &ae::PF_InData,
    id: i32,
    name: &str,
    label: &'static CStr,
    default: bool,
    flags: ae::PF_ParamFlags,
) -> ae::PF_Err {
    // SAFETY: Caller guarantees valid in_data during PARAMS_SETUP.
    unsafe {
        let mut def: ae::PF_ParamDef = std::mem::zeroed();
        def.uu.id = id;
        def.param_type = ae::PF_Param_CHECKBOX as _;
        set_name(&mut def.name_do_not_use_directly, name);
        def.flags = flags;
        def.u.bd.dephault = default as ae::PF_Boolean;
        def.u.bd.value = i32::from(default);
        def.u.bd.u.nameptr = label.as_ptr();
        in_data.inter.add_param.expect("add_param")(in_data.effect_ref, -1, &mut def)
    }
}

unsafe fn add_button(
    in_data: &ae::PF_InData,
    id: i32,
    name: &str,
    label: &'static CStr,
) -> ae::PF_Err {
    // SAFETY: Caller guarantees valid in_data during PARAMS_SETUP.
    unsafe {
        let mut def: ae::PF_ParamDef = std::mem::zeroed();
        def.uu.id = id;
        def.param_type = ae::PF_Param_BUTTON as _;
        set_name(&mut def.name_do_not_use_directly, name);
        def.flags = (ae::PF_ParamFlag_SUPERVISE | ae::PF_ParamFlag_CANNOT_TIME_VARY) as _;
        def.u.button_d.u.namesptr = label.as_ptr();
        in_data.inter.add_param.expect("add_param")(in_data.effect_ref, -1, &mut def)
    }
}

/// # Safety
/// Must be called only during `PF_Cmd_PARAMS_SETUP` with valid pointers.
pub unsafe fn setup_params(
    in_data: &ae::PF_InData,
    out_data: &mut ae::PF_OutData,
    lang: Lang,
) -> ae::PF_Err {
    let s = ParamStrings::for_lang(lang);
    let no_tv = ae::PF_ParamFlag_CANNOT_TIME_VARY as ae::PF_ParamFlags;
    // SAFETY: All calls forward directly to the host's add_param callback.
    unsafe {
        macro_rules! check {
            ($expr:expr) => {{
                let err = $expr;
                if err != ae::PF_Err_NONE as ae::PF_Err {
                    return err;
                }
            }};
        }
        check!(add_button(
            in_data,
            PARAM_OPEN_STUDIO,
            s.open_studio_name,
            s.open_studio_label,
        ));
        check!(add_button(
            in_data,
            PARAM_REFRESH,
            s.refresh_name,
            s.refresh_label,
        ));
        check!(add_popup(
            in_data,
            PARAM_OUTPUT_MODE,
            s.output_mode_name,
            4,
            1,
            s.output_mode_choices,
            no_tv,
        ));
        check!(add_popup(
            in_data,
            PARAM_MASK_SOURCE,
            s.mask_source_name,
            3,
            1,
            s.mask_source_choices,
            no_tv,
        ));
        check!(add_int_slider(
            in_data,
            PARAM_OBJECT_ID,
            s.object_id_name,
            -1,
            15,
            -1,
            15,
            -1,
            no_tv,
        ));
        check!(add_float_slider(
            in_data,
            PARAM_FEATHER,
            s.feather_name,
            0.0,
            100.0,
            0.0,
            30.0,
            0.0,
            1,
            0,
        ));
        check!(add_float_slider(
            in_data,
            PARAM_CHOKE,
            s.choke_name,
            -50.0,
            50.0,
            -20.0,
            20.0,
            0.0,
            1,
            0,
        ));
        check!(add_float_slider(
            in_data,
            PARAM_EDGE_CONTRAST,
            s.edge_contrast_name,
            0.1,
            5.0,
            0.2,
            3.0,
            1.0,
            2,
            0,
        ));
        check!(add_checkbox(
            in_data,
            PARAM_INVERT,
            s.invert_name,
            s.invert_label,
            false,
            0,
        ));
        check!(add_float_slider(
            in_data,
            PARAM_OVERLAY_OPACITY,
            s.overlay_opacity_name,
            0.0,
            100.0,
            0.0,
            100.0,
            50.0,
            0,
            0,
        ));
        check!(add_int_slider(
            in_data,
            PARAM_FRAME_OFFSET,
            s.frame_offset_name,
            -10000,
            10000,
            -100,
            100,
            0,
            no_tv,
        ));
        check!(add_button(
            in_data,
            PARAM_HELP_MODELS,
            s.help_models_name,
            s.help_models_label,
        ));
        out_data.num_params = TOTAL_PARAMS;
        ae::PF_Err_NONE as ae::PF_Err
    }
}

/// Checks out all parameters via `in_data.inter.checkout_param`.
///
/// # Safety
/// Caller must pass a valid `in_data` inside a render command.
pub unsafe fn checkout_all_params(in_data: &ae::PF_InData) -> Params {
    let mut p = Params::default();
    let (Some(checkout), Some(checkin)) =
        (in_data.inter.checkout_param, in_data.inter.checkin_param)
    else {
        return p;
    };
    let read_one = |idx: i32, apply: &mut dyn FnMut(&ae::PF_ParamDef)| {
        // SAFETY: Valid host checkout/checkin pair on a zero-initialized PF_ParamDef.
        unsafe {
            let mut def: ae::PF_ParamDef = std::mem::zeroed();
            let err = checkout(
                in_data.effect_ref,
                idx,
                in_data.current_time,
                in_data.time_step,
                in_data.time_scale,
                &mut def,
            );
            if err == ae::PF_Err_NONE as ae::PF_Err {
                apply(&def);
                let _ = checkin(in_data.effect_ref, &mut def);
            }
        }
    };
    // SAFETY: Union variant matches the param type registered at each index.
    unsafe {
        read_one(PARAM_OUTPUT_MODE, &mut |d| {
            p.output_mode = OutputMode::from_popup(d.u.pd.value);
        });
        read_one(PARAM_MASK_SOURCE, &mut |d| {
            p.mask_source = MaskSource::from_popup(d.u.pd.value);
        });
        read_one(PARAM_OBJECT_ID, &mut |d| {
            p.object_id = d.u.sd.value.clamp(-1, 15);
        });
        read_one(PARAM_FEATHER, &mut |d| {
            p.feather_px = (d.u.fs_d.value as f32).clamp(0.0, 100.0);
        });
        read_one(PARAM_CHOKE, &mut |d| {
            p.choke_px = (d.u.fs_d.value as f32).clamp(-50.0, 50.0);
        });
        read_one(PARAM_EDGE_CONTRAST, &mut |d| {
            p.edge_contrast = (d.u.fs_d.value as f32).clamp(0.1, 5.0);
        });
        read_one(PARAM_INVERT, &mut |d| p.invert = d.u.bd.value != 0);
        read_one(PARAM_OVERLAY_OPACITY, &mut |d| {
            p.overlay_opacity = (d.u.fs_d.value as f32).clamp(0.0, 100.0);
        });
        read_one(PARAM_FRAME_OFFSET, &mut |d| {
            p.frame_offset = d.u.sd.value.clamp(-10000, 10000);
        });
    }
    p
}

/// Reads parameters from a populated `PF_ParamList` (used in legacy `PF_Cmd_RENDER`).
///
/// # Safety
/// `params` must hold at least `TOTAL_PARAMS` valid non-null entries.
pub unsafe fn read_params_from_list(params: ae::PF_ParamList) -> Params {
    let mut p = Params::default();
    if params.is_null() {
        return p;
    }
    // SAFETY: Caller guarantees valid param list populated by host on PF_Cmd_RENDER.
    unsafe {
        let get = |idx: i32| -> Option<&ae::PF_ParamDef> {
            let ptr = *params.offset(idx as isize);
            ptr.as_ref()
        };
        if let Some(d) = get(PARAM_OUTPUT_MODE) {
            p.output_mode = OutputMode::from_popup(d.u.pd.value);
        }
        if let Some(d) = get(PARAM_MASK_SOURCE) {
            p.mask_source = MaskSource::from_popup(d.u.pd.value);
        }
        if let Some(d) = get(PARAM_OBJECT_ID) {
            p.object_id = d.u.sd.value.clamp(-1, 15);
        }
        if let Some(d) = get(PARAM_FEATHER) {
            p.feather_px = (d.u.fs_d.value as f32).clamp(0.0, 100.0);
        }
        if let Some(d) = get(PARAM_CHOKE) {
            p.choke_px = (d.u.fs_d.value as f32).clamp(-50.0, 50.0);
        }
        if let Some(d) = get(PARAM_EDGE_CONTRAST) {
            p.edge_contrast = (d.u.fs_d.value as f32).clamp(0.1, 5.0);
        }
        if let Some(d) = get(PARAM_INVERT) {
            p.invert = d.u.bd.value != 0;
        }
        if let Some(d) = get(PARAM_OVERLAY_OPACITY) {
            p.overlay_opacity = (d.u.fs_d.value as f32).clamp(0.0, 100.0);
        }
        if let Some(d) = get(PARAM_FRAME_OFFSET) {
            p.frame_offset = d.u.sd.value.clamp(-10000, 10000);
        }
    }
    p
}
