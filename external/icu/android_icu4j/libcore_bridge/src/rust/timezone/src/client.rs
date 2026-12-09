// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed, stateless access to the single ICU ZoneInfoDb and its immutable records.
use std::{ffi::c_void, ptr::NonNull};

/// Original owner error category and diagnostic, not an unknown-ID result.
#[derive(Clone, Debug)]
pub struct Error {
    /// Original owner error category, as specified by the C boundary.
    pub code: i32,
    /// Diagnostic copied synchronously from the owner.
    pub message: String,
    /// Retains the original initialization failure and any original policy payload.
    pub initialization: Option<InitializationFailure>,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for Error {}

/// Offset decomposition at an instant, in milliseconds.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Offsets {
    /// Milliseconds east of UTC including DST.
    pub total: i32,
    /// Standard component at this instant.
    pub raw: i32,
    /// Daylight-saving component.
    pub dst: i32,
    /// One if the active transition is daylight-saving, otherwise zero.
    pub is_daylight: i32,
}
/// ZoneInfo construction-time daylight facts.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct State {
    /// Latest standard offset in milliseconds.
    pub raw_offset: i32,
    /// Latest active/future DST savings, or zero.
    pub dst_savings: i32,
    /// One if there is an active/future DST transition, otherwise zero.
    pub use_dst: i32,
}
type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);
extern "C" {
    fn native_zone_info_db_failure_retain(handle: *const c_void);
    fn native_zone_info_db_failure_release(handle: *const c_void);
    fn native_zone_info_db_failure_message(handle: *const c_void, context: *mut c_void, text: Text);
    fn native_zone_info_db_failure_view(handle: *const c_void, kind: *mut i32)
        -> *const native_block_guard_abi::Failure;
    fn native_zone_info_db_acquire_utf16(id: *const u16, length: usize, output: *mut *const c_void,
        context: *mut c_void, error: Text, failure: *mut *const c_void) -> i32;
    fn native_zone_info_data_retain(handle: *const c_void);
    fn native_zone_info_data_release(handle: *const c_void);
    fn native_zone_info_data_offsets(handle: *const c_void, millis: i64, output: *mut Offsets);
    fn native_zone_info_data_state(handle: *const c_void, millis: i64, output: *mut State);
    fn native_zone_info_data_id(handle: *const c_void, context: *mut c_void, value: Text);
}
/// An immutable owner-held initialization cause; cloning retains, never clones its payload.
#[derive(Debug)]
pub struct InitializationFailure(NonNull<c_void>);
// Same atomic owner reference and cross-thread failure contract as BlockGuard's original error.
unsafe impl Send for InitializationFailure {}
unsafe impl Sync for InitializationFailure {}
impl InitializationFailure {
    /// Takes ownership of one reference produced by ZoneInfoDb, or None for null.
    /// # Safety
    /// Non-null handle must be an unreleased acquired ZoneInfoDb failure reference.
    pub unsafe fn from_raw(handle: *const c_void) -> Option<Self> {
        NonNull::new(handle.cast_mut()).map(Self)
    }
    /// Transfer this reference across the narrow ABI without releasing it.
    pub fn into_raw(self) -> *const c_void {
        let pointer = self.0.as_ptr(); std::mem::forget(self); pointer
    }
    /// Copy the original owner's diagnostic without replacing its retained cause.
    pub fn message(&self) -> String {
        let mut message = String::new();
        unsafe { native_zone_info_db_failure_message(self.0.as_ptr(), (&mut message as *mut String).cast(), text) };
        message
    }
    /// Original kind and borrowed policy payload; neither is inferred from a diagnostic string.
    pub fn view(&self) -> (i32, Option<&native_block_guard_abi::Failure>) {
        let mut kind = 0;
        let policy = unsafe { native_zone_info_db_failure_view(self.0.as_ptr(), &mut kind) };
        (kind, unsafe { policy.as_ref() })
    }
}
impl Clone for InitializationFailure {
    fn clone(&self) -> Self {
        unsafe { native_zone_info_db_failure_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for InitializationFailure {
    fn drop(&mut self) { unsafe { native_zone_info_db_failure_release(self.0.as_ptr()) } }
}
unsafe extern "C" fn text(context: *mut c_void, data: *const u8, length: usize) {
    *context.cast::<String>() = std::str::from_utf8(std::slice::from_raw_parts(data, length))
        .expect("ICU owner text is UTF-8").to_owned();
}
/// One owned reference; cloning retains shared immutable data, never a private tzdata cache.
pub struct Data(NonNull<c_void>);
// Owner records are immutable, and owner retain/release uses atomic Arc references.
unsafe impl Send for Data {}
unsafe impl Sync for Data {}
impl Clone for Data {
    fn clone(&self) -> Self {
        unsafe { native_zone_info_data_retain(self.0.as_ptr()); }
        Self(self.0)
    }
}
impl Drop for Data {
    fn drop(&mut self) { unsafe { native_zone_info_data_release(self.0.as_ptr()); } }
}
impl Data {
    /// Decode through the owner's original cache. Unknown ID is the only Ok(None) case.
    pub fn acquire(id: &[u16]) -> Result<Option<Self>, Error> {
        let mut handle = std::ptr::null();
        let mut message = String::new();
        let mut failure = std::ptr::null();
        let code = unsafe { native_zone_info_db_acquire_utf16(id.as_ptr(), id.len(), &mut handle,
            (&mut message as *mut String).cast(), text, &mut failure) };
        match code {
            0 => Ok(None),
            1 => Ok(Some(Self(NonNull::new(handle.cast_mut()).expect("owned data handle")))),
            _ => Err(Error { code, message, initialization: unsafe { InitializationFailure::from_raw(failure) } }),
        }
    }
    /// Query the same immutable snapshot even after its cache entry is evicted.
    pub fn offsets(&self, millis: i64) -> Offsets {
        let mut out = Offsets::default();
        unsafe { native_zone_info_data_offsets(self.0.as_ptr(), millis, &mut out); }
        out
    }
    /// Capture original ZoneInfo constructor facts at the supplied wall time.
    pub fn state(&self, millis: i64) -> State {
        let mut out = State::default();
        unsafe { native_zone_info_data_state(self.0.as_ptr(), millis, &mut out); }
        out
    }
    /// Copy the record's original ID.
    pub fn id(&self) -> String {
        let mut out = String::new();
        unsafe { native_zone_info_data_id(self.0.as_ptr(), (&mut out as *mut String).cast(), text); }
        out
    }
}
