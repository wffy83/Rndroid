// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ObjectUtils.java
//   Copyright (C) 2017 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/ObjectUtils.java.
//! No state/GC dependency. Generic values preserve the caller's original references.
use native_handler_runtime::CallbackFailure;
/// Original firstNotNull: b is checked only when a is null.
pub fn first_not_null<T>(a: Option<T>, b: Option<T>) -> Result<T, CallbackFailure> {
    a.or(b)
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
/// Original nullable Comparable dispatch, including the exact comparator result
/// and failure. No comparator is invoked when either input is null.
pub fn compare<T: ?Sized>(
    a: Option<&T>,
    b: Option<&T>,
    compare: &mut dyn FnMut(&T, &T) -> Result<i32, CallbackFailure>,
) -> Result<i32, CallbackFailure> {
    match (a, b) {
        (Some(a), Some(b)) => compare(a, b),
        (Some(_), None) => Ok(1),
        (None, Some(_)) => Ok(-1),
        (None, None) => Ok(0),
    }
}
/// Original getOrElse; otherwise was already evaluated by the caller.
pub fn get_or_else<T>(object: Option<T>, otherwise: Option<T>) -> Option<T> {
    object.or(otherwise)
}
