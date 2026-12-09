// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocalDateTime's actual SDK producer in its original core-oj product.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_java_time_sdk::{Completion, LocalDateTimeReference, Text};
use std::{ffi::c_void, sync::Arc};

struct Snapshot(crate::native_java_time::LocalDateTime);
// API: M:java.time.LocalDateTime#now()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Snapshot>());
}
// API: M:java.time.LocalDateTime#now()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Snapshot>()));
}
// API: M:java.time.chrono.ChronoLocalDateTime#toString()
unsafe extern "C" fn to_string(data: *const c_void, receive: Text, output: *mut c_void) {
    let units: Vec<u16> = (*data.cast::<Snapshot>()).0.iso_string().to_utf16_vec();
    receive(output, units.as_ptr(), units.len());
}
// API: M:java.time.LocalDateTime#plus(long,java.time.temporal.TemporalUnit)
unsafe extern "C" fn plus_millis(data: *const c_void, millis: i64,
    receive: Completion, output: *mut c_void) {
    complete((*data.cast::<Snapshot>()).0.plus_millis(millis), receive, output);
}

// Both operations transfer the same producer-owned descriptor and original error carrier.
unsafe fn complete(result: Result<crate::native_java_time::LocalDateTime, crate::native_java_time::Error>,
    receive: Completion, output: *mut c_void) {
    match result {
        Ok(date) => {
            let data = Arc::into_raw(Arc::new(Snapshot(date))).cast();
            let reference = LocalDateTimeReference { data, retain, release, to_string, plus_millis };
            receive(output, &reference, std::ptr::null_mut());
        }
        Err(error) => receive(output, std::ptr::null(),
            native_handler_runtime::CallbackFailure::new(error).into_owned_handle()),
    }
}
/// Original LocalDateTime.now, retaining the original default-outcome failure until release.
/// No fallback zone, clock sample, Throwable classification or formatting algorithm is added.
///
/// # Safety
/// Receiver and output are valid for this synchronous call. Success transfers one snapshot;
/// failure transfers one CallbackFailure whose original error remains producer-owned.
// API: M:java.time.LocalDateTime#now()
#[no_mangle]
pub unsafe extern "C" fn native_local_date_time_sdk_now(receive: Completion, output: *mut c_void) {
    complete(crate::native_java_time::LocalDateTime::now(), receive, output);
}
