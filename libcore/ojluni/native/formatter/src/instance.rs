// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java/util/Formatter.java: default instance and live Object/Formattable
//! general-string formatting responsibility. Numerical/calendar printers and
//! file/stream constructors remain separate responsibilities of that class.

#[cfg(native_framework_libcore)]
use crate::native_locale_value;
use crate::native_long as native_long_client;

#[cfg(native_core_oj_image)]
use crate::native_core_oj::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
use super::{Error, IllegalFormat, Part, Spec, Value, illegal};
use native_handler_runtime::CallbackFailure;
use crate::native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_locale_client::{Category, LocaleValue};
use crate::native_string_builder::StringBuilder;
use std::{any::Any, sync::{Arc, Mutex}};

/// Original Flushable capability, supplied only by its actual implementation.
pub trait Flushable { /// Original virtual flush and its unchanged completion.
    fn flush(&self) -> Result<(), CallbackFailure>; }
/// Original Closeable capability, supplied only by its actual implementation.
pub trait Closeable { /// Original virtual close and its unchanged completion.
    fn close(&self) -> Result<(), CallbackFailure>; }
/// The actual Appendable receiver. These are three distinct virtual overloads;
/// null is passed to the receiver, rather than normalized by Formatter.
pub trait Appendable: Any {
    /// Same Native concrete receiver, for the original out() type observation.
    fn as_any(&self) -> &dyn Any;
    /// Original append(CharSequence).
    fn append_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure>;
    /// Original append(CharSequence,int,int), including the SAME full source.
    fn append_range(&self, text: Option<&[u16]>, start: i32, end: i32) -> Result<(), CallbackFailure>;
    /// Original append(char).
    fn append_char(&self, unit: u16) -> Result<(), CallbackFailure>;
    /// Original receiver's virtual nullable String result.
    fn string(&self) -> Result<Option<SharedUtf16>, CallbackFailure>;
    /// Positive original Flushable declaration, or known non-Flushable.
    fn flushable(&self) -> Option<&dyn Flushable>;
    /// Positive original Closeable declaration, or known non-Closeable.
    fn closeable(&self) -> Option<&dyn Closeable>;
}
/// Actual non-Formattable Object's virtual toString. The real input owner
/// supplies this fact; an opaque object is never guessed to be non-Formattable.
pub trait ObjectText {
    /// The real owner's original Class.getName, used only on failed conversion.
    fn class_name(&self) -> &'static str;
    /// Returns that original nullable String, retaining it through append.
    fn string(&self) -> Result<Option<SharedUtf16>, CallbackFailure>;
}
/// Original Formattable's override, receiving the SAME retainable Formatter.
pub trait Formattable: ObjectText {
    /// Original flags/width/precision and same output/Locale on this instance.
    fn format_to(&self, formatter: &Formatter, flags: i32, width: i32, precision: i32) -> Result<(), Error>;
}
/// A positively typed original argument. Cloning only retains the same source;
/// no object text is evaluated before its selected print control point.
#[derive(Clone)]
pub enum Argument<'a> {
    /// Original null Object.
    Null,
    /// Existing original primitive/String value boundary, without guessing types.
    Value(Value<'a>),
    /// Real non-Formattable object loan.
    Object(Arc<dyn ObjectText + 'a>),
    /// Real Formattable override, never substituted by Object.toString.
    Formattable(Arc<dyn Formattable + 'a>),
}
struct Fields { out: Option<Arc<dyn Appendable>>, last_exception: Option<CallbackFailure> }
struct Instance { fields: Mutex<Fields>, locale: Option<LocaleValue>, zero: u16 }
/// A handle to the SAME original Formatter, including recursive or escaped
/// Formattable use. It does not contain a parallel buffer or formatting cache.
/// - inner / same-instance alias / original four fields / final Formatter alias drop.
/// - a / original Appendable member / destination / close finally or instance drop.
/// - l / original immutable Locale member / construction locale / instance drop.
/// - lastException / original IOException member / latest caught failure / next catch or drop.
#[derive(Clone)]
pub struct Formatter { inner: Arc<Instance> }
impl Formatter {
    /// Original Formatter(): FORMAT default is evaluated before StringBuilder.
    pub fn new() -> Result<Self, Error> {
        let locale = LocaleValue::default_category(Category::Format).map_err(super::default_error)?;
        Self::new_with_locale(Some(locale))
    }
    /// Original Formatter(Appendable), including a null destination.
    pub fn with_output(out: Option<Arc<dyn Appendable>>) -> Result<Self, Error> {
        let locale = LocaleValue::default_category(Category::Format).map_err(super::default_error)?;
        Self::with_output_locale(out, Some(locale))
    }
    /// Original Formatter(Locale), including its legal null Locale.
    pub fn new_with_locale(locale: Option<LocaleValue>) -> Result<Self, Error> {
        Self::with_output_locale(None, locale)
    }
    /// Original Formatter(Appendable,Locale); null creates the actual Builder.
    pub fn with_output_locale(out: Option<Arc<dyn Appendable>>, locale: Option<LocaleValue>) -> Result<Self, Error> {
        let out = match out { Some(out) => out, None => StringBuilder::new().map_err(builder_error)? };
        let zero = super::construct_locale(locale.as_ref())?;
        Ok(Self { inner: Arc::new(Instance { fields: Mutex::new(Fields { out: Some(out), last_exception: None }), locale, zero }) })
    }
    /// Original reference identity, while both same-instance handles are live.
    pub fn same_instance(&self, other: &Self) -> bool { Arc::ptr_eq(&self.inner, &other.inner) }
    fn ensure_open(&self) -> Result<(), Error> {
        if self.inner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).out.is_none() {
            Err(Error::Original(unsafe { native_throwable_sdk::constructor_failure(crate::native_throwable_sdk_owner::formatter_closed()) }))
        } else { Ok(()) }
    }
    /// Original locale(): the same Locale is retained, not cloned as an object.
    pub fn locale(&self) -> Result<Option<LocaleValue>, Error> { self.ensure_open()?; Ok(self.inner.locale.clone()) }
    /// Original out(), with the same actual Appendable allocation.
    pub fn out(&self) -> Result<Arc<dyn Appendable>, Error> {
        self.ensure_open()?;
        self.destination().map_err(Error::Original)
    }
    /// Original toString invokes the output's override after ensureOpen.
    pub fn string(&self) -> Result<Option<SharedUtf16>, Error> {
        self.ensure_open()?;
        self.destination()?.string().map_err(Error::Original)
    }
    fn destination(&self) -> Result<Arc<dyn Appendable>, CallbackFailure> {
        self.current_output().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn current_output(&self) -> Option<Arc<dyn Appendable>> {
        self.inner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).out.clone()
    }
    fn catch_io(&self, result: Result<(), CallbackFailure>) -> Result<(), Error> {
        if let Err(error) = result {
            if !native_throwable_sdk::has_catch_membership(&error, native_throwable_sdk::CatchMembership::IOException) { return Err(Error::Original(error)); }
            let old = self.inner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_exception.replace(error);
            drop(old);
        }
        Ok(())
    }
    /// Original flush catches only IOException, storing the same Throwable.
    pub fn flush(&self) -> Result<(), Error> {
        self.ensure_open()?;
        let out = self.destination()?;
        match out.flushable() { Some(flush) => self.catch_io(flush.flush()), None => Ok(()) }
    }
    /// Original close's finally clears a even if the actual close throws.
    pub fn close(&self) -> Result<(), Error> {
        let out = self.inner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).out.clone();
        let Some(out) = out else { return Ok(()); };
        let result = match out.closeable() { Some(close) => self.catch_io(close.close()), None => Ok(()) };
        let old = self.inner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).out.take();
        drop(old);
        result
    }
    /// Original ioException has no closed check and returns the SAME exception.
    pub fn io_exception(&self) -> Option<CallbackFailure> {
        self.inner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_exception.clone()
    }
    /// Original format(String,Object...), using this instance's construction Locale.
    pub fn format(&self, pattern: Option<&[u16]>, arguments: Option<&[Argument<'_>]>) -> Result<Self, Error> {
        self.format_locale(self.inner.locale.as_ref(), pattern, arguments)
    }
    /// Original explicit Locale overload; it never changes the instance Locale.
    pub fn format_locale(&self, locale: Option<&LocaleValue>, pattern: Option<&[u16]>, arguments: Option<&[Argument<'_>]>) -> Result<Self, Error> {
        self.format_live(locale, pattern, arguments.map(<[Argument<'_>]>::len), |index| Ok(arguments.expect("nonnull array selected")[index].clone()))
    }
    /// Original fixed-array live reads: length is captured from that same array,
    /// each read happens only after its specifier is selected. The source must
    /// release its short field guard before returning the original argument.
    /// None length denotes the original null Object[], not an empty array.
    pub fn format_live<'a>(&self, locale: Option<&LocaleValue>, pattern: Option<&[u16]>, length: Option<usize>,
        mut argument: impl FnMut(usize) -> Result<Argument<'a>, Error>) -> Result<Self, Error> {
        self.ensure_open()?;
        let pattern = pattern.ok_or_else(|| Error::Original(string_length_null()))?;
        let parts = super::parse(pattern, true)?;
        let mut last = -1i32;
        let mut ordinary = -1i32;
        for part in parts {
            let result = match part {
                Part::Fixed { text, start, end } => append_range(&self.current_output(), Some(text), start as i32, end as i32).map_err(Error::Original),
                Part::Spec(spec) => {
                    let value = if spec.index == -2 { Argument::Null } else {
                        match spec.index {
                            -1 => {},
                            0 => { ordinary = ordinary.wrapping_add(1); last = ordinary; },
                            index => last = index.wrapping_sub(1),
                        }
                        if last < 0 || length.is_some_and(|length| last as usize >= length) {
                            return Err(illegal(IllegalFormat::MissingArgument(spec.string())));
                        }
                        if length.is_some() { argument(last as usize)? } else { Argument::Null }
                    };
                    self.print(&spec, value, locale)
                }
            };
            match result {
                Err(Error::Original(error)) => self.catch_io(Err(error))?,
                other => other?,
            }
        }
        Ok(self.clone())
    }
    fn print(&self, spec: &Spec, argument: Argument<'_>, locale: Option<&LocaleValue>) -> Result<(), Error> {
        if spec.conversion == 110 {
            let out = self.current_output();
            return crate::native_system_property_object::with_line_separator(|text| append_string(&out, text)).map_err(Error::Original);
        }
        if spec.conversion == 37 { return self.print_string(spec, Some(&[37]), locale); }
        if spec.conversion == 102 {
            let value = match argument {
                Argument::Null | Argument::Value(Value::Integer(None) | Value::Character(None)
                    | Value::Long(None) | Value::String(None) | Value::Float(None) | Value::Double(None)) => None,
                Argument::Value(Value::Float(Some(value))) => Some(f64::from(value)),
                Argument::Value(Value::Double(Some(value))) => Some(value),
                Argument::Value(value) => return Err(illegal(IllegalFormat::Conversion {
                    conversion: 102, class: value_class(value) })),
                Argument::Object(object) => return Err(illegal(IllegalFormat::Conversion {
                    conversion: 102, class: object.class_name() })),
                Argument::Formattable(object) => return Err(illegal(IllegalFormat::Conversion {
                    conversion: 102, class: object.class_name() })),
            };
            let text = match value {
                Some(value) => super::float_text(value, spec, locale, || self.localized_zero(locale))?,
                None => vec![110,117,108,108],
            };
            // appendJustified does not apply the numeric precision as a String
            // truncation. Null follows the original print("null") path, where it does.
            let mut output_spec = spec.clone();
            if value.is_some() { output_spec.precision = None; }
            return self.print_string(&output_spec, Some(&text), locale);
        }
        if spec.conversion == 115 {
            if let Argument::Formattable(argument) = argument {
                let current = self.locale()?;
                let same_locale = match (current.as_ref(), locale) {
                    (None, None) => true,
                    (Some(left), Some(right)) => unsafe { native_locale_value::Locale::same_object_handles(left.as_raw(), right.as_raw()) },
                    _ => false,
                };
                let formatter = if same_locale { self.clone() } else { Self::with_output_locale(Some(self.out()?), locale.cloned())? };
                return argument.format_to(&formatter, spec.flag_bits(), spec.width.unwrap_or(-1), spec.precision.unwrap_or(-1));
            }
            if spec.flag(35) { return Err(illegal(IllegalFormat::Mismatch { flag: 35, conversion: 115 })); }
            return match argument {
                Argument::Null => self.print_string(spec, Some(&[110,117,108,108]), locale),
                Argument::Object(object) => {
                    let text = object.string().map_err(Error::Original)?;
                    self.print_string(spec, text.as_ref().map(|text|text.as_slice()), locale)
                },
                Argument::Value(value) => {
                    let text = value_text(value, spec, || self.localized_zero(locale))?;
                    self.print_string(spec, Some(&text), locale)
                },
                Argument::Formattable(_) => unreachable!(),
            };
        }
        let text = match argument {
            Argument::Null => vec![110,117,108,108],
            Argument::Value(value) => value_text(value, spec, || self.localized_zero(locale))?,
            Argument::Object(object) => return Err(illegal(IllegalFormat::Conversion { conversion: spec.conversion, class: object.class_name() })),
            Argument::Formattable(object) => return Err(illegal(IllegalFormat::Conversion { conversion: spec.conversion, class: object.class_name() })),
        };
        self.print_string(spec, Some(&text), locale)
    }
    fn localized_zero(&self, locale: Option<&LocaleValue>) -> Result<u16, Error> {
        // The inner FormatSpecifier.getZero differs from the ctor's static
        // helper: null keeps the instance digit; nonnull calls public locale()
        // before value equality and, when unequal, performs the data lookup.
        if let Some(locale) = locale {
            if self.locale()?.as_ref() != Some(locale) { return super::locale_data_zero(locale); }
        }
        Ok(self.inner.zero)
    }
    fn print_string(&self, spec: &Spec, mut text: Option<&[u16]>, locale: Option<&LocaleValue>) -> Result<(), Error> {
        if let Some(precision) = spec.precision {
            let source = text.ok_or_else(|| Error::Original(string_length_null()))?;
            if (precision as usize) < source.len() { text = Some(&source[..precision as usize]); }
        }
        let upper = if spec.flag(94) {
            // Java evaluates the requireNonNullElse default argument eagerly,
            // including when this explicit Locale is already nonnull.
            let default = LocaleValue::default_category(Category::Format).map_err(super::default_error)?;
            let locale = locale.unwrap_or(&default);
            let source = text.ok_or_else(|| Error::Original(null_method("virtual", "java.lang.String java.lang.String.toUpperCase(java.util.Locale)")))?;
            native_core_libart::native_string_case_sdk_owner::uppercase(source, locale).map_err(Error::Original)?
        } else { None };
        // This local projection borrows either the input or the newly mapped
        // value only through append RETURN; it never extends upper to the
        // caller's input lifetime.
        let text = upper.as_deref().or(text);
        // appendJustified captures a once. Reentrant append/close does not switch
        // receivers between padding chars and the final text append.
        let out = self.current_output();
        let Some(width) = spec.width else { return append_string(&out, text).map_err(Error::Original); };
        let text = text.ok_or_else(|| Error::Original(null_method("interface", "int java.lang.CharSequence.length()")))?;
        let padding = (width as i64 - text.len() as i64).max(0);
        if spec.flag(45) { append_string(&out, Some(text))?; }
        for _ in 0..padding { append_char(&out, 32)?; }
        if !spec.flag(45) { append_string(&out, Some(text))?; }
        Ok(())
    }
}
impl From<CallbackFailure> for Error { fn from(error: CallbackFailure) -> Self { Error::Original(error) } }

fn value_text(value: Value<'_>, spec: &Spec, zero: impl FnOnce() -> Result<u16, Error>) -> Result<Vec<u16>, Error> {
    Ok(match (spec.conversion, value) {
        (_, Value::Integer(None) | Value::Character(None) | Value::Long(None) | Value::Float(None) | Value::Double(None) | Value::String(None)) => vec![110,117,108,108],
        (100, Value::Integer(Some(value))) => super::integer_text(i64::from(value), spec, zero)?,
        (100, Value::Long(Some(value))) => super::integer_text(value, spec, zero)?,
        (99, Value::Character(Some(value))) => vec![value],
        (99, Value::Integer(Some(value))) if (0..=0x10ffff).contains(&value) => {
            if value < 0x10000 { vec![value as u16] } else { let value = value - 0x10000; vec![(0xd800 + (value >> 10)) as u16, (0xdc00 + (value & 0x3ff)) as u16] }
        },
        (115, Value::String(Some(value))) => {
            let mut text = Vec::new(); super::reserve(&mut text, value.len())?; text.extend_from_slice(value); text
        },
        (115, Value::Character(Some(value))) => vec![value],
        (115, Value::Integer(Some(value))) => native_long_client::decimal_string(i64::from(value)).map_err(|_| native_throwable_sdk::out_of_memory_failure())?,
        (115, Value::Long(Some(value))) => native_long_client::decimal_string(value).map_err(|_| native_throwable_sdk::out_of_memory_failure())?,
        (115, Value::Float(Some(value))) => crate::native_floating_decimal::float_to_string(value.to_bits()).encode_utf16().collect(),
        (115, Value::Double(Some(value))) => crate::native_floating_decimal::double_to_string(value.to_bits()).encode_utf16().collect(),
        (99, Value::Integer(Some(value))) => return Err(illegal(IllegalFormat::CodePoint(value))),
        (_, value) => return Err(illegal(IllegalFormat::Conversion { conversion: spec.conversion, class: value_class(value) })),
    })
}
fn value_class(value: Value<'_>) -> &'static str {
    match value {
        Value::Integer(_) => "java.lang.Integer", Value::Character(_) => "java.lang.Character",
        Value::Long(_) => "java.lang.Long", Value::Float(_) => "java.lang.Float",
        Value::Double(_) => "java.lang.Double", Value::String(_) => "java.lang.String",
    }
}
fn null_method(kind: &str, method: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&format!("Attempt to invoke {kind} method '{method}' on a null object reference").encode_utf16().collect::<Vec<_>>()))
}
fn string_length_null() -> CallbackFailure { null_method("virtual", "int java.lang.String.length()") }
fn append_string(out: &Option<Arc<dyn Appendable>>, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
    out.as_ref().ok_or_else(|| null_method("interface", "java.lang.Appendable java.lang.Appendable.append(java.lang.CharSequence)"))?.append_string(text)
}
fn append_range(out: &Option<Arc<dyn Appendable>>, text: Option<&[u16]>, start: i32, end: i32) -> Result<(), CallbackFailure> {
    out.as_ref().ok_or_else(|| null_method("interface", "java.lang.Appendable java.lang.Appendable.append(java.lang.CharSequence, int, int)"))?.append_range(text, start, end)
}
fn append_char(out: &Option<Arc<dyn Appendable>>, unit: u16) -> Result<(), CallbackFailure> {
    out.as_ref().ok_or_else(|| null_method("interface", "java.lang.Appendable java.lang.Appendable.append(char)"))?.append_char(unit)
}
impl ObjectText for SharedUtf16 {
    fn class_name(&self) -> &'static str { "java.lang.String" }
    fn string(&self) -> Result<Option<SharedUtf16>, CallbackFailure> { Ok(Some(self.clone())) }
}
fn builder_error(error: crate::native_string_builder::Error) -> Error { Error::Original(match error {
    crate::native_string_builder::Error::Allocation(message) => { let message = message.map(|message| message.encode_utf16().collect::<Vec<_>>()); native_throwable_sdk::out_of_memory_message(message.as_deref()) },
    crate::native_string_builder::Error::StringBounds(message) => native_throwable_sdk::string_index_out_of_bounds_message(Some(&message.encode_utf16().collect::<Vec<_>>())),
    crate::native_string_builder::Error::Bounds(message) => native_throwable_sdk::index_out_of_bounds_message(Some(&message.encode_utf16().collect::<Vec<_>>())),
    crate::native_string_builder::Error::NegativeSize(size) => native_throwable_sdk::negative_array_size_message(Some(&size.to_string().encode_utf16().collect::<Vec<_>>())),
    crate::native_string_builder::Error::ArrayBounds { length, index } => native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!("length={length}; index={index}").encode_utf16().collect::<Vec<_>>())),
}) }
impl Appendable for StringBuilder {
    fn as_any(&self) -> &dyn Any { self }
    fn append_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> { self.append_utf16(text).map_err(|error| super::integer_failure(builder_error(error))) }
    fn append_range(&self, text: Option<&[u16]>, start: i32, end: i32) -> Result<(), CallbackFailure> {
        let text = text.unwrap_or(&[110,117,108,108]);
        // AbstractStringBuilder.append(CharSequence,start,end) does not turn
        // this source into an eagerly sliced append(String).
        match self.append_sequence([start,end], || Ok::<_, CallbackFailure>(text.len() as i32), |index| Ok(text[index as usize])) {
            Ok(()) => Ok(()),
            Err(crate::native_string_builder::AppendError::Carrier(error)) => Err(super::integer_failure(builder_error(error))),
            Err(crate::native_string_builder::AppendError::Callback(error)) => Err(error),
        }
    }
    fn append_char(&self, unit: u16) -> Result<(), CallbackFailure> { StringBuilder::append_char(self, unit).map_err(|error| super::integer_failure(builder_error(error))) }
    fn string(&self) -> Result<Option<SharedUtf16>, CallbackFailure> { self.string_value().map(Some).map_err(|error| super::integer_failure(builder_error(error))) }
    fn flushable(&self) -> Option<&dyn Flushable> { None }
    fn closeable(&self) -> Option<&dyn Closeable> { None }
}
