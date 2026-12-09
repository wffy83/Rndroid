// Copyright (C) 2007 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! com/android/internal/util/CharSequences.java, including both original
//! anonymous array views. The input facet below borrows only the two virtual
//! operations actually called here; it is not a CharSequence class registry.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Original implicit public constructor of this stateless utility namespace.
#[derive(Default)]
pub struct CharSequences;
impl CharSequences {
    /// Original constructor; no fields or retained inputs.
    pub fn new() -> Self {
        Self
    }
}

/// Native fixed byte[] handle. Clones hold the same actual array; storage never
/// resizes, and access loans do not escape or cross an input virtual operation.
/// - bytes / owned original primitive array / live view contents / last alias or view drop.
#[derive(Clone)]
pub struct ByteArray {
    bytes: Arc<Mutex<Vec<u8>>>,
}
impl ByteArray {
    /// Takes the producer's original fixed Java-sized byte allocation.
    pub fn from_vec(bytes: Vec<u8>) -> Result<Self, CallbackFailure> {
        if bytes.len() > i32::MAX as usize {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        Ok(Self {
            bytes: Arc::new(Mutex::new(bytes)),
        })
    }
    /// Original fixed array length.
    pub fn length(&self) -> i32 {
        self.bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() as i32
    }
    /// Original alias-visible primitive byte store, without changing the allocation.
    pub fn set(&self, index: i32, value: u8) -> Result<(), CallbackFailure> {
        let length = {
            let mut bytes = self
                .bytes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(slot) = bytes.get_mut(index as usize) {
                *slot = value;
                return Ok(());
            }
            bytes.len()
        };
        Err(array_bounds(length, index))
    }
    fn read(&self, index: i32) -> Result<u8, CallbackFailure> {
        let (value, length) = {
            let bytes = self
                .bytes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (bytes.get(index as usize).copied(), bytes.len())
        };
        value.ok_or_else(|| array_bounds(length, index))
    }
}

/// Borrow of the real input's original length/charAt virtual operations. A
/// formatter or iterator is not substituted for these live, fallible calls.
pub trait Sequence {
    /// Original virtual length().
    fn length(&self) -> Result<i32, CallbackFailure>;
    /// Original virtual charAt(index), preserving its actual thrown failure.
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure>;
}
impl Sequence for SharedUtf16 {
    fn length(&self) -> Result<i32, CallbackFailure> {
        Ok(self.as_slice().len() as i32)
    }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        self.as_slice().get(index as usize).copied().ok_or_else(|| {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&utf16(&format!(
                "length={}; index={index}",
                self.as_slice().len()
            ))))
        })
    }
}

/// The actual original anonymous CharSequence receiver, with one of its two
/// declared capture sets. Range subtraction in subSequence deliberately follows
/// the original source even when a nested view's start is nonzero.
/// - bytes / original captured byte[] member / live content and physical bounds / final view drop.
/// - range / primitive start/end captures for the ranged anonymous class / fixed view extent / final drop.
pub struct AsciiSequence {
    bytes: Option<ByteArray>,
    range: Option<(i32, i32)>,
}

/// Original full-array factory: captures even a null array without dereferencing it.
pub fn for_ascii_bytes(bytes: Option<ByteArray>) -> Arc<AsciiSequence> {
    Arc::new(AsciiSequence { bytes, range: None })
}

/// Original ranged factory: bytes.length is evaluated before all validate checks.
pub fn for_ascii_bytes_range(
    bytes: Option<ByteArray>,
    start: i32,
    end: i32,
) -> Result<Arc<AsciiSequence>, CallbackFailure> {
    let bytes = bytes.ok_or_else(null_length)?;
    validate(start, end, bytes.length())?;
    Ok(Arc::new(AsciiSequence {
        bytes: Some(bytes),
        range: Some((start, end)),
    }))
}

/// Original package-visible validate; each failed condition throws the same noarg exception.
pub fn validate(start: i32, end: i32, length: i32) -> Result<(), CallbackFailure> {
    if start < 0 || end < 0 || end > length || start > end {
        Err(native_throwable_sdk::index_out_of_bounds_failure())
    } else {
        Ok(())
    }
}

impl AsciiSequence {
    /// Original charAt reads the physical byte[] index; it adds no view-range check.
    pub fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        let bytes = self.bytes.as_ref().ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&utf16(
                "Attempt to read from null array",
            )))
        })?;
        let index = match self.range {
            Some((start, _)) => index.wrapping_add(start),
            None => index,
        };
        // Java byte is signed: the original (char) byte sign-extends through int.
        bytes.read(index).map(|value| value as i8 as u16)
    }
    /// Original live array length or the ranged receiver's fixed end-start.
    pub fn length(&self) -> Result<i32, CallbackFailure> {
        match self.range {
            Some((start, end)) => Ok(end.wrapping_sub(start)),
            None => self
                .bytes
                .as_ref()
                .map(ByteArray::length)
                .ok_or_else(null_length),
        }
    }
    /// Original anonymous subSequence and its exact validation/offset order.
    pub fn sub_sequence(&self, mut start: i32, mut end: i32) -> Result<Arc<Self>, CallbackFailure> {
        if let Some((offset, _)) = self.range {
            start = start.wrapping_sub(offset);
            end = end.wrapping_sub(offset);
            validate(start, end, self.length()?)?;
        }
        for_ascii_bytes_range(self.bytes.clone(), start, end)
    }
    /// Original new String(byte[]) or new String(byte[],start,length), using
    /// the same Core StringFactory UTF-8 decoder, including non-ASCII bytes.
    pub fn to_string_value(&self) -> Result<SharedUtf16, CallbackFailure> {
        let bytes = self.bytes.as_ref().ok_or_else(null_length)?;
        let units = {
            let bytes = bytes
                .bytes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let range = match self.range {
                Some((start, end)) => start as usize..end as usize,
                None => 0..bytes.len(),
            };
            // Only the pure Core constructor/primitive decoder sees this loan;
            // no input, user, virtual or receiver callback crosses the array guard.
            native_core_libart::native_string_factory_owner::from_utf8_bytes(Some(&bytes[range]))?
        };
        Ok(Arc::new(units))
    }
}
impl Sequence for AsciiSequence {
    fn length(&self) -> Result<i32, CallbackFailure> {
        AsciiSequence::length(self)
    }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        AsciiSequence::char_at(self, index)
    }
}

/// Original equals: a.length, b.length, then a.length again before live paired charAt calls.
pub fn equals(a: Option<&dyn Sequence>, b: Option<&dyn Sequence>) -> Result<bool, CallbackFailure> {
    let a = a.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let first_length = a.length()?;
    let b = b.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if first_length != b.length()? {
        return Ok(false);
    }
    let length = a.length()?;
    let mut index = 0i32;
    while index < length {
        if a.char_at(index)? != b.char_at(index)? {
            return Ok(false);
        }
        index = index.wrapping_add(1);
    }
    Ok(true)
}

/// Original per-char Character.toLowerCase comparison, without String's extra
/// upper-then-lower folding or surrogate/code-point iteration.
pub fn compare_to_ignore_case(
    me: Option<&dyn Sequence>,
    another: Option<&dyn Sequence>,
) -> Result<i32, CallbackFailure> {
    let me = me.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let my_length = me.length()?;
    let another = another.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let another_length = another.length()?;
    let mut my_position = 0i32;
    let mut other_position = 0i32;
    let end = my_length.min(another_length);
    while my_position < end {
        let mine = native_core_oj::native_character::lower_char(me.char_at(my_position)?);
        my_position = my_position.wrapping_add(1);
        let other = native_core_oj::native_character::lower_char(another.char_at(other_position)?);
        other_position = other_position.wrapping_add(1);
        let result = i32::from(mine) - i32::from(other);
        if result != 0 {
            return Ok(result);
        }
    }
    Ok(my_length.wrapping_sub(another_length))
}

fn utf16(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn null_length() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&utf16("Attempt to get length of null array")))
}
fn array_bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(&utf16(&format!(
        "length={length}; index={index}"
    ))))
}
