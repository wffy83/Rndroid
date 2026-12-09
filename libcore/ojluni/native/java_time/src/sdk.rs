// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure LocalDateTime SDK projection. Clock, default zone and formatting remain core-oj-owned.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Immutable result of the original LocalDateTime.now operation.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LocalDateTimeReference {
    /// Producer-owned immutable snapshot, never a Rust value in a consuming APEX.
    pub data: *const c_void,
    /// Retains that same snapshot in its producing core-oj product.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one producer reference.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original ISO local-date-time representation, synchronously borrowed.
    pub to_string: unsafe extern "C" fn(*const c_void, Text, *mut c_void),
    /// Adds milliseconds to this local value, transferring a new immutable producer snapshot.
    pub plus_millis: unsafe extern "C" fn(*const c_void, i64, Completion, *mut c_void),
}
/// Synchronous UTF-16 String transport; the receiver copies before returning.
pub type Text = unsafe extern "C" fn(*mut c_void, *const u16, usize);
/// Success transfers one snapshot; failure transfers an original owned CallbackFailure.
pub type Completion = unsafe extern "C" fn(*mut c_void, *const LocalDateTimeReference, *mut c_void);
extern "C" {
    fn native_local_date_time_sdk_now(receive: Completion, output: *mut c_void);
}

/// Opaque immutable LocalDateTime; no default-zone cache or calendar is copied here.
pub struct LocalDateTime(LocalDateTimeReference);
unsafe impl Send for LocalDateTime {}
unsafe impl Sync for LocalDateTime {}
impl LocalDateTime {
    /// Samples the original default zone and realtime clock in their original producer.
    pub fn now() -> Result<Self, CallbackFailure> {
        let mut result: Option<Result<LocalDateTimeReference, CallbackFailure>> = None;
        unsafe { native_local_date_time_sdk_now(receive,
            (&mut result as *mut Option<Result<LocalDateTimeReference, CallbackFailure>>).cast()); }
        result.expect("synchronous LocalDateTime.now completion").map(Self)
    }
    /// Reached MILLIS case of LocalDateTime.plus(long, TemporalUnit), without clock resampling.
    /// Other TemporalUnits and complete Java calendar-range errors remain uncovered.
    pub fn plus_millis(&self, millis: i64) -> Result<Self, CallbackFailure> {
        let mut result: Option<Result<LocalDateTimeReference, CallbackFailure>> = None;
        unsafe { (self.0.plus_millis)(self.0.data, millis, receive,
            (&mut result as *mut Option<Result<LocalDateTimeReference, CallbackFailure>>).cast()); }
        result.expect("synchronous LocalDateTime.plus completion").map(Self)
    }
    /// Copies only this immutable snapshot's original ISO representation.
    pub fn iso_string(&self) -> String {
        let mut units = Vec::<u16>::new();
        unsafe { (self.0.to_string)(self.0.data, receive_text,
            (&mut units as *mut Vec<u16>).cast()); }
        // The original formatter emits ISO ASCII, not arbitrary user-supplied String units.
        String::from_utf16(&units).expect("original ISO LocalDateTime representation")
    }
}
impl Clone for LocalDateTime {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) }
}
impl Drop for LocalDateTime {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; }
}
// API: M:java.time.LocalDateTime#now()
unsafe extern "C" fn receive(output: *mut c_void, reference: *const LocalDateTimeReference,
    failure: *mut c_void) {
    *output.cast::<Option<Result<LocalDateTimeReference, CallbackFailure>>>() = Some(
        if failure.is_null() { Ok(*reference) }
        else { Err(CallbackFailure::from_owned_handle(failure)) });
}
// API: M:java.time.chrono.ChronoLocalDateTime#toString()
unsafe extern "C" fn receive_text(output: *mut c_void, units: *const u16, length: usize) {
    *output.cast::<Vec<u16>>() = if length == 0 { Vec::new() }
        else { std::slice::from_raw_parts(units, length).to_vec() };
}
