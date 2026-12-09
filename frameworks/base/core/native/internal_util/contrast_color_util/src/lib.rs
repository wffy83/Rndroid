// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ContrastColorUtil's private ColorUtilsFromCompat calculation.
use native_handler_runtime::CallbackFailure;

const OPAQUE_BLACK: u32 = 0xff000000;

fn component(color: u32, shift: u32) -> u32 {
    (color >> shift) & 255
}

fn composite(foreground: u32, background: u32) -> u32 {
    let foreground_alpha = component(foreground, 24);
    let background_alpha = component(background, 24);
    let alpha = 255 - ((255 - background_alpha) * (255 - foreground_alpha)) / 255;
    if alpha == 0 {
        return 0;
    }
    let composite_component = |shift| {
        let fg = component(foreground, shift);
        let bg = component(background, shift);
        (255 * fg * foreground_alpha + bg * background_alpha * (255 - foreground_alpha)) / (alpha * 255)
    };
    (alpha << 24) | (composite_component(16) << 16) | (composite_component(8) << 8) | composite_component(0)
}

fn luminance(color: u32) -> f64 {
    let linear = |shift| {
        let v = f64::from(component(color, shift)) / 255.0;
        if v < 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let y = 100.0 * (linear(16) * 0.2126 + linear(8) * 0.7152 + linear(0) * 0.0722);
    y / 100.0
}

fn contrast(foreground: u32, background: u32) -> f64 {
    let foreground = if component(foreground, 24) == 255 {
        foreground
    } else {
        composite(foreground, background)
    };
    let first = luminance(foreground) + 0.05;
    let second = luminance(background) + 0.05;
    first.max(second) / first.min(second)
}

/// Original calculateContrast(pixel, Color.BLACK) used by the shared image path.
pub fn contrast_with_black(foreground: i32) -> f64 {
    contrast(foreground as u32, OPAQUE_BLACK)
}

fn calculate_contrast(foreground: i32, background: i32) -> Result<f64, CallbackFailure> {
    if component(background as u32, 24) != 255 {
        crate::native_log_wtf::wtf_message(0, "ContrastColorUtil",
            &format!("background can not be translucent: #{:x}", background as u32))
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
    }
    Ok(contrast(foreground as u32, background as u32))
}

/// Original shared contrast helper, including alpha compositing.
/// # Safety
/// output points to one writable double.
// API: M:com.android.internal.util.ContrastColorUtil#calculateContrast(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_contrast_color_util_sdk_calculate_contrast(
    foreground: i32, background: i32, output: *mut f64,
) -> *mut std::ffi::c_void {
    calculate_contrast(foreground, background).map(|ratio| output.write(ratio))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original ContrastColorUtil.isColorLight(int): calculateLuminance(color) > 0.5f.
// API: M:com.android.internal.util.ContrastColorUtil#isColorLight(int)
#[no_mangle]
pub extern "C" fn native_contrast_color_util_sdk_is_color_light(color: i32) -> bool {
    luminance(color as u32) > f64::from(0.5_f32)
}
