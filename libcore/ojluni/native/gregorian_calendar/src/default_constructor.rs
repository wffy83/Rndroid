// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GregorianCalendar() inputs, distinct from Calendar.getInstance/defaultTimeZone(locale).
//! Week-data fields remain outside the date/clock projection exposed by this owner.
#[cfg(not(native_icu_date_core))]
mod full {
use native_locale_client::{Category, DefaultError, LocaleValue};
use native_time_zone_abi as tz;
use std::{ffi::c_void, ptr};

#[repr(C)]
#[cfg(not(native_calendar_date_diagnostic))]
struct SymbolsView { code: i32, detail: i32, query_code: i32, source: *const c_void }
#[repr(C)]
#[cfg(not(native_calendar_date_diagnostic))]
struct Failure { payload: *mut c_void, destroy: *mut c_void, describe: *mut c_void }
#[repr(C)]
#[cfg(not(native_calendar_date_diagnostic))]
struct Span { data: *const u16, length: usize }
#[repr(C)]
#[cfg(not(native_calendar_date_diagnostic))]
struct ULocaleView { code: i32, detail: i32, owner_code: i32, source: *const c_void,
    name: Span, language: Span, script: Span, region: Span }
#[repr(C)]
#[cfg(not(native_calendar_date_diagnostic))]
struct WeekView { code: i32, detail: i32, query_code: i32, source: *const c_void,
    fields: [i32; 6] }
#[cfg(not(native_calendar_date_diagnostic))]
extern "C" {
    fn native_locale_data_date_initialize(locale: *const c_void) -> *mut c_void;
    fn native_locale_data_date_view(result: *const c_void, source: *mut SymbolsView,
        read_error: *mut i32, initialized_fields: *mut usize);
    fn native_locale_data_date_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    fn native_locale_data_date_release(result: *mut c_void) -> bool;
    fn native_icu_ulocale_for_locale(locale: *const c_void) -> *mut c_void;
    fn native_icu_ulocale_view(result: *const c_void, output: *mut ULocaleView);
    fn native_icu_ulocale_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    fn native_icu_ulocale_result_drained(result: *const c_void) -> bool;
    fn native_icu_ulocale_result_release(result: *mut c_void) -> bool;
    fn native_icu_calendar_constructor_week(name: *const u16, length: usize) -> *mut c_void;
    fn native_icu_calendar_week_view(result: *const c_void, output: *mut WeekView);
    fn native_icu_calendar_week_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    fn native_icu_calendar_week_release(result: *mut c_void) -> bool;
}

struct Outcome {
    calendar: *mut c_void,
    zone: *mut c_void,
    locale_error: Option<DefaultError>,
    #[cfg_attr(native_calendar_date_diagnostic, allow(dead_code))]
    date_result: *mut c_void,
    date_status: i32,
    #[cfg_attr(native_calendar_date_diagnostic, allow(dead_code))]
    week_result: *mut c_void,
    week_status: i32,
}
impl Drop for Outcome {
    fn drop(&mut self) { unsafe {
        if !self.calendar.is_null() { super::super::native_gregorian_calendar_release(self.calendar); }
        if !self.zone.is_null() { tz::native_time_zone_default_release(self.zone); }
        #[cfg(not(native_calendar_date_diagnostic))]
        {
        if !self.date_result.is_null() {
            let mut failure = Failure { payload: ptr::null_mut(), destroy: ptr::null_mut(), describe: ptr::null_mut() };
            while native_locale_data_date_cleanup_next(self.date_result, &mut failure) {
                // A failed Cleaner step must not be silently discarded at this owner boundary.
                assert!(failure.payload.is_null());
            }
            let _ = native_locale_data_date_release(self.date_result);
        }
        if !self.week_result.is_null() {
            let mut failure = Failure { payload: ptr::null_mut(), destroy: ptr::null_mut(), describe: ptr::null_mut() };
            while native_icu_calendar_week_cleanup_next(self.week_result, &mut failure) {
                assert!(failure.payload.is_null());
            }
            let _ = native_icu_calendar_week_release(self.week_result);
        }
        }
    } }
}

/// Original default inputs are evaluated left-to-right, before the constructor clock read.
#[no_mangle]
pub extern "C" fn native_gregorian_calendar_default_create() -> *mut c_void {
    let mut result = Box::new(Outcome { calendar: ptr::null_mut(),
        zone: unsafe { tz::native_time_zone_default_ref() }, locale_error: None,
        date_result: ptr::null_mut(), date_status: 0, week_result: ptr::null_mut(), week_status: 0 });
    let mut view = std::mem::MaybeUninit::uninit();
    unsafe { tz::native_time_zone_default_view(result.zone, view.as_mut_ptr()); }
    let view = unsafe { view.assume_init() };
    if view.code != 0 { return Box::into_raw(result).cast(); }
    let locale = match LocaleValue::default_category(Category::Format) {
        Ok(locale) => locale,
        Err(error) => {
            unsafe { tz::native_time_zone_default_release(result.zone); }
            result.zone = ptr::null_mut();
            result.locale_error = Some(error);
            return Box::into_raw(result).cast();
        }
    };
    #[cfg(native_calendar_date_diagnostic)]
    {
        // Only the current Native recovery diagnostic product selects this branch. Preserve
        // the original default-TimeZone/FORMAT inputs before reporting the actual date-data
        // gap; this is not an ICU error, empty data, successful Calendar, or final product.
        let _ = &locale;
        result.date_status = -1;
        Box::into_raw(result).cast()
    }
    #[cfg(not(native_calendar_date_diagnostic))]
    {
    result.date_result = unsafe { native_locale_data_date_initialize(locale.as_raw()) };
    let mut date_view = SymbolsView { code: 0, detail: 0, query_code: 0, source: ptr::null() };
    let mut read_error = 0;
    let mut fields = 0usize;
    unsafe { native_locale_data_date_view(result.date_result, &mut date_view, &mut read_error, &mut fields); }
    if date_view.code != 0 || read_error != 0 || fields != 14 {
        result.date_status = if date_view.code != 0 { date_view.code } else if read_error != 0 { read_error } else { 6 };
        return Box::into_raw(result).cast();
    }
    // Successful date phase has no retained Java-visible object here; release it only after
    // all original cleanup steps, before the Calendar object is published.
    unsafe {
        let mut failure = Failure { payload: ptr::null_mut(), destroy: ptr::null_mut(), describe: ptr::null_mut() };
        while native_locale_data_date_cleanup_next(result.date_result, &mut failure) {
            assert!(failure.payload.is_null());
        }
        if !native_locale_data_date_release(result.date_result) { return Box::into_raw(result).cast(); }
    }
    result.date_result = ptr::null_mut();
    let ulocale = unsafe { native_icu_ulocale_for_locale(locale.as_raw()) };
    let mut ulocale_view = ULocaleView { code: 0, detail: 0, owner_code: 0, source: ptr::null(),
        name: Span { data: ptr::null(), length: 0 }, language: Span { data: ptr::null(), length: 0 },
        script: Span { data: ptr::null(), length: 0 }, region: Span { data: ptr::null(), length: 0 } };
    unsafe { native_icu_ulocale_view(ulocale, &mut ulocale_view); }
    if ulocale_view.code != 0 {
        result.week_status = ulocale_view.code;
        let mut failure = Failure { payload: ptr::null_mut(), destroy: ptr::null_mut(), describe: ptr::null_mut() };
        unsafe { while native_icu_ulocale_cleanup_next(ulocale, &mut failure) { assert!(failure.payload.is_null()); }
            assert!(native_icu_ulocale_result_release(ulocale)); }
        return Box::into_raw(result).cast();
    }
    result.week_result = unsafe { native_icu_calendar_constructor_week(ulocale_view.name.data, ulocale_view.name.length) };
    let mut week_view = WeekView { code: 0, detail: 0, query_code: 0, source: ptr::null(), fields: [0; 6] };
    unsafe { native_icu_calendar_week_view(result.week_result, &mut week_view); }
    unsafe {
        let mut failure = Failure { payload: ptr::null_mut(), destroy: ptr::null_mut(), describe: ptr::null_mut() };
        while native_icu_ulocale_cleanup_next(ulocale, &mut failure) { assert!(failure.payload.is_null()); }
        assert!(native_icu_ulocale_result_drained(ulocale));
        assert!(native_icu_ulocale_result_release(ulocale));
    }
    if week_view.code != 0 {
        result.week_status = week_view.code;
        return Box::into_raw(result).cast();
    }
    unsafe {
        let mut failure = Failure { payload: ptr::null_mut(), destroy: ptr::null_mut(), describe: ptr::null_mut() };
        while native_icu_calendar_week_cleanup_next(result.week_result, &mut failure) { assert!(failure.payload.is_null()); }
        if !native_icu_calendar_week_release(result.week_result) { result.week_status = 7; return Box::into_raw(result).cast(); }
    }
    result.week_result = ptr::null_mut();
    // No Calendar.defaultTimeZone(locale) tz-extension override. getDefaultRef's original
    // zone is retained by the actual Gregorian owner. A later getTimeZone cloning surface
    // and unused week-data fields are not represented as implemented by this entry.
    let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
    unsafe { libc::gettimeofday(&mut now, ptr::null_mut()); }
    #[allow(clippy::unnecessary_cast)]
    let millis = (now.tv_sec as i64).wrapping_mul(1000).wrapping_add(now.tv_usec as i64 / 1000);
    result.calendar = unsafe { super::super::native_gregorian_calendar_create(view.zone, millis) };
    unsafe { tz::native_time_zone_default_release(result.zone); }
    result.zone = ptr::null_mut();
    Box::into_raw(result).cast()
    }
}

/// # Safety
/// result is live; status points to three i32s, zone to one pointer. The zone is borrowed.
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_default_view(
    result: *const c_void, status: *mut i32, zone: *mut *const c_void,
) {
    let result = &*result.cast::<Outcome>();
    let values = if let Some(error) = &result.locale_error { [2, error.code, error.detail] }
        else if result.date_status != 0 {
            #[cfg(native_calendar_date_diagnostic)]
            { [-1, 0, 0] } // Native-only unimplemented diagnostic, not an ICU/Locale error.
            #[cfg(not(native_calendar_date_diagnostic))]
            { [3, result.date_status, 0] }
        }
        else if result.week_status != 0 { [4, result.week_status, 0] }
        else if !result.zone.is_null() { [1, 0, 0] } else { [0, 0, 0] };
    ptr::copy_nonoverlapping(values.as_ptr(), status, 3);
    *zone = result.zone;
}
/// # Safety
/// result is a live successful constructor outcome; transfers its calendar once.
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_default_take(result: *mut c_void) -> *mut c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).calendar, ptr::null_mut())
}
/// # Safety
/// result is an owned outcome, not used after this call. Error owners release their own data.
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_default_release(result: *mut c_void) {
    drop(Box::from_raw(result.cast::<Outcome>()));
}
}

#[cfg(native_icu_date_core)]
mod selected {

    #[cfg(native_core_oj_image)]
    use crate::native_core_oj::native_core_libart;
    #[cfg(all(target_os = "android", not(native_core_oj_image)))]
    use native_core_oj::native_core_libart;
    use native_block_guard_abi as guard;
    use native_core_libart::native_locale_data;
    use native_locale_client::{Category, DefaultError, LocaleValue};
    use native_time_zone_abi as tz;
    use std::{ffi::c_void, mem::MaybeUninit, ptr};
    struct Outcome { calendar: *mut c_void, zone: *mut c_void,
        locale_error: Option<DefaultError>, data_error: Option<native_locale_data::CalendarDataError>,
        failure: MaybeUninit<guard::Failure>, has_failure: bool, transferred: bool }
    impl Outcome { fn fail(&mut self, failure: guard::Failure) {
        self.failure.write(failure); self.has_failure = true;
    } }
    impl Drop for Outcome { fn drop(&mut self) { unsafe {
        if !self.calendar.is_null() { super::super::native_gregorian_calendar_release(self.calendar); }
        if !self.zone.is_null() { tz::native_time_zone_default_release(self.zone); }
        if self.has_failure && !self.transferred {
            let original = self.failure.assume_init_read();
            if let Some(destroy) = original.destroy { destroy(original.payload); }
        }
    } } }
    // ABI-EXISTING: original zone→FORMAT→Calendar week data→Gregorian clock factory.
    #[no_mangle]
    pub extern "C" fn native_gregorian_calendar_default_create() -> *mut c_void {
        let mut out = Box::new(Outcome { calendar: ptr::null_mut(),
            zone: unsafe { tz::native_time_zone_default_ref() }, locale_error: None, data_error: None,
            failure: MaybeUninit::uninit(), has_failure: false, transferred: false });
        let mut view = MaybeUninit::uninit();
        unsafe { tz::native_time_zone_default_view(out.zone, view.as_mut_ptr()); }
        let view = unsafe { view.assume_init() };
        if view.code != 0 {
            let original = if view.code == 2 { view.supplier }
                else if view.code == 3 && !view.file.is_null() { unsafe { (*view.file).policy } }
                else { ptr::null() };
            if let Some(original) = unsafe { original.as_ref() } {
                let failure = guard::Failure { payload: out.zone,
                    destroy: Some(tz::native_time_zone_default_release), describe: None,
                    runtime_exception: original.runtime_exception, readout: original.readout };
                out.zone = ptr::null_mut(); out.fail(failure);
            } else if view.code == 4 { out.fail(native_throwable_reference_sdk::out_of_memory()
                .map_or_else(|e| e.into_original(), |e| e.into_original())); }
            return Box::into_raw(out).cast();
        }
        let locale = match LocaleValue::default_category(Category::Format) {
            Ok(locale) => locale,
            Err(mut error) => {
                if let Some(original) = error.take_original_failure() { out.fail(original); }
                out.locale_error = Some(error);
                return Box::into_raw(out).cast();
            }
        };
        let week = match crate::native_core_oj::native_calendar_week_data::constructor_week_count(&locale) {
            Ok(week) => week,
            Err(mut error) => {
                if let Some(original) = error.take_original_failure() { out.fail(original); }
                out.data_error = Some(error);
                return Box::into_raw(out).cast();
            }
        };
        // This is the original no-arg Gregorian constructor's own clock read, after super.
        let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
        unsafe { libc::gettimeofday(&mut now, ptr::null_mut()); }
        #[allow(clippy::unnecessary_cast)]
        let millis = (now.tv_sec as i64).wrapping_mul(1000).wrapping_add(now.tv_usec as i64 / 1000);
        out.calendar = unsafe { super::super::create_with_week(view.zone, millis, week) };
        unsafe { tz::native_time_zone_default_release(out.zone); }
        out.zone = ptr::null_mut();
        Box::into_raw(out).cast()
    }
    /// Original explicit TimeZone, Locale constructor: Calendar's week-data cache is
    /// consulted before GregorianCalendar reads its constructor clock. No FORMAT/default
    /// locale or Calendar.getInstance timezone-extension selection is substituted.
    /// # Safety
    /// Both inputs borrow live immutable original owners until this synchronous return.
    // API: C:java.util.GregorianCalendar#<init>(java.util.TimeZone,java.util.Locale)
    #[no_mangle]
    pub unsafe extern "C" fn native_gregorian_calendar_with_zone_locale(
        zone: *const c_void, locale: *const c_void) -> *mut c_void {
        let mut out = Box::new(Outcome { calendar: ptr::null_mut(), zone: ptr::null_mut(),
            locale_error: None, data_error: None, failure: MaybeUninit::uninit(),
            has_failure: false, transferred: false });
        let locale = LocaleValue::clone_borrowed(locale);
        let week = match crate::native_core_oj::native_calendar_week_data::constructor_week_count(&locale) {
            Ok(week) => week,
            Err(mut error) => {
                if let Some(original) = error.take_original_failure() { out.fail(original); }
                out.data_error = Some(error);
                return Box::into_raw(out).cast();
            }
        };
        let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
        libc::gettimeofday(&mut now, ptr::null_mut());
        #[allow(clippy::unnecessary_cast)]
        let millis = (now.tv_sec as i64).wrapping_mul(1000).wrapping_add(now.tv_usec as i64 / 1000);
        out.calendar = super::super::create_with_week(zone, millis, week);
        Box::into_raw(out).cast()
    }

    // ABI-EXISTING: code5 borrows the original guard until same default outcome release.
    #[no_mangle]
    pub unsafe extern "C" fn native_gregorian_calendar_default_view(result: *const c_void,
        status: *mut i32, source: *mut *const c_void) {
        let result = &*result.cast::<Outcome>();
        let values = if result.has_failure { [5, 0, 0] }
            else if let Some(error) = &result.locale_error { [2, error.code, error.detail] }
            else if result.data_error.is_some() { [3, 0, 0] }
            else if !result.zone.is_null() { [1, 0, 0] } else { [0, 0, 0] };
        ptr::copy_nonoverlapping(values.as_ptr(), status, 3);
        *source = if result.has_failure {
            if result.transferred { ptr::null() } else { result.failure.as_ptr().cast() }
        } else { result.zone };
    }
    // ABI-EXISTING: success transfers Calendar, code5 returns the once-transferred guard slot.
    #[no_mangle]
    pub unsafe extern "C" fn native_gregorian_calendar_default_take(result: *mut c_void) -> *mut c_void {
        let result = &mut *result.cast::<Outcome>();
        if result.has_failure {
            if result.transferred { return ptr::null_mut(); }
            result.transferred = true; result.failure.as_mut_ptr().cast()
        } else { std::mem::replace(&mut result.calendar, ptr::null_mut()) }
    }
    // ABI-EXISTING: original guards and temporary owner references each release once.
    #[no_mangle]
    pub unsafe extern "C" fn native_gregorian_calendar_default_release(result: *mut c_void) {
        drop(Box::from_raw(result.cast::<Outcome>()));
    }
}
