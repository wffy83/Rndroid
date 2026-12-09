// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Calendar default-input/clock-day client. No client-side default cache or date calculation.
use native_calendar_abi as abi;
pub use native_calendar_abi::View;
use native_time_zone_client::InitializationFailure;
use std::{ffi::c_void, fmt, ptr::NonNull, sync::Arc};
/// One Calendar instance using the original default-input factory and shared Gregorian owner.
pub struct Calendar(NonNull<c_void>);
unsafe impl Send for Calendar {}
#[derive(Debug)]
struct ErrorResult(NonNull<c_void>);
// Only failed, immutable outcomes are shared; original failures permit cross-thread ownership.
unsafe impl Send for ErrorResult {}
unsafe impl Sync for ErrorResult {}
impl Drop for ErrorResult {
    fn drop(&mut self) {
        unsafe {
            abi::native_calendar_result_release(self.0.as_ptr());
        }
    }
}
/// Retains original owner metadata, payloads and cleanup failures instead of a message-only error.
#[derive(Clone, Debug)]
pub struct Error(Arc<ErrorResult>);
impl Error {
    /// Transfers this same immutable factory failure, with its actual Throwable if present.
    /// source retains the supplying SDK/image until the final Error release has returned.
    pub fn into_callback_failure(self)
        -> native_handler_runtime::CallbackFailure {
        // API: M:java.util.Calendar#getInstance()
        unsafe extern "C" fn release(payload: *mut c_void) {
            drop(Box::from_raw(payload.cast::<Error>()));
        }
        // This is the existing Native error diagnostic, not a replacement Throwable.
        // API: M:java.util.Calendar#getInstance()
        unsafe extern "C" fn describe(payload: *const c_void, output: *mut c_void,
            emit: native_thread_abi::Text) {
            let error = &*payload.cast::<Error>();
            let readout = error.view().original;
            if let Some(describe) = readout.operations.describe {
                return describe(readout.context, output, emit);
            }
            let text = error.to_string();
            emit(output, text.as_ptr(), text.len());
        }
        // The ownership payload is NOT the original Throwable callback context.
        // API: M:java.util.Calendar#getInstance()
        unsafe extern "C" fn print(payload: *const c_void,
            target: *const native_throwable_print_abi::PrintStreamOrWriter)
            -> native_throwable_print_abi::CallResult {
            let readout = (*payload.cast::<Error>()).view().original;
            match readout.operations.print_stack {
                Some(print) => print(readout.context, target),
                None => native_throwable_print_abi::CallResult::FormatCode(
                    native_throwable_print_abi::FormatCode::UnsupportedReadout),
            }
        }
        let readout = self.view().original;
        let original = native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: Box::into_raw(Box::new(self)).cast(),
                destroy: Some(release), describe: Some(describe),
            },
            thread_death: readout.operations.thread_death, print_stack: Some(print), readout,
        };
        unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) }
    }
    /// Pointers in this view are borrowed until the error is dropped.
    pub fn view(&self) -> View {
        view(self.0 .0.as_ptr())
    }
    /// Retains the original ZoneInfoDb cause if the failing factory supplied one.
    pub fn initialization(&self) -> Option<InitializationFailure> {
        unsafe {
            InitializationFailure::from_raw(abi::native_calendar_result_zone_failure(
                self.0 .0.as_ptr(),
            ))
        }
    }
}
impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Error {}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = self.view();
        write!(f, "Calendar factory error {}/{}", v.code, v.detail)
    }
}
impl std::error::Error for Error {}
fn view(result: *const c_void) -> View {
    let mut v = std::mem::MaybeUninit::uninit();
    unsafe {
        abi::native_calendar_result_view(result, v.as_mut_ptr());
        v.assume_init()
    }
}
impl Calendar {
    /// Original FORMAT/default-TimeZone/tz-extension selection; no ICU default Calendar.
    pub fn get_instance() -> Result<Self, Error> {
        let result =
            NonNull::new(unsafe { abi::native_calendar_get_instance() }).expect("Calendar result");
        if view(result.as_ptr()).code == 0 {
            Ok(Self(result))
        } else {
            Err(Error(Arc::new(ErrorResult(result))))
        }
    }
    /// Calendar.getInstance(Locale): use the supplied immutable FORMAT selection, not a
    /// second read of the process default. Default TimeZone and tz extension stay in the owner.
    pub fn get_instance_for_locale(locale: &native_locale_client::LocaleValue) -> Result<Self, Error> {
        let result = NonNull::new(unsafe {
            abi::native_calendar_get_instance_for_locale(locale.as_raw())
        }).expect("Calendar result");
        if view(result.as_ptr()).code == 0 { Ok(Self(result)) }
        else { Err(Error(Arc::new(ErrorResult(result)))) }
    }
    /// Calendar.getInstance(TimeZone): the caller supplies the original zone object;
    /// the owner reads FORMAT locale and retains that zone in the Gregorian instance.
    pub fn get_instance_for_zone(zone: &native_time_zone_client::TimeZone) -> Result<Self, Error> {
        let result = NonNull::new(unsafe {
            abi::native_calendar_get_instance_for_zone(zone.as_raw())
        }).expect("Calendar result");
        if view(result.as_ptr()).code == 0 { Ok(Self(result)) }
        else { Err(Error(Arc::new(ErrorResult(result)))) }
    }
    /// setTimeInMillis through the shared instance.
    pub fn set_time_in_millis(&mut self, millis: i64) {
        unsafe {
            abi::native_calendar_set_time(self.0.as_ptr(), millis);
        }
    }
    /// Ordered HOUR_OF_DAY/MINUTE/SECOND/MILLISECOND edits.
    pub fn set_clock_fields(&mut self, fields: [i32; 4]) {
        unsafe {
            abi::native_calendar_set_clock(self.0.as_ptr(), fields.as_ptr());
        }
    }
    /// add(DAY_OF_MONTH), not UTC-duration addition.
    pub fn add_days(&mut self, days: i32) {
        unsafe {
            abi::native_calendar_add_days(self.0.as_ptr(), days);
        }
    }
    /// Original next DAY_OF_YEAR field edit followed by clock setters, without an intermediate
    /// timezone normalization. The shared Gregorian owner retains the calendar calculation.
    pub fn next_day_clock(&mut self, fields: [i32; 4]) {
        unsafe { abi::native_calendar_next_day_clock(self.0.as_ptr(), fields.as_ptr()); }
    }
    /// Original set(HOUR_OF_DAY), preserving minute/second/millisecond fields.
    pub fn set_hour_of_day(&mut self, hour: i32) {
        unsafe { abi::native_calendar_set_hour(self.0.as_ptr(), hour); }
    }
    /// Original add(Calendar.HOUR, hours), preserving the same Gregorian/TimeZone owner.
    pub fn add_hours(&mut self, hours: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { abi::native_calendar_add_hours(self.0.as_ptr(), hours) };
        if failure.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original before on the same objects, including clone-only normalization of pending fields.
    /// Neither the original receiver nor the argument is completed or mutated for comparison.
    pub fn before_completed(&self, other: &Self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut before = std::mem::MaybeUninit::uninit();
        let failure = unsafe { abi::native_calendar_before(self.0.as_ptr(), other.0.as_ptr(), before.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { before.assume_init() }) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// getTimeInMillis completes pending fields.
    pub fn time_in_millis(&mut self) -> i64 {
        unsafe { abi::native_calendar_time(self.0.as_ptr()) }
    }
    /// Calendar.get(YEAR) and get(DAY_OF_YEAR) on this same completed instance.
    pub fn year_and_day_of_year(&mut self) -> [i32; 2] {
        let mut fields = [0; 2];
        unsafe { abi::native_calendar_year_day(self.0.as_ptr(), fields.as_mut_ptr()); }
        fields
    }
    /// Original clear() then set(YEAR, year), leaving computation pending until getTimeInMillis.
    pub fn clear_and_set_year(&mut self, year: i32) {
        unsafe { abi::native_calendar_clear_set_year(self.0.as_ptr(), year); }
    }
    /// Original Calendar.getTimeZone().getID after locale/default-zone selection.
    pub fn zone_id(&self) -> String {
        unsafe extern "C" fn receive(context: *mut c_void, value: *const u8, length: usize) {
            *context.cast::<String>() = String::from_utf8_lossy(
                std::slice::from_raw_parts(value, length)).into_owned();
        }
        let mut id = String::new();
        unsafe { abi::native_calendar_zone_id(self.0.as_ptr(),
            (&mut id as *mut String).cast(), receive); }
        id
    }
    /// `Calendar.getTimeZone()` returns its exact selected TimeZone instance, not a fresh
    /// lookup by ID or process default. The original owner retains one reference for us.
    pub fn time_zone(&self) -> native_time_zone_client::TimeZone {
        unsafe { native_time_zone_client::TimeZone::from_retained_raw(
            abi::native_calendar_get_zone(self.0.as_ptr())) }
    }
    /// Original Calendar.setTimeZone on the same mutable Calendar object. Its Gregorian
    /// owner retains the supplied zone; no new Calendar or default-zone lookup occurs.
    pub fn set_time_zone(&mut self, zone: &native_time_zone_client::TimeZone) {
        unsafe { abi::native_calendar_set_zone(self.0.as_ptr(), zone.as_raw()); }
    }
    /// Calendar.get(DAY_OF_WEEK) on this same completed instance, Sunday=1 to Saturday=7.
    pub fn day_of_week(&mut self) -> i32 {
        unsafe { abi::native_calendar_day_of_week(self.0.as_ptr()) }
    }
    /// Calendar.get(HOUR_OF_DAY) then Calendar.get(MINUTE), using the original Gregorian
    /// owner computation and current selected TimeZone, not a UTC or ICU default shortcut.
    pub fn hour_and_minute(&mut self) -> [i32; 2] {
        let mut fields = [0; 6];
        unsafe { abi::native_calendar_date_clock(self.0.as_ptr(), fields.as_mut_ptr()); }
        [fields[3], fields[4]]
    }
}
impl Drop for Calendar {
    fn drop(&mut self) {
        unsafe {
            abi::native_calendar_result_release(self.0.as_ptr());
        }
    }
}
