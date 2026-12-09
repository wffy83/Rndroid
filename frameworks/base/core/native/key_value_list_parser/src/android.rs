// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! KeyValueListParser.java: all fields/methods and the four original nested values.
//! values / member / original ArrayMap with shared UTF-16 keys and values / parser end.
//! splitter.source / member / last NONNULL setString source, even after null reset / replacement or parser end.
//! nested key/default/value / member / same nullable UTF-16 data or primitive values / replacement or value end.
//! No field/map/array guard spans a virtual print, parser getter or Throwable construction.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_array_map_sdk_owner::original::ArrayMap;
use native_java_lang_string_sdk::Utf16String;
use native_core_oj::{
    native_handler_runtime::CallbackFailure,
    native_java_lang_string::value::{self, SharedUtf16},
    native_print_writer::PrintWriterReceiver,
    native_throwable_sdk::{self, CatchMembership},
};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    sync::{Arc, Mutex},
};
/// Original completion, retaining the actual shared Throwable.
pub type Result<T> = std::result::Result<T, CallbackFailure>;
fn oom() -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}
// ART common_throws.cc ThrowNullPointerExceptionForMethodAccessImpl.
// All callers pass this class's fixed declared invoke-virtual method signature.
fn null_invoke(method: &str) -> CallbackFailure {
    let prefix = "Attempt to invoke virtual method '";
    let suffix = "' on a null object reference";
    let mut message = Vec::new();
    if message
        .try_reserve_exact(prefix.len() + method.len() + suffix.len())
        .is_err()
    {
        return oom();
    }
    message.extend(prefix.encode_utf16());
    message.extend(method.encode_utf16());
    message.extend(suffix.encode_utf16());
    native_throwable_sdk::null_pointer_message(Some(&message))
}
fn utf16(text: &str) -> Result<Vec<u16>> {
    let mut units = Vec::new();
    units.try_reserve_exact(text.len()).map_err(|_| oom())?;
    units.extend(text.encode_utf16());
    Ok(units)
}
fn nfe_or<T>(result: Result<T>, default: T) -> Result<T> {
    match result {
        Err(error)
            if native_throwable_sdk::has_catch_membership(
                &error,
                CatchMembership::NumberFormat,
            ) =>
        {
            drop(error);
            Ok(default)
        }
        other => other,
    }
}
struct Splitter {
    source: Option<SharedUtf16>,
    position: usize,
    length: usize,
    delimiter: u16,
}
/// Original mutable parser. Like its Java class it is not internally synchronized;
/// a consumer that shares it serializes complete parser operations in its own lock.
pub struct KeyValueListParser {
    values: ArrayMap<Utf16String, Utf16String>,
    splitter: RefCell<Splitter>,
}
impl KeyValueListParser {
    /// Original char constructor: map initialization precedes splitter initialization.
    pub fn new(delimiter: u16) -> Self {
        Self {
            values: ArrayMap::new_empty(),
            splitter: RefCell::new(Splitter {
                source: None,
                position: 0,
                length: 0,
                delimiter,
            }),
        }
    }
    /// Clears first. A null source leaves the last splitter source and position intact.
    pub fn set_string(&self, source: Option<&SharedUtf16>) -> Result<()> {
        self.values.clear()?;
        let Some(source) = source else {
            return Ok(());
        };
        let retired = {
            let mut splitter = self.splitter.borrow_mut();
            let retired = splitter.source.replace(source.clone());
            splitter.position = 0;
            splitter.length = source.as_slice().len();
            retired
        };
        drop(retired);
        loop {
            let (input, start, end) = {
                let splitter = self.splitter.borrow();
                if splitter.position >= splitter.length {
                    break;
                }
                let input = splitter
                    .source
                    .as_ref()
                    .expect("nonnull splitter source")
                    .clone();
                let end = input.as_slice()[splitter.position..]
                    .iter()
                    .position(|c| *c == splitter.delimiter)
                    .map_or(splitter.length, |n| n + splitter.position);
                (input, splitter.position, end)
            };
            let pair = unsafe { value::substring_valid(&input, start, end) }?;
            self.splitter.borrow_mut().position = end + 1;
            let Some(separator) = pair.as_slice().iter().position(|c| *c == u16::from(b'=')) else {
                self.values.clear()?;
                let mut message = Vec::new();
                let length = pair
                    .len()
                    .checked_add(source.as_slice().len())
                    .and_then(|length| length.checked_add(39))
                    .ok_or_else(oom)?;
                message.try_reserve_exact(length).map_err(|_| oom())?;
                message.extend("'".encode_utf16());
                message.extend_from_slice(pair.as_slice());
                message.extend("' in '".encode_utf16());
                message.extend_from_slice(source.as_slice());
                message.extend("' is not a valid key-value pair".encode_utf16());
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &message,
                )));
            };
            let key = value::trim(&unsafe { value::substring_valid(&pair, 0, separator) }?)?;
            let value =
                value::trim(&unsafe { value::substring_valid(&pair, separator + 1, pair.len()) }?)?;
            // Left-to-right value construction before the original map operation. Each
            // typed view retains the existing immutable span; no String object is signed.
            let key = value::into_sdk(key);
            let value = value::into_sdk(value);
            drop(self.values.put(Some(&key), Some(&value))?);
        }
        Ok(())
    }
    fn value(&self, key: Option<&[u16]>) -> Result<Option<Utf16String>> {
        match key {
            Some(key) => self.values.get_string(key),
            None => self.values.get(None),
        }
    }
    /// Original Integer.parseInt, catching only the real NumberFormat hierarchy.
    pub fn get_int(&self, key: Option<&[u16]>, default: i32) -> Result<i32> {
        match self.value(key)? {
            None => Ok(default),
            Some(value) => nfe_or(
                native_core_oj::native_integer_sdk_owner::parse_int(Some(value.units())),
                default,
            ),
        }
    }
    /// Original Long.parseLong, with the original failure or fallback.
    pub fn get_long(&self, key: Option<&[u16]>, default: i64) -> Result<i64> {
        match self.value(key)? {
            None => Ok(default),
            Some(value) => nfe_or(
                native_core_oj::native_long_sdk_owner::parse_long(Some(value.units())),
                default,
            ),
        }
    }
    /// Original Float.parseFloat, retaining errors outside NumberFormatException.
    pub fn get_float(&self, key: Option<&[u16]>, default: f32) -> Result<f32> {
        match self.value(key)? {
            None => Ok(default),
            Some(value) => nfe_or(
                native_core_oj::native_float_parse_sdk_owner::parse_float(Some(value.units())),
                default,
            ),
        }
    }
    /// Returns the same UTF-16 data view or nullable default; no reconstruction from a raw owner.
    pub fn get_string(
        &self,
        key: Option<&[u16]>,
        default: Option<&Utf16String>,
    ) -> Result<Option<Utf16String>> {
        Ok(self.value(key)?.or_else(|| default.cloned()))
    }
    /// Boolean.parseBoolean: a present value other than case-insensitive true is false.
    pub fn get_boolean(&self, key: Option<&[u16]>, default: bool) -> Result<bool> {
        Ok(self.value(key)?.map_or(default, |value| {
            value.units().len() == 4
                && value
                    .units()
                    .iter()
                    .zip(b"true")
                    .all(|(a, b)| *a == u16::from(*b) || *a == u16::from(b.to_ascii_uppercase()))
        }))
    }
    /// Original String.split(":",0), then new int[] and sequential parse/assignment.
    /// A caught NumberFormat returns the same nullable default allocation.
    pub fn get_int_array(
        &self,
        key: Option<&[u16]>,
        default: Option<&IntArray>,
    ) -> Result<Option<IntArray>> {
        let Some(value) = self.value(key)? else {
            return Ok(default.cloned());
        };
        let units = value.units();
        // Pattern.fastSplit's fixed ':' path: count and remove trailing empties
        // before creating any part String. Empty input has one empty part.
        let end = if units.is_empty() {
            0
        } else {
            units
                .iter()
                .rposition(|c| *c != u16::from(b':'))
                .map_or(0, |i| i + 1)
        };
        if end == 0 && !units.is_empty() {
            return Ok(default.cloned());
        }
        let count = units[..end]
            .iter()
            .filter(|c| **c == u16::from(b':'))
            .count()
            + 1;
        // The immutable returned value owns every split span until parsing completes.
        // Native slices replace only the private temporary String objects; they preserve
        // all UTF-16 units, part order and each parse/array assignment boundary.
        let mut parts: Vec<&[u16]> = Vec::new();
        parts.try_reserve_exact(count).map_err(|_| oom())?;
        let mut start = 0;
        for i in 0..count {
            let stop = if i + 1 == count {
                end
            } else {
                start
                    + units[start..end]
                        .iter()
                        .position(|c| *c == u16::from(b':'))
                        .expect("counted separator")
            };
            parts.push(&units[start..stop]);
            start = stop + 1;
        }
        let result = IntArray::zeroed(count)?;
        for (i, part) in parts.iter().enumerate() {
            let number =
                match native_core_oj::native_integer_sdk_owner::parse_int(Some(*part)) {
                    Ok(number) => number,
                    Err(error)
                        if native_throwable_sdk::has_catch_membership(
                            &error,
                            CatchMembership::NumberFormat,
                        ) =>
                    {
                        drop(error);
                        return Ok(default.cloned());
                    }
                    Err(error) => return Err(error),
                };
            result.set(i, number);
        }
        Ok(Some(result))
    }
    /// Original actual map size.
    pub fn size(&self) -> i32 {
        self.values.size()
    }
    /// Original ArrayMap.keyAt, including its actual target-SDK and physical-array checks.
    pub fn key_at(&self, index: i32) -> Result<Option<Utf16String>> {
        self.values.key_at(index)
    }
    /// Decimal Long or private Duration value parse; only toMillis arithmetic escapes.
    pub fn get_duration_millis(&self, key: Option<&[u16]>, default: i64) -> Result<i64> {
        let Some(value) = self.value(key)? else {
            return Ok(default);
        };
        if !matches!(value.units().first(), Some(80 | 112)) {
            return nfe_or(
                native_core_oj::native_long_sdk_owner::parse_long(Some(value.units())),
                default,
            );
        }
        let Some((seconds, nanos)) = super::duration::parse(value.units()) else {
            return Ok(default);
        };
        seconds
            .checked_mul(1000)
            .and_then(|value| value.checked_add(i64::from(nanos / 1_000_000)))
            .ok_or_else(|| {
                native_throwable_sdk::arithmetic_message(Some(&[
                    108, 111, 110, 103, 32, 111, 118, 101, 114, 102, 108, 111, 119,
                ]))
            })
    }
}
/// Stateless virtual dispatch to the same parser and its original fields.
/// A subclass may override getters independently; nested Value.parse invokes these methods.
pub trait ParserReceiver {
    /// The one original parent, with no duplicate state.
    fn parser(&self) -> &KeyValueListParser;
    /// Original virtual setString.
    fn set_string(&self, source: Option<&SharedUtf16>) -> Result<()> {
        self.parser().set_string(source)
    }
    /// Original virtual getInt.
    fn get_int(&self, key: Option<&[u16]>, default: i32) -> Result<i32> {
        self.parser().get_int(key, default)
    }
    /// Original virtual getLong.
    fn get_long(&self, key: Option<&[u16]>, default: i64) -> Result<i64> {
        self.parser().get_long(key, default)
    }
    /// Original virtual getFloat.
    fn get_float(&self, key: Option<&[u16]>, default: f32) -> Result<f32> {
        self.parser().get_float(key, default)
    }
    /// Original virtual getString.
    fn get_string(
        &self,
        key: Option<&[u16]>,
        default: Option<&Utf16String>,
    ) -> Result<Option<Utf16String>> {
        self.parser().get_string(key, default)
    }
    /// Original virtual getBoolean.
    fn get_boolean(&self, key: Option<&[u16]>, default: bool) -> Result<bool> {
        self.parser().get_boolean(key, default)
    }
    /// Original virtual getIntArray.
    fn get_int_array(
        &self,
        key: Option<&[u16]>,
        default: Option<&IntArray>,
    ) -> Result<Option<IntArray>> {
        self.parser().get_int_array(key, default)
    }
    /// Original virtual size.
    fn size(&self) -> i32 {
        self.parser().size()
    }
    /// Original virtual keyAt.
    fn key_at(&self, index: i32) -> Result<Option<Utf16String>> {
        self.parser().key_at(index)
    }
    /// Original virtual getDurationMillis.
    fn get_duration_millis(&self, key: Option<&[u16]>, default: i64) -> Result<i64> {
        self.parser().get_duration_millis(key, default)
    }
}
impl ParserReceiver for KeyValueListParser {
    fn parser(&self) -> &Self {
        self
    }
}
/// Fixed original int[] data handle. Cloning retains the same mutable allocation;
/// no Java object/VM registration or identity hash is introduced for primitive access.
#[derive(Clone)]
pub struct IntArray(Arc<Mutex<Box<[i32]>>>);
impl IntArray {
    fn zeroed(length: usize) -> Result<Self> {
        let mut values = Vec::new();
        values.try_reserve_exact(length).map_err(|_| oom())?;
        values.resize(length, 0);
        Ok(Self::from_values(values))
    }
    /// Moves the actual fixed values into one shared array allocation.
    pub fn from_values(values: Vec<i32>) -> Self {
        Self(Arc::new(Mutex::new(values.into_boxed_slice())))
    }
    /// Same allocation, as in the original default-array equality assertions.
    pub fn same_array(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    /// Fixed Java-array length.
    pub fn len(&self) -> usize {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }
    /// Native primitive read; no loan escapes.
    pub fn get(&self, index: usize) -> Option<i32> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(index)
            .copied()
    }
    /// Native primitive store; false is an invalid Native index, not a Java API completion.
    pub fn set(&self, index: usize, value: i32) -> bool {
        let mut values = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(slot) = values.get_mut(index) {
            *slot = value;
            true
        } else {
            false
        }
    }
}
fn key_units(key: Option<&Utf16String>) -> Option<&[u16]> {
    key.map(Utf16String::units)
}
fn dump_prefix<'a>(
    pw: Option<&'a dyn PrintWriterReceiver>,
    prefix: Option<&Utf16String>,
    key: Option<&Utf16String>,
) -> Result<&'a dyn PrintWriterReceiver> {
    let pw = pw.ok_or_else(|| null_invoke("void java.io.PrintWriter.print(java.lang.String)"))?;
    pw.print_string(key_units(prefix))?;
    pw.print_string(key_units(key))?;
    pw.print_string(Some(&[61]))?;
    Ok(pw)
}
macro_rules! primitive_value {
    ($name:ident,$ty:ty,$get:ident,$print:ident,$write:ident,$java_type:literal,$java_get:literal) => {
        /// Original nested configuration value, sharing the supplied UTF-16 key.
        pub struct $name {
            key: Option<Utf16String>,
            default: $ty,
            value: Cell<$ty>,
        }
        impl $name {
            /// Original constructor, value initially equals default.
            pub fn new(key: Option<Utf16String>, default: $ty) -> Self {
                Self {
                    key,
                    default,
                    value: Cell::new(default),
                }
            }
            /// Virtual parser getter, committing only on successful return.
            pub fn parse(&self, parser: Option<&dyn ParserReceiver>) -> Result<()> {
                let value = parser
                    .ok_or_else(|| {
                        null_invoke(concat!(
                            $java_type,
                            " android.util.KeyValueListParser.",
                            $java_get,
                            "(java.lang.String, ",
                            $java_type,
                            ")"
                        ))
                    })?
                    .$get(key_units(self.key.as_ref()), self.default)?;
                self.value.set(value);
                Ok(())
            }
            /// Same nullable key data.
            pub fn get_key(&self) -> Option<Utf16String> {
                self.key.clone()
            }
            /// Original default scalar.
            pub fn get_default_value(&self) -> $ty {
                self.default
            }
            /// Current scalar.
            pub fn get_value(&self) -> $ty {
                self.value.get()
            }
            /// Original direct assignment.
            pub fn set_value(&self, value: $ty) {
                self.value.set(value)
            }
            /// Five original virtual calls, with the current value read after the three prefixes.
            pub fn dump(
                &self,
                pw: Option<&dyn PrintWriterReceiver>,
                prefix: Option<&Utf16String>,
            ) -> Result<()> {
                let pw = dump_prefix(pw, prefix, self.key.as_ref())?;
                pw.$print(self.value.get())?;
                pw.println_empty()
            }
            /// Original typed Proto overload on the same concrete C++ output object.
            pub fn dump_proto(
                &self,
                proto: Option<&mut crate::native_proto_output::Output>,
                tag: i64,
            ) -> std::result::Result<(), crate::native_proto_output_java::WriteError> {
                let value = self.value.get();
                let proto = proto.ok_or_else(|| {
                    null_invoke(concat!(
                        "void android.util.proto.ProtoOutputStream.write(long, ",
                        $java_type,
                        ")"
                    ))
                })?;
                crate::native_proto_output_java::$write(proto, tag, value)
            }
        }
    };
}
primitive_value!(IntValue, i32, get_int, print_int, write_int, "int", "getInt");
primitive_value!(LongValue, i64, get_long, print_long, write_long, "long", "getLong");
primitive_value!(
    FloatValue,
    f32,
    get_float,
    print_float,
    write_float,
    "float",
    "getFloat"
);
/// Original nested StringValue; key/default/current retain their actual nullable UTF-16 values.
pub struct StringValue {
    key: Option<Utf16String>,
    default: Option<Utf16String>,
    value: RefCell<Option<Utf16String>>,
}
impl StringValue {
    /// Original constructor; current and default initially retain the same UTF-16 value.
    pub fn new(key: Option<Utf16String>, default: Option<Utf16String>) -> Self {
        Self {
            key,
            default: default.clone(),
            value: RefCell::new(default),
        }
    }
    /// Virtual getString, retiring the old field after its data loan ends.
    pub fn parse(&self, parser: Option<&dyn ParserReceiver>) -> Result<()> {
        let value = parser
            .ok_or_else(|| null_invoke("java.lang.String android.util.KeyValueListParser.getString(java.lang.String, java.lang.String)"))?
            .get_string(key_units(self.key.as_ref()), self.default.as_ref())?;
        self.set_value(value);
        Ok(())
    }
    /// Same nullable key.
    pub fn get_key(&self) -> Option<Utf16String> {
        self.key.clone()
    }
    /// Same nullable default.
    pub fn get_default_value(&self) -> Option<Utf16String> {
        self.default.clone()
    }
    /// Same current nullable UTF-16 value.
    pub fn get_value(&self) -> Option<Utf16String> {
        self.value.borrow().clone()
    }
    /// Original assignment, without a guard spanning retirement.
    pub fn set_value(&self, value: Option<Utf16String>) {
        let retired = self.value.replace(value);
        drop(retired)
    }
    /// Original separate virtual calls; current value is captured only at its print call.
    pub fn dump(
        &self,
        pw: Option<&dyn PrintWriterReceiver>,
        prefix: Option<&Utf16String>,
    ) -> Result<()> {
        let pw = dump_prefix(pw, prefix, self.key.as_ref())?;
        let value = self.get_value();
        pw.print_string(key_units(value.as_ref()))?;
        pw.println_empty()
    }
    /// Original nullable String overload on the same concrete Proto object.
    pub fn dump_proto(
        &self,
        proto: Option<&mut crate::native_proto_output::Output>,
        tag: i64,
    ) -> std::result::Result<(), crate::native_proto_output_java::WriteError> {
        let value = self.get_value();
        let proto = proto.ok_or_else(|| {
            null_invoke("void android.util.proto.ProtoOutputStream.write(long, java.lang.String)")
        })?;
        crate::native_proto_output_java::write_string(proto, tag, key_units(value.as_ref()))
    }
}
/// UTF-8 value projection for existing Native settings consumers. It owns exactly
/// one original parser, never a parallel map. Only valid UTF-8 sources and a
/// non-surrogate delimiter can enter here, so its returned UTF-8 projection is exact.
/// The UTF-16 value API above independently preserves arbitrary UTF-16.
pub struct Utf8Parser {
    parser: KeyValueListParser,
}
impl Utf8Parser {
    /// Native delimiter value projected to the original char constructor.
    pub fn new(delimiter: u8) -> Self {
        Self {
            parser: KeyValueListParser::new(u16::from(delimiter)),
        }
    }
    /// One immutable UTF-16 value for this Native boundary, then original setString.
    pub fn set_string(&self, text: Option<&str>) -> Result<()> {
        let text = text
            .map(|text| utf16(text).map(Arc::new))
            .transpose()?;
        self.parser.set_string(text.as_ref())
    }
    /// Same original int getter and Throwable.
    pub fn get_int(&self, key: &str, default: i32) -> Result<i32> {
        self.parser.get_int(Some(&utf16(key)?), default)
    }
    /// Same original long getter and Throwable.
    pub fn get_long(&self, key: &str, default: i64) -> Result<i64> {
        self.parser.get_long(Some(&utf16(key)?), default)
    }
    /// Same original float getter and Throwable.
    pub fn get_float(&self, key: &str, default: f32) -> Result<f32> {
        self.parser.get_float(Some(&utf16(key)?), default)
    }
    /// Exact UTF-8 value projection, with a borrowed default when missing.
    pub fn get_string<'a>(&self, key: &str, default: &'a str) -> Result<Cow<'a, str>> {
        let value = self.parser.get_string(Some(&utf16(key)?), None)?;
        match value {
            None => Ok(Cow::Borrowed(default)),
            Some(value) => {
                let bytes = native_core_oj::native_java_lang_string::get_bytes_utf8(value.units())?;
                // Sources are valid UTF8, delimiters cannot split a surrogate pair,
                // and trim removes only ASCII. This immutable private parser never
                // accepts values from the arbitrary-UTF16 Android setter.
                Ok(Cow::Owned(unsafe { String::from_utf8_unchecked(bytes) }))
            }
        }
    }
    /// Same original boolean getter and map failure.
    pub fn get_boolean(&self, key: &str, default: bool) -> Result<bool> {
        self.parser.get_boolean(Some(&utf16(key)?), default)
    }
    /// Same original duration getter, including actual arithmetic failure.
    pub fn get_duration_millis(&self, key: &str, default: i64) -> Result<i64> {
        self.parser.get_duration_millis(Some(&utf16(key)?), default)
    }
}
