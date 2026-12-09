// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow lifetime and value boundary for consumers of the shared immutable ZoneInfoData.
use crate::{initialization, ReadError, ZoneInfoData};
use std::{ffi::c_void, sync::Arc};
type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);

fn report(code: i32, message: &str, context: *mut c_void, error: Text) -> i32 {
    unsafe { error(context, message.as_ptr(), message.len()); }
    code
}

/// Resolves/decodes through the original one-entry cache. Returns 1 with an owned handle, 0 for
/// unknown ID, -1 for database initialization, -2 for caught IO, -3 for bounds, -4 for state,
/// or -5 for invalid ABI input. Failures never become unknown-ID / GMT fallback results.
/// # Safety
/// Input is a valid UTF-8 buffer; output is writable; callback/context are valid during the call.
/// failure is writable and receives an acquired initialization cause, or null; release it once.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_db_acquire(id: *const u8, length: usize,
    output: *mut *const c_void, context: *mut c_void, error: Text,
    failure: *mut *const c_void) -> i32 {
    *failure = std::ptr::null();
    if output.is_null() { return report(-5, "null ZoneInfoData output", context, error); }
    *output = std::ptr::null();
    if id.is_null() { return report(-5, "null timezone ID", context, error); }
    let Ok(id) = std::str::from_utf8(std::slice::from_raw_parts(id, length)) else {
        return report(-5, "timezone ID is not UTF-8", context, error);
    };
    let data = match initialization::get() {
        Ok(data) => data,
        Err(cause) => {
            let code = report(-1, cause.message(), context, error);
            *failure = Arc::into_raw(cause).cast();
            return code;
        }
    };
    match data.make_zone_info_data(id) {
        Ok(Some(data)) => { *output = Arc::into_raw(data).cast(); 1 },
        Ok(None) => 0,
        Err(ReadError::Io(cause)) => report(-2,
            &format!("Unable to load timezone for ID={id}: {cause}"), context, error),
        Err(ReadError::Bounds(cause)) => report(-3, &cause, context, error),
        Err(ReadError::IllegalState(cause)) => report(-4, &cause, context, error),
    }
}

/// UTF-16 client boundary. An unpaired surrogate cannot equal an ID decoded from US_ASCII;
/// it is unknown, but only after the original database initialization has taken place.
/// # Safety
/// Input/output and synchronous callback/context must be valid for this call.
/// failure is writable; a non-null returned initialization cause owns one reference.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_db_acquire_utf16(id: *const u16, length: usize,
    output: *mut *const c_void, context: *mut c_void, error: Text,
    failure: *mut *const c_void) -> i32 {
    *failure = std::ptr::null();
    if output.is_null() { return report(-5, "null ZoneInfoData output", context, error); }
    *output = std::ptr::null();
    if id.is_null() { return report(-5, "null timezone ID", context, error); }
    if let Err(cause) = initialization::get() {
        let code = report(-1, cause.message(), context, error);
        *failure = Arc::into_raw(cause).cast();
        return code;
    }
    let Ok(id) = String::from_utf16(std::slice::from_raw_parts(id, length)) else { return 0; };
    native_zone_info_db_acquire(id.as_ptr(), id.len(), output, context, error, failure)
}

/// Retains the same immutable data, not a copy or a registry entry.
/// # Safety
/// Handle must refer to a live retained ZoneInfoData for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_data_retain(handle: *const c_void) {
    Arc::increment_strong_count(handle.cast::<ZoneInfoData>());
}

/// Releases one ownership reference. Cache eviction does not invalidate other live references.
/// # Safety
/// Handle must represent one unreleased ownership reference obtained from acquire/retain.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_data_release(handle: *const c_void) {
    drop(Arc::from_raw(handle.cast::<ZoneInfoData>()));
}

/// Original total / raw / DST offset decomposition and daylight flag at an instant.
#[repr(C)]
pub struct Offsets {
    /// Milliseconds east of UTC, including daylight saving.
    pub total: i32,
    /// Standard-time component at this instant, not necessarily the latest raw offset.
    pub raw: i32,
    /// Daylight-saving component.
    pub dst: i32,
    /// 1 if the active transition is daylight-saving, 0 otherwise.
    pub is_daylight: i32,
}

/// Queries an immutable snapshot without reopening the tzdata file.
/// # Safety
/// Handle must remain live, and output must be a writable Offsets object.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_data_offsets(handle: *const c_void, millis: i64,
    output: *mut Offsets) {
    let (total, raw, dst, is_dst) = (&*handle.cast::<ZoneInfoData>()).offsets(millis);
    *output = Offsets { total, raw, dst, is_daylight: i32::from(is_dst) };
}

/// Values captured by libcore.util.ZoneInfo when its TimeZone instance is constructed.
#[repr(C)]
pub struct State {
    /// Latest standard offset in milliseconds.
    pub raw_offset: i32,
    /// Latest known future DST saving, or zero when no such transition exists.
    pub dst_savings: i32,
    /// Distinguishes an actual zero saving from no future DST transition.
    pub use_dst: i32,
}

/// Captures ZoneInfo's construction-time daylight information from the same immutable data.
/// # Safety
/// Handle must remain live and output must be a writable State object.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_data_state(handle: *const c_void, millis: i64,
    output: *mut State) {
    let data = &*handle.cast::<ZoneInfoData>();
    let dst = data.latest_dst_savings(millis);
    *output = State { raw_offset: data.raw_offset, dst_savings: dst.unwrap_or(0),
        use_dst: i32::from(dst.is_some()) };
}

/// Copies the original immutable ID through a synchronous callback.
/// # Safety
/// Handle, callback and context must remain valid for this call; the text is only borrowed.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_data_id(handle: *const c_void, context: *mut c_void,
    value: Text) {
    let id = &(&*handle.cast::<ZoneInfoData>()).id;
    value(context, id.as_ptr(), id.len());
}
