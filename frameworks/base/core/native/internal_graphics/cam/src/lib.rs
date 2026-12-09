// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Cam.fromInt and DEFAULT-frame HCT gamut conversion. WallpaperColors
//! and ColorStateList use the same original immutable viewing frame and tools.
//! Alternate viewing conditions and the legacy custom-frame inverse stay unissued.

#[cfg(not(native_framework_libcore))]
extern crate self as native_internal_graphics_cam;

use once_cell::sync::Lazy;
mod cam_utils;
mod hct_solver;

const WHITE_POINT_D65: [f32; 3] = [95.047, 100.0, 108.883];

const XYZ_TO_CAM16: [[f32; 3]; 3] = [
    [0.401288, 0.650173, -0.051461],
    [-0.250268, 1.204414, 0.045854],
    [-0.002079, 0.048952, 0.953127],
];
const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.41233895, 0.35762064, 0.18051042],
    [0.2126, 0.7152, 0.0722],
    [0.01932141, 0.11916382, 0.95034478],
];

struct Frame {
    n: f32,
    aw: f32,
    nbb: f32,
    c: f32,
    nc: f32,
    rgb_d: [f32; 3],
    fl: f32,
    z: f32,
}

// The original single immutable Frame.DEFAULT, shared by every Cam.fromInt.
static DEFAULT: Lazy<Frame> = Lazy::new(|| {
    let white = WHITE_POINT_D65;
    let response = cone_response(white);
    let y = cam_utils::y_from_lstar(50.0);
    let adapting = (200.0_f64 / std::f64::consts::PI * y / 100.0) as f32;
    let f = 0.8_f32 + 2.0_f32 / 10.0_f32;
    let c = 0.59_f32 + (0.69_f32 - 0.59_f32) * ((f - 0.9_f32) * 10.0_f32);
    let d = f * (1.0_f32 - (1.0_f32 / 3.6_f32)
        * f64::from((-adapting - 42.0_f32) / 92.0_f32).exp() as f32);
    let d = d.clamp(0.0, 1.0);
    let rgb_d = response.map(|value| d * (100.0_f32 / value) + 1.0_f32 - d);
    let k = 1.0_f32 / (5.0_f32 * adapting + 1.0_f32);
    let k4 = k * k * k * k;
    let k4_f = 1.0_f32 - k4;
    let fl = k4 * adapting + 0.1_f32 * k4_f * k4_f
        * (5.0_f64 * f64::from(adapting)).cbrt() as f32;
    let n = y as f32 / white[1];
    let z = 1.48_f32 + f64::from(n).sqrt() as f32;
    let nbb = 0.725_f32 / f64::from(n).powf(0.2) as f32;
    let rgb_a: [f32; 3] = std::array::from_fn(|index| {
        let factor = (f64::from(fl * rgb_d[index] * response[index]) / 100.0).powf(0.42) as f32;
        400.0_f32 * factor / (factor + 27.13_f32)
    });
    let aw = (2.0_f32 * rgb_a[0] + rgb_a[1] + 0.05_f32 * rgb_a[2]) * nbb;
    Frame { n, aw, nbb, c, nc: f, rgb_d, fl, z }
});

fn cone_response(xyz: [f32; 3]) -> [f32; 3] {
    XYZ_TO_CAM16.map(|row| xyz[0] * row[0] + xyz[1] * row[1] + xyz[2] * row[2])
}

fn linearized(channel: i32) -> f32 {
    let normalized = channel as f32 / 255.0_f32;
    if normalized <= 0.04045_f32 {
        normalized / 12.92_f32 * 100.0_f32
    } else {
        f64::from((normalized + 0.055_f32) / 1.055_f32).powf(f64::from(2.4_f32)) as f32
            * 100.0_f32
    }
}

/// Original color-appearance values required by WallpaperColors' score/hue filter.
#[derive(Clone, Copy)]
pub struct Cam {
    hue: f32,
    chroma: f32,
}

impl Cam {
    /// Original Cam.fromInt in the single default sRGB viewing conditions.
    pub fn from_int(argb: i32) -> Self {
        let rgb = [linearized((argb >> 16) & 255), linearized((argb >> 8) & 255),
            linearized(argb & 255)];
        let xyz = SRGB_TO_XYZ.map(|row| (f64::from(rgb[0]) * row[0]
            + f64::from(rgb[1]) * row[1] + f64::from(rgb[2]) * row[2]) as f32);
        let cone = cone_response(xyz);
        let frame = &*DEFAULT;
        let adapted: [f32; 3] = std::array::from_fn(|index| {
            let response = frame.rgb_d[index] * cone[index];
            let factor = (f64::from(frame.fl * response.abs()) / 100.0).powf(0.42) as f32;
            // Math.signum preserves signed zero; these inputs are finite ARGB-derived values.
            let sign = if response == 0.0 { response } else { response.signum() };
            sign * 400.0_f32 * factor / (factor + 27.13_f32)
        });
        let [r, g, b] = adapted;
        let red_green = (11.0_f64 * f64::from(r) - 12.0_f64 * f64::from(g)
            + f64::from(b)) as f32 / 11.0_f32;
        let yellow_blue = (f64::from(r + g) - 2.0_f64 * f64::from(b)) as f32 / 9.0_f32;
        let u = (20.0_f32 * r + 20.0_f32 * g + 21.0_f32 * b) / 20.0_f32;
        let p2 = (40.0_f32 * r + 20.0_f32 * g + b) / 20.0_f32;
        let atan = f64::from(yellow_blue).atan2(f64::from(red_green)) as f32;
        let degrees = atan * 180.0_f32 / std::f32::consts::PI;
        let hue = if degrees < 0.0 { degrees + 360.0 }
            else if degrees >= 360.0 { degrees - 360.0 } else { degrees };
        let ac = p2 * frame.nbb;
        let j = 100.0_f32 * f64::from(ac / frame.aw).powf(f64::from(frame.c * frame.z)) as f32;
        let hue_prime = if f64::from(hue) < 20.14 { hue + 360.0 } else { hue };
        let e_hue = 0.25_f32 * ((f64::from(hue_prime) * std::f64::consts::PI / 180.0 + 2.0)
            .cos() + 3.8) as f32;
        let p1 = 50000.0_f32 / 13.0_f32 * e_hue * frame.nc * frame.nbb;
        let t = p1 * f64::from(red_green * red_green + yellow_blue * yellow_blue).sqrt() as f32
            / (u + 0.305_f32);
        let alpha = f64::from(t).powf(0.9) as f32
            * (1.64_f64 - 0.29_f64.powf(f64::from(frame.n))).powf(0.73) as f32;
        let chroma = alpha * (f64::from(j) / 100.0).sqrt() as f32;
        Self { hue, chroma }
    }
    /// Original immutable hue in degrees.
    pub fn hue(&self) -> f32 { self.hue }
    /// Original immutable CAM16 chroma.
    pub fn chroma(&self) -> f32 { self.chroma }
    /// Original Cam.getInt(hue,chroma,L*) dispatches to HctSolver when frame is
    /// exactly Frame.DEFAULT. Do not substitute the older custom-frame search.
    pub fn get_int(hue: f32, chroma: f32, lstar: f32) -> i32 {
        hct_solver::solve_to_int(f64::from(hue), f64::from(chroma), f64::from(lstar))
    }
}
