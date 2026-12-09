// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/FastMath.java
//   Copyright (C) 2007 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/FastMath.java.
/// Original stateless class, including its implicit public constructor.
pub struct FastMath;
impl FastMath {
    /// Original empty constructor; no reference fields or GC dependency.
    pub fn new() -> Self {
        Self
    }
}
/// Original float multiply, saturating float-to-long conversion, wrapping long
/// addition, arithmetic shift and narrowing. This deliberately is not Math.round.
pub fn round(value: f32) -> i32 {
    let scaled = (value * (65536.0 * 256.0)) as i64;
    (scaled.wrapping_add(0x800000) >> 24) as i32
}
