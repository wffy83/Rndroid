// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.util.TimeZone explicit-ID factory and instant-query path.
//! Default cache, original RuntimeHooks input and ICU invalidation remain in this owner.


#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[cfg(not(native_core_oj_image))]
extern crate self as native_time_zone;

mod default;
pub use default::clear_default;
#[cfg(native_icu_date_core)]
pub use default::DefaultFailure;
mod custom;
mod simple_time_zone;
use native_core_libart::native_zone_info;
pub use native_zone_info::Error as FactoryError;
use native_zone_info::{ZoneInfo, Offsets};
use simple_time_zone::SimpleTimeZone;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, ffi::c_void, sync::Arc};

#[derive(Clone, Debug)]
struct Error { code: i32, message: String, initialization: Option<native_zone_info::InitializationFailure> }
impl From<native_zone_info::Error> for Error {
    fn from(error: native_zone_info::Error) -> Self {
        Self { code: error.code, message: error.message, initialization: error.initialization }
    }
}
static CLASS_MONITOR: ReentrantMutex<RefCell<Option<Arc<Zone>>>> = ReentrantMutex::new(RefCell::new(None));
#[derive(Clone)]
enum Zone { Database(ZoneInfo), Fixed(SimpleTimeZone) }
impl Zone {
    fn get(id: &[u16]) -> Result<Self, Error> {
        let _monitor = CLASS_MONITOR.lock();
        if id == [71, 77, 84] || id == [85, 84, 67] {
            return Ok(Self::Fixed(SimpleTimeZone::new(String::from_utf16(id).unwrap(), 0)));
        }
        if let Some(zone) = ZoneInfo::acquire(id)? { return Ok(Self::Database(zone)); }
        if id.len() > 3 && id[..3] == [71, 77, 84] {
            if let Some(zone) = custom::parse(id)? { return Ok(Self::Fixed(zone)); }
        }
        Ok(Self::Fixed(SimpleTimeZone::new("GMT".to_owned(), 0)))
    }
    fn id(&self) -> String {
        match self { Self::Database(zone) => zone.id(), Self::Fixed(zone) => zone.id.clone() }
    }
    fn offsets(&self, millis: i64) -> Offsets {
        match self {
            Self::Database(zone) => zone.offsets(millis),
            Self::Fixed(zone) => Offsets { total: zone.raw_offset, raw: zone.raw_offset,
                dst: 0, is_daylight: 0 },
        }
    }
}
/// Original immutable java.util.TimeZone query instance, returned directly to platform Rust.
/// - inner / same original Zone allocation / factory ID, transitions and offsets / final holder.
#[derive(Clone)]
pub struct TimeZone(Arc<Zone>);
impl TimeZone {
    /// Original explicit factory without a C SDK call or a second implementation.
    pub fn get(id: &[u16]) -> Result<Self, FactoryError> {
        Zone::get(id).map(|zone| Self(Arc::new(zone))).map_err(|error| native_zone_info::Error {
            code:error.code,message:error.message,initialization:error.initialization })
    }
    /// The factory's actual ID, including its original GMT/custom fallback spelling.
    pub fn id(&self) -> String { self.0.id() }
    /// Clones the original default only after releasing its class monitor.
    #[cfg(native_icu_date_core)]
    pub fn get_default() -> Result<Self, DefaultFailure> { default::get_default() }
    /// Retains the original zone named by a borrowed SDK handle.
    /// # Safety
    /// The handle is a live TimeZone allocation retained through this call.
    #[cfg(native_icu_date_core)]
    pub(crate) unsafe fn retain_borrowed(handle: *const c_void) -> Self {
        let zone = handle.cast::<Zone>();
        unsafe { Arc::increment_strong_count(zone); Self(Arc::from_raw(zone)) }
    }
    #[cfg(native_icu_date_core)]
    pub(crate) fn offsets(&self, millis: i64) -> Offsets { self.0.offsets(millis) }
    #[cfg(native_icu_date_core)]
    pub(crate) fn raw_offset(&self) -> i32 {
        match self.0.as_ref() {
            Zone::Database(zone) => zone.raw_offset(),
            Zone::Fixed(zone) => zone.raw_offset,
        }
    }
    /// The captured daylight-use flag, or daylight at a new System clock sample.
    #[cfg(native_icu_date_core)]
    pub fn observes_daylight_time(&self) -> bool {
        if let Zone::Database(zone) = self.0.as_ref() {
            if zone.use_daylight_time() { return true; }
        }
        self.offsets(crate::native_system_time::current_time_millis()).is_daylight != 0
    }
    /// Transfers this same canonical allocation to an Android API SDK consumer.
    pub fn into_raw(self) -> *const c_void { Arc::into_raw(self.0).cast() }
}
type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);

/// Retains the original immutable TimeZone query object for a Calendar constructor.
/// # Safety
/// handle is a live TimeZone reference, borrowed throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_retain(handle: *const c_void) {
    Arc::increment_strong_count(handle.cast::<Zone>());
}

/// Explicit TimeZone.getTimeZone, returning one owned immutable query handle.
/// Null ID is an error; unknown ID falls back to GMT, database/parse failure does not.
/// # Safety
/// ID is a readable UTF-16 buffer; output and callback/context are valid for the call.
/// failure is writable; release a non-null cause through the original ZoneInfoDb owner.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_acquire(id: *const u16, length: usize,
    output: *mut *const c_void, context: *mut c_void, error: Text,
    failure: *mut *const c_void) -> i32 {
    *failure = std::ptr::null();
    if output.is_null() { return -5; }
    *output = std::ptr::null();
    let result = if id.is_null() {
        Err(Error { code: -5, message: "id == null".to_owned(), initialization: None })
    } else { Zone::get(std::slice::from_raw_parts(id, length)) };
    match result {
        Ok(zone) => { *output = Arc::into_raw(Arc::new(zone)).cast(); 1 },
        Err(cause) => {
            error(context, cause.message.as_ptr(), cause.message.len());
            *failure = cause.initialization.map_or(std::ptr::null(), |value| value.into_raw());
            cause.code
        }
    }
}
/// Release one acquired query handle.
/// # Safety
/// Handle is an unreleased reference from native_time_zone_acquire.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_release(handle: *const c_void) {
    drop(Arc::from_raw(handle.cast::<Zone>()));
}
/// Query offsets without changing constructor-time DST state.
/// # Safety
/// Handle remains live and output points to writable Offsets storage.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_offsets(handle: *const c_void, millis: i64,
    output: *mut Offsets) {
    *output = (*handle.cast::<Zone>()).offsets(millis);
}
/// Copy the factory's actual ID, including GMT fallback and canonical custom GMT spelling.
/// # Safety
/// Handle, callback and context are valid for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_id(handle: *const c_void, context: *mut c_void,
    value: Text) {
    let id = (*handle.cast::<Zone>()).id();
    value(context, id.as_ptr(), id.len());
}
/// Constructor-time raw offset, DST savings and useDaylightTime.
#[repr(C)]
pub struct State {
    /// Latest standard offset in milliseconds.
    pub raw_offset: i32,
    /// Constructor-time DST savings, zero without current/future DST.
    pub dst_savings: i32,
    /// One if the constructed instance uses daylight saving, otherwise zero.
    pub use_dst: i32,
}
/// # Safety
/// Handle remains live and output points to writable State storage.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_state(handle: *const c_void, output: *mut State) {
    *output = match &*handle.cast::<Zone>() {
        Zone::Database(zone) => State { raw_offset: zone.raw_offset(),
            dst_savings: zone.dst_savings(), use_dst: i32::from(zone.use_daylight_time()) },
        Zone::Fixed(zone) => State { raw_offset: zone.raw_offset, dst_savings: 0, use_dst: 0 },
    };
}
