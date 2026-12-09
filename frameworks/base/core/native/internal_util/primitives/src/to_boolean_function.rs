// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ToBooleanFunction.java
//   Copyright (C) 2016 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/ToBooleanFunction.java.
use native_handler_runtime::CallbackFailure;
/// Original single abstract method. T uses the caller's real value/null type;
/// callback failures propagate from the override instead of becoming false.
pub trait ToBooleanFunction<T> {
    /// Invoke the original override.
    fn apply(&self, value: T) -> Result<bool, CallbackFailure>;
}
impl<T, F: Fn(T) -> Result<bool, CallbackFailure>> ToBooleanFunction<T> for F {
    fn apply(&self, value: T) -> Result<bool, CallbackFailure> {
        self(value)
    }
}
