// Copyright (C) 2026 Unicode, Inc. and others.
// SPDX-License-Identifier: Unicode-DFS-2016
//! Original android.icu.SimpleDateFormat constructor used by BufferEulogizer.
//! The selected US numeric pattern reuses shared ICU4C data/engine. No ICU4C
//! global timezone or locale is used in place of Android's original defaults.
use native_application_abi::{Reference, SharedReference};
use native_icu_calendar_owner::{Calendar, CalendarError};
use native_icu_date_format_symbols_owner::DateSymbols;
use native_icu_numbering_system_owner::Numbering;
use native_icu_simple_date_format_abi::Outcome;
use native_icu_ulocale_owner::DateLocaleError;
use native_locale_client::LocaleValue;
use native_throwable_print_abi::BorrowedException;
use std::{ffi::{c_char, c_void, CString}, ptr, sync::{Arc, Mutex}};

mod java_text;
pub use java_text::JavaTextDateFormat;

extern "C" {
    fn udat_open_72(time_style: i32, date_style: i32, locale: *const c_char,
        zone: *const u16, zone_len: i32, pattern: *const u16, pattern_len: i32,
        status: *mut i32) -> *mut c_void;
    fn udat_setCalendar_72(format: *mut c_void, calendar: *const c_void);
    fn udat_close_72(format: *mut c_void);
    fn udat_setContext_72(format: *mut c_void, context: i32, status: *mut i32);
    fn udat_format_72(format: *const c_void, millis: f64, output: *mut u16,
        capacity: i32, position: *mut c_void, status: *mut i32) -> i32;
}
struct Engine(*mut c_void);
// The formatter retains its own Calendar and all access to the ICU4C engine
// is synchronous under the enclosing SimpleDateFormat's mutex.
unsafe impl Send for Engine {}
impl Drop for Engine { fn drop(&mut self) {
    if !self.0.is_null() { unsafe { udat_close_72(self.0); } }
} }
// The Calendar, locale data and formatting engine stay in I18n.
#[allow(dead_code)]
struct SimpleDateFormat {
    engine: Mutex<Engine>, symbols: DateSymbols, calendar: Calendar,
    numbering: Arc<Numbering>, default_century_base: i64,
    locale: Arc<Vec<u16>>, pattern: Vec<u16>,
}
enum Error { Locale(DateLocaleError), Calendar(CalendarError), Unsupported }
impl Error {
    fn readout(&self) -> BorrowedException {
        match self { Self::Locale(error) => error.exception_readout(),
            Self::Calendar(error) => error.exception_readout(), Self::Unsupported => None }
            .unwrap_or(BorrowedException::UNAVAILABLE)
    }
    fn code(&self) -> i32 {
        match self { Self::Locale(error) => error.code, Self::Calendar(error) => error.code(),
            Self::Unsupported => -1 }
    }
}
impl From<DateLocaleError> for Error { fn from(error: DateLocaleError) -> Self { Self::Locale(error) } }
impl From<CalendarError> for Error { fn from(error: CalendarError) -> Self { Self::Calendar(error) } }
fn construct(pattern: &[u16], locale: &LocaleValue) -> Result<SimpleDateFormat, Error> {
    let name = native_icu_ulocale_owner::date_locale_name(locale)?;
    // The pattern constructor has one existing SystemUI caller. Skeleton
    // construction gets its validated, locale-selected pattern from the generator.
    if !name.iter().copied().eq("en_US".encode_utf16())
        || !pattern.iter().copied().eq("MM-dd HH:mm:ss.SSS".encode_utf16()) {
        return Err(Error::Unsupported);
    }
    with_pattern(pattern, locale, name)
}

fn with_pattern(pattern: &[u16], locale: &LocaleValue, name: Arc<Vec<u16>>)
    -> Result<SimpleDateFormat, Error> {
    // Original initialize order: symbols, captured-default Calendar,
    // NumberingSystem/date numbers, then the construction clock. Private ICU4J
    // formatting machinery is supplied by the same ICU4C engine/data instead.
    let symbols = DateSymbols::for_locale(locale)?;
    let calendar = native_icu_calendar_owner::get_instance_for_locale(locale)?;
    let numbering = native_icu_numbering_system_owner::date_numbering(&name)?;
    let zone = calendar.captured_time_zone_id()?;
    let locale8 = CString::new(String::from_utf16_lossy(&name))
        .map_err(|_| DateLocaleError::icu(-1, &name))?;
    let mut status = 0;
    let pattern_length = i32::try_from(pattern.len()).map_err(|_| DateLocaleError::icu(7, &name))?;
    let engine = Engine(unsafe { udat_open_72(-2, -2, locale8.as_ptr(), zone.as_ptr(),
        zone.len() as i32, pattern.as_ptr(), pattern_length, &mut status) });
    if status > 0 || engine.0.is_null() {
        return Err(DateLocaleError::icu(if status > 0 { status } else { -1 }, &name).into());
    }
    // Copy only the original Calendar's actual engine state under this retained
    // same-owner borrow. This does not read/replace the I18n default again.
    calendar.with_icu_calendar(|raw| unsafe { udat_setCalendar_72(engine.0, raw); });
    let default_century_base = native_system_time_client::current_time_millis();
    Ok(SimpleDateFormat { engine: Mutex::new(engine), symbols, calendar, numbering,
        default_century_base, locale: name, pattern: pattern.to_vec() })
}

impl SimpleDateFormat {
    fn format_date(&self, millis: i64) -> Result<Vec<u16>, DateLocaleError> {
        let engine = self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut text = vec![0; 32];
        loop {
            let mut status = 0;
            let count = unsafe { udat_format_72(engine.0, millis as f64, text.as_mut_ptr(),
                text.len() as i32, ptr::null_mut(), &mut status) };
            if status == 15 && count >= 0 {
                text.resize(count as usize + 1, 0);
                continue;
            }
            if status > 0 || count < 0 || count as usize > text.len() {
                return Err(DateLocaleError::icu(if status > 0 { status } else { -1 }, &self.locale));
            }
            text.truncate(count as usize);
            return Ok(text);
        }
    }

    fn set_beginning_of_sentence_capitalization(&self) -> Result<(), DateLocaleError> {
        // UDISPCTX_CAPITALIZATION_FOR_BEGINNING_OF_SENTENCE in the shared ICU4C ABI.
        const BEGINNING_OF_SENTENCE: i32 = (1 << 8) + 2;
        let engine = self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut status = 0;
        unsafe { udat_setContext_72(engine.0, BEGINNING_OF_SENTENCE, &mut status); }
        if status > 0 { Err(DateLocaleError::icu(status, &self.locale)) } else { Ok(()) }
    }
}

/// Original DateFormat.format(Date) on the retained US numeric formatter.
/// # Safety
/// object is a live same-issuer SimpleDateFormat and receive borrows text only for the call.
// API: M:android.icu.text.DateFormat#format(java.util.Date)
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_date_format_sdk_format(object: *const c_void,
    millis: i64, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> i32 {
    let format = &*object.cast::<SimpleDateFormat>();
    match format.format_date(millis) {
        Ok(text) if receive(context, text.as_ptr(), text.len()) => 0,
        Ok(_) => -1,
        Err(error) => error.code,
    }
}
// API: C:android.icu.text.SimpleDateFormat#<init>(String,java.util.Locale)
unsafe extern "C" fn release_format(data: *const c_void) {
    drop(Box::from_raw(data.cast_mut().cast::<SimpleDateFormat>()));
}
// API: C:android.icu.text.SimpleDateFormat#<init>(String,java.util.Locale)
unsafe extern "C" fn retain_error(data: *const c_void) {
    if !data.is_null() { Arc::increment_strong_count(data.cast::<Error>()); }
}
// API: C:android.icu.text.SimpleDateFormat#<init>(String,java.util.Locale)
unsafe extern "C" fn release_error(data: *const c_void) {
    if !data.is_null() { drop(Arc::from_raw(data.cast::<Error>())); }
}
/// Original constructor for the selected actual Eulogizer input.
/// # Safety
/// Pattern and same allocating Locale are non-null/live for this synchronous
/// call. The returned owned formatter/error must each be released exactly once.
// API: C:android.icu.text.SimpleDateFormat#<init>(String,java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_date_format_sdk_new(pattern: *const u16,
    pattern_len: usize, locale: *const c_void) -> Outcome {
    let result = if pattern.is_null() || locale.is_null() { Err(Error::Unsupported) }
        else { construct(std::slice::from_raw_parts(pattern, pattern_len),
            &LocaleValue::clone_borrowed(locale)) };
    outcome(result)
}

/// DateFormat.getInstanceForSkeleton(skeleton, locale) for the actual Keyguard date.
/// # Safety
/// The input span and original Locale stay live until this call returns.
// API: M:android.icu.text.DateFormat#getInstanceForSkeleton(String,java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_format_sdk_from_skeleton(
    skeleton: *const u16, length: usize, locale: *const c_void,
) -> Outcome {
    outcome((|| {
        if skeleton.is_null() || locale.is_null() { return Err(Error::Unsupported); }
        let locale = LocaleValue::clone_borrowed(locale);
        let name = native_icu_ulocale_owner::date_locale_name(&locale)?;
        let skeleton = std::slice::from_raw_parts(skeleton, length);
        let pattern = native_icu_date_pattern_owner::best_pattern_for_name(
            &name, skeleton, None, false)?;
        with_pattern(&pattern, &locale, name)
    })())
}

/// Original reached CAPITALIZATION_FOR_BEGINNING_OF_SENTENCE setContext call.
/// # Safety
/// `object` is the live original DateFormat issued by this owner.
// API: M:android.icu.text.DateFormat#setContext(android.icu.text.DisplayContext)
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_format_sdk_capitalize_sentence(
    object: *const c_void,
) -> i32 {
    let format = &*object.cast::<SimpleDateFormat>();
    format.set_beginning_of_sentence_capitalization().err().map_or(0, |error| error.code)
}

fn outcome(result: Result<SimpleDateFormat, Error>) -> Outcome {
    match result {
        Ok(format) => Outcome { object: Box::into_raw(Box::new(format)).cast(), release: release_format,
            failure: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                ptr::null(), retain_error, release_error,
            )) },
            readout: BorrowedException::UNAVAILABLE, code: 0 },
        Err(error) => {
            let readout = error.readout(); let code = error.code();
            // Published errors are immutable. Any retained partial Calendar
            // only releases its own constructor-time native resources on drop.
            let failure = unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(error)).cast(), retain_error, release_error,
            )) };
            Outcome { object: ptr::null(), release: release_format, failure, readout, code }
        }
    }
}
