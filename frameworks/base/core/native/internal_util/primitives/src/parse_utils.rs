// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ParseUtils.java
//   Copyright (C) 2018 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/ParseUtils.java.
//! Stateless original defaults/catches; numeric algorithms remain in CoreOj.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_handler_runtime::CallbackFailure;
fn default_after_format<T>(
    value: Result<T, CallbackFailure>,
    default: T,
) -> Result<T, CallbackFailure> {
    match value {
        Err(error)
            if native_throwable_sdk::has_catch_membership(
                &error,
                native_throwable_sdk::CatchMembership::NumberFormat,
            ) =>
        {
            Ok(default)
        }
        result => result,
    }
}
/// Original decimal int overload.
pub fn parse_int(value: Option<&[u16]>, default: i32) -> Result<i32, CallbackFailure> {
    parse_int_with_base(value, 10, default)
}
/// Original null-before-radix branch; only NumberFormatException selects default.
pub fn parse_int_with_base(
    value: Option<&[u16]>,
    base: i32,
    default: i32,
) -> Result<i32, CallbackFailure> {
    let Some(value) = value else {
        return Ok(default);
    };
    default_after_format(
        native_core_oj::native_integer_sdk_owner::parse_int_radix(Some(value), base),
        default,
    )
}
/// Original decimal long overload.
pub fn parse_long(value: Option<&[u16]>, default: i64) -> Result<i64, CallbackFailure> {
    parse_long_with_base(value, 10, default)
}
/// Original nullable long with radix and full-width default.
pub fn parse_long_with_base(
    value: Option<&[u16]>,
    base: i32,
    default: i64,
) -> Result<i64, CallbackFailure> {
    let Some(value) = value else {
        return Ok(default);
    };
    default_after_format(
        native_core_oj::native_long_sdk_owner::parse_long_radix(Some(value), base),
        default,
    )
}
/// Original Float parser/catch. Error or opaque failures are never defaults.
pub fn parse_float(value: Option<&[u16]>, default: f32) -> Result<f32, CallbackFailure> {
    let Some(value) = value else {
        return Ok(default);
    };
    default_after_format(
        native_core_oj::native_float_parse_sdk_owner::parse_float(Some(value)),
        default,
    )
}
/// Original Double parser/catch.
pub fn parse_double(value: Option<&[u16]>, default: f64) -> Result<f64, CallbackFailure> {
    let Some(value) = value else {
        return Ok(default);
    };
    default_after_format(
        native_core_oj::native_float_parse_sdk_owner::parse_double(Some(value)),
        default,
    )
}
/// Exact lowercase literal checks precede decimal int parsing; no trim/case folding.
pub fn parse_boolean(value: Option<&[u16]>, default: bool) -> Result<bool, CallbackFailure> {
    if value == Some(&[116, 114, 117, 101]) {
        return Ok(true);
    }
    if value == Some(&[102, 97, 108, 115, 101]) {
        return Ok(false);
    }
    Ok(parse_int(value, i32::from(default))? != 0)
}
