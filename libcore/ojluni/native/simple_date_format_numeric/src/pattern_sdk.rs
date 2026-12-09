// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SimpleDateFormat(pattern[, Locale]) instance, shared in CoreOj. Its Android
//! inputs/state remain in java.text; only the algorithms use the existing shared ICU4C.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::long::{self, ConstructorError, Parts};
use native_core_icu4j::native_icu_simple_date_format_owner::JavaTextDateFormat;
use native_core_icu4j::native_icu_ulocale_owner::date_locale_name;
use native_handler_runtime::CallbackFailure;
use native_locale_client::{Category, LocaleValue};
use crate::native_core_oj::native_time_zone::TimeZone;
use std::ffi::c_void;

/// Original mutable java.text formatter instance in CoreOj. The ordinary Rust
/// factory shares its concrete owner with the existing API constructor handles.
pub struct PatternFormat { engine: JavaTextDateFormat, parts: Parts }
fn failure(mut error: ConstructorError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            // SAFETY: transfer the producer's same owned guard and immutable readout once.
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload,
                    destroy: original.destroy, describe: original.describe },
                thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}
// Unique algorithm/Calendar ownership permits serial transfer; it has no thread-affine data.
// Shared access still requires the original consumer's synchronization.
unsafe impl Send for PatternFormat {}
impl PatternFormat {
    /// Original one-pattern constructor, retaining FORMAT/default-zone capture in CoreOj.
    pub fn with_pattern(pattern: &[u16]) -> Result<Self, CallbackFailure> {
        let locale = LocaleValue::default_category(Category::Format)
            .map_err(ConstructorError::locale).map_err(failure)?;
        Self::new(Some(pattern.to_vec()), &locale)
    }
    /// Original DateFormat.setTimeZone on this same Calendar and algorithm instance.
    pub fn set_time_zone(&mut self, zone: &TimeZone) -> Result<(), CallbackFailure> {
        self.parts.calendar.set_time_zone(zone);
        let id: Vec<_> = zone.id().to_utf16_vec();
        self.engine.set_time_zone(&id).map_err(ConstructorError::engine).map_err(failure)
    }

    fn short_date_time() -> Result<Self, CallbackFailure> {
        // DateFormat.getDateTimeInstance reads FORMAT before entering get's
        // style-constructor try. Both actual styles are SHORT=3 and valid.
        let locale=LocaleValue::default_category(Category::Format)
            .map_err(ConstructorError::locale).map_err(failure)?;
        match super::default_format::DefaultDateFormat::for_locale(locale) {
            Ok(value)=>{
                let (engine,parts)=value.into_pattern_parts();
                Ok(Self{engine,parts})
            },
            Err(error) if missing_resource(&error)=>{
                // Original catch constructs SimpleDateFormat(String), so FORMAT
                // is read AGAIN. Unknown native failures never select this arm.
                let result=(||{
                    let locale=LocaleValue::default_category(Category::Format)
                        .map_err(ConstructorError::locale).map_err(failure)?;
                    let mut pattern=Vec::new();
                    pattern.try_reserve_exact(13).map_err(|_|failure(long::allocation()))?;
                    pattern.extend("M/d/yy h:mm a".encode_utf16());
                    Self::new(Some(pattern),&locale)
                })();
                // The caught producer phase stays alive through the complete
                // fallback construction/CF; its resident release returns here.
                drop(error);
                result
            },
            Err(error)=>Err(failure(error)),
        }
    }
    /// Original DateFormat.getDateTimeInstance(), with both DEFAULT styles
    /// MEDIUM and the actual FORMAT locale/default Calendar time zone.
    pub fn default_date_time() -> Result<Self, CallbackFailure> {
        // Original no-arg getDateTimeInstance uses DEFAULT=MEDIUM=2.
        // FORMAT is evaluated before the constructor's MissingResource catch.
        let locale=LocaleValue::default_category(Category::Format)
            .map_err(ConstructorError::locale).map_err(failure)?;
        match super::default_format::DefaultDateFormat::medium_for_locale(locale) {
            Ok(value)=>{
                let (engine,parts)=value.into_pattern_parts();
                Ok(Self{engine,parts})
            },
            Err(error) if missing_resource(&error)=>{
                // Original catch constructs SimpleDateFormat(String), so FORMAT
                // is read AGAIN. Unknown native failures never select this arm.
                let result=(||{
                    let locale=LocaleValue::default_category(Category::Format)
                        .map_err(ConstructorError::locale).map_err(failure)?;
                    let mut pattern=Vec::new();
                    pattern.try_reserve_exact(13).map_err(|_|failure(long::allocation()))?;
                    pattern.extend("M/d/yy h:mm a".encode_utf16());
                    Self::new(Some(pattern),&locale)
                })();
                // The caught producer phase stays alive through the complete
                // fallback construction/CF; its resident release returns here.
                drop(error);
                result
            },
            Err(error)=>Err(failure(error)),
        }
    }
    /// Original format(Date) on this same instance, with lossless UTF-16 output.
    pub fn format(&mut self, millis: i64) -> Result<Vec<u16>, CallbackFailure> {
        self.parts.calendar.set_time_in_millis(millis);
        self.engine.format(millis).map_err(ConstructorError::engine).map_err(failure)
    }
    fn new(pattern: Option<Vec<u16>>, locale: &LocaleValue) -> Result<Self, CallbackFailure> {
        let parts = long::construct_pattern(pattern, locale).map_err(failure)?;
        let name = date_locale_name(locale).map_err(ConstructorError::engine).map_err(failure)?;
        let zone: Vec<_> = parts.calendar.time_zone_id().to_utf16_vec();
        let engine = JavaTextDateFormat::from_java_inputs(&name, &zone,
            parts.calendar.week_count_data(), &parts.pattern, parts.symbols.fields(), &parts.integer)
            .map_err(ConstructorError::engine).map_err(failure)?;
        Ok(Self { engine, parts })
    }
}
fn missing_resource(error:&ConstructorError)->bool {
    let Some(readout)=error.exception_readout()else{return false;};
    let Some(root)=(unsafe{readout.root()})else{return false;};
    unsafe{root.description.as_ref()}.and_then(|description|description.catch_membership())
        ==Some(native_throwable_text_abi::CatchMembership::MissingResource)
}

/// Original selected DateFormat factory. Output owns the SAME PatternFormat
/// issuer used by format/setTimeZone/release, never a differently typed handle.
/// # Safety
/// output is writable and successful ownership must be released exactly once;
/// on failure it is not initialized and the return transfers the original CF.
// API: M:java.text.DateFormat#getDateTimeInstance(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_simple_date_format_short_date_time_new(output:*mut *mut c_void)->*mut c_void {
    match PatternFormat::short_date_time(){
        Ok(value)=>{output.write(Box::into_raw(Box::new(value)).cast());std::ptr::null_mut()},
        Err(original)=>original.into_owned_handle(),
    }
}

/// # Safety
/// Pattern is live UTF-16 when present; locale is an original retained Locale when explicit.
/// The caller exclusively owns output, and releases a successful object exactly once.
// API: C:java.text.SimpleDateFormat#<init>(String), C:java.text.SimpleDateFormat#<init>(String,java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_simple_date_format_pattern_new(pattern: *const u16,
    length: usize, present: bool, default_locale: bool, locale: *const c_void,
    output: *mut *mut c_void) -> *mut c_void {
    let result = (|| {
        // The one-String overload evaluates FORMAT before its delegated null-pattern check.
        let locale = if default_locale { LocaleValue::default_category(Category::Format)
            .map_err(ConstructorError::locale).map_err(failure)? }
            else { LocaleValue::clone_borrowed(locale) };
        let pattern = if present {
            let mut units = Vec::new();
            units.try_reserve(length).map_err(|_| failure(long::allocation()))?;
            if length != 0 { units.extend_from_slice(std::slice::from_raw_parts(pattern, length)); }
            Some(units)
        } else { None };
        PatternFormat::new(pattern, &locale)
    })();
    match result { Ok(value) => { output.write(Box::into_raw(Box::new(value)).cast()); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle() }
}
/// # Safety
/// Object is one exclusively borrowed live formatter; zone is the same original TimeZone.
// API: M:java.text.DateFormat#setTimeZone(java.util.TimeZone)
#[no_mangle]
pub unsafe extern "C" fn native_simple_date_format_pattern_set_zone(object: *mut c_void,
    zone: *const c_void) -> *mut c_void {
    let value = &mut *object.cast::<PatternFormat>();
    // Retain the same original input allocation for Calendar before the API caller may drop it.
    let zone = TimeZone::retain_borrowed(zone);
    match value.set_time_zone(&zone) {
        Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle(),
    }
}
/// # Safety
/// Object is exclusively borrowed. The receiver synchronously copies UTF-16 and never
/// retains the span. A false receiver result means its output allocation failed.
// API: M:java.text.DateFormat#format(java.util.Date)
#[no_mangle]
pub unsafe extern "C" fn native_simple_date_format_pattern_format(object: *mut c_void,
    millis: i64, receiver: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    context: *mut c_void) -> *mut c_void {
    let value = &mut *object.cast::<PatternFormat>();
    value.parts.calendar.set_time_in_millis(millis);
    let result = value.engine.format(millis).map_err(ConstructorError::engine).and_then(|text| {
        if receiver(context, text.as_ptr(), text.len()) { Ok(()) } else { Err(long::allocation()) }
    }).map_err(failure);
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}
/// # Safety
/// Object is the unique owned formatter from the original constructor, used by no other call.
// API: C:java.text.SimpleDateFormat#<init>(String), M:java.text.DateFormat#getDateTimeInstance(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_simple_date_format_pattern_release(object: *mut c_void) {
    drop(Box::from_raw(object.cast::<PatternFormat>()));
}
