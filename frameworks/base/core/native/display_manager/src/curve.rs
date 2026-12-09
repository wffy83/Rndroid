// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.hardware.display.Curve's reached constructor and original shared control points.
use crate::native_spline::ControlPoints;
/// Original Curve stores the same arrays supplied to Spline, without copying or validation.
pub struct Curve {
    /// Same X array; retained in the shared control-point owner.
    pub x: ControlPoints,
    /// Same Y array; retained in the shared control-point owner.
    pub y: ControlPoints,
}
impl Curve {
    /// Retains the arrays. Spline.createSpline performs its own later validation.
    pub fn new(x: ControlPoints, y: ControlPoints) -> Self { Self { x, y } }
}
