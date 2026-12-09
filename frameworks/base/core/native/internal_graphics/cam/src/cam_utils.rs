// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! CamUtils operations required by HctSolver's DEFAULT-frame conversion.
//! Keep the original precise matrix (not ColorUtils.XYZToColor's older matrix).

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
const XYZ_TO_SRGB: [[f64; 3]; 3] = [
    [3.2413774792388685, -1.5376652402851851, -0.49885366846268053],
    [-0.9691452513005321, 1.8758853451067872, 0.04156585616912061],
    [0.05562093689691305, -0.20395524564742123, 1.0571799111220335],
];

pub(super) fn signum(value: f64) -> f64 {
    if value < 0.0 { -1.0 } else if value == 0.0 { 0.0 } else { 1.0 }
}

pub(super) fn y_from_lstar(lstar: f64) -> f64 {
    if lstar > 8.0 { ((lstar + 16.0) / 116.0).powf(3.0) * 100.0 }
    else { lstar / (24389.0 / 27.0) * 100.0 }
}

fn delinearized(component: f64) -> i32 {
    let normalized = component / 100.0;
    let value = if normalized <= 0.0031308 { normalized * 12.92 }
        else { 1.055 * normalized.powf(1.0 / 2.4) - 0.055 };
    // Original Math.round(double) -> long -> int narrowing -> clampInt, not
    // floor(x+0.5) with an extra rounded addition at critical half planes.
    (native_core_oj::native_java_math::round_double(value * 255.0) as i32).clamp(0, 255)
}

pub(super) fn argb_from_linrgb([r, g, b]: [f64; 3]) -> i32 {
    (0xff00_0000_u32 | ((delinearized(r) as u32 & 255) << 16)
        | ((delinearized(g) as u32 & 255) << 8) | (delinearized(b) as u32 & 255)) as i32
}

pub(super) fn argb_from_lstar(lstar: f64) -> i32 {
    let fy = (lstar + 16.0) / 116.0;
    let kappa = 24389.0 / 27.0;
    let epsilon = 216.0 / 24389.0;
    let y = if lstar > 8.0 { fy * fy * fy } else { lstar / kappa };
    let cube_exceeds = fy * fy * fy > epsilon;
    let x = if cube_exceeds { fy * fy * fy } else { lstar / kappa };
    let z = if cube_exceeds { fy * fy * fy } else { lstar / kappa };
    let xyz = [x * f64::from(super::WHITE_POINT_D65[0]),
        y * f64::from(super::WHITE_POINT_D65[1]), z * f64::from(super::WHITE_POINT_D65[2])];
    argb_from_linrgb(XYZ_TO_SRGB.map(|row| xyz[0] * row[0] + xyz[1] * row[1] + xyz[2] * row[2]))
}
