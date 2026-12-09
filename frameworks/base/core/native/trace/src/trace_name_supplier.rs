// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/TraceNameSupplier.java
//   Copyright (C) 2019 The Android Open Source Project

//! frameworks/base/core/java/android/os/TraceNameSupplier.java.
use native_handler_runtime::CallbackFailure;
/// Original interface: concrete overrides supply the name and may throw.
/// The annotation alone never inserted a Java null check, so null stays representable.
pub trait TraceNameSupplier {
    /// Invoke the actual override, without a VM class-name replacement.
    fn get_trace_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
}
