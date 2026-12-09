// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached numeric java.text.SimpleDateFormat operations in ProcessCpuTracker,
//! StackTracesDumpHelper and SyncLogger. Android 14 ICU4J is the behavior baseline; ICU4C supplies the
//! algorithm/data with explicit libcore FORMAT locale and Calendar-selected default zone.

#[cfg(not(native_core_oj_image))]
extern crate self as native_simple_date_format_numeric;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod stateless {
#[cfg(native_framework_libcore)]
use super::super::native_calendar::{get_instance_for_locale_owned, SelectedError};
#[cfg(not(native_framework_libcore))]
use native_calendar_client::{Calendar, Error as CalendarError};
use native_locale_client::{Category, DefaultError, LocaleValue};
use std::ffi::c_void;

/// Failure from the original FORMAT locale/Calendar inputs or the shared ICU4C engine.
#[derive(Debug)]
pub enum Error {
    /// FORMAT locale default initialization failed.
    Locale(DefaultError),
    /// Original Calendar factory failed while selecting the default zone.
    #[cfg(native_framework_libcore)]
    Calendar(Box<SelectedError>),
    /// Original Calendar client failure in the standalone test/legacy build.
    #[cfg(not(native_framework_libcore))]
    Calendar(CalendarError),
    /// The selected Locale could not be encoded as a language tag.
    LocaleTag(String),
    /// ICU4C reported a formatting or locale-selection error code.
    Icu(i32),
    /// The narrow engine callback did not provide every requested timestamp.
    Callback,
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "SimpleDateFormat numeric timestamp failed: {self:?}")
    }
}
impl std::error::Error for Error {}

impl Error {
    /// The Calendar constructor's original exception readout, when provided.
    pub fn calendar_exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        let Self::Calendar(error) = self else { return None; };
        #[cfg(native_framework_libcore)]
        { error.exception_readout() }
        #[cfg(not(native_framework_libcore))]
        { Some(error.view().original) }
    }
}

extern "C" {
    fn native_simple_date_format_numeric_format(pattern: i32,
        locale: *const u8, locale_len: usize, zone: *const u8, zone_len: usize,
        times: *const i64, count: usize, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize) -> bool) -> i32;
}

/// Captured original SimpleDateFormat constructor inputs. StackTracesDumpHelper retains one
/// static instance; ProcessCpuTracker constructs a new instance for each report.
pub struct NumericDateFormat {
    locale_tag: String,
    zone_id: String,
    pattern: i32,
}

impl NumericDateFormat {
    fn construct(pattern: i32) -> Result<Self, Error> {
        let locale = LocaleValue::default_category(Category::Format).map_err(Error::Locale)?;
        Self::with_locale(pattern, &locale)
    }

    fn with_locale(pattern: i32, locale: &LocaleValue) -> Result<Self, Error> {
        #[cfg(native_framework_libcore)]
        let calendar = get_instance_for_locale_owned(locale)
            .map_err(|error| Error::Calendar(Box::new(error)))?;
        #[cfg(not(native_framework_libcore))]
        let calendar = Calendar::get_instance_for_locale(locale).map_err(Error::Calendar)?;
        let locale_tag = locale.language_tag().map_err(Error::LocaleTag)?;
        #[cfg(native_framework_libcore)]
        let zone_id = calendar.time_zone_id();
        #[cfg(not(native_framework_libcore))]
        let zone_id = calendar.zone_id();
        Ok(Self { locale_tag, zone_id, pattern })
    }

    /// The exact StackTracesDumpHelper class-static `yyyy-MM-dd-HH-mm-ss-SSS` formatter.
    pub fn anr_file() -> Result<Self, Error> { Self::construct(1) }

    /// The per-call ProcessCpuTracker `yyyy-MM-dd HH:mm:ss.SSS` formatter.
    pub fn cpu_report() -> Result<Self, Error> { Self::construct(0) }

    /// SyncLogger's retained `yyyy-MM-dd HH:mm:ss.SSS` timestamp formatter.
    pub fn sync_log_timestamp() -> Result<Self, Error> { Self::construct(0) }

    /// SyncLogger's retained `yyyy-MM-dd` filename-date formatter.
    pub fn sync_log_filename() -> Result<Self, Error> { Self::construct(2) }

    /// Original BiometricScheduler's per-call SimpleDateFormat(pattern, Locale.US).
    /// Calendar still selects the original process-default TimeZone. No ICU global
    /// default or numeric timestamp substitutes the original captured constructor.
    pub fn biometric_scheduler_crash() -> Result<Self, Error> {
        Self::with_locale(0, &LocaleValue::us())
    }

    /// ShutdownCheckPoints' class-static `yyyy-MM-dd HH:mm:ss.SSS z` formatter.
    /// FORMAT locale and Calendar-selected default zone are captured at class-first-use.
    pub fn shutdown_checkpoint() -> Result<Self, Error> { Self::construct(3) }

    fn format(&self, times: &[i64]) -> Result<Vec<String>, Error> {
        unsafe extern "C" fn receive(context: *mut c_void, index: i32,
            bytes: *const u8, length: usize) -> bool {
            let Ok(index) = usize::try_from(index) else { return false };
            let Some(slot) = (&mut *context.cast::<Vec<Option<String>>>()).get_mut(index) else {
                return false;
            };
            let bytes = std::slice::from_raw_parts(bytes, length);
            let Ok(value) = std::str::from_utf8(bytes) else { return false };
            *slot = Some(value.to_owned());
            true
        }
        let mut values = vec![None; times.len()];
        let code = unsafe { native_simple_date_format_numeric_format(self.pattern,
            self.locale_tag.as_ptr(), self.locale_tag.len(), self.zone_id.as_ptr(),
            self.zone_id.len(), times.as_ptr(), times.len(),
            (&mut values as *mut Vec<Option<String>>).cast(), receive) };
        if code != 0 { return Err(Error::Icu(code)); }
        values.into_iter().map(|value| value.ok_or(Error::Callback)).collect()
    }

    /// Formats the ANR file's single current wall-clock timestamp with captured defaults.
    pub fn format_one(&self, millis: i64) -> Result<String, Error> {
        self.format(&[millis])?.pop().ok_or(Error::Callback)
    }

    /// Formats two CPU sample clocks with the same per-call formatter instance.
    pub fn format_pair(&self, first: i64, second: i64) -> Result<(String, String), Error> {
        let values = self.format(&[first, second])?;
        let [first, second] = <[String; 2]>::try_from(values).map_err(|_| Error::Callback)?;
        Ok((first, second))
    }
}
}
pub use stateless::*;

/// Same-product java.text constructor operations selected by Alarm's LONG query.
/// The original formatter prototype belongs here in CoreOj, not in the Framework caller.
#[cfg(native_icu_date_core)]
mod long {
    #[cfg(native_core_oj_image)]
    use crate::native_core_oj as core_oj_root;
    #[cfg(not(native_core_oj_image))]
    use crate as core_oj_root;
    #[cfg(native_core_oj_image)]
    use core_oj_root::native_core_libart;
    #[cfg(all(target_os = "android", not(native_core_oj_image)))]
    use native_core_oj::native_core_libart;
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use native_block_guard_abi::Failure;
    use native_core_icu4j::native_icu_number_format_owner::formatter::JavaIntegerFormat;
    use native_core_icu4j::native_icu_ulocale_owner::{date_locale_name, DateLocaleError};
    use native_core_libart::native_simple_date_format_data::{Data, Error as DataError};
    use crate::native_decimal_format_data_abi as decimal;
    use native_locale_client::LocaleValue;
    use native_throwable_print_abi::BorrowedException;
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::{ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};

    struct Original(Failure);
    impl Original {
        fn readout(&self) -> Option<BorrowedException> {
            unsafe { self.0.readout.cast::<BorrowedException>().as_ref().copied() }
        }
    }
    impl Drop for Original {
        fn drop(&mut self) { if let Some(destroy) = self.0.destroy.take() {
            unsafe { destroy(self.0.payload); }
        } }
    }
    enum Kind {
        Data(DataError), Calendar(core_oj_root::native_calendar::SelectedError),
        Symbols(native_core_libart::native_locale_data::CalendarDataError),
        Integer(DateLocaleError), Decimal(Decimal), Original(Original),
        Locale(native_locale_client::DefaultError),
    }
    /// A failed original constructor, retaining its phase and actual Throwable producer.
    pub struct ConstructorError(Kind);
    // A failed phase is immutable after publication, owns its original readout,
    // and its shared producer's retain/release contract permits final retirement
    // on the catching/uncaught thread. Mutable formatter instances are NOT Sync.
    unsafe impl Send for ConstructorError {}
    unsafe impl Sync for ConstructorError {}
    impl ConstructorError {
        /// Borrows the producer-issued class/cause/readout while this error owns the phase.
        pub fn exception_readout(&self) -> Option<BorrowedException> {
            match &self.0 {
                Kind::Data(error) => error.exception_readout(),
                Kind::Calendar(error) => error.exception_readout(),
                Kind::Symbols(error) => error.exception_readout(),
                Kind::Integer(error) => error.exception_readout(),
                Kind::Decimal(error) => error.readout(),
                Kind::Original(error) => error.readout(),
                Kind::Locale(error) => error.exception_readout(),
            }
        }
        /// Transfers one original failure before dropping its enclosing construction phase.
        pub fn take_original_failure(&mut self) -> Option<Failure> {
            match &mut self.0 {
                Kind::Data(error) => error.take_original_failure(),
                Kind::Calendar(error) => error.take_original_failure(),
                Kind::Symbols(error) => error.take_original_failure(),
                Kind::Integer(error) => error.take_original_failure(),
                Kind::Decimal(error) => error.take(),
                Kind::Original(error) if error.0.destroy.is_some() => {
                    let failure = Failure { payload: error.0.payload,
                        destroy: error.0.destroy.take(), describe: error.0.describe,
                        runtime_exception: error.0.runtime_exception, readout: error.0.readout };
                    Some(failure)
                },
                Kind::Original(_) => None,
                Kind::Locale(error) => error.take_original_failure(),
            }
        }
    }
    impl std::fmt::Debug for ConstructorError {
        fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match &self.0 {
                Kind::Integer(error) => write!(output, "Original SimpleDateFormat ICU phase: {error:?}"),
                Kind::Locale(error) => write!(output, "Original SimpleDateFormat Locale phase: {error:?}"),
                _ => output.write_str("Original SimpleDateFormat constructor failed"),
            }
        }
    }
    impl std::fmt::Display for ConstructorError {
        fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            std::fmt::Debug::fmt(self, output)
        }
    }
    impl std::error::Error for ConstructorError {}
    impl ConstructorError {
        pub(super) fn locale(error: native_locale_client::DefaultError) -> Self {
            Self(Kind::Locale(error))
        }
        pub(super) fn data(error: DataError) -> Self { Self(Kind::Data(error)) }
        pub(super) fn engine(error: DateLocaleError) -> Self { Self(Kind::Integer(error)) }
    }
    fn original(result: Result<native_throwable_reference_sdk::Throwable,
        native_throwable_reference_sdk::Failure>) -> ConstructorError {
        ConstructorError(Kind::Original(Original(result.map_or_else(
            |error| error.into_original(), |value| value.into_original()))))
    }
    pub(super) fn allocation() -> ConstructorError { original(native_throwable_reference_sdk::out_of_memory()) }
    fn illegal(message: &str) -> ConstructorError {
        let message: Vec<u16> = message.to_utf16_vec();
        original(native_throwable_reference_sdk::illegal_argument_message(Some(&message)))
    }

    // This result owns the producer's complete DecimalFormatData phase. View.source is
    // only borrowed, and the existing code100 take must run before releasing the result.
    struct Decimal(*mut c_void);
    impl Decimal {
        fn view(&self) -> decimal::View {
            let mut view = MaybeUninit::uninit();
            unsafe { decimal::native_decimal_format_data_view(self.0, view.as_mut_ptr());
                view.assume_init() }
        }
        fn readout(&self) -> Option<BorrowedException> {
            let view = self.view();
            if view.code != 100 { return None; }
            unsafe { view.source.cast::<Failure>().as_ref().and_then(|failure|
                failure.readout.cast::<BorrowedException>().as_ref().copied()) }
        }
        fn take(&mut self) -> Option<Failure> {
            if self.view().code != 100 { return None; }
            let source = unsafe { decimal::native_decimal_format_data_take_error(self.0) }.cast::<Failure>();
            if source.is_null() { None } else { Some(unsafe { ptr::read(source) }) }
        }
    }
    impl Drop for Decimal {
        fn drop(&mut self) { assert!(unsafe { decimal::native_decimal_format_data_release(self.0) }); }
    }
    // Keep the failed original phase/guard by value, without a fallible Box allocation.
    #[allow(clippy::result_large_err)]
    fn decimal(locale: &LocaleValue) -> Result<Decimal, ConstructorError> {
        let result = Decimal(unsafe { decimal::native_decimal_format_data_get(locale.as_raw()) });
        if result.view().code != 0 { return Err(ConstructorError(Kind::Decimal(result))); }
        Ok(result)
    }
    // Keep the failed original phase/guard by value, without a fallible Box allocation.
    #[allow(clippy::result_large_err)]
    unsafe fn copy(span: decimal::Span) -> Result<Vec<u16>, ConstructorError> {
        let mut units = Vec::new(); units.try_reserve(span.length).map_err(|_| allocation())?;
        if span.length != 0 { units.extend_from_slice(std::slice::from_raw_parts(span.data, span.length)); }
        Ok(units)
    }
    static INTEGER_CACHE: Lazy<Mutex<Vec<(LocaleValue, Arc<JavaIntegerFormat>)>>> =
        Lazy::new(|| Mutex::new(Vec::new()));
    // Keep the failed original phase/guard by value, without a fallible Box allocation.
    #[allow(clippy::result_large_err)]
    fn integer(locale: &LocaleValue) -> Result<JavaIntegerFormat, ConstructorError> {
        let cached = INTEGER_CACHE.lock().iter().find(|(key, _)| key == locale)
            .map(|(_, value)| value.clone());
        let prototype = if let Some(value) = cached { value } else {
            // NumberFormat reads all three patterns before DecimalFormatSymbols' own
            // same-data lookup and the selected integer DecimalFormat construction.
            let patterns = decimal(locale)?;
            let view = patterns.view();
            let mut number_patterns: [Vec<u16>; 3] = std::array::from_fn(|_| Vec::new());
            for (output, input) in number_patterns.iter_mut().zip(&view.strings[8..11]) {
                *output = unsafe { copy(*input)? };
            }
            let compatible = crate::native_locale_data_client::compatible_locale(Some(locale))
                .expect("nonnull DecimalFormatSymbols Locale");
            let symbols = decimal(&compatible)?; let view = symbols.view();
            let mut strings: [Vec<u16>; 11] = std::array::from_fn(|_| Vec::new());
            for (output, input) in strings.iter_mut().zip(view.strings) {
                *output = unsafe { copy(input)? };
            }
            let name = date_locale_name(&compatible).map_err(|error| ConstructorError(Kind::Integer(error)))?;
            let candidate = Arc::new(JavaIntegerFormat::from_java_data(&name, &number_patterns[0],
                view.characters, &strings).map_err(|error| ConstructorError(Kind::Integer(error)))?);
            candidate.set_grouping_used(false);
            let mut cache = INTEGER_CACHE.lock();
            // Original putIfAbsent ignores a concurrent winner: this constructor still
            // clones its local candidate, whereas later calls use the published winner.
            if !cache.iter().any(|(key, _)| key == locale) {
                cache.try_reserve(1).map_err(|_| allocation())?;
                cache.push((locale.clone(), candidate.clone()));
            }
            candidate
        };
        prototype.try_clone().map_err(|error| ConstructorError(Kind::Integer(error)))
    }
    // Keep the failed original phase/guard by value, without a fallible Box allocation.
    #[allow(clippy::result_large_err)]
    fn compile(pattern: &[u16]) -> Result<(), ConstructorError> {
        // Compiled bytecode is a Java implementation form, but its original validation
        // and allocation/quote failures precede the shared NumberFormat cache lookup.
        let mut compiled = Vec::<u16>::new();
        compiled.try_reserve(pattern.len().saturating_mul(2)).map_err(|_| allocation())?;
        let mut quoted = false; let mut at = 0;
        while at < pattern.len() {
            let unit = pattern[at]; at += 1;
            if unit == 39 {
                if pattern.get(at) == Some(&39) { at += 1; continue; }
                quoted = !quoted; continue;
            }
            if !quoted && matches!(unit, 65..=90 | 97..=122)
                && !"GyMdkHmsSEDFwWahKzZYuXLcbB".encode_utf16().any(|valid| valid == unit) {
                return Err(illegal(&format!("Illegal pattern character '{}'", char::from_u32(u32::from(unit))
                    .expect("ASCII letter"))));
            }
        }
        if quoted { return Err(illegal("Unterminated quote")); }
        Ok(())
    }
    /// Fully evaluates the original SimpleDateFormat(String,Locale) constructor prefix.
    /// Only its immutable pattern is returned by the selected subsequent toPattern call.
    // Keep the failed original phase/guard by value, without a fallible Box allocation.
    #[allow(clippy::result_large_err)]
    pub fn explicit_pattern(pattern: Option<Vec<u16>>, locale: &LocaleValue)
        -> Result<Vec<u16>, ConstructorError> {
        Ok(construct_pattern(pattern, locale)?.pattern)
    }
    pub(super) struct Parts {
        pub(super) integer: JavaIntegerFormat,
        pub(super) symbols: Arc<core_oj_root::native_java_text_date_format_symbols::Symbols>,
        pub(super) calendar: core_oj_root::native_calendar::SelectedCalendar,
        pub(super) pattern: Vec<u16>,
    }
    // Same by-value failed phase as explicit_pattern; do not allocate to box it.
    #[allow(clippy::result_large_err)]
    pub(super) fn construct_pattern(pattern: Option<Vec<u16>>, locale: &LocaleValue)
        -> Result<Parts, ConstructorError> {
        let pattern = pattern.ok_or_else(|| original(native_throwable_reference_sdk::null_pointer()))?;
        let mut calendar = core_oj_root::native_calendar::get_instance_for_locale_owned(locale)
            .map_err(|error| ConstructorError(Kind::Calendar(error)))?;
        let symbols = core_oj_root::native_java_text_date_format_symbols::Symbols::get_instance_ref(locale)
            .map_err(|error| ConstructorError(Kind::Symbols(error)))?;
        compile(&pattern)?;
        let integer = integer(locale)?;
        calendar.initialize_default_century();
        Ok(Parts { pattern, calendar, symbols, integer })
    }
    /// Original style constructor first obtains the complete libcore eight-pattern data.
    // Keep the failed original phase/guard by value, without a fallible Box allocation.
    #[allow(clippy::result_large_err)]
    pub fn long_time_pattern(locale: &LocaleValue) -> Result<Vec<u16>, ConstructorError> {
        let data = Data::get_instance(locale).map_err(|error| ConstructorError(Kind::Data(error)))?;
        let pattern = data.long_time_pattern().map_err(|error| ConstructorError(Kind::Data(error)))?;
        explicit_pattern(pattern, locale)
    }
}
#[cfg(native_icu_date_core)]
pub use long::{explicit_pattern, long_time_pattern, ConstructorError};

#[cfg(native_icu_date_core)]
mod default_format;
#[cfg(native_icu_date_core)]
pub use default_format::{date_format_hour_preference, set_date_format_hour_preference,
    DefaultDateFormat};

#[cfg(native_icu_date_core)]
mod pattern_sdk;
#[cfg(native_icu_date_core)]
pub use pattern_sdk::PatternFormat;

/// One constructor and its two original `sdf.format(new Date(...))` calls.
pub fn format_pair(first: i64, second: i64) -> Result<(String, String), Error> {
    NumericDateFormat::cpu_report()?.format_pair(first, second)
}
