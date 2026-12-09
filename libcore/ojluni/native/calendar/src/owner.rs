// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.util.Calendar.getInstance default inputs and Gregorian clock/day consumer.
//! Unused year/week/roll fields are not supplied by this boundary. Full LocaleData/week-data
//! constructor coverage remains explicit work; this is not the public Calendar surface.
#![allow(missing_docs)]


#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[cfg(not(native_core_oj_image))]
extern crate self as native_calendar;

use native_calendar_abi::View;
#[cfg(not(native_icu_date_core))]
use crate::native_gregorian_calendar_client::GregorianCalendar;
#[cfg(native_icu_date_core)]
use core_oj_root::native_gregorian_calendar::PlatformCalendar as GregorianCalendar;
use native_icu_ulocale_abi as ulocale;
use native_locale_client::{Category, Extension, FieldsError, LocaleValue};
use native_time_zone_abi as tz;
use native_time_zone_client::InitializationFailure;
#[cfg(not(native_icu_date_core))]
use native_time_zone_client::TimeZone;
#[cfg(native_icu_date_core)]
use core_oj_root::native_time_zone::TimeZone;
use std::{ffi::c_void, mem::MaybeUninit, ptr};
#[cfg(native_icu_date_core)]
use native_core_libart::native_locale_data;
/// Same original Calendar cache; implementation is compiled once in CoreOj.
#[cfg(native_icu_date_core)]
pub use core_oj_root::native_calendar_week_data::constructor_week_count;
#[cfg(not(native_framework_libcore))]
extern "C" {
    fn native_libcore_icu_convert_to_tz_id(
        input: *const u8,
        length: usize,
        found: *mut bool,
    ) -> *mut c_void;
}

#[cfg(native_framework_libcore)]
use crate::native_libcore_icu::convert_to_tz_id;

#[cfg(not(native_framework_libcore))]
fn convert_to_tz_id(input: &[u8]) -> (*mut c_void, bool) {
    let mut found = false;
    let mapping = unsafe {
        native_libcore_icu_convert_to_tz_id(input.as_ptr(), input.len(), &mut found)
    };
    (mapping, found)
}
struct Outcome {
    value: Option<GregorianCalendar>,
    code: i32,
    detail: i32,
    auxiliary: i32,
    default_result: *mut c_void,
    mapping: *mut c_void,
    source: *const c_void,
    message: String,
    initialization: Option<InitializationFailure>,
    #[cfg(native_icu_date_core)]
    original: Option<native_block_guard_abi::Failure>,
    #[cfg(native_icu_date_core)]
    locale_error: Option<native_locale_client::DefaultError>,
    #[cfg(native_icu_date_core)]
    week_error: Option<native_locale_data::CalendarDataError>,
    #[cfg(native_icu_date_core)]
    week: [i32; 2],
}
impl Outcome {
    fn new() -> Self {
        Self {
            value: None,
            code: 0,
            detail: 0,
            auxiliary: 0,
            default_result: ptr::null_mut(),
            mapping: ptr::null_mut(),
            source: ptr::null(),
            message: String::new(),
            initialization: None,
            #[cfg(native_icu_date_core)] original: None,
            #[cfg(native_icu_date_core)] locale_error: None,
            #[cfg(native_icu_date_core)] week_error: None,
            #[cfg(native_icu_date_core)] week: [0; 2],
        }
    }
    unsafe fn initialize(&mut self, supplied: Option<LocaleValue>) {
        let locale = match supplied.map_or_else(|| LocaleValue::default_category(Category::Format), Ok) {
            Ok(v) => v,
            Err(e) => {
                self.code = 1;
                self.detail = e.code;
                self.auxiliary = e.detail;
                #[cfg(native_icu_date_core)] { self.locale_error = Some(e); }
                return;
            }
        };
        // Calendar.defaultTimeZone always gets the libcore default clone BEFORE reading tz.
        self.default_result = tz::native_time_zone_default();
        let mut view = MaybeUninit::uninit();
        tz::native_time_zone_default_view(self.default_result, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 {
            self.code = 2;
            self.detail = view.code;
            self.source = self.default_result;
            self.initialization = InitializationFailure::from_raw(
                tz::native_time_zone_default_take_zone_failure(self.default_result),
            );
            #[cfg(native_icu_date_core)]
            {
                let original = if view.code == 2 { view.supplier }
                    else if view.code == 3 && !view.file.is_null() { (*view.file).policy }
                    else { ptr::null() };
                if let Some(original) = original.as_ref() {
                    self.original = Some(native_block_guard_abi::Failure {
                        payload: self.default_result, destroy: Some(tz::native_time_zone_default_release),
                        describe: None, runtime_exception: original.runtime_exception, readout: original.readout });
                    self.default_result = ptr::null_mut();
                } else if view.code == 4 { self.original = Some(oom()); }
            }
            return;
        }
        let fields = match locale.fields() {
            Ok(v) => v,
            Err(e) => {
                self.code = 6;
                self.detail = match e {
                    FieldsError::Allocation => 1,
                    FieldsError::OwnerProtocol => 2,
                };
                #[cfg(native_icu_date_core)]
                if self.detail == 1 { self.original = Some(oom()); }
                return;
            }
        };
        let short = fields.extensions.iter().find_map(|e| match e {
            Extension::Keyword { key, value } if key == "tz" => Some(value),
            _ => None,
        });
        let mut explicit = None;
        if let Some(short) = short {
            let (mapping, found) = convert_to_tz_id(short.as_bytes());
            self.mapping = mapping;
            let mut mapped = MaybeUninit::uninit();
            ulocale::native_icu_ulocale_view(self.mapping, mapped.as_mut_ptr());
            let mapped = mapped.assume_init();
            if mapped.code != 0 {
                self.code = 3;
                self.detail = mapped.code;
                self.auxiliary = mapped.detail;
                // The Calendar error owns `mapping`; this borrowed source is protected until
                // its final release, including failed lookup and later TimeZone construction.
                self.source = self.mapping;
                #[cfg(native_icu_date_core)]
                if mapped.code == 100 {
                    let original = ulocale::native_icu_ulocale_take_data_error(self.mapping)
                        .cast::<native_block_guard_abi::Failure>();
                    if !original.is_null() { self.original = Some(ptr::read(original)); }
                }
            }
            // This standalone mapping uses ICU4C and owns no Rust resource/cleanup chain.
            if self.code != 0 {
                return;
            }
            if found {
                match TimeZone::get(std::slice::from_raw_parts(
                    mapped.name.data,
                    mapped.name.length,
                )) {
                    Ok(v) => explicit = Some(v),
                    Err(e) => {
                        self.code = 4;
                        self.detail = e.code;
                        self.message = e.message;
                        self.initialization = e.initialization;
                        return;
                    }
                }
            }
        }
        #[cfg(not(native_icu_date_core))]
        let selected = explicit.as_ref().map_or(view.zone, TimeZone::as_raw);
        #[cfg(native_icu_date_core)]
        {
            self.week = match constructor_week_count(&locale) {
                Ok(week) => week,
                Err(error) => { self.code = 7; self.week_error = Some(error); return; },
            };
        }
        // The constructor's clock read is here, not earlier than default/locale selection.
        let mut now = libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        libc::gettimeofday(&mut now, ptr::null_mut());
        #[allow(clippy::unnecessary_cast)]
        let millis = (now.tv_sec as i64)
            .wrapping_mul(1000)
            .wrapping_add(now.tv_usec as i64 / 1000);
        #[cfg(native_icu_date_core)]
        {
            let selected = explicit.unwrap_or_else(|| unsafe { TimeZone::retain_borrowed(view.zone) });
            self.value = Some(GregorianCalendar::with_zone_time_and_week(selected, millis, self.week));
        }
        #[cfg(not(native_icu_date_core))]
        { self.value = Some(GregorianCalendar::with_borrowed_zone_and_time(selected, millis)); }
        // No extra default clone or mapping result is kept alive for successful objects.
        self.release_inputs();
    }
    fn initialize_for_zone(&mut self, construct: impl FnOnce(i64) -> GregorianCalendar) {
        // Calendar.getInstance(zone) evaluates the supplied TimeZone first, then
        // Locale.getDefault(FORMAT); it does not consult defaultTimeZone(locale).
        if let Err(e) = LocaleValue::default_category(Category::Format) {
            self.code = 1;
            self.detail = e.code;
            self.auxiliary = e.detail;
            #[cfg(native_icu_date_core)] { self.locale_error = Some(e); }
            return;
        }
        let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
        unsafe { libc::gettimeofday(&mut now, ptr::null_mut()); }
        #[allow(clippy::unnecessary_cast)]
        let millis = (now.tv_sec as i64)
            .wrapping_mul(1000)
            .wrapping_add(now.tv_usec as i64 / 1000);
        self.value = Some(construct(millis));
    }
    unsafe fn release_inputs(&mut self) {
        if !self.mapping.is_null() {
            // View.name/source borrow this exact outcome. Release only after the selected
            // TimeZone retained its own object, or when the failed Calendar lease is dropped.
            assert!(ulocale::native_icu_ulocale_result_release(self.mapping));
            self.mapping = ptr::null_mut();
        }
        if !self.default_result.is_null() {
            tz::native_time_zone_default_release(self.default_result);
            self.default_result = ptr::null_mut();
        }
    }
}
impl Drop for Outcome {
    fn drop(&mut self) {
        unsafe {
            self.release_inputs();
            #[cfg(native_icu_date_core)]
            if let Some(original) = self.original.take() {
                if let Some(destroy) = original.destroy { destroy(original.payload); }
            }
        }
    }
}

#[cfg(native_icu_date_core)]
fn oom() -> native_block_guard_abi::Failure {
    native_throwable_reference_sdk::out_of_memory()
        .map_or_else(|error| error.into_original(), |value| value.into_original())
}

/// Same-platform selected Calendar constructor failure. Its private phase protects every
/// borrowed default/mapping/ZoneInfo source until a real original guard is moved or dropped.
#[cfg(native_icu_date_core)]
pub struct SelectedError(Outcome);
#[cfg(native_icu_date_core)]
impl Outcome {
    fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        if let Some(original) = &self.original {
            return unsafe { original.readout.cast::<native_throwable_print_abi::BorrowedException>()
                .as_ref().copied() };
        }
        if let Some(error) = &self.locale_error { return error.exception_readout(); }
        if let Some(error) = &self.week_error { return error.exception_readout(); }
        self.initialization.as_ref().and_then(|failure| failure.view().1).and_then(|original|
            unsafe { original.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied() })
    }
}
#[cfg(native_icu_date_core)]
impl SelectedError {
    /// Borrows the same original Throwable; no phase code supplies its class.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        self.0.exception_readout()
    }
    /// Transfers the original once, retaining its real context through the existing owner
    /// release function. No new C take/getter, callback or Throwable capture is introduced.
    pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> {
        if let Some(original) = self.0.original.take() { return Some(original); }
        if let Some(error) = &mut self.0.locale_error { return error.take_original_failure(); }
        if let Some(error) = &mut self.0.week_error { return error.take_original_failure(); }
        let initialization = self.0.initialization.as_ref()?;
        let original = initialization.view().1?;
        let runtime_exception = original.runtime_exception; let readout = original.readout;
        // The old ZoneInfoDb release consumes an opaque owner reference. Pointer constness
        // here is only the Rust function-pointer projection of that existing release ABI.
        extern "C" { fn native_zone_info_db_failure_release(handle: *mut c_void); }
        let payload = self.0.initialization.take().expect("same initialization lease").into_raw();
        Some(native_block_guard_abi::Failure { payload: payload.cast_mut(),
            destroy: Some(native_zone_info_db_failure_release), describe: None,
            runtime_exception, readout })
    }
}
#[cfg(native_icu_date_core)]
impl std::fmt::Debug for SelectedError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Calendar original constructor failure {}/{}", self.0.code, self.0.detail)
    }
}
// SAFETY: only nonzero failed Outcome values construct this type, before any
// successful Calendar is published. Every pointer owns the same immutable
// native/Locale/TimeZone failure lease already carried by client::ErrorResult
// (which is Send+Sync). Readouts are resident, not MAIN Rc callbacks. Transferring
// a failure needs unique &mut self; no mutable calendar or field loan is shared.
#[cfg(native_icu_date_core)]
unsafe impl Send for SelectedError {}
#[cfg(native_icu_date_core)]
unsafe impl Sync for SelectedError {}
#[cfg(native_icu_date_core)]
impl std::fmt::Display for SelectedError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Calendar factory error {}/{}", self.0.code, self.0.detail)
    }
}
#[cfg(native_icu_date_core)]
impl std::error::Error for SelectedError {}
#[cfg(native_icu_date_core)]
impl SelectedError {
    /// Transfers the same original failure once. The failed immutable factory
    /// result has the same resident cross-thread ownership as the old client
    /// ErrorResult; no successful Calendar or mutable field loan is shared here.
    pub fn into_callback_failure(mut self) -> native_handler_runtime::CallbackFailure {
        if let Some(readout) = self.exception_readout() {
            if let Some(original) = self.take_original_failure() {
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
        // A genuine existing Native factory/transport failure retains its full
        // original outcome. A phase code never invents a Java exception class.
        native_handler_runtime::CallbackFailure::new(self)
    }
}
/// Calendar state retained during the selected SimpleDateFormat constructor.
#[cfg(native_icu_date_core)]
pub struct SelectedCalendar { calendar: GregorianCalendar, _week: [i32; 2] }
#[cfg(native_icu_date_core)]
impl SelectedCalendar {
    /// Borrows this Calendar's captured original default/locale-selected zone ID.
    /// No TimeZone default or ICU global state is queried again.
    pub fn time_zone_id(&self) -> String { self.calendar.zone_id() }

    /// The original formatter's Calendar.setTime(Date) updates this same private object.
    pub fn set_time_in_millis(&mut self, millis: i64) {
        self.calendar.set_time_in_millis(millis);
    }

    /// Original ordered HOUR_OF_DAY, MINUTE, SECOND and MILLISECOND edits.
    pub fn set_clock_fields(&mut self, fields: [i32; 4]) {
        self.calendar.set_clock_fields(fields);
    }

    /// Original local calendar day addition.
    pub fn add_days(&mut self, days: i32) {
        self.calendar.add_days(days);
    }

    /// Sets the next local day and pending clock fields in original order.
    pub fn next_day_clock(&mut self, fields: [i32; 4]) {
        self.calendar.next_day_clock(fields);
    }

    /// Original hour field edit, retaining the other pending clock fields.
    pub fn set_hour_of_day(&mut self, hour: i32) {
        self.calendar.set_hour_of_day(hour);
    }

    /// Original YEAR and DAY_OF_YEAR of the same completed Calendar.
    pub fn year_and_day_of_year(&mut self) -> [i32; 2] {
        self.calendar.year_and_day_of_year()
    }

    /// Clears this Calendar then assigns its pending YEAR field.
    pub fn clear_and_set_year(&mut self, year: i32) {
        self.calendar.clear_and_set_year(year);
    }

    /// Retains this Calendar's current TimeZone object.
    pub fn time_zone(&self) -> TimeZone { self.calendar.time_zone() }

    /// Original local Calendar.DAY_OF_WEEK read.
    pub fn day_of_week(&mut self) -> i32 { self.calendar.day_of_week() }

    /// Original completed HOUR_OF_DAY and MINUTE read.
    pub fn hour_and_minute(&mut self) -> [i32; 2] {
        let fields = self.calendar.date_and_clock_fields();
        [fields[3], fields[4]]
    }

    /// DateFormat.setTimeZone updates this same constructor-selected Calendar, not a
    /// new Calendar.getInstance lookup or a mutation of libcore/ICU's default state.
    pub fn set_time_zone(&mut self, zone: &TimeZone) {
        self.calendar.set_time_zone(zone);
    }

    /// Actual first-day/minimal-days data already captured by this Calendar constructor.
    pub fn week_count_data(&self) -> [i32; 2] { self._week }

    /// Original Calendar.set with the same pending fields and stamps.
    pub fn set_field(&self, field: i32, value: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> { self.calendar.set_field(field, value) }
    /// Original Calendar.get completes this same object.
    pub fn field(&self, field: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> { self.calendar.field(field) }
    /// Original Calendar.add on the same Gregorian object and zone.
    pub fn add_field(&self, field: i32, amount: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> { self.calendar.add_field(field, amount) }
    /// Original getActualMaximum, preserving clone-only pending-field normalization.
    pub fn actual_maximum(&self, field: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> { self.calendar.actual_maximum(field) }
    /// Original getTimeInMillis, including pending field completion.
    pub fn time_in_millis(&self) -> i64 { self.calendar.time_in_millis() }

    /// The constructor's later initializeDefaultCentury clock is evaluated after the
    /// formatter clone. The parsing-only Date/window object is not exposed by toPattern.
    pub fn initialize_default_century(&mut self) {
        let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
        unsafe { libc::gettimeofday(&mut now, ptr::null_mut()); }
        #[allow(clippy::unnecessary_cast)]
        let millis = (now.tv_sec as i64).wrapping_mul(1000).wrapping_add(now.tv_usec as i64 / 1000);
        self.calendar.set_time_in_millis(millis);
    }
}
/// Explicit Locale factory for same-product constructors, preserving the original default
/// zone→tz extension→week data→constructor clock and its same original error objects.
#[cfg(native_icu_date_core)]
// Preserve the actual failed construction and its original leases by value.
#[allow(clippy::result_large_err)]
pub fn get_instance_for_locale_owned(locale: &LocaleValue) -> Result<SelectedCalendar, SelectedError> {
    let mut outcome = Outcome::new();
    unsafe { outcome.initialize(Some(locale.clone())); }
    if outcome.code != 0 { return Err(SelectedError(outcome)); }
    Ok(SelectedCalendar { calendar: outcome.value.take().expect("successful original Calendar"),
        _week: outcome.week })
}
/// Original default FORMAT locale, default/extension zone, week data and clock
/// factory for platform Rust callers. No C client or second default lookup.
#[cfg(native_icu_date_core)]
#[allow(clippy::result_large_err)]
pub fn get_instance_owned() -> Result<SelectedCalendar, SelectedError> {
    let mut outcome = Outcome::new();
    unsafe { outcome.initialize(None); }
    if outcome.code != 0 { return Err(SelectedError(outcome)); }
    Ok(SelectedCalendar { calendar: outcome.value.take().expect("successful original Calendar"),
        _week: outcome.week })
}
/// Same original Calendar.getInstance(TimeZone) construction for platform consumers.
#[cfg(native_icu_date_core)]
pub fn get_instance_for_zone_owned(zone: &core_oj_root::native_time_zone::TimeZone)
    -> Result<SelectedCalendar, SelectedError> {
    let mut outcome = Outcome::new();
    outcome.initialize_for_zone(|millis| GregorianCalendar::with_zone_time_and_week(zone.clone(), millis, [1, 1]));
    if outcome.code != 0 { return Err(SelectedError(outcome)); }
    Ok(SelectedCalendar { calendar: outcome.value.take().expect("successful original Calendar"), _week: outcome.week })
}
/// Original default-input order; returned nonzero results retain their actual owner failures.
#[no_mangle]
pub extern "C" fn native_calendar_get_instance() -> *mut c_void {
    let mut result = Outcome::new();
    unsafe {
        result.initialize(None);
    }
    Box::into_raw(Box::new(result)).cast()
}
/// # Safety
/// `locale` borrows a live immutable Locale from the shared libcore owner.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_get_instance_for_locale(locale: *const c_void) -> *mut c_void {
    let mut result = Outcome::new();
    result.initialize(Some(LocaleValue::clone_borrowed(locale)));
    Box::into_raw(Box::new(result)).cast()
}
/// # Safety
/// `zone` borrows a live original TimeZone through the factory call. The calendar
/// retains it independently; the caller may then release its own reference.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_get_instance_for_zone(zone: *const c_void) -> *mut c_void {
    let mut result = Outcome::new();
    result.initialize_for_zone(|millis| {
        #[cfg(native_icu_date_core)]
        { GregorianCalendar::with_borrowed_zone_time_and_week(zone, millis, [1, 1]) }
        #[cfg(not(native_icu_date_core))]
        { GregorianCalendar::with_borrowed_zone_and_time(zone, millis) }
    });
    Box::into_raw(Box::new(result)).cast()
}
/// # Safety
/// result is live and out is writable; pointers in the view borrow result.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_result_view(result: *const c_void, out: *mut View) {
    let r = &*result.cast::<Outcome>();
    *out = View {
        code: r.code,
        detail: r.detail,
        auxiliary: r.auxiliary,
        source: r.source,
        message: r.message.as_ptr(),
        message_length: r.message.len(),
        original: {
            #[cfg(native_icu_date_core)]
            { r.exception_readout().unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE) }
            #[cfg(not(native_icu_date_core))]
            { native_throwable_print_abi::BorrowedException::UNAVAILABLE }
        },
    };
}
/// # Safety
/// result is live; release a non-null returned cause through ZoneInfoDb.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_result_zone_failure(
    result: *const c_void,
) -> *const c_void {
    (*result.cast::<Outcome>())
        .initialization
        .as_ref()
        .map_or(ptr::null(), |e| e.clone().into_raw())
}
/// # Safety
/// result is successful, live, and exclusively borrowed for this operation.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_set_time(result: *mut c_void, millis: i64) {
    (*result.cast::<Outcome>())
        .value
        .as_mut()
        .unwrap()
        .set_time_in_millis(millis);
}
/// # Safety
/// result is successful/exclusive and fields contains four readable clock values.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_set_clock(result: *mut c_void, fields: *const i32) {
    (*result.cast::<Outcome>())
        .value
        .as_mut()
        .unwrap()
        .set_clock_fields(std::slice::from_raw_parts(fields, 4).try_into().unwrap());
}
/// # Safety
/// result is successful, live, and exclusively borrowed for this operation.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_add_days(result: *mut c_void, days: i32) {
    (*result.cast::<Outcome>())
        .value
        .as_mut()
        .unwrap()
        .add_days(days);
}
/// Original selected Calendar.add(Calendar.HOUR,amount), through its same Gregorian owner.
/// # Safety
/// result is a successful retained Calendar and exclusively borrowed for this mutation.
// API: M:java.util.Calendar#add(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_calendar_add_hours(result: *mut c_void, amount: i32) -> *mut c_void {
    #[cfg(native_icu_date_core)]
    {
        (*result.cast::<Outcome>()).value.as_ref().expect("successful Calendar")
            .add_field(10, amount).err()
            .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
    }
    #[cfg(not(native_icu_date_core))]
    {
        let _ = (result, amount);
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Calendar.HOUR add is unavailable in the old non-Core Calendar owner")).into_owned_handle()
    }
}
/// Original Calendar.before's same-object Gregorian compareTo. Right millis precedes left;
/// the mature owner preserves pending fields by normalizing only a private clone.
/// # Safety
/// Both operands are successful retained Calendars; output is writable only on success.
// API: M:java.util.Calendar#before(Object)
#[no_mangle]
pub unsafe extern "C" fn native_calendar_before(result: *const c_void, other: *const c_void,
    output: *mut bool) -> *mut c_void {
    #[cfg(native_icu_date_core)]
    {
        let left = (*result.cast::<Outcome>()).value.as_ref().expect("successful Calendar");
        let right = (*other.cast::<Outcome>()).value.as_ref().expect("successful Calendar");
        output.write(left.compare_to(right) < 0);
        std::ptr::null_mut()
    }
    #[cfg(not(native_icu_date_core))]
    {
        let _ = (result, other, output);
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Calendar.before is unavailable in the old non-Core Calendar owner")).into_owned_handle()
    }
}
/// # Safety
/// result is successful/exclusive and fields contains four readable clock values.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_next_day_clock(result: *mut c_void, fields: *const i32) {
    (*result.cast::<Outcome>()).value.as_mut().unwrap()
        .next_day_clock(std::slice::from_raw_parts(fields, 4).try_into().unwrap());
}
/// # Safety
/// result is successful, live and exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_set_hour(result: *mut c_void, hour: i32) {
    (*result.cast::<Outcome>()).value.as_mut().unwrap().set_hour_of_day(hour);
}
/// # Safety
/// result is successful, live, and exclusively borrowed for this operation.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_time(result: *mut c_void) -> i64 {
    (*result.cast::<Outcome>())
        .value
        .as_mut()
        .unwrap()
        .time_in_millis()
}
/// # Safety
/// `result` is successful/exclusive and `fields` points to two writable i32 values.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_year_day(result: *mut c_void, fields: *mut i32) {
    let values = (*result.cast::<Outcome>()).value.as_mut().unwrap().year_and_day_of_year();
    ptr::copy_nonoverlapping(values.as_ptr(), fields, values.len());
}
/// # Safety
/// `result` is successful, live, and exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_clear_set_year(result: *mut c_void, year: i32) {
    (*result.cast::<Outcome>()).value.as_mut().unwrap().clear_and_set_year(year);
}
/// # Safety
/// `result` is successful and live; the callback copies the selected TimeZone ID synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_zone_id(result: *const c_void, context: *mut c_void,
    value: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let id = (*result.cast::<Outcome>()).value.as_ref().unwrap().zone_id();
    value(context, id.as_ptr(), id.len());
}
/// # Safety
/// `result` is successful and live; the returned TimeZone is retained by its owner and must
/// be released through the matching TimeZone client lease.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_get_zone(result: *const c_void) -> *const c_void {
    (*result.cast::<Outcome>()).value.as_ref().unwrap().time_zone().into_raw()
}
/// # Safety
/// `result` is successful and exclusively borrowed; `zone` is a live original TimeZone
/// reference retained by its GregorianCalendar before this call returns.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_set_zone(result: *mut c_void, zone: *const c_void) {
    (*result.cast::<Outcome>()).value.as_mut().unwrap().set_time_zone_raw(zone);
}
/// # Safety
/// `result` is successful/exclusive and `fields` points to six writable i32 values.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_date_clock(result: *mut c_void, fields: *mut i32) {
    let values = (*result.cast::<Outcome>()).value.as_mut().unwrap().date_and_clock_fields();
    ptr::copy_nonoverlapping(values.as_ptr(), fields, values.len());
}
/// # Safety
/// `result` is successful, live, and exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_day_of_week(result: *mut c_void) -> i32 {
    (*result.cast::<Outcome>()).value.as_mut().unwrap().day_of_week()
}
/// # Safety
/// result is owned, no longer borrowed, and released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_calendar_result_release(result: *mut c_void) {
    drop(Box::from_raw(result.cast::<Outcome>()));
}
