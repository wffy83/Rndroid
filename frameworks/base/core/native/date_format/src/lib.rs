// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/format/DateFormat.java
// Copyright (C) 2006 The Android Open Source Project

//! android.text.format.DateFormat's String/Calendar overload, on the ProcessStats numeric path.
//! Millis/default Calendar construction and weekday text use the original shared owners.
//! Spanned input and zone text remain unfinished.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_date_format;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_formatter_strings::{LocaleIntegerError, LocaleIntegerOutcome};
use crate::native_gregorian_calendar_client::{DefaultConstructorError, GregorianCalendar};
#[cfg(not(any(native_icu_date_core, native_framework_libcore)))]
use native_icu_date_pattern_abi as patterns;
use native_icu_date_format_symbols_abi as symbols;
use native_locale_client::{DefaultError, LocaleValue};
use native_handler_runtime::CallbackFailure;
use native_block_guard_abi as guard;
use native_throwable_print_abi::BorrowedException;
use std::{ffi::c_void, mem::MaybeUninit, ptr};
pub use symbols::Failure;

/// Original dependency errors are retained, not replaced with an empty timestamp.
#[derive(Debug)]
pub enum Error {
    /// Original Locale.getDefault failure.
    Locale(DefaultError),
    /// Original DateFormatSymbols construction result; source stays borrowed from this outcome.
    Symbols(symbols::View),
    /// ICU array getter/copy failure, with original engine status.
    SymbolsRead(i32),
    /// Formatter outcome index, available through formatter_error().
    Formatter(usize),
    /// Recognized DateFormat operation not implemented in this reached path.
    OutsideCurrentPath(u16),
    /// Original array index cannot be represented by the returned symbol data.
    SymbolIndex,
    /// Original GregorianCalendar default-constructor failure.
    Calendar(DefaultConstructorError),
}

/// Owns the original Symbols/Formatter outcomes. As with those owners, drain the explicit
/// error/cleanup protocol before release; no fallible Cleaner operation is hidden in Drop.
#[must_use = "drain original errors/cleanup and release the DateFormat outcome"]
pub struct Outcome {
    result: Result<Vec<u16>, Error>,
    symbols: *mut c_void,
    formats: Vec<LocaleIntegerOutcome>,
}
impl Outcome {
    /// Requested String result or its retained error.
    pub fn result(&self) -> Result<&[u16], &Error> { self.result.as_deref() }
    /// Inspect the original Formatter failure, including its borrowed original data source.
    pub fn formatter_error(&self) -> Option<&LocaleIntegerError> {
        if let Err(Error::Formatter(i)) = &self.result { self.formats[*i].result().err() } else { None }
    }
    /// Borrows the original producer's Throwable, protected by this outcome's error lease.
    /// Legacy status-only results remain unknown; their status is not a Throwable type.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match &self.result {
            Err(Error::Locale(error)) => error.exception_readout(),
            Err(Error::Calendar(error)) => error.exception_readout(),
            Err(Error::Formatter(index)) => self.formats[*index].exception_readout(),
            Err(Error::Symbols(_)) | Err(Error::SymbolsRead(_)) => {
                let mut view = MaybeUninit::uninit();
                unsafe { symbols::native_icu_date_symbols_view(self.symbols, view.as_mut_ptr()); }
                let view = unsafe { view.assume_init() };
                if view.code != 100 { return None; }
                unsafe { view.source.cast::<guard::Failure>().as_ref()
                    .and_then(|failure| failure.readout.cast::<BorrowedException>().as_ref().copied()) }
            }
            _ => None,
        }
    }
    /// Transfers the original failure once, before releasing any enclosing producer outcome.
    /// Code 100 alone declares the Symbols source to be its resident guard field; the old
    /// ICUBinary pointer protocol is never interpreted as this type. The original take marks
    /// the field transferred, and release must no longer destroy that moved guard.
    pub fn take_original_failure(&mut self) -> Option<guard::Failure> {
        match &mut self.result {
            Err(Error::Locale(error)) => error.take_original_failure(),
            Err(Error::Calendar(error)) => error.take_original_failure(),
            Err(Error::Formatter(index)) => self.formats[*index].take_original_failure(),
            Err(Error::Symbols(_)) | Err(Error::SymbolsRead(_)) => unsafe {
                let mut view = MaybeUninit::uninit();
                symbols::native_icu_date_symbols_view(self.symbols, view.as_mut_ptr());
                if view.assume_init().code != 100 { return None; }
                let original = symbols::native_icu_date_symbols_take_error(self.symbols).cast::<guard::Failure>();
                if original.is_null() { None } else { Some(ptr::read(original)) }
            },
            _ => None,
        }
    }
    /// Completes the selected Native operation, retaining the same original failure through
    /// the Framework callback boundary and releasing each producer outcome exactly once.
    /// The selected ICU4C resources have explicit infallible closes, not Java Cleaners. A
    /// legacy Host/full Cleaner failure remains an unfinished fatal boundary: its owned
    /// payload is retained, but returning it here does not implement Cleaner.print/exit.
    pub fn into_callback_result(mut self) -> Result<Vec<u16>, CallbackFailure> {
        let original = self.take_original_failure().map(original_callback_failure);
        let mut cleanup_failure = None;
        loop {
            let mut failure = Failure::success();
            if !unsafe { self.cleanup_next(&mut failure) } { break; }
            if !failure.payload.is_null() {
                // The old Cleaner ABI has only payload/destroy/describe. It cannot declare
                // a Throwable readout or be reinterpreted as the six-field guard contract.
                let failure = CallbackFailure::new(UnreadableFailure::Cleanup(failure));
                if cleanup_failure.is_none() { cleanup_failure = Some(failure); }
                // Further old Host/full cleanup failures drop their own original lease,
                // instead of overwriting and leaking the first fatal payload.
            }
        }
        if let Some(failure) = cleanup_failure.or(original) {
            unsafe { self.release(); }
            return Err(failure);
        }
        if self.result.is_err() {
            // An unselected old producer can still lack a typed transfer. Keep its entire
            // original outcome alive; do not box its borrowed view/status as a Throwable.
            return Err(CallbackFailure::new(UnreadableOutcome(Some(self))));
        }
        let result = std::mem::replace(&mut self.result, Ok(Vec::new()))
            .expect("successful DateFormat result");
        unsafe { self.release(); }
        Ok(result)
    }
    /// Transfer the original dependency ICUBinary error to its original error consumer.
    /// # Safety
    /// Complete that original error protocol for a returned non-null owned result.
    pub unsafe fn take_data_error(&mut self) -> *mut c_void {
        match &self.result {
            Err(Error::Symbols(_)) => symbols::native_icu_date_symbols_take_error(self.symbols),
            Err(Error::Formatter(i)) => self.formats[*i].take_data_error(),
            _ => ptr::null_mut(),
        }
    }
    /// One original cleanup step; true may carry no failure and still requires another step.
    /// # Safety
    /// Handle each returned original failure before requesting another step.
    pub unsafe fn cleanup_next(&mut self, failure: &mut Failure) -> bool {
        if !self.symbols.is_null() && symbols::native_icu_date_symbols_cleanup_next(self.symbols, failure) {
            return true;
        }
        self.formats.iter_mut().any(|f| f.cleanup_next(failure))
    }
    /// Releases the original references after explicit error/cleanup processing.
    /// # Safety
    /// All transferred errors must be handled and cleanup_next must have reached false.
    /// An abnormal Cleaner boundary must run its original Runtime action, not reach this call.
    pub unsafe fn release(self) {
        if !self.symbols.is_null() { assert!(symbols::native_icu_date_symbols_release(self.symbols)); }
        for f in self.formats { assert!(f.release().is_ok()); }
    }
    fn strings(&self, kind: i32, context: i32, width: i32) -> Result<Vec<Vec<u16>>, Error> {
        unsafe extern "C" fn receive(c: *mut c_void, _i: i32, _count: i32, p: *const u16, n: i32) -> bool {
            let values = &mut *c.cast::<Vec<Vec<u16>>>();
            let mut item = Vec::new();
            if values.try_reserve(1).is_err() || item.try_reserve(n as usize).is_err() { return false; }
            if n != 0 { item.extend_from_slice(std::slice::from_raw_parts(p, n as usize)); }
            values.push(item); true
        }
        let mut values = Vec::<Vec<u16>>::new();
        let status = unsafe { symbols::native_icu_date_symbols_strings(self.symbols, kind, context,
            width, (&mut values as *mut Vec<Vec<u16>>).cast(), receive) };
        if status > 0 { Err(Error::SymbolsRead(status)) } else { Ok(values) }
    }
    fn number(&mut self, value: i32, width: Option<usize>) -> Result<Vec<u16>, Error> {
        // Each original zeroPad/getYearString reads the process default again, after the
        // Calendar field argument was evaluated. Do not snapshot it with the Symbols locale.
        let locale = LocaleValue::default_value().map_err(Error::Locale)?;
        let pattern = width.map_or_else(|| "%d".to_owned(), |w| format!("%0{w}d"));
        let index = self.formats.len();
        self.formats.push(crate::native_formatter_strings::format_locale_integers(Some(&locale),
            &pattern.to_utf16_vec(), &[Some(value)]));
        self.formats[index].result().map(<[u16]>::to_vec).map_err(|_| Error::Formatter(index))
    }
    fn format(&mut self, pattern: &[u16], calendar: &mut GregorianCalendar) -> Result<Vec<u16>, Error> {
        let mut result = Vec::with_capacity(pattern.len());
        let locale = LocaleValue::default_value().map_err(Error::Locale)?;
        self.symbols = unsafe { symbols::native_icu_date_symbols_gregorian(locale.as_raw()) };
        let mut v = MaybeUninit::uninit();
        unsafe { symbols::native_icu_date_symbols_view(self.symbols, v.as_mut_ptr()); }
        let v = unsafe { v.assume_init() };
        if v.code != 0 { return Err(Error::Symbols(v)); }
        let am_pm = self.strings(0, 0, 0)?; // Original unconditional getAmPmStrings, even empty format.
        let mut at = 0;
        while at < pattern.len() {
            let c = pattern[at];
            if c == 39 {
                at += 1;
                if pattern.get(at) == Some(&39) { result.push(39); at += 1; continue; }
                while at < pattern.len() {
                    if pattern[at] == 39 {
                        at += 1;
                        if pattern.get(at) != Some(&39) { break; }
                    }
                    result.push(pattern[at]); at += 1;
                }
                continue;
            }
            let start = at;
            while at < pattern.len() && pattern[at] == c { at += 1; }
            let count = at - start;
            if ![65,97,100,99,69,75,104,72,107,76,77,109,115,121,122].contains(&c) {
                result.extend_from_slice(&pattern[start..at]); continue;
            }
            if c == 122 { return Err(Error::OutsideCurrentPath(c)); }
            let f = calendar.date_and_clock_fields();
            let replacement = match c {
                65 | 97 => am_pm.get((f[3] / 12) as usize).ok_or(Error::SymbolIndex)?.clone(),
                100 => self.number(f[2], Some(count))?,
                99 | 69 => {
                    // DateFormat.getDayOfWeekString uses the original Calendar.DAY_OF_WEEK
                    // and ICU DateFormatSymbols' 1-based weekday array. Five letters select
                    // NARROW, four WIDE, every other count ABBREVIATED.
                    let width = if count == 5 { 2 } else if count == 4 { 1 } else { 0 };
                    self.strings(2, i32::from(c == 99), width)?
                        .get(calendar.day_of_week() as usize)
                        .ok_or(Error::SymbolIndex)?.clone()
                },
                75 | 104 => { let h = f[3] % 12;
                    self.number(if c == 104 && h == 0 { 12 } else { h }, Some(count))? },
                72 | 107 => self.number(f[3], Some(count))?, // Original Android k == H, including 0.
                76 | 77 if (3..=5).contains(&count) => {
                    let width = match count { 3 => 0, 4 => 1, _ => 2 };
                    self.strings(1, i32::from(c == 76), width)?.get(f[1] as usize)
                        .ok_or(Error::SymbolIndex)?.clone()
                },
                76 | 77 => self.number(f[1] + 1, Some(count))?,
                109 => self.number(f[4], Some(count))?,
                115 => self.number(f[5], Some(count))?,
                121 if count <= 2 => self.number(f[0] % 100, Some(2))?,
                121 => self.number(f[0], None)?, // count>2 does not imply a four-digit minimum.
                _ => unreachable!(),
            };
            result.extend(replacement);
        }
        Ok(result)
    }
}

fn original_callback_failure(original: guard::Failure) -> CallbackFailure {
    let readout = unsafe { original.readout.cast::<BorrowedException>().as_ref().copied() };
    let Some(readout) = readout.filter(|readout| !readout.context.is_null()) else {
        return CallbackFailure::new(UnreadableFailure::Original(original));
    };
    unsafe { CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure { payload: original.payload,
            destroy: original.destroy, describe: original.describe },
        thread_death: readout.operations.thread_death,
        // The ownership payload can be a capsule. Printing borrows the actual Throwable
        // context from the copied readout, never that ownership wrapper.
        print_stack: None, readout,
    }) }
}

// The shared guard contract permits cross-thread readout/final destruction. No class or
// printing capability is inferred for this genuinely opaque original failure.
enum UnreadableFailure {
    Original(guard::Failure),
    Cleanup(Failure),
}
unsafe impl Send for UnreadableFailure {}
unsafe impl Sync for UnreadableFailure {}
impl Drop for UnreadableFailure {
    fn drop(&mut self) {
        let (payload, destroy) = match self {
            Self::Original(original) => (original.payload, original.destroy),
            Self::Cleanup(original) => (original.payload, original.destroy),
        };
        if !payload.is_null() { unsafe {
            destroy.expect("original DateFormat failure release")(payload);
        } }
    }
}
impl std::fmt::Display for UnreadableFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::Original(_) => "Original DateFormat failure has no Throwable readout",
            Self::Cleanup(_) => "Original Host/full Cleaner fatal boundary is not implemented",
        })
    }
}
impl std::fmt::Debug for UnreadableFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for UnreadableFailure {}

// After the explicit cleanup protocol is drained this immutable diagnostic only borrows
// its retained result. Final destruction releases through each original resident owner.
struct UnreadableOutcome(Option<Outcome>);
unsafe impl Send for UnreadableOutcome {}
unsafe impl Sync for UnreadableOutcome {}
impl Drop for UnreadableOutcome {
    fn drop(&mut self) {
        if let Some(outcome) = self.0.take() { unsafe { outcome.release(); } }
    }
}
impl std::fmt::Display for UnreadableOutcome {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Original DateFormat producer has no Throwable transfer: {:?}",
            self.0.as_ref().expect("retained DateFormat outcome").result.as_ref().err())
    }
}
impl std::fmt::Debug for UnreadableOutcome {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for UnreadableOutcome {}
/// Original String/Calendar overload for the reached Gregorian instance. No Calendar factory,
/// process default cache, timezone override or epoch arithmetic is placed in this consumer.
pub fn format_calendar(pattern: &[u16], calendar: &mut GregorianCalendar) -> Outcome {
    let mut out = Outcome { result: Ok(Vec::new()), symbols: ptr::null_mut(), formats: Vec::new() };
    out.result = out.format(pattern, calendar);
    out
}

/// Original DateFormat.format(String,long) entry: construct the default GregorianCalendar,
/// set its current time, then use the same String/Calendar formatter. The constructor result
/// remains the authority for timezone/locale errors; no UTC or empty-calendar fallback exists.
pub fn format_millis(pattern: &[u16], millis: i64) -> Outcome {
    let mut calendar = match GregorianCalendar::default_date_calendar() {
        Ok(value) => value,
        Err(error) => return Outcome { result: Err(Error::Calendar(error)),
            symbols: ptr::null_mut(), formats: Vec::new() },
    };
    calendar.set_time_in_millis(millis);
    format_calendar(pattern, &mut calendar)
}

/// The reached ICU4J DateTimePatternGenerator operation, retaining its original ULocale,
/// resource and cleanup outcomes until the caller has handled them.
#[must_use = "handle the original error/cleanup and release the pattern outcome"]
#[cfg(not(any(native_icu_date_core, native_framework_libcore)))]
pub struct PatternOutcome {
    raw: *mut c_void,
    result: Result<Vec<u16>, patterns::View>,
}

#[cfg(not(any(native_icu_date_core, native_framework_libcore)))]
impl PatternOutcome {
    /// Generated ICU pattern or the original owner boundary that failed.
    pub fn result(&self) -> Result<&[u16], &patterns::View> { self.result.as_deref() }

    /// Transfer an original ICU data error to the runtime error consumer.
    /// # Safety
    /// The returned non-null result must be handled by that original consumer.
    pub unsafe fn take_data_error(&mut self) -> *mut c_void {
        patterns::native_icu_date_pattern_take_error(self.raw)
    }

    /// One original cleanup step. A non-null failure must take the Cleaner fatal path.
    /// # Safety
    /// Handle each returned failure before requesting another step.
    pub unsafe fn cleanup_next(&mut self, failure: &mut Failure) -> bool {
        patterns::native_icu_date_pattern_cleanup_next(self.raw, failure)
    }

    /// Release only after original data errors and cleanup have been handled.
    /// # Safety
    /// Every cleanup step and transferred error must have been handled.
    pub unsafe fn release(self) {
        assert!(patterns::native_icu_date_pattern_release(self.raw));
    }
}

#[cfg(not(any(native_icu_date_core, native_framework_libcore)))]
fn generated_pattern(locale: &LocaleValue, skeleton: &[u16], mode: i32,
    before_best: Option<extern "C" fn()>) -> PatternOutcome {
    let raw = unsafe { patterns::native_icu_date_pattern_generate(locale.as_raw(),
        skeleton.as_ptr(), skeleton.len(), mode, before_best) };
    let mut view = MaybeUninit::uninit();
    unsafe { patterns::native_icu_date_pattern_view(raw, view.as_mut_ptr()); }
    let view = unsafe { view.assume_init() };
    let result = if view.code == 0 {
        let mut value = if view.pattern.length == 0 { Vec::new() } else {
            unsafe { std::slice::from_raw_parts(view.pattern.data, view.pattern.length) }.to_vec()
        };
        // DateFormat.getCompatibleEnglishPattern modifies only the en / en-US ICU result.
        let language = if view.language.length == 0 { &[][..] } else {
            unsafe { std::slice::from_raw_parts(view.language.data, view.language.length) }
        };
        if mode == 0 && language == [101, 110] {
            let region = if view.region.length == 0 { &[][..] } else {
                unsafe { std::slice::from_raw_parts(view.region.data, view.region.length) }
            };
            if region.is_empty() || region == [85, 83] {
                for unit in &mut value { if *unit == 0x202f { *unit = 32; } }
            }
        }
        Ok(value)
    } else { Err(view) };
    PatternOutcome { raw, result }
}

/// DateFormat.getBestDateTimePattern for one explicit original Locale. The fixed Alarm
/// skeleton has no duplicate fields; its CompatChanges reporting remains at the caller.
#[cfg(not(any(native_icu_date_core, native_framework_libcore)))]
pub fn best_date_time_pattern(locale: &LocaleValue, skeleton: &[u16],
    report_compat_change: extern "C" fn()) -> PatternOutcome {
    generated_pattern(locale, skeleton, 0, Some(report_compat_change))
}

/// java.text.DateFormat.getTimeInstance(LONG, locale) obtains a libcore Gregorian pattern.
/// This operation is the fallback only when Settings.System.TIME_12_24 is absent.
#[cfg(not(any(native_icu_date_core, native_framework_libcore)))]
pub fn long_time_pattern_for_locale(locale: &LocaleValue) -> PatternOutcome {
    let compatible = crate::native_locale_data_client::compatible_locale(Some(locale))
        .expect("non-null Locale remains non-null under libcore compatibility mapping");
    generated_pattern(&compatible, &[], 1, None)
}

/// Selected Native pattern completion, already retaining its original producer failure.
#[cfg(any(native_icu_date_core, native_framework_libcore))]
pub struct PatternOutcome(Result<Vec<u16>, CallbackFailure>);
#[cfg(any(native_icu_date_core, native_framework_libcore))]
impl PatternOutcome {
    /// Moves the requested pattern or same owned original failure to the real caller.
    pub fn into_callback_result(self) -> Result<Vec<u16>, CallbackFailure> { self.0 }
}
#[cfg(any(native_icu_date_core, native_framework_libcore))]
// Keep the original owned phase/guard by value; boxing would add a fallible allocation.
#[allow(clippy::large_enum_variant)]
enum PatternError {
    Locale(DefaultError),
    Long(native_core_oj::native_simple_date_format_numeric::ConstructorError),
    Generator(native_core_icu4j::native_icu_ulocale_owner::DateLocaleError),
}
// These immutable failed phases retain original shared-owner leases. No further operation
// accesses their mutable construction state; final release uses each resident owner.
#[cfg(any(native_icu_date_core, native_framework_libcore))]
unsafe impl Send for PatternError {}
#[cfg(any(native_icu_date_core, native_framework_libcore))]
unsafe impl Sync for PatternError {}
#[cfg(any(native_icu_date_core, native_framework_libcore))]
impl PatternError {
    fn into_callback_failure(mut self) -> CallbackFailure {
        let original = match &mut self {
            Self::Locale(error) => error.take_original_failure(),
            Self::Long(error) => error.take_original_failure(),
            Self::Generator(error) => error.take_original_failure(),
        };
        if let Some(original) = original { original_callback_failure(original) }
        else { CallbackFailure::new(self) }
    }
}
#[cfg(any(native_icu_date_core, native_framework_libcore))]
impl std::fmt::Debug for PatternError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Locale(error) => std::fmt::Debug::fmt(error, output),
            Self::Long(error) => std::fmt::Debug::fmt(error, output),
            Self::Generator(error) => std::fmt::Debug::fmt(error, output) }
    }
}
#[cfg(any(native_icu_date_core, native_framework_libcore))]
impl std::fmt::Display for PatternError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Original DateFormat pattern phase: {self:?}")
    }
}
#[cfg(any(native_icu_date_core, native_framework_libcore))]
impl std::error::Error for PatternError {}

/// Preserves a GENERAL default-locale failure at the actual Framework pattern boundary.
#[cfg(any(native_icu_date_core, native_framework_libcore))]
pub fn locale_pattern_failure(error: DefaultError) -> CallbackFailure {
    PatternError::Locale(error).into_callback_failure()
}
#[cfg(any(native_icu_date_core, native_framework_libcore))]
fn missing_resource(readout: Option<BorrowedException>) -> bool {
    let Some(readout) = readout else { return false; };
    let Some(root) = (unsafe { readout.root() }) else { return false; };
    unsafe { root.description.as_ref() }.and_then(|description| description.catch_membership())
        == Some(native_throwable_text_abi::CatchMembership::MissingResource)
}
/// DateFormat.getBestDateTimePattern, through the original I18n pattern owner. Compat reporting
/// remains after generator construction and before the best-pattern query.
#[cfg(any(native_icu_date_core, native_framework_libcore))]
pub fn best_date_time_pattern(locale: &LocaleValue, skeleton: &[u16],
    report_compat_change: extern "C" fn()) -> PatternOutcome {
    use native_core_icu4j::{native_icu_date_pattern_owner as patterns,
        native_icu_ulocale_owner::DateLocaleError};
    let result: Result<Vec<u16>, DateLocaleError> = (|| {
        let mut pattern = patterns::best_pattern(locale, skeleton, Some(report_compat_change))?;
        let fields = locale.fields().map_err(|error| DateLocaleError::icu(match error {
            native_locale_client::FieldsError::Allocation => 7,
            native_locale_client::FieldsError::OwnerProtocol => -1,
        }, &[]))?;
        if fields.language == [101,110] && (fields.country.is_empty() || fields.country == [85,83]) {
            for unit in &mut pattern { if *unit == 0x202f { *unit = 32; } }
        }
        Ok(pattern)
    })();
    PatternOutcome(result.map_err(|error| PatternError::Generator(error).into_callback_failure()))
}
/// Original LONG constructor, including Calendar/Symbols/NumberFormat and its sole MRE catch.
/// The fallback constructor reads FORMAT only after the real MissingResourceException.
#[cfg(any(native_icu_date_core, native_framework_libcore))]
pub fn long_time_pattern_for_locale(locale: &LocaleValue) -> PatternOutcome {
    use native_core_oj::native_simple_date_format_numeric as text;
    let result = match text::long_time_pattern(locale) {
        Ok(pattern) => Ok(pattern),
        Err(error) if missing_resource(error.exception_readout()) => {
            drop(error);
            LocaleValue::default_category(native_locale_client::Category::Format)
                .map_err(locale_pattern_failure).and_then(|locale|
                    text::explicit_pattern(Some("M/d/yy h:mm a".to_utf16_vec()), &locale)
                        .map_err(|error| PatternError::Long(error).into_callback_failure()))
        },
        Err(error) => Err(PatternError::Long(error).into_callback_failure()),
    };
    PatternOutcome(result)
}

#[cfg(any(native_icu_date_core, native_framework_libcore))]
static HOUR_LOCALE: std::sync::Mutex<Option<(LocaleValue, bool)>> = std::sync::Mutex::new(None);
/// Original is24HourLocale's independent last-Locale cache. LONG construction runs outside
/// the short lock; only a successful query replaces the shared Locale/value pair.
#[cfg(any(native_icu_date_core, native_framework_libcore))]
pub fn is_24_hour_locale(locale: &LocaleValue) -> Result<bool, CallbackFailure> {
    if let Some((key, value)) = &*HOUR_LOCALE.lock().unwrap_or_else(|error| error.into_inner()) {
        if key == locale { return Ok(*value); }
    }
    let pattern = long_time_pattern_for_locale(locale).into_callback_result()?;
    let value = long_time_pattern_uses_24_hour(&pattern);
    *HOUR_LOCALE.lock().unwrap_or_else(|error| error.into_inner()) = Some((locale.clone(), value));
    Ok(value)
}

/// Original hour-cycle decision after Settings.System.getString has supplied
/// its nullable value. Locale is evaluated only for the unset setting.
/// # Safety
/// Explicit preference (when present) and Locale fallback have live caller storage.
// API: M:android.text.format.DateFormat#is24HourFormat(android.content.Context)
#[cfg(any(native_icu_date_core, native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_date_format_sdk_is_24_hour_format(locale: *const c_void,
    preference_present: bool, preference_24_hour: bool, output: *mut bool) -> *mut c_void {
    if preference_present {
        output.write(preference_24_hour);
        return ptr::null_mut();
    }
    let locale = LocaleValue::clone_borrowed(locale);
    match is_24_hour_locale(&locale) {
        Ok(value) => { output.write(value); ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// DateFormat.hasDesignator(pattern, 'H'), preserving quoted literal exclusion.
pub fn long_time_pattern_uses_24_hour(pattern: &[u16]) -> bool {
    let mut quoted = false;
    for &unit in pattern {
        if unit == 39 { quoted = !quoted; }
        else if !quoted && unit == 72 { return true; }
    }
    false
}

/// DateFormat.getBestDateTimePattern's CompatChanges query for DISALLOW_DUPLICATE_FIELD_IN_SKELETON.
// API: M:android.text.format.DateFormat#getBestDateTimePattern(java.util.Locale,String)
#[cfg(target_os = "android")]
extern "C" fn report_best_pattern_compat() {
    let _ = native_compatibility_client::is_change_enabled(170_233_598);
}

/// Original DateFormat.getBestDateTimePattern(Locale, String) for an APP caller.
/// # Safety
/// Live Locale, skeleton slice and receiver context through synchronous return.
// API: M:android.text.format.DateFormat#getBestDateTimePattern(java.util.Locale,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_date_format_sdk_get_best_date_time_pattern(locale: *const c_void,
    skeleton: *const u16, length: usize,
    receiver: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    context: *mut c_void) -> *mut c_void {
    let locale = LocaleValue::clone_borrowed(locale);
    let skeleton = if length == 0 { &[][..] } else { std::slice::from_raw_parts(skeleton, length) };
    match best_date_time_pattern(&locale, skeleton, report_best_pattern_compat).into_callback_result() {
        Ok(pattern) => {
            if receiver(context, pattern.as_ptr(), pattern.len()) { ptr::null_mut() }
            else { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::OutOfMemory,
                "getBestDateTimePattern result allocation")).into_owned_handle() }
        }
        Err(original) => original.into_owned_handle(),
    }
}
