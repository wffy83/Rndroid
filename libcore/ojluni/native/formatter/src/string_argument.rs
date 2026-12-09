// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Formatter's selected String/integer path and fixed-f path used by StatLogger.
//! This is the original Formatter owner, not a format replacement in inputmethod business code.


#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_long as native_long_client;

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[cfg(not(native_core_oj_image))]
extern crate self as native_formatter_string_argument;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::ffi::c_void;
mod instance;
pub use instance::{Appendable, Argument, Closeable, Flushable, Formattable, Formatter, ObjectText};

/// Only actual IllegalFormatException subclasses constructed by this parse/print path.
/// Their original constructor fields are retained until the catch evaluates toString.
pub enum IllegalFormat {
    /// The original unrecognized conversion text.
    UnknownConversion(Vec<u16>),
    /// The original duplicate format flags.
    DuplicateFlags(Vec<u16>),
    /// The format specifier whose argument is missing.
    MissingArgument(Vec<u16>),
    /// The format specifier requiring an explicit width.
    MissingWidth(Vec<u16>),
    /// The original rejected precision value.
    Precision(i32),
    /// The original rejected width value.
    Width(i32),
    /// The original invalid combination of format flags.
    Flags(Vec<u16>),
    /// A flag that is incompatible with the selected conversion.
    Mismatch {
        /// The original incompatible flag.
        flag: u16,
        /// The original conversion character.
        conversion: u16,
    },
    /// Actual argument class rejected by a reached conversion.
    Conversion { /// Original conversion.
        conversion: u16, /// Original Class.getName, supplied by the input owner.
        class: &'static str },
    /// Actual invalid integer code point supplied to the character conversion.
    CodePoint(i32),
}

/// Constructor/default/decimal failures are not caught as an IllegalFormatException.
pub enum Error {
    /// An actual IllegalFormatException subclass from the selected path.
    Illegal(IllegalFormat),
    /// The original owned failure outside the IllegalFormatException catch.
    Original(CallbackFailure),
}

fn unpaired(message: &'static str) -> Error {
    Error::Original(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)))
}
fn illegal(value: IllegalFormat) -> Error { Error::Illegal(value) }

// Hold the actual transferred payload and its original readout separately. BlockGuard's
// positive typed failure supplies the readout; legacy Cleaner failures do not supply one.
struct Original {
    failure: native_thread_abi::Failure,
    readout: native_throwable_print_abi::BorrowedException,
}
unsafe impl Send for Original {}
unsafe impl Sync for Original {}
impl Drop for Original {
    fn drop(&mut self) { if let Some(destroy) = self.failure.destroy.take() {
        unsafe { destroy(self.failure.payload); }
    } }
}
// API: M:java.lang.String#format(String,java.lang.Object...)
unsafe extern "C" fn destroy_original(value: *mut c_void) { drop(Box::from_raw(value.cast::<Original>())); }
// API: M:java.lang.String#format(String,java.lang.Object...)
unsafe extern "C" fn describe_original(value: *const c_void, context: *mut c_void, text: native_thread_abi::Text) {
    let value = &*value.cast::<Original>();
    if let Some(describe) = value.failure.describe { describe(value.failure.payload, context, text); }
}
// API: M:java.lang.String#format(String,java.lang.Object...)
unsafe extern "C" fn print_original(value: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_thread_abi::OutputResult {
    let value = &*value.cast::<Original>();
    let readout = value.readout;
    match readout.operations.print_stack {
        Some(print) if !readout.context.is_null() => print(readout.context, target),
        _ => native_thread_abi::OutputResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout),
    }
}
fn original(value: native_block_guard_abi::Failure) -> CallbackFailure {
    let readout = unsafe { value.readout.cast::<native_throwable_print_abi::BorrowedException>()
        .as_ref().copied() }.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    original_owner(Original {
        failure: native_thread_abi::Failure { payload: value.payload,
            destroy: value.destroy, describe: value.describe },
        readout,
    })
}
fn original_owner(value: Original) -> CallbackFailure {
    let readout = value.readout;
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(value)).cast(),
            destroy: Some(destroy_original), describe: Some(describe_original) },
        thread_death: readout.operations.thread_death, print_stack: Some(print_original), readout,
    }) }
}
fn default_error(mut error: native_locale_client::DefaultError) -> Error {
    Error::Original(match error.take_original_failure() {
        Some(failure) => original(failure), None => CallbackFailure::new(error),
    })
}

fn construct_locale(locale: Option<&LocaleValue>) -> Result<u16, Error> {
    let Some(locale) = locale else { return Ok(48); };
    if *locale == LocaleValue::us() { return Ok(48); }
    locale_data_zero(locale)
}
fn locale_data_zero(locale: &LocaleValue) -> Result<u16, Error> {
    let locale = crate::native_locale_data_client::map_invalid_and_null(Some(locale)).map_err(default_error)?;
    native_core_libart::native_decimal_format_data::zero_digit(&locale).map_err(data_error)
}
fn data_error(mut error: native_core_libart::native_decimal_format_data::LookupError) -> Error {
    Error::Original(match error.take_original_failure() {
        Some(failure) => original(failure),
        None => match error.take_cleanup_failure() {
            Some(failure) => original_owner(Original { failure, readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE }),
            None => CallbackFailure::new(error),
        },
    })
}

fn units(text: &str) -> Vec<u16> { text.to_utf16_vec() }
fn end() -> Error { illegal(IllegalFormat::UnknownConversion(units("End of String"))) }
fn peek(pattern: &[u16], cursor: usize) -> Result<u16, Error> { pattern.get(cursor).copied().ok_or_else(end) }
fn digit(unit: u16) -> bool {
    // Character.isDigit(char) is the same ICU Nd property consumed by Integer's
    // existing decimal parser; a single unsigned decimal unit cannot overflow.
    native_decimal_parse::i32_from_utf16(&[unit]).is_some()
}
fn integer(pattern: &[u16], cursor: &mut usize) -> Result<i32, Error> {
    let start = *cursor;
    while *cursor < pattern.len() && digit(pattern[*cursor]) {
        *cursor += 1;
    }
    Ok(native_decimal_parse::i32_from_utf16(&pattern[start..*cursor]).unwrap_or(-1))
}

const FLAG_CHARS: &[u16] = &[45, 35, 43, 32, 48, 44, 40, 60]; // - # + space 0 , ( <
const FLAG_ORDER: &[u16] = &[45, 94, 35, 43, 32, 48, 44, 40, 60];
#[derive(Clone)]
struct Spec { index: i32, flags: Vec<u16>, width: Option<i32>, precision: Option<i32>, conversion: u16 }
impl Spec {
    fn flag(&self, flag: u16) -> bool { self.flags.contains(&flag) }
    fn flag_bits(&self) -> i32 {
        [(45,1),(94,2),(35,4),(43,8),(32,16),(48,32),(44,64),(40,128),(60,256)]
            .into_iter().filter_map(|(flag,bit)| self.flag(flag).then_some(bit)).sum()
    }
    fn flags_string(&self) -> Vec<u16> { FLAG_ORDER.iter().copied().filter(|flag| self.flag(*flag)).collect() }
    fn string(&self) -> Vec<u16> {
        let mut result = units("%");
        result.extend(self.flags_string().into_iter().filter(|flag| *flag != 94));
        if self.index > 0 { result.extend(units(&format!("{}$", self.index))); }
        if let Some(width) = self.width { result.extend(units(&width.to_string())); }
        if let Some(precision) = self.precision { result.extend(units(&format!(".{precision}"))); }
        result.push(if self.flag(94) { self.conversion - 32 } else { self.conversion });
        result
    }
}
enum Part<'a> { Fixed { text: &'a [u16], start: usize, end: usize }, Spec(Spec) }

fn spec(pattern: &[u16], cursor: &mut usize, integer_argument: bool) -> Result<Spec, Error> {
    let mut index = 0;
    let mut width = None;
    let mut width_lexeme = false;
    if digit(peek(pattern, *cursor)?) {
        let start = *cursor;
        let number = integer(pattern, cursor)?;
        if peek(pattern, *cursor)? == 36 { index = number; *cursor += 1; }
        else if pattern[start] == 48 { *cursor = start; }
        else { width_lexeme = true; width = (number != -1).then_some(number); }
    }
    let mut flags = Vec::new();
    while !width_lexeme && FLAG_CHARS.contains(&peek(pattern, *cursor)?) {
        let flag = pattern[*cursor]; *cursor += 1;
        flags.push(flag);
    }
    if !width_lexeme && digit(peek(pattern, *cursor)?) { let value = integer(pattern, cursor)?; width = (value != -1).then_some(value); }
    let precision = if peek(pattern, *cursor)? == 46 {
        *cursor += 1;
        let next = peek(pattern, *cursor)?;
        if !digit(next) { return Err(illegal(IllegalFormat::Precision(i32::from(next)))); }
        { let value = integer(pattern, cursor)?; (value != -1).then_some(value) }
    } else { None };
    let date_time = matches!(peek(pattern, *cursor)?, 116 | 84);
    if date_time { *cursor += 1; }
    let conversion = peek(pattern, *cursor)?; *cursor += 1;
    // FormatSpecifierParser reads the complete lexeme before the FormatSpecifier
    // constructor parses/checks flags. An incomplete "%--" is End of String first.
    let mut parsed_flags = Vec::new();
    for flag in flags {
        if parsed_flags.contains(&flag) { return Err(illegal(IllegalFormat::DuplicateFlags(vec![flag]))); }
        parsed_flags.push(flag);
    }
    let mut flags = parsed_flags;
    if date_time {
        // Original checkDateTime tests precision before the conversion's validity.
        if let Some(precision) = precision { return Err(illegal(IllegalFormat::Precision(precision))); }
        if !b"HIklMNLQpsSTzZaAbBCdehjmyYrRcDF".iter()
            .any(|unit| u16::from(*unit) == conversion) {
            return Err(illegal(IllegalFormat::UnknownConversion(vec![116, conversion])));
        }
        return Err(unpaired("Formatter selected date/time constructor/printing is unfinished"));
    }
    let conversion = if matches!(conversion, 83 | 67) { flags.push(94); conversion + 32 } else { conversion };
    if flags.contains(&60) { index = -1; }
    if conversion == 37 || conversion == 110 { index = -2; }
    let result = Spec { index, flags, width, precision, conversion };
    match conversion {
        99 if integer_argument => {
            // Original checkCharacter precedes argument lookup or output.
            if let Some(precision) = result.precision { return Err(illegal(IllegalFormat::Precision(precision))); }
            for flag in [35, 43, 32, 48, 44, 40] {
                if result.flag(flag) { return Err(illegal(IllegalFormat::Mismatch { flag, conversion })); }
            }
            if result.width.is_none() && result.flag(45) {
                return Err(illegal(IllegalFormat::MissingWidth(result.string())));
            }
        }
        100 if integer_argument => {
            // Same FormatSpecifier.checkInteger/checkNumeric, before printing
            // ANY arguments. The old single-String consumer is not broadened.
            if result.width.is_none() && (result.flag(45) || result.flag(48)) {
                return Err(illegal(IllegalFormat::MissingWidth(result.string())));
            }
            if (result.flag(43) && result.flag(32)) || (result.flag(45) && result.flag(48)) {
                return Err(illegal(IllegalFormat::Flags(result.flags_string())));
            }
            if let Some(precision) = result.precision { return Err(illegal(IllegalFormat::Precision(precision))); }
            if result.flag(35) { return Err(illegal(IllegalFormat::Mismatch { flag: 35, conversion })); }
        }
        102 if integer_argument => {
            // Original checkFloat(DECIMAL_FLOAT) is precisely checkNumeric.
            // '#' and ',' are both legal here; no other float conversion is admitted.
            if result.width.is_none() && (result.flag(45) || result.flag(48)) {
                return Err(illegal(IllegalFormat::MissingWidth(result.string())));
            }
            if (result.flag(43) && result.flag(32)) || (result.flag(45) && result.flag(48)) {
                return Err(illegal(IllegalFormat::Flags(result.flags_string())));
            }
        }
        115 => { // original general/string validation, before any argument selection
            if width.is_none() && result.flag(45) { return Err(illegal(IllegalFormat::MissingWidth(result.string()))); }
            for flag in [43, 32, 48, 44, 40] {
                if result.flag(flag) { return Err(illegal(IllegalFormat::Mismatch { flag, conversion })); }
            }
        }
        37 | 110 => {
            if let Some(precision) = precision { return Err(illegal(IllegalFormat::Precision(precision))); }
            if conversion == 110 {
                if let Some(width) = width { return Err(illegal(IllegalFormat::Width(width))); }
                if !result.flags.is_empty() { return Err(illegal(IllegalFormat::Flags(result.flags_string()))); }
            } else {
                if result.flags.iter().any(|flag| *flag != 45) { return Err(illegal(IllegalFormat::Flags(result.flags_string()))); }
                if width.is_none() && result.flag(45) { return Err(illegal(IllegalFormat::MissingWidth(result.string()))); }
            }
        }
        83 | 98 | 66 | 104 | 72 | 99 | 67 | 100 | 111 | 120 | 88 | 101 | 69 | 103 | 71 | 102 | 97 | 65 | 116 | 84 =>
            return Err(unpaired("Formatter non-selected legal conversion is unfinished")),
        _ => return Err(illegal(IllegalFormat::UnknownConversion(vec![conversion]))),
    }
    Ok(result)
}

/// String.format(pattern, replacement), preserving full parse-before-print and one argument.
/// UTF-16 precision, ordinary/explicit/relative indices and %%/%n use the original rules.
fn parse(pattern: &[u16], integer_argument: bool) -> Result<Vec<Part<'_>>, Error> {
    let mut parts = Vec::new();
    let mut cursor = 0;
    while cursor < pattern.len() {
        let part = if pattern[cursor] == 37 {
            cursor += 1;
            Part::Spec(spec(pattern, &mut cursor, integer_argument)?)
        } else {
            let start = cursor;
            while cursor < pattern.len() && pattern[cursor] != 37 { cursor += 1; }
            Part::Fixed { text: pattern, start, end: cursor }
        };
        parts.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        parts.push(part);
    }
    Ok(parts)
}
/// Original String.format single String path on the same Formatter instance.
pub fn format_single(pattern: &[u16], replacement: &[u16]) -> Result<Vec<u16>, Error> {
    let formatter = Formatter::new()?;
    formatter.format(Some(pattern), Some(&[Argument::Value(Value::String(Some(replacement)))]))?;
    formatted_units(&formatter)
}
/// Original String.format's default-locale entry for live real Objects and
/// Formattable overrides. The returned String is the actual Builder result.
pub fn format_default_objects(pattern: Option<&[u16]>, arguments: Option<&[Argument<'_>]>)
    -> Result< core_oj_root::native_java_lang_string::value::SharedUtf16, Error> {
    let formatter = Formatter::new()?;
    formatter.format(pattern, arguments)?;
    Ok(formatter.string()?.expect("original final StringBuilder returns a nonnull String"))
}
fn formatted_units(formatter: &Formatter) -> Result<Vec<u16>, Error> {
    let text = formatter.string()?.expect("original final StringBuilder returns a nonnull String");
    match std::sync::Arc::try_unwrap(text) {
        Ok(text) => Ok(text),
        Err(text) => { let mut result = Vec::new(); reserve(&mut result,text.len())?; result.extend_from_slice(&text); Ok(result) },
    }
}

fn integer_failure(error: Error) -> CallbackFailure {
    match error {
        Error::Original(error) => error,
        Error::Illegal(IllegalFormat::MissingArgument(specifier)) =>
            native_throwable_sdk::missing_format_argument(Some(&specifier)),
        // The actual Preconditions templates are parse-valid integer patterns;
        // do not misclassify an unadmitted Formatter subclass as IAE or success.
        Error::Illegal(_) => CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "Formatter integer parse-failure subclass is not paired")),
    }
}
fn reserve(output: &mut Vec<u16>, additional: usize) -> Result<(), CallbackFailure> {
    output.try_reserve(additional).map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
fn integer_text(value: i64, spec: &Spec, zero: impl FnOnce() -> Result<u16, Error>) -> Result<Vec<u16>, Error> {
    if spec.flag(44) { return Err(unpaired("Formatter default-locale grouped integer path is not paired")); }
    // Integer widens before the original Long.toString decimal path. The
    // signed text also handles Long.MIN_VALUE; localizedMagnitude skips just
    // that original leading minus. Locale never changes fixed literals.
    let negative = value < 0;
    let parentheses = negative && spec.flag(40);
    let signed = native_long_client::decimal_string(value)
        .map_err(|_| Error::Original(native_throwable_sdk::out_of_memory_failure()))?;
    let digits = &signed[usize::from(negative)..];
    let mut output = Vec::new();
    if negative { output.push(if parentheses { 40 } else { 45 }); }
    else if spec.flag(43) { output.push(43); }
    else if spec.flag(32) { output.push(32); }
    // Original localizedMagnitude reads getZero AFTER the sign prefix and
    // Long's decimal text, before magnitude/grouping/padding work.
    let zero = zero()?;
    let padding = if spec.flag(48) {
        (i64::from(spec.width.unwrap_or(0)) - output.len() as i64
            - digits.len() as i64 - i64::from(parentheses)).max(0) as usize
    } else { 0 };
    output.try_reserve(padding + digits.len() + usize::from(parentheses))
        .map_err(|_| Error::Original(native_throwable_sdk::out_of_memory_failure()))?;
    output.extend(std::iter::repeat(zero).take(padding));
    output.extend(digits.iter().map(|digit| zero.wrapping_add(*digit - 48)));
    if parentheses { output.push(41); }
    Ok(output)
}
/// Original String.format's default FORMAT-locale Integer d/s/%/n family used
/// by MeasuredText Preconditions. This reads the existing Locale/DecimalData
/// owners before parse-all/print; it never writes ICU's global default or makes
/// a new cache. Missing arguments construct the actual original Throwable.
pub fn format_default_integers(pattern: &[u16], arguments: &[Option<i32>])
    -> Result<Vec<u16>, CallbackFailure> {
    format_arguments(pattern, arguments.len(), |index| arguments[index].map_or(Value::Integer(None), |value| Value::Integer(Some(value))))
}

/// Actual arguments used by the selected original Formatter conversions. They replace
/// Java boxing only; String and Character are not guessed from an Integer's value.
#[derive(Clone, Copy)]
pub enum Value<'a> {
    /// Original boxed nullable Integer.
    Integer(Option<i32>),
    /// Original boxed nullable Character, including a standalone surrogate unit.
    Character(Option<u16>),
    /// Original boxed nullable Long, never narrowed to Integer for formatting.
    Long(Option<i64>),
    /// Original nullable Float; the f printer widens it to Double before dtoa.
    Float(Option<f32>),
    /// Original nullable Double, preserving signed zero and all IEEE values.
    Double(Option<f64>),
    /// Original nullable String argument borrowed through this synchronous format call.
    String(Option<&'a [u16]>),
}
/// Original default Formatter constructor, parse-all then print, for the reached d/s/c/f
/// primitive and String family. All callers use this same parse/print authority.
pub fn format_default_values(pattern: &[u16], arguments: &[Value<'_>])
    -> Result<Vec<u16>, CallbackFailure> {
    format_arguments(pattern, arguments.len(), |index| arguments[index])
}
/// Original String.format(Locale, pattern, String arguments) on the selected
/// lowercase String conversion family. Null Locale has its original unlocalized zero.
/// Parsing, argument indexes, errors and release remain shared with the default entry.
pub fn format_strings_with_locale(locale: Option<&LocaleValue>, pattern: &[u16],
    arguments: &[Option<&[u16]>]) -> Result<Vec<u16>, CallbackFailure> {
    let formatter = Formatter::with_output_locale(None, locale.cloned()).map_err(integer_failure)?;
    formatter.format_live(locale, Some(pattern), Some(arguments.len()), |index|
        Ok(Argument::Value(Value::String(arguments[index])))).map_err(integer_failure)?;
    formatted_units(&formatter).map_err(integer_failure)
}
fn format_arguments<'a>(pattern: &[u16], length: usize, argument: impl Fn(usize) -> Value<'a>)
    -> Result<Vec<u16>, CallbackFailure> {
    let formatter = Formatter::new().map_err(integer_failure)?;
    let locale = formatter.locale().map_err(integer_failure)?;
    formatter.format_live(locale.as_ref(), Some(pattern), Some(length), |index|
        Ok(Argument::Value(argument(index)))).map_err(integer_failure)?;
    formatted_units(&formatter).map_err(integer_failure)
}

// Formatter.localizedMagnitude's f-only symbol/grouping path. No new locale or
// NumberFormat cache is introduced. JavaIntegerFormat is the existing algorithm
// owner for java.text NumberFormat.INTEGERSTYLE, and ICU4C owns its attributes.
fn float_symbols(locale: Option<&LocaleValue>, decimal_needed: bool, grouping: bool)
    -> Result<(u16, u16, usize), Error> {
    let Some(locale) = locale else { return Ok((46, 44, 3)); };
    if *locale == LocaleValue::us() { return Ok((46, 44, 3)); }
    use native_core_libart::native_decimal_format_data as data;
    let compatible = crate::native_locale_data_client::map_invalid_and_null(Some(locale))
        .map_err(default_error)?;
    let decimal = if decimal_needed {
        data::with_data(&compatible, |characters, _| characters[1]).map_err(data_error)?
    } else { 46 };
    if !grouping { return Ok((decimal, 0, 0)); }
    let group = data::with_data(&compatible, |characters, _| characters[2]).map_err(data_error)?;
    // Original NumberFormat reads its three patterns first; DecimalFormatSymbols
    // then borrows the same data at the compatible locale. Loans end after the
    // actual ICU instance is built; no borrowed data is stored in that instance.
    let size = data::with_data(locale, |_, patterns| {
        data::with_data(&compatible, |characters, strings| {
            use native_core_icu4j::{native_icu_number_format_owner::formatter::JavaIntegerFormat,
                native_icu_ulocale_owner::date_locale_name};
            let name = date_locale_name(&compatible)
                .map_err(|error| Error::Original(error.into_callback_failure()))?;
            let integer = JavaIntegerFormat::from_java_data(&name, &patterns[8], characters, strings)
                .map_err(|error| Error::Original(error.into_callback_failure()))?;
            let (used, size) = integer.grouping();
            Ok::<_, Error>(if used { size.max(0) as usize } else { 0 })
        }).map_err(data_error)?
    }).map_err(data_error)??;
    Ok((decimal, if size == 0 { 0 } else { group }, size))
}

fn format_default_percent(value: f64) -> Result<Vec<u16>, CallbackFailure> {
    use native_core_icu4j::{
        native_icu_number_format_owner::formatter::format_java_percent,
        native_icu_ulocale_owner::date_locale_name,
    };
    use native_core_libart::native_decimal_format_data as data;
    let locale = LocaleValue::default_category(native_locale_client::Category::Format)
        .map_err(|error| integer_failure(default_error(error)))?;
    // The NumberFormat pattern lookup comes before the DecimalFormatSymbols
    // lookup, using the latter's original compatibility normalization.
    let pattern = data::with_data(&locale, |_, strings| {
        let pattern = &strings[10];
        let mut copied = Vec::new();
        copied.try_reserve_exact(pattern.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        copied.extend_from_slice(pattern);
        Ok::<_, CallbackFailure>(copied)
    }).map_err(|error| integer_failure(data_error(error)))??;
    let compatible = crate::native_locale_data_client::map_invalid_and_null(Some(&locale))
        .map_err(|error| integer_failure(default_error(error)))?;
    data::with_data(&compatible, |characters, symbols| {
        let name = date_locale_name(&compatible).map_err(|error| error.into_callback_failure())?;
        format_java_percent(&name, &pattern, characters, symbols, value)
            .map_err(|error| error.into_callback_failure())
    }).map_err(|error| integer_failure(data_error(error)))?
}

/// Formats immediately with the original default-locale percent instance.
/// # Safety
/// The receiver synchronously copies the UTF-16 result. Its context is live
/// for the whole call, and returning false reports an allocation failure.
// API: M:java.text.NumberFormat#getPercentInstance(), M:java.text.NumberFormat#format(double)
#[no_mangle]
pub unsafe extern "C" fn native_number_format_default_percent(
    value: f64,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    context: *mut c_void,
) -> *mut c_void {
    match format_default_percent(value) {
        Ok(text) if receive(context, text.as_ptr(), text.len()) => std::ptr::null_mut(),
        Ok(_) => native_throwable_sdk::out_of_memory_failure().into_owned_handle(),
        Err(error) => error.into_owned_handle(),
    }
}

fn float_text(value: f64, spec: &Spec, locale: Option<&LocaleValue>,
    zero: impl FnOnce() -> Result<u16, Error>) -> Result<Vec<u16>, Error> {
    if value.is_nan() { return Ok(units("NaN")); }
    let negative = value.is_sign_negative();
    let parentheses = negative && spec.flag(40);
    let mut result = Vec::new();
    if negative { result.push(if parentheses { 40 } else { 45 }); }
    else if spec.flag(43) { result.push(43); }
    else if spec.flag(32) { result.push(32); }
    if value.is_infinite() { result.extend(units("Infinity")); }
    else {
        let precision = spec.precision.unwrap_or(6) as usize;
        let mut magnitude = crate::native_floating_decimal::decimal_float(value.abs(), precision)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        if precision == 0 && spec.flag(35) { magnitude.push(46); }
        // Original getZero happens before DecimalFormatSymbols/NumberFormat.
        let zero = zero()?;
        let (decimal, group, group_size) = if magnitude.contains(&46) || spec.flag(44) {
            float_symbols(locale, magnitude.contains(&46), spec.flag(44))?
        } else { (46, 0, 0) };
        let dot = magnitude.iter().position(|unit| *unit == 46).unwrap_or(magnitude.len());
        let groups = if group != 0 && dot != 0 { (dot - 1) / group_size } else { 0 };
        let width = i64::from(spec.width.unwrap_or(0)) - i64::from(parentheses);
        let padding = if spec.flag(48) { (width - result.len() as i64 - magnitude.len() as i64 - groups as i64).max(0) as usize } else { 0 };
        reserve(&mut result, padding + magnitude.len() + groups + usize::from(parentheses))?;
        result.extend(std::iter::repeat(zero).take(padding));
        for (at, unit) in magnitude.into_iter().enumerate() {
            if at == dot { result.push(decimal); }
            else { result.push(zero.wrapping_add(unit - 48)); }
            if group != 0 && at < dot - 1 && (dot - at) % group_size == 1 { result.push(group); }
        }
    }
    if parentheses { result.push(41); }
    Ok(result)
}

/// Original nullable boxed primitive argument at the String.format API boundary.
#[repr(C)]
pub struct PrimitiveArgument {
    /// 0/1: null/value Integer; 2/3: null/value Character; 4/5: null/value String.
    pub kind: i32,
    /// Original int or unsigned UTF-16 char bits, ignored for the nullable alternatives.
    pub value: i32,
    /// Borrowed UTF-16 only for kind5, ignored for all other alternatives.
    pub text:*const u16,
    /// UTF-16 length for kind5; zero is a nonnull empty String.
    pub length:usize,
}
/// # Safety
/// Pattern and argument spans are borrowed through the call. The receiver synchronously
/// copies the original UTF-16 String and does not retain its buffer; false means allocation
/// failure. kind0 is nullable Integer, kind1 nonnull Integer, kind2 nullable Character,
/// kind3 nonnull Character, kind4 null String, kind5 borrowed String (text readable for
/// length units). Every span lives through receive/CF RETURN, never escapes this call.
// API: M:java.lang.String#format(String,java.lang.Object...)
#[no_mangle]
pub unsafe extern "C" fn native_string_format_default_primitives(pattern: *const u16,
    length: usize, arguments: *const PrimitiveArgument, count: usize,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    context: *mut c_void) -> *mut c_void {
    let result = (|| {
        let pattern = if length == 0 { &[] } else { std::slice::from_raw_parts(pattern, length) };
        let arguments = if count == 0 { &[] } else { std::slice::from_raw_parts(arguments, count) };
        let mut values = Vec::new();
        values.try_reserve(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for argument in arguments {
            values.push(match argument.kind {
                0 => Value::Integer(None), 1 => Value::Integer(Some(argument.value)),
                2 => Value::Character(None), 3 => Value::Character(Some(argument.value as u16)),
                4 => Value::String(None),5 => Value::String(Some(if argument.length==0{&[]}else{
                    std::slice::from_raw_parts(argument.text,argument.length)})),
                _ => return Err(integer_failure(unpaired("Formatter SDK primitive receipt is not paired"))),
            });
        }
        let text = format_default_values(pattern, &values)?;
        if !receive(context, text.as_ptr(), text.len()) { return Err(native_throwable_sdk::out_of_memory_failure()); }
        Ok(())
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}

impl IllegalFormat {
    /// Original inherited Throwable.toString with each subclass's getMessage. The two
    /// getMessage implementations using String.format execute that real constructor again.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let (class, message) = match self {
            Self::UnknownConversion(value) => ("UnknownFormatConversionException", formatted_message("Conversion = '%s'", value)?),
            Self::DuplicateFlags(value) => ("DuplicateFormatFlagsException", formatted_message("Flags = '%s'", value)?),
            Self::MissingArgument(value) => {
                let mut text = units("Format specifier '"); text.extend_from_slice(value); text.push(39);
                ("MissingFormatArgumentException", text)
            }
            Self::MissingWidth(value) => ("MissingFormatWidthException", value.clone()),
            Self::Precision(value) => ("IllegalFormatPrecisionException", units(&value.to_string())),
            Self::Width(value) => ("IllegalFormatWidthException", units(&value.to_string())),
            Self::Flags(value) => {
                let mut text = units("Flags = '"); text.extend_from_slice(value); text.push(39);
                ("IllegalFormatFlagsException", text)
            }
            Self::Mismatch { flag, conversion } => {
                let mut text = units("Conversion = "); text.push(*conversion); text.extend(units(", Flags = ")); text.push(*flag);
                ("FormatFlagsConversionMismatchException", text)
            }
            Self::Conversion { conversion, class } => {
                let name = units(class);
                let text = format_default_values(&units("%c != %s"),
                    &[Value::Character(Some(*conversion)), Value::String(Some(&name))])?;
                ("IllegalFormatConversionException", text)
            }
            Self::CodePoint(value) => {
                // Its original getMessage constructs the default Formatter
                // before printing this unsigned hexadecimal Integer value.
                Formatter::new().map_err(integer_failure)?;
                ("IllegalFormatCodePointException", units(&format!("Code point = {:#x}", *value as u32)))
            }
        };
        let mut result = units(&format!("java.util.{class}: "));
        result.extend(message);
        Ok(result)
    }
}
fn formatted_message(pattern: &str, value: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    match format_single(&units(pattern), value) {
        Ok(text) => Ok(text), Err(Error::Original(error)) => Err(error),
        Err(Error::Illegal(_)) => unreachable!("fixed original getMessage formats have one %s"),
    }
}
