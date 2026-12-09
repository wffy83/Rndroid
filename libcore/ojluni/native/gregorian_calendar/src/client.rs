// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C-boundary client; all GregorianCalendar mutable state and algorithms stay shared.

#[cfg(not(native_framework_libcore))]
extern crate self as native_gregorian_calendar_client;

use native_time_zone_client::TimeZone;
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_gregorian_calendar_default_create() -> *mut c_void;
    fn native_gregorian_calendar_default_view(result: *const c_void, status: *mut i32,
        zone: *mut *const c_void);
    fn native_gregorian_calendar_default_take(result: *mut c_void) -> *mut c_void;
    fn native_gregorian_calendar_default_release(result: *mut c_void);
    fn native_gregorian_calendar_create(zone: *const c_void, time: i64) -> *mut c_void;
    fn native_gregorian_calendar_set_time(calendar: *mut c_void, time: i64);
    fn native_gregorian_calendar_set_clock(calendar: *mut c_void, fields: *const i32);
    fn native_gregorian_calendar_add_days(calendar: *mut c_void, days: i32);
    fn native_gregorian_calendar_next_day_clock(calendar: *mut c_void, fields: *const i32);
    fn native_gregorian_calendar_set_hour(calendar: *mut c_void, hour: i32);
    fn native_gregorian_calendar_time(calendar: *mut c_void) -> i64;
    fn native_gregorian_calendar_date_clock(calendar: *mut c_void, output: *mut i32);
    fn native_gregorian_calendar_year_day(calendar: *mut c_void, output: *mut i32);
    fn native_gregorian_calendar_clear_set_year(calendar: *mut c_void, year: i32);
    fn native_gregorian_calendar_zone_id(calendar: *const c_void, context: *mut c_void,
        value: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_gregorian_calendar_get_zone(calendar: *const c_void) -> *const c_void;
    fn native_gregorian_calendar_day_of_week(calendar: *mut c_void) -> i32;
    fn native_gregorian_calendar_set_zone(calendar: *mut c_void, zone: *const c_void);
    fn native_gregorian_calendar_release(calendar: *mut c_void);
}
/// Explicit-zone GregorianCalendar clock/day operations, not Calendar.getInstance().
pub struct GregorianCalendar(NonNull<c_void>);
unsafe impl Send for GregorianCalendar {}
// The handle is immutable; all original Calendar field accesses take its same owner Mutex.
// SDK sharing does not duplicate Calendar state or keep a Rust mutable borrow across callbacks.
unsafe impl Sync for GregorianCalendar {}

/// Owns the original default-factory failure, including TimeZone supplier/I/O/ZoneInfo causes.
#[derive(Debug)]
pub struct DefaultConstructorError(NonNull<c_void>);
// The original constructor outcome retains immutable Throwable/Locale/zone leases. Their
// resident owner operations support concurrent readout and final destruction on any thread.
unsafe impl Send for DefaultConstructorError {}
unsafe impl Sync for DefaultConstructorError {}
impl DefaultConstructorError {
    /// Transfers the actual producer's original guard/readout. Native gaps remain opaque,
    /// with the same constructor outcome retained rather than a fabricated Java exception.
    #[cfg(native_icu_date_core)]
    pub fn into_callback_failure(mut self) -> native_handler_runtime::CallbackFailure {
        if let Some(readout) = self.exception_readout() {
            if let Some(original) = self.take_original_failure() {
                // SAFETY: take_original_failure transfers this original payload and its
                // destructor once; dropping the constructor result cannot release it again.
                return unsafe { native_handler_runtime::CallbackFailure::from_uncaught(
                    native_thread_abi::UncaughtFailure {
                        error: native_thread_abi::Failure { payload: original.payload,
                            destroy: original.destroy, describe: original.describe },
                        thread_death: readout.operations.thread_death,
                        // The payload owns the failure lease, not necessarily the
                        // Throwable context. Use the established readout.context
                        // printing fallback; never call its printer on payload.
                        print_stack: None, readout,
                    }) };
            }
        }
        native_handler_runtime::CallbackFailure::new(self)
    }
    /// Borrows the real original Throwable from its protected Native constructor outcome.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        let mut status = [0; 3];
        let mut source = std::ptr::null();
        unsafe { native_gregorian_calendar_default_view(self.0.as_ptr(), status.as_mut_ptr(), &mut source); }
        if status[0] != 5 { return None; }
        unsafe { source.cast::<native_block_guard_abi::Failure>().as_ref().and_then(|error|
            error.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()) }
    }
    /// Transfers the same original failure once, before releasing the constructor outcome.
    pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> {
        if self.status()[0] != 5 { return None; }
        let original = unsafe { native_gregorian_calendar_default_take(self.0.as_ptr()) }
            .cast::<native_block_guard_abi::Failure>();
        if original.is_null() { None } else { Some(unsafe { std::ptr::read(original) }) }
    }
    /// [1,0,0] identifies TimeZone; [2,code,detail] preserves Locale's current error boundary.
    /// [-1,0,0] is the current Native recovery product's explicitly unimplemented date prefix.
    pub fn status(&self) -> [i32; 3] {
        let mut status = [0; 3];
        let mut zone = std::ptr::null();
        unsafe { native_gregorian_calendar_default_view(self.0.as_ptr(), status.as_mut_ptr(), &mut zone); }
        status
    }
    /// Borrowed original TimeZone failure view, valid only while this error remains alive.
    pub fn time_zone_error(&self) -> Option<native_time_zone_abi::View> {
        let mut status = [0; 3];
        let mut zone = std::ptr::null();
        unsafe { native_gregorian_calendar_default_view(self.0.as_ptr(), status.as_mut_ptr(), &mut zone); }
        if status[0] != 1 { return None; }
        let mut view = std::mem::MaybeUninit::uninit();
        unsafe { native_time_zone_abi::native_time_zone_default_view(zone, view.as_mut_ptr());
            Some(view.assume_init()) }
    }
}
impl std::fmt::Display for DefaultConstructorError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let status = self.status();
        #[cfg(native_calendar_date_diagnostic)]
        if status[0] == -1 {
            return out.write_str("Native GregorianCalendar default date/week constructor is not implemented");
        }
        write!(out, "GregorianCalendar default constructor failure {:?}", status)
    }
}
impl std::error::Error for DefaultConstructorError {}
impl Drop for DefaultConstructorError {
    fn drop(&mut self) { unsafe { native_gregorian_calendar_default_release(self.0.as_ptr()); } }
}
impl GregorianCalendar {
    /// Original explicit TimeZone/Locale constructor for the selected Android owner. The
    /// Locale is the caller's actual argument, not a fresh FORMAT/default lookup.
    #[cfg(native_icu_date_core)]
    pub fn with_zone_and_locale(zone: &TimeZone, locale: &native_locale_client::LocaleValue)
        -> Result<Self, DefaultConstructorError> {
        extern "C" { fn native_gregorian_calendar_with_zone_locale(zone: *const c_void,
            locale: *const c_void) -> *mut c_void; }
        let raw = NonNull::new(unsafe { native_gregorian_calendar_with_zone_locale(
            zone.as_raw(), locale.as_raw()) }).expect("GregorianCalendar explicit constructor outcome");
        let outcome = DefaultConstructorError(raw);
        if outcome.status()[0] != 0 { return Err(outcome); }
        let calendar = NonNull::new(unsafe { native_gregorian_calendar_default_take(raw.as_ptr()) })
            .expect("successful original explicit Calendar");
        drop(outcome);
        Ok(Self(calendar))
    }
    /// Original default TimeZone reference, then FORMAT locale, then current time.
    /// Does not use Calendar.getInstance's Unicode timezone-extension selection.
    pub fn default_date_calendar() -> Result<Self, DefaultConstructorError> {
        let result = NonNull::new(unsafe { native_gregorian_calendar_default_create() })
            .expect("GregorianCalendar constructor outcome");
        let error = DefaultConstructorError(result);
        if error.status()[0] != 0 { return Err(error); }
        let calendar = NonNull::new(unsafe { native_gregorian_calendar_default_take(result.as_ptr()) })
            .expect("GregorianCalendar successful constructor");
        drop(error);
        Ok(Self(calendar))
    }
    /// Retains a live original TimeZone for the Calendar factory without making an ID clone.
    /// # Safety
    /// zone is an original TimeZone handle, borrowed throughout this constructor call.
    pub unsafe fn with_borrowed_zone_and_time(zone: *const c_void, time: i64) -> Self {
        Self(NonNull::new(native_gregorian_calendar_create(zone, time)).expect("GregorianCalendar constructor"))
    }
    /// Constructs initialized state with the supplied TimeZone object and initial millis.
    /// The owner retains the actual zone. No default or ICU replacement factory is consulted.
    pub fn with_zone_and_time(zone: &TimeZone, time: i64) -> Self {
        Self(
            NonNull::new(unsafe { native_gregorian_calendar_create(zone.as_raw(), time) })
                .expect("GregorianCalendar constructor"),
        )
    }
    /// Original setTimeInMillis, discarding pending field edits.
    pub fn set_time_in_millis(&self, time: i64) {
        unsafe {
            native_gregorian_calendar_set_time(self.0.as_ptr(), time);
        }
    }
    /// Original ordered HOUR_OF_DAY, MINUTE, SECOND, MILLISECOND setters as one narrow call.
    pub fn set_clock_fields(&self, fields: [i32; 4]) {
        unsafe {
            native_gregorian_calendar_set_clock(self.0.as_ptr(), fields.as_ptr());
        }
    }
    /// Original add(DAY_OF_MONTH, amount), preserving local clock time across DST.
    pub fn add_days(&self, days: i32) {
        unsafe {
            native_gregorian_calendar_add_days(self.0.as_ptr(), days);
        }
    }
    /// set(DAY_OF_YEAR, get(DAY_OF_YEAR)+1), followed by pending clock-field edits.
    pub fn next_day_clock(&self, fields: [i32; 4]) {
        unsafe { native_gregorian_calendar_next_day_clock(self.0.as_ptr(), fields.as_ptr()); }
    }
    /// Change HOUR_OF_DAY only, preserving all other fields and deferred normalization.
    pub fn set_hour_of_day(&self, hour: i32) {
        unsafe { native_gregorian_calendar_set_hour(self.0.as_ptr(), hour); }
    }
    /// Original getTimeInMillis, completing pending fields first.
    pub fn time_in_millis(&self) -> i64 {
        unsafe { native_gregorian_calendar_time(self.0.as_ptr()) }
    }
    /// Original YEAR, MONTH (zero-based), DAY_OF_MONTH, HOUR_OF_DAY, MINUTE and SECOND.
    /// Uses the same object's complete(), TimeZone and default Gregorian/Julian cutover.
    pub fn date_and_clock_fields(&self) -> [i32; 6] {
        let mut fields = [0; 6];
        unsafe { native_gregorian_calendar_date_clock(self.0.as_ptr(), fields.as_mut_ptr()); }
        fields
    }
    /// Original YEAR and DAY_OF_YEAR fields after complete(), including the 1582 cutover.
    pub fn year_and_day_of_year(&self) -> [i32; 2] {
        let mut fields = [0; 2];
        unsafe { native_gregorian_calendar_year_day(self.0.as_ptr(), fields.as_mut_ptr()); }
        fields
    }
    /// Calendar.clear(); Calendar.set(YEAR, year), still pending until getTimeInMillis.
    pub fn clear_and_set_year(&self, year: i32) {
        unsafe { native_gregorian_calendar_clear_set_year(self.0.as_ptr(), year); }
    }
    /// The same Calendar object's selected TimeZone ID, including the Locale `tz` extension.
    pub fn zone_id(&self) -> String {
        unsafe extern "C" fn receive(context: *mut c_void, value: *const u8, length: usize) {
            *context.cast::<String>() = String::from_utf8_lossy(
                std::slice::from_raw_parts(value, length)).into_owned();
        }
        let mut id = String::new();
        unsafe { native_gregorian_calendar_zone_id(self.0.as_ptr(),
            (&mut id as *mut String).cast(), receive); }
        id
    }
    /// Calendar.getTimeZone returns the same original TimeZone object, retained for the
    /// caller before the Gregorian owner's monitor is released.
    pub fn time_zone(&self) -> TimeZone {
        unsafe { TimeZone::from_retained_raw(native_gregorian_calendar_get_zone(self.0.as_ptr())) }
    }
    /// Original Calendar.DAY_OF_WEEK, Sunday=1 through Saturday=7, from this same
    /// zone-adjusted GregorianCalendar rather than a separate date calculation.
    pub fn day_of_week(&self) -> i32 {
        unsafe { native_gregorian_calendar_day_of_week(self.0.as_ptr()) }
    }
    /// Calendar.setTimeZone replaces this same object's zone and invalidates its local fields;
    /// the original TimeZone owner is retained until another replacement or calendar release.
    pub fn set_time_zone(&self, zone: &TimeZone) {
        unsafe { self.set_time_zone_raw(zone.as_raw()); }
    }
    /// # Safety
    /// `zone` is a live original TimeZone reference for this call; the owner retains it.
    pub unsafe fn set_time_zone_raw(&self, zone: *const c_void) {
        native_gregorian_calendar_set_zone(self.0.as_ptr(), zone);
    }
}
#[cfg(native_icu_date_core)]
impl GregorianCalendar {
    /// Original clear, preserving the same calendar allocation and timezone.
    #[cfg(native_icu_date_core)]
    pub fn clear(&self) {
        extern "C" { fn native_gregorian_calendar_clear(calendar: *mut c_void); }
        unsafe { native_gregorian_calendar_clear(self.0.as_ptr()); }
    }
    /// Original deferred set on the field space actually issued by calendar-common Time.
    #[cfg(native_icu_date_core)]
    pub fn set_field(&self, field: i32, value: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_gregorian_calendar_set_field(calendar: *mut c_void,
            field: i32, value: i32) -> *mut c_void; }
        let error = unsafe { native_gregorian_calendar_set_field(self.0.as_ptr(), field, value) };
        if error.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
    /// Original get completes this same object's pending field edits.
    #[cfg(native_icu_date_core)]
    pub fn field(&self, field: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_gregorian_calendar_get_field(calendar: *mut c_void,
            field: i32, output: *mut i32) -> *mut c_void; }
        let mut out = std::mem::MaybeUninit::uninit();
        let error = unsafe { native_gregorian_calendar_get_field(self.0.as_ptr(), field, out.as_mut_ptr()) };
        if error.is_null() { Ok(unsafe { out.assume_init() }) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
    /// Original add, with absolute clock arithmetic and zone-adjusted local date arithmetic.
    #[cfg(native_icu_date_core)]
    pub fn add_field(&self, field: i32, amount: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_gregorian_calendar_add_field(calendar: *mut c_void,
            field: i32, amount: i32) -> *mut c_void; }
        let error = unsafe { native_gregorian_calendar_add_field(self.0.as_ptr(), field, amount) };
        if error.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
    /// Original selected fixed/date/week maxima; pending fields normalize only on a clone.
    #[cfg(native_icu_date_core)]
    pub fn actual_maximum(&self, field: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_gregorian_calendar_maximum_field(calendar: *mut c_void,
            field: i32, output: *mut i32) -> *mut c_void; }
        let mut out = std::mem::MaybeUninit::uninit();
        let error = unsafe { native_gregorian_calendar_maximum_field(self.0.as_ptr(), field, out.as_mut_ptr()) };
        if error.is_null() { Ok(unsafe { out.assume_init() }) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
    /// Original setFirstDayOfWeek, on Time's actual cleared calendar.
    #[cfg(native_icu_date_core)]
    pub fn set_first_day_of_week(&self, value: i32) {
        extern "C" { fn native_gregorian_calendar_first_day(calendar: *mut c_void, value: i32); }
        unsafe { native_gregorian_calendar_first_day(self.0.as_ptr(), value); }
    }
    /// Original setMinimalDaysInFirstWeek, after Time's first-day write.
    #[cfg(native_icu_date_core)]
    pub fn set_minimal_days_in_first_week(&self, value: i32) {
        extern "C" { fn native_gregorian_calendar_minimal_days(calendar: *mut c_void, value: i32); }
        unsafe { native_gregorian_calendar_minimal_days(self.0.as_ptr(), value); }
    }
    /// Original compareTo evaluates the other Calendar first and normalizes pending values
    /// only on private clones, leaving both actual Calendar fields/stamps unchanged.
    #[cfg(native_icu_date_core)]
    pub fn compare_to(&self, other: &Self) -> i32 {
        extern "C" { fn native_gregorian_calendar_compare(left: *const c_void, right: *const c_void) -> i32; }
        unsafe { native_gregorian_calendar_compare(self.0.as_ptr(), other.0.as_ptr()) }
    }
}
impl Drop for GregorianCalendar {
    fn drop(&mut self) {
        unsafe {
            native_gregorian_calendar_release(self.0.as_ptr());
        }
    }
}
