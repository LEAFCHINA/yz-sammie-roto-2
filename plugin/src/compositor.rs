//! Pure-Rust matte refinement & 8/16/32f HDR straight-ARGB compositor.
//! Strictly conforms to `protocol.md` section 5.2:
//! - Choke / Grow: separable monotonic-deque dilation/erosion with fractional blend.
//! - Feather: 3-pass separable O(1) running-sum box blur approximating Gaussian.
//! - Edge Contrast & Invert Matte.
//! - Cutout (unclamped HDR RGB in 32f!), Alpha Matte, Overlay Preview,
//!   Inverted Cutout (`Cutout` + `invert`), Object Removal (`srgb_to_linear` in 32f),
//!   and Source Pass-Through.

use std::collections::VecDeque;

use crate::params::{OutputMode, Params};

const AE_16BIT_MAX: f32 = 32768.0;
const OVERLAY_TINT: [f32; 3] = [1.0, 0.12, 0.18];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitDepth {
    Eight,
    Sixteen,
    Float32,
}

impl BitDepth {
    pub fn from_smart_bitdepth(bits: i16) -> Self {
        match bits {
            16 => Self::Sixteen,
            32 => Self::Float32,
            _ => Self::Eight,
        }
    }

    pub fn from_world_flags(world_flags: i32) -> Self {
        // Matches bae-aex-runner/src/host.rs:
        // ARGB128 sets PF_WorldFlag_RESERVED1 (33554432), ARGB64 sets PF_WorldFlag_DEEP (1).
        const RESERVED1: i32 = 33_554_432;
        const DEEP: i32 = 1;
        if world_flags & RESERVED1 != 0 {
            Self::Float32
        } else if world_flags & DEEP != 0 {
            Self::Sixteen
        } else {
            Self::Eight
        }
    }

    pub fn bpp(self) -> usize {
        match self {
            Self::Eight => 4,
            Self::Sixteen => 8,
            Self::Float32 => 16,
        }
    }
}

#[inline]
pub fn srgb_to_linear(c: f32) -> f32 {
    if !c.is_finite() || c <= 0.0 {
        return 0.0;
    }
    if c >= 1.0 {
        return 1.0;
    }
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

// ---------------------------------------------------------------------------
// Separable O(N) monotonic-deque morphology (Choke / Grow)
// ---------------------------------------------------------------------------

fn morph_1d_line(
    line: &[f32],
    out: &mut [f32],
    radius: usize,
    dilate: bool,
    dq: &mut VecDeque<usize>,
) {
    let n = line.len();
    if n == 0 {
        return;
    }
    if radius == 0 {
        out.copy_from_slice(line);
        return;
    }
    dq.clear();
    let r = radius as isize;
    // Clamp-to-edge sliding window [i - r, i + r] over [0, n - 1].
    let mut right_pushed = 0usize;
    let init_end = radius.min(n - 1);
    while right_pushed <= init_end {
        let v = line[right_pushed];
        while let Some(&back) = dq.back() {
            let pop = if dilate {
                line[back] <= v
            } else {
                line[back] >= v
            };
            if pop {
                dq.pop_back();
            } else {
                break;
            }
        }
        dq.push_back(right_pushed);
        right_pushed += 1;
    }
    for (i, dst) in out.iter_mut().enumerate() {
        let target_right = (i + radius).min(n - 1);
        while right_pushed <= target_right {
            let v = line[right_pushed];
            while let Some(&back) = dq.back() {
                let pop = if dilate {
                    line[back] <= v
                } else {
                    line[back] >= v
                };
                if pop {
                    dq.pop_back();
                } else {
                    break;
                }
            }
            dq.push_back(right_pushed);
            right_pushed += 1;
        }
        let min_idx = (i as isize - r).max(0) as usize;
        while let Some(&front) = dq.front() {
            if front < min_idx {
                dq.pop_front();
            } else {
                break;
            }
        }
        *dst = line[*dq.front().unwrap()];
    }
}

fn morph_2d(src: &[f32], width: usize, height: usize, radius: usize, dilate: bool) -> Vec<f32> {
    if radius == 0 || width == 0 || height == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![0.0f32; width * height];
    let mut dst = vec![0.0f32; width * height];
    let mut dq = VecDeque::with_capacity(radius * 2 + 2);
    for y in 0..height {
        let start = y * width;
        morph_1d_line(
            &src[start..start + width],
            &mut tmp[start..start + width],
            radius,
            dilate,
            &mut dq,
        );
    }
    let mut col_in = vec![0.0f32; height];
    let mut col_out = vec![0.0f32; height];
    for x in 0..width {
        for y in 0..height {
            col_in[y] = tmp[y * width + x];
        }
        morph_1d_line(&col_in, &mut col_out, radius, dilate, &mut dq);
        for y in 0..height {
            dst[y * width + x] = col_out[y];
        }
    }
    dst
}

pub fn apply_choke_grow(mask: &[f32], width: usize, height: usize, choke_px: f32) -> Vec<f32> {
    let mag = choke_px.abs();
    if !choke_px.is_finite() || mag <= 0.01 || width == 0 || height == 0 {
        return mask.to_vec();
    }
    let dilate = choke_px > 0.0;
    let r = mag.floor() as usize;
    let frac = mag - r as f32;
    let base = morph_2d(mask, width, height, r, dilate);
    if frac <= 0.01 {
        return base;
    }
    let next = morph_2d(mask, width, height, r + 1, dilate);
    base.iter()
        .zip(next.iter())
        .map(|(&a, &b)| (a + (b - a) * frac).clamp(0.0, 1.0))
        .collect()
}

// ---------------------------------------------------------------------------
// 3-pass separable O(1) running-sum box blur (Gaussian approximation)
// ---------------------------------------------------------------------------

fn box_blur_1d_line(src: &[f32], dst: &mut [f32], radius: usize) {
    let n = src.len();
    if n == 0 {
        return;
    }
    if radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let r = radius as isize;
    let inv_w = 1.0 / ((radius * 2 + 1) as f32);
    let mut sum = 0.0f32;
    for k in -r..=r {
        let idx = k.clamp(0, (n - 1) as isize) as usize;
        sum += src[idx];
    }
    for (i, out) in dst.iter_mut().enumerate() {
        *out = sum * inv_w;
        let out_idx = (i as isize - r).clamp(0, (n - 1) as isize) as usize;
        let in_idx = (i as isize + r + 1).clamp(0, (n - 1) as isize) as usize;
        sum += src[in_idx] - src[out_idx];
    }
}

fn box_blur_2d_3pass(src: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    if radius == 0 || width == 0 || height == 0 {
        return src.to_vec();
    }
    let mut cur = src.to_vec();
    let mut tmp = vec![0.0f32; width * height];
    let mut col_in = vec![0.0f32; height];
    let mut col_out = vec![0.0f32; height];
    for _ in 0..3 {
        for y in 0..height {
            let start = y * width;
            box_blur_1d_line(
                &cur[start..start + width],
                &mut tmp[start..start + width],
                radius,
            );
        }
        for x in 0..width {
            for y in 0..height {
                col_in[y] = tmp[y * width + x];
            }
            box_blur_1d_line(&col_in, &mut col_out, radius);
            for y in 0..height {
                cur[y * width + x] = col_out[y];
            }
        }
    }
    for v in &mut cur {
        *v = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    cur
}

pub fn apply_feather(mask: &[f32], width: usize, height: usize, feather_px: f32) -> Vec<f32> {
    if !feather_px.is_finite() || feather_px <= 0.01 || width == 0 || height == 0 {
        return mask.to_vec();
    }
    let scaled = (feather_px * 0.5).max(0.0);
    let r0 = scaled.floor() as usize;
    let frac = scaled - r0 as f32;
    let base = if r0 == 0 {
        mask.to_vec()
    } else {
        box_blur_2d_3pass(mask, width, height, r0)
    };
    if frac <= 0.01 {
        return base;
    }
    let next = box_blur_2d_3pass(mask, width, height, r0 + 1);
    base.iter()
        .zip(next.iter())
        .map(|(&a, &b)| (a + (b - a) * frac).clamp(0.0, 1.0))
        .collect()
}

/// Applies the full matte refinement chain in `protocol.md` section 5.2 order:
/// Choke/Grow -> Feather -> Edge Contrast -> Invert.
pub fn refine_mask(raw: &[f32], width: u32, height: u32, params: &Params) -> Vec<f32> {
    let w = width as usize;
    let h = height as usize;
    let mut m = apply_choke_grow(raw, w, h, params.choke_px);
    if params.feather_px.is_finite() && params.feather_px > 0.01 {
        m = apply_feather(&m, w, h, params.feather_px);
    }
    let contrast = params.edge_contrast;
    let apply_contrast = contrast.is_finite() && (contrast - 1.0).abs() > 1e-4;
    if apply_contrast || params.invert {
        for v in &mut m {
            let mut x = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            };
            if apply_contrast {
                x = ((x - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
            }
            if params.invert {
                x = 1.0 - x;
            }
            *v = x;
        }
    }
    m
}

// ---------------------------------------------------------------------------
// Straight ARGB Compositing (8bpc, 16bpc 0..=32768, 32f unclamped HDR)
// ---------------------------------------------------------------------------

/// Writes composited mask output (`Cutout`, `AlphaMatte`, `OverlayPreview`)
/// aligned by ROI origins and supporting padded or negative `rowbytes`.
///
/// # Safety
/// Buffers must be valid for their declared extents, rowbytes, and `depth`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn composite_mask_output(
    mask: &[f32],
    mask_w: u32,
    mask_h: u32,
    params: &Params,
    depth: BitDepth,
    in_data: *const u8,
    in_rowbytes: isize,
    in_origin: [i32; 2],
    out_data: *mut u8,
    out_rowbytes: isize,
    out_origin: [i32; 2],
    out_width: u32,
    out_height: u32,
) {
    let overlay_op = (params.overlay_opacity / 100.0).clamp(0.0, 1.0);
    let mw = mask_w as usize;
    let bpp = depth.bpp();

    for y in 0..out_height as usize {
        let out_row = unsafe { out_data.offset(y as isize * out_rowbytes) };
        let src_y = out_origin[1] + y as i32 - in_origin[1];
        let y_ok = !in_data.is_null() && src_y >= 0 && (src_y as u32) < mask_h;
        if !y_ok {
            unsafe { std::ptr::write_bytes(out_row, 0, out_width as usize * bpp) };
            continue;
        }
        let in_row = unsafe { in_data.offset(src_y as isize * in_rowbytes) };
        let m_row = src_y as usize * mw;

        for x in 0..out_width as usize {
            let src_x = out_origin[0] + x as i32 - in_origin[0];
            if src_x < 0 || (src_x as u32) >= mask_w {
                unsafe { std::ptr::write_bytes(out_row.add(x * bpp), 0, bpp) };
                continue;
            }
            let sx = src_x as usize;
            let raw_m = mask[m_row + sx];
            let m = if raw_m.is_finite() {
                raw_m.clamp(0.0, 1.0)
            } else {
                0.0
            };

            match depth {
                BitDepth::Eight => {
                    let ipx = unsafe { in_row.add(sx * 4) };
                    let opx = unsafe { out_row.add(x * 4) };
                    let in_a = unsafe { *ipx };
                    let in_r = unsafe { *ipx.add(1) };
                    let in_g = unsafe { *ipx.add(2) };
                    let in_b = unsafe { *ipx.add(3) };
                    match params.output_mode {
                        OutputMode::Cutout | OutputMode::ObjectRemoval => {
                            let out_a = (f32::from(in_a) * m + 0.5).clamp(0.0, 255.0) as u8;
                            unsafe {
                                *opx = out_a;
                                *opx.add(1) = in_r;
                                *opx.add(2) = in_g;
                                *opx.add(3) = in_b;
                            }
                        }
                        OutputMode::AlphaMatte => {
                            let g = (m * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                            unsafe {
                                *opx = 255;
                                *opx.add(1) = g;
                                *opx.add(2) = g;
                                *opx.add(3) = g;
                            }
                        }
                        OutputMode::OverlayPreview => {
                            let blend = m * overlay_op;
                            let inv = 1.0 - blend;
                            let r = (f32::from(in_r) / 255.0) * inv + OVERLAY_TINT[0] * blend;
                            let g = (f32::from(in_g) / 255.0) * inv + OVERLAY_TINT[1] * blend;
                            let b = (f32::from(in_b) / 255.0) * inv + OVERLAY_TINT[2] * blend;
                            unsafe {
                                *opx = in_a;
                                *opx.add(1) = (r * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                                *opx.add(2) = (g * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                                *opx.add(3) = (b * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                            }
                        }
                    }
                }
                BitDepth::Sixteen => {
                    let ipx = unsafe { in_row.add(sx * 8).cast::<u16>() };
                    let opx = unsafe { out_row.add(x * 8).cast::<u16>() };
                    let in_a = unsafe { *ipx };
                    let in_r = unsafe { *ipx.add(1) };
                    let in_g = unsafe { *ipx.add(2) };
                    let in_b = unsafe { *ipx.add(3) };
                    match params.output_mode {
                        OutputMode::Cutout | OutputMode::ObjectRemoval => {
                            let out_a = (f32::from(in_a) * m + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                            unsafe {
                                *opx = out_a;
                                *opx.add(1) = in_r;
                                *opx.add(2) = in_g;
                                *opx.add(3) = in_b;
                            }
                        }
                        OutputMode::AlphaMatte => {
                            let g = (m * AE_16BIT_MAX + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                            unsafe {
                                *opx = 32768;
                                *opx.add(1) = g;
                                *opx.add(2) = g;
                                *opx.add(3) = g;
                            }
                        }
                        OutputMode::OverlayPreview => {
                            let blend = m * overlay_op;
                            let inv = 1.0 - blend;
                            let r =
                                (f32::from(in_r) / AE_16BIT_MAX) * inv + OVERLAY_TINT[0] * blend;
                            let g =
                                (f32::from(in_g) / AE_16BIT_MAX) * inv + OVERLAY_TINT[1] * blend;
                            let b =
                                (f32::from(in_b) / AE_16BIT_MAX) * inv + OVERLAY_TINT[2] * blend;
                            unsafe {
                                *opx = in_a;
                                *opx.add(1) =
                                    (r * AE_16BIT_MAX + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                                *opx.add(2) =
                                    (g * AE_16BIT_MAX + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                                *opx.add(3) =
                                    (b * AE_16BIT_MAX + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                            }
                        }
                    }
                }
                BitDepth::Float32 => {
                    let ipx = unsafe { in_row.add(sx * 16).cast::<f32>() };
                    let opx = unsafe { out_row.add(x * 16).cast::<f32>() };
                    let in_a = unsafe { *ipx };
                    let in_r = unsafe { *ipx.add(1) };
                    let in_g = unsafe { *ipx.add(2) };
                    let in_b = unsafe { *ipx.add(3) };
                    match params.output_mode {
                        OutputMode::Cutout | OutputMode::ObjectRemoval => {
                            // Preserve unclamped HDR RGB bit-exactly!
                            let a_clean = if in_a.is_finite() { in_a } else { 0.0 };
                            unsafe {
                                *opx = a_clean * m;
                                *opx.add(1) = in_r;
                                *opx.add(2) = in_g;
                                *opx.add(3) = in_b;
                            }
                        }
                        OutputMode::AlphaMatte => unsafe {
                            *opx = 1.0;
                            *opx.add(1) = m;
                            *opx.add(2) = m;
                            *opx.add(3) = m;
                        },
                        OutputMode::OverlayPreview => {
                            let blend = m * overlay_op;
                            let inv = 1.0 - blend;
                            // Preserve unclamped HDR RGB while blending overlay tint.
                            unsafe {
                                *opx = in_a;
                                *opx.add(1) = in_r * inv + OVERLAY_TINT[0] * blend;
                                *opx.add(2) = in_g * inv + OVERLAY_TINT[1] * blend;
                                *opx.add(3) = in_b * inv + OVERLAY_TINT[2] * blend;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Writes Object Removal sRGB RGB output (converted via `srgb_to_linear` in 32f),
/// preserving original input alpha.
///
/// # Safety
/// Buffers must be valid for their declared extents, rowbytes, and `depth`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn composite_removal_output(
    removal_rgb: &[f32],
    width: u32,
    height: u32,
    depth: BitDepth,
    in_data: *const u8,
    in_rowbytes: isize,
    in_origin: [i32; 2],
    out_data: *mut u8,
    out_rowbytes: isize,
    out_origin: [i32; 2],
    out_width: u32,
    out_height: u32,
) {
    let w = width as usize;
    let bpp = depth.bpp();
    for y in 0..out_height as usize {
        let out_row = unsafe { out_data.offset(y as isize * out_rowbytes) };
        let src_y = out_origin[1] + y as i32 - in_origin[1];
        let y_ok = !in_data.is_null() && src_y >= 0 && (src_y as u32) < height;
        if !y_ok {
            unsafe { std::ptr::write_bytes(out_row, 0, out_width as usize * bpp) };
            continue;
        }
        let in_row = unsafe { in_data.offset(src_y as isize * in_rowbytes) };
        let r_row = src_y as usize * w * 3;
        for x in 0..out_width as usize {
            let src_x = out_origin[0] + x as i32 - in_origin[0];
            if src_x < 0 || (src_x as u32) >= width {
                unsafe { std::ptr::write_bytes(out_row.add(x * bpp), 0, bpp) };
                continue;
            }
            let sx = src_x as usize;
            let idx = r_row + sx * 3;
            let rr = removal_rgb[idx];
            let rg = removal_rgb[idx + 1];
            let rb = removal_rgb[idx + 2];
            match depth {
                BitDepth::Eight => {
                    let in_a = unsafe { *in_row.add(sx * 4) };
                    let opx = unsafe { out_row.add(x * 4) };
                    unsafe {
                        *opx = in_a;
                        *opx.add(1) = (rr * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                        *opx.add(2) = (rg * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                        *opx.add(3) = (rb * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    }
                }
                BitDepth::Sixteen => {
                    let in_a = unsafe { *in_row.add(sx * 8).cast::<u16>() };
                    let opx = unsafe { out_row.add(x * 8).cast::<u16>() };
                    unsafe {
                        *opx = in_a;
                        *opx.add(1) = (rr * AE_16BIT_MAX + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                        *opx.add(2) = (rg * AE_16BIT_MAX + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                        *opx.add(3) = (rb * AE_16BIT_MAX + 0.5).clamp(0.0, AE_16BIT_MAX) as u16;
                    }
                }
                BitDepth::Float32 => {
                    let in_a = unsafe { *in_row.add(sx * 16).cast::<f32>() };
                    let opx = unsafe { out_row.add(x * 16).cast::<f32>() };
                    unsafe {
                        *opx = if in_a.is_finite() { in_a } else { 0.0 };
                        *opx.add(1) = srgb_to_linear(rr);
                        *opx.add(2) = srgb_to_linear(rg);
                        *opx.add(3) = srgb_to_linear(rb);
                    }
                }
            }
        }
    }
}

/// Copies source pixels straight through to output cleanly.
///
/// # Safety
/// Buffers must be valid for their declared extents, rowbytes, and `depth`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn copy_passthrough(
    in_data: *const u8,
    in_rowbytes: isize,
    in_width: u32,
    in_height: u32,
    in_origin: [i32; 2],
    out_data: *mut u8,
    out_rowbytes: isize,
    out_width: u32,
    out_height: u32,
    out_origin: [i32; 2],
    depth: BitDepth,
) {
    let bpp = depth.bpp();
    for y in 0..out_height as usize {
        let out_row = unsafe { out_data.offset(y as isize * out_rowbytes) };
        let src_y = out_origin[1] + y as i32 - in_origin[1];
        if in_data.is_null() || src_y < 0 || (src_y as u32) >= in_height {
            unsafe { std::ptr::write_bytes(out_row, 0, out_width as usize * bpp) };
            continue;
        }
        let in_row = unsafe { in_data.offset(src_y as isize * in_rowbytes) };
        for x in 0..out_width as usize {
            let src_x = out_origin[0] + x as i32 - in_origin[0];
            unsafe {
                let dst_px = out_row.add(x * bpp);
                if src_x >= 0 && (src_x as u32) < in_width {
                    std::ptr::copy_nonoverlapping(in_row.add(src_x as usize * bpp), dst_px, bpp);
                } else {
                    std::ptr::write_bytes(dst_px, 0, bpp);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_to_linear_endpoints_and_mid() {
        assert_eq!(srgb_to_linear(-0.1), 0.0);
        assert_eq!(srgb_to_linear(f32::NAN), 0.0);
        assert_eq!(srgb_to_linear(0.0), 0.0);
        assert_eq!(srgb_to_linear(1.0), 1.0);
        assert_eq!(srgb_to_linear(2.0), 1.0);
        assert!((srgb_to_linear(0.5) - 0.214_041).abs() < 1e-4);
        assert!((srgb_to_linear(0.02) - 0.02 / 12.92).abs() < 1e-6);
    }

    #[test]
    fn choke_grow_dilates_and_erodes_with_fractional_blend() {
        let mut m = vec![0.0f32; 25];
        m[12] = 1.0; // center of 5x5
        let grown = apply_choke_grow(&m, 5, 5, 1.0);
        assert_eq!(grown[12], 1.0);
        assert_eq!(grown[6], 1.0);
        assert_eq!(grown[0], 0.0);

        let half = apply_choke_grow(&m, 5, 5, 0.5);
        assert!((half[6] - 0.5).abs() < 1e-5);
        assert_eq!(half[12], 1.0);

        let full = vec![1.0f32; 25];
        let mut hole = full.clone();
        hole[12] = 0.0;
        let choked = apply_choke_grow(&hole, 5, 5, -1.0);
        assert_eq!(choked[6], 0.0);
        assert_eq!(choked[0], 1.0);
    }

    #[test]
    fn feather_contrast_and_invert_pipeline() {
        let mut m = vec![0.0f32; 15 * 15];
        for y in 4..11 {
            for x in 4..11 {
                m[y * 15 + x] = 1.0;
            }
        }
        let p = Params {
            feather_px: 2.0,
            edge_contrast: 2.0,
            invert: false,
            ..Params::default()
        };
        let out = refine_mask(&m, 15, 15, &p);
        let center = out[7 * 15 + 7];
        let edge = out[7 * 15 + 4];
        let corner = out[0];
        assert!(center > 0.95, "center={center}");
        assert!(edge > 0.05 && edge < 0.95, "edge={edge}");
        assert!(center > edge && edge > corner);
        assert!(corner < 0.01, "corner={corner}");

        let p_inv = Params { invert: true, ..p };
        let out_inv = refine_mask(&m, 15, 15, &p_inv);
        for (a, b) in out.iter().zip(out_inv.iter()) {
            assert!((a + b - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn composite_cutout_and_inverted_cutout_preserve_unclamped_32f_hdr() {
        let src: [f32; 8] = [
            0.8, 3.5, -0.25, 1.2, // pixel 0: HDR R=3.5, negative B=-0.25
            1.0, 2.0, 0.5, 0.25, // pixel 1
        ];
        let mask = [0.5f32, 0.0];
        let mut out = [0.0f32; 8];
        unsafe {
            composite_mask_output(
                &mask,
                2,
                1,
                &Params::default(),
                BitDepth::Float32,
                src.as_ptr().cast(),
                32,
                [0, 0],
                out.as_mut_ptr().cast(),
                32,
                [0, 0],
                2,
                1,
            );
        }
        // Cutout: bit-exact unclamped RGB, alpha *= mask.
        assert!((out[0] - 0.4).abs() < 1e-6);
        assert_eq!(out[1], 3.5);
        assert_eq!(out[2], -0.25);
        assert_eq!(out[3], 1.2);
        assert_eq!(out[4], 0.0);
        assert_eq!(out[5], 2.0);

        // Inverted Cutout: Invert Matte = true.
        let p_inv = Params {
            invert: true,
            ..Params::default()
        };
        let refined = refine_mask(&mask, 2, 1, &p_inv);
        unsafe {
            composite_mask_output(
                &refined,
                2,
                1,
                &p_inv,
                BitDepth::Float32,
                src.as_ptr().cast(),
                32,
                [0, 0],
                out.as_mut_ptr().cast(),
                32,
                [0, 0],
                2,
                1,
            );
        }
        assert!((out[0] - 0.4).abs() < 1e-6);
        assert!((out[4] - 1.0).abs() < 1e-6);
        assert_eq!(out[1], 3.5);
    }

    #[test]
    fn composite_alpha_matte_and_overlay_8_and_16_bit_plus_roi() {
        // 8bpc 2x1 padded stride (12B/row).
        let src8: [u8; 8] = [200, 100, 100, 100, 255, 0, 0, 0];
        let mask = [0.5f32, 1.0];
        let mut out8 = vec![0xAAu8; 12];
        let p_matte = Params {
            output_mode: OutputMode::AlphaMatte,
            ..Params::default()
        };
        unsafe {
            composite_mask_output(
                &mask,
                2,
                1,
                &p_matte,
                BitDepth::Eight,
                src8.as_ptr(),
                8,
                [0, 0],
                out8.as_mut_ptr(),
                12,
                [0, 0],
                2,
                1,
            );
        }
        assert_eq!(out8[0], 255);
        assert_eq!(out8[1], 128);
        assert_eq!(out8[2], 128);
        assert_eq!(out8[3], 128);
        assert_eq!(out8[4], 255);
        assert_eq!(out8[5], 255);
        assert_eq!(out8[8], 0xAA); // padding untouched

        // 16bpc Overlay Preview with ROI offset (1, 0).
        let src16: [u16; 8] = [32768, 0, 0, 0, 20000, 0, 32768, 0];
        let mut out16 = [0u16; 4];
        let p_ov = Params {
            output_mode: OutputMode::OverlayPreview,
            overlay_opacity: 50.0,
            ..Params::default()
        };
        unsafe {
            composite_mask_output(
                &mask,
                2,
                1,
                &p_ov,
                BitDepth::Sixteen,
                src16.as_ptr().cast(),
                16,
                [0, 0],
                out16.as_mut_ptr().cast(),
                8,
                [1, 0],
                1,
                1,
            );
        }
        assert_eq!(out16[0], 20000); // source alpha preserved
        assert_eq!(out16[1], 16384); // R: 0 * 0.5 + 1.0 * 0.5
        assert!((out16[2] as i32 - 18350).abs() <= 2); // G: 1.0*0.5 + 0.12*0.5
        assert!((out16[3] as i32 - 2949).abs() <= 2); // B: 0.0*0.5 + 0.18*0.5
    }

    #[test]
    fn composite_object_removal_and_passthrough() {
        let src32: [f32; 4] = [0.6, 0.0, 0.0, 0.0];
        let removal_srgb: [f32; 3] = [0.5, 1.0, 0.0];
        let mut out32 = [0.0f32; 4];
        unsafe {
            composite_removal_output(
                &removal_srgb,
                1,
                1,
                BitDepth::Float32,
                src32.as_ptr().cast(),
                16,
                [0, 0],
                out32.as_mut_ptr().cast(),
                16,
                [0, 0],
                1,
                1,
            );
        }
        assert!((out32[0] - 0.6).abs() < 1e-6);
        assert!((out32[1] - srgb_to_linear(0.5)).abs() < 1e-5);
        assert!((out32[2] - 1.0).abs() < 1e-6);
        assert_eq!(out32[3], 0.0);

        let src_pt: [f32; 4] = [0.7, 2.5, -0.5, 0.25];
        let mut out_pt = [0.0f32; 4];
        unsafe {
            copy_passthrough(
                src_pt.as_ptr().cast(),
                16,
                1,
                1,
                [0, 0],
                out_pt.as_mut_ptr().cast(),
                16,
                1,
                1,
                [0, 0],
                BitDepth::Float32,
            );
        }
        assert_eq!(out_pt, src_pt);
    }
}
