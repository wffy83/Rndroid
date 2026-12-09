// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/UpdateEngineCallback.java
//   Copyright (C) 2016 The Android Open Source Project

//! frameworks/base/core/java/android/os/UpdateEngineCallback.java.
use native_handler_runtime::CallbackFailure;
/// Original abstract UpdateEngine callback, with no fields, registration or
/// added execution position. The actual caller retains and invokes its receiver.
pub trait UpdateEngineCallback {
    /// Original abstract status callback; percent is an unmodified Java float.
    fn on_status_update(&self, status: i32, percent: f32) -> Result<(), CallbackFailure>;
    /// Original abstract completion callback, with the original signed error code.
    fn on_payload_application_complete(&self, error_code: i32) -> Result<(), CallbackFailure>;
}
