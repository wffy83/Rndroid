// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/Clock.java
//   Copyright (C) 2021 The Android Open Source Project

//! Complete com.android.internal.os.Clock.java.
//! Holding table: no reference fields; SYSTEM_CLOCK / original class-static object /
//! process lifetime. The nonzero-sized private identity anchor preserves one static
//! object, while Rust trait implementations replace Java subclass mechanics.
//! Time values still come from the same shared SystemClock/libutils/System owners.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

use native_handler_runtime::CallbackFailure;
/// Original abstract wrapper: non-overridden methods throw, rather than read a fallback clock.
pub trait Clock {
    /// Original default elapsedRealtime method.
    fn elapsed_realtime(&self) -> Result<i64, CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
    /// Original default uptimeMillis method.
    fn uptime_millis(&self) -> Result<i64, CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
    /// Original default currentTimeMillis method.
    fn current_time_millis(&self) -> Result<i64, CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
}
/// Original anonymous SYSTEM_CLOCK implementation; callers cannot create a second instance.
pub struct SystemClock {
    _identity: u8,
}
/// Original process-shared SYSTEM_CLOCK field, with no reader-specific cached sample.
pub static SYSTEM_CLOCK: SystemClock = SystemClock { _identity: 0 };
impl Clock for SystemClock {
    fn elapsed_realtime(&self) -> Result<i64, CallbackFailure> {
        Ok(native_handler_runtime::elapsed_realtime_millis() as i64)
    }
    fn uptime_millis(&self) -> Result<i64, CallbackFailure> {
        Ok(native_handler_runtime::uptime_millis() as i64)
    }
    fn current_time_millis(&self) -> Result<i64, CallbackFailure> {
        Ok(native_system_time::current_time_millis())
    }
}
