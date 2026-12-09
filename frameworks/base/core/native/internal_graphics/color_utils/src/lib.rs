// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original ColorUtils arithmetic and delegation to the shared CAM owner.
//! No palette, cache, color-space authority or alternate Lab transform is introduced.

#[cfg(not(native_framework_libcore))]
extern crate self as native_internal_graphics_color_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_internal_graphics_cam;

/// Original ColorUtils.colorToCAM delegates to the same CAM16 owner; alpha is ignored there.
pub fn color_to_cam(color: i32) -> crate::native_internal_graphics_cam::Cam {
    crate::native_internal_graphics_cam::Cam::from_int(color)
}

/// Original ColorUtils.CAMToColor delegates to DEFAULT-frame Cam.getInt.
pub fn cam_to_color(hue: f32, chroma: f32, lstar: f32) -> i32 {
    crate::native_internal_graphics_cam::Cam::get_int(hue, chroma, lstar)
}

/// Original compositeColors, with integer alpha/channel divisions.
pub fn composite_colors(foreground: i32, background: i32) -> i32 {
    let fa = (foreground as u32 >> 24) as i32;
    let ba = (background as u32 >> 24) as i32;
    let alpha = 255 - ((255-ba)*(255-fa))/255;
    let component = |shift: u32| -> i32 {
        if alpha == 0 { return 0; }
        let fg = (foreground >> shift) & 255;
        let bg = (background >> shift) & 255;
        (255*fg*fa + bg*ba*(255-fa)) / (alpha*255)
    };
    alpha.wrapping_shl(24) | component(16).wrapping_shl(16)
        | component(8).wrapping_shl(8) | component(0)
}
/// Original colorToXYZ/XYZ Y division, retaining each double arithmetic step.
pub fn calculate_luminance(color: i32) -> f64 {
    let linear = |shift| {
        let value = f64::from((color >> shift) & 255) / 255.0;
        if value < 0.04045 { value / 12.92 } else { ((value+0.055)/1.055).powf(2.4) }
    };
    let r = linear(16);
    let g = linear(8);
    let b = linear(0);
    let y = 100.0 * (r*0.2126+g*0.7152+b*0.0722);
    y / 100.0
}

fn constrain_f(amount: f32, low: f32, high: f32) -> f32 {
    if amount < low { low } else if amount > high { high } else { amount }
}
/// Java Math.round(float): floor(value + 0.5) clamped to int, NaN to zero.
fn java_round(value: f32) -> i32 {
    if value.is_nan() { 0 } else { (value + 0.5).floor() as i32 }
}

/// Original RGBToHSL, in float arithmetic with Java remainder semantics.
pub fn rgb_to_hsl(r: i32, g: i32, b: i32) -> [f32; 3] {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf.max(bf));
    let min = rf.min(gf.min(bf));
    let delta = max - min;
    let l = (max + min) / 2.0;
    let (mut h, s);
    if max == min {
        h = 0.0; s = 0.0;
    } else {
        h = if max == rf { ((gf - bf) / delta) % 6.0 }
            else if max == gf { ((bf - rf) / delta) + 2.0 }
            else { ((rf - gf) / delta) + 4.0 };
        s = delta / (1.0 - (2.0 * l - 1.0).abs());
    }
    h = (h * 60.0) % 360.0;
    if h < 0.0 { h += 360.0; }
    [constrain_f(h, 0.0, 360.0), constrain_f(s, 0.0, 1.0), constrain_f(l, 0.0, 1.0)]
}

/// Original colorToHSL.
pub fn color_to_hsl(color: i32) -> [f32; 3] {
    rgb_to_hsl((color >> 16) & 255, (color >> 8) & 255, color & 255)
}

/// Original HSLToColor, returning an opaque Color.rgb value.
pub fn hsl_to_color(hsl: [f32; 3]) -> i32 {
    let [h, s, l] = hsl;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let m = l - 0.5 * c;
    let x = c * (1.0 - ((h / 60.0 % 2.0) - 1.0).abs());
    let (r, g, b) = match (h as i32) / 60 {
        0 => (java_round(255.0 * (c + m)), java_round(255.0 * (x + m)), java_round(255.0 * m)),
        1 => (java_round(255.0 * (x + m)), java_round(255.0 * (c + m)), java_round(255.0 * m)),
        2 => (java_round(255.0 * m), java_round(255.0 * (c + m)), java_round(255.0 * (x + m))),
        3 => (java_round(255.0 * m), java_round(255.0 * (x + m)), java_round(255.0 * (c + m))),
        4 => (java_round(255.0 * (x + m)), java_round(255.0 * m), java_round(255.0 * (c + m))),
        5 | 6 => (java_round(255.0 * (c + m)), java_round(255.0 * m), java_round(255.0 * (x + m))),
        _ => (0, 0, 0),
    };
    let clamp = |value: i32| value.clamp(0, 255);
    (0xff << 24) | (clamp(r) << 16) | (clamp(g) << 8) | clamp(b)
}
