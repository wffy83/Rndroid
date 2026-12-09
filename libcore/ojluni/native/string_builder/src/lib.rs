// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original mutable, non-Spanned StringBuilder result used by CaseMap. This
//! bounded language carrier is not a second Android text engine or VM hierarchy.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_string_builder;

use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

/// Actual original failure facts; the Framework caller uses its existing
/// Throwable constructors. Callback errors are never recategorized here.
#[derive(Debug)]
pub enum Error {
    /// Original allocation failure, with an optional original OOM message.
    Allocation(Option<String>),
    /// StringIndexOutOfBoundsException carrying the actual range/index message.
    StringBounds(String),
    /// IndexOutOfBoundsException from append/getChars's checkRange.
    Bounds(String),
    /// NegativeArraySizeException from an original array allocation.
    NegativeSize(i32),
    /// A byte array access on a retained old array after reentry.
    ArrayBounds { /// Actual original byte-array length.
        length: usize, /// Actual original byte index.
        index: i32 },
}
/// A source callback is separate from an original StringBuilder failure.
#[derive(Debug)]
pub enum AppendError<E> {
    /// Original carrier operation failure.
    Carrier(Error),
    /// Same virtual source callback failure, without string conversion.
    Callback(E),
}
impl<E> From<Error> for AppendError<E> { fn from(error: Error) -> Self { Self::Carrier(error) } }
type Array = Arc<Mutex<Box<[u8]>>>;
struct Fields { value: Array, coder: u8, count: i32 }
/// SAME mutable StringBuilder allocation. UTF-16 characters are stored in the
/// original Latin-1/UTF-16 forms only to preserve append's callback/commit order.
pub struct StringBuilder { fields: Mutex<Fields> }
static EMPTY_STRING: Lazy<Arc<Vec<u16>>> = Lazy::new(|| Arc::new(Vec::new()));
fn array(length: i32) -> Result<Array, Error> {
    if length < 0 { return Err(Error::NegativeSize(length)); }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length as usize).map_err(|_| Error::Allocation(None))?;
    bytes.resize(length as usize, 0);
    Ok(Arc::new(Mutex::new(bytes.into_boxed_slice())))
}
fn bounds(start: i32, end: i32, length: i32, string: bool) -> Result<(), Error> {
    if start < 0 || start > end || end > length {
        let message = format!("start {start}, end {end}, length {length}");
        return Err(if string { Error::StringBounds(message) } else { Error::Bounds(message) });
    }
    Ok(())
}
fn put(value: &Array, coder: u8, index: i32, unit: u16) -> Result<(), Error> {
    let mut bytes = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let at = index.wrapping_shl(u32::from(coder));
    for (offset, byte) in if coder == 0 { [(0, unit as u8), (0, 0)] } else {
        let pair = unit.to_ne_bytes(); [(0, pair[0]), (1, pair[1])]
    }.into_iter().take(usize::from(coder) + 1) {
        let at = at.wrapping_add(offset);
        if at < 0 || at as usize >= bytes.len() { return Err(Error::ArrayBounds { length: bytes.len(), index: at }); }
        bytes[at as usize] = byte;
    }
    Ok(())
}
fn unit(bytes: &[u8], coder: u8, index: usize) -> u16 {
    if coder == 0 { u16::from(bytes[index]) } else { u16::from_ne_bytes([bytes[index * 2], bytes[index * 2 + 1]]) }
}
impl Fields {
    fn capacity(&self) -> i32 { (self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() >> self.coder) as i32 }
    fn ensure(&mut self, minimum: i32) -> Result<(), Error> {
        let old = self.capacity();
        if minimum.wrapping_sub(old) <= 0 { return Ok(()); }
        let mut next = old.wrapping_mul(2).wrapping_add(2);
        if next.wrapping_sub(minimum) < 0 { next = minimum; }
        let safe = (i32::MAX - 8) >> self.coder;
        if next <= 0 || safe.wrapping_sub(next) < 0 {
            if (i32::MAX >> self.coder).wrapping_sub(minimum) < 0 { return Err(Error::Allocation(None)); }
            next = minimum.max(safe);
        }
        let replacement = array(next.wrapping_shl(u32::from(self.coder)))?;
        {
            let old = self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            replacement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[..old.len()].copy_from_slice(&old);
        }
        self.value = replacement;
        Ok(())
    }
    fn inflate(&mut self) -> Result<(), Error> {
        if self.coder != 0 { return Ok(()); }
        let old = self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if old.len() > (i32::MAX as usize >> 1) {
            return Err(Error::Allocation(Some(format!("UTF16 String size is {}, should be less than {}", old.len(), i32::MAX >> 1))));
        }
        let replacement = array((old.len() as i32).wrapping_mul(2))?;
        for index in 0..self.count { put(&replacement, 1, index, u16::from(old[index as usize]))?; }
        drop(old);
        self.value = replacement; self.coder = 1;
        Ok(())
    }
}
impl StringBuilder {
    /// Original default capacity 16; the returned Arc owns this SAME object.
    pub fn new() -> Result<Arc<Self>, Error> { Self::with_capacity(16) }
    /// Original capacity constructor (negative capacity is an array failure).
    pub fn with_capacity(capacity: i32) -> Result<Arc<Self>, Error> {
        Ok(Arc::new(Self { fields: Mutex::new(Fields { value: array(capacity)?, coder: 0, count: 0 }) }))
    }
    /// Current original count, not backing capacity.
    pub fn len(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count }
    /// Whether the current original count is zero.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    /// Actual backing capacity in UTF-16 units.
    pub fn capacity(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).capacity() }
    /// Original charAt including String.checkIndex's error.
    pub fn char_at(&self, index: i32) -> Result<u16, Error> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if index < 0 || index >= fields.count { return Err(Error::StringBounds(format!("index {index},length {}", fields.count))); }
        let bytes = fields.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(unit(&bytes, fields.coder, index as usize))
    }
    /// Original getChars checks source range, then destination range, then copy.
    pub fn get_chars(&self, range: [i32; 2], destination: &mut [u16], offset: i32) -> Result<(), Error> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        bounds(range[0], range[1], fields.count, true)?;
        bounds(offset, offset.wrapping_add(range[1].wrapping_sub(range[0])), destination.len() as i32, false)?;
        let bytes = fields.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for index in range[0]..range[1] { destination[(offset + index - range[0]) as usize] = unit(&bytes, fields.coder, index as usize); }
        Ok(())
    }
    /// Original substring/subSequence result is an immutable String copy.
    pub fn substring(&self, range: [i32; 2]) -> Result<Arc<Vec<u16>>, Error> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        bounds(range[0], range[1], fields.count, true)?;
        let mut text = Vec::new(); text.try_reserve_exact((range[1] - range[0]) as usize).map_err(|_| Error::Allocation(None))?;
        let bytes = fields.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for index in range[0]..range[1] { text.push(unit(&bytes, fields.coder, index as usize)); }
        Ok(Arc::new(text))
    }
    /// Original empty constant or a new immutable String, never shared backing.
    pub fn string_value(&self) -> Result<Arc<Vec<u16>>, Error> {
        let length = self.len();
        if length == 0 { Ok(EMPTY_STRING.clone()) } else { self.substring([0, length]) }
    }
    /// Original char append. Count++ is committed after capacity/inflate but
    /// BEFORE the actual byte-store or UTF-16 checkIndex/store can fail.
    pub fn append_char(&self, value: u16) -> Result<(), Error> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = fields.count.wrapping_add(1); fields.ensure(next)?;
        if value > 255 { fields.inflate()?; }
        let index = fields.count;
        fields.count = next;
        if fields.coder == 1 && (index < 0 || index >= fields.capacity()) {
            return Err(Error::StringBounds(format!("index {index},length {}", fields.capacity())));
        }
        put(&fields.value, fields.coder, index, value)?;
        Ok(())
    }
    /// String append: null is literal "null", not an invented null exception.
    pub fn append_utf16(&self, source: Option<&[u16]>) -> Result<(), Error> {
        let source = source.unwrap_or(&[110, 117, 108, 108]);
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = fields.count.wrapping_add(source.len() as i32); fields.ensure(next)?;
        if source.iter().any(|unit| *unit > 255) { fields.inflate()?; }
        for (index, value) in source.iter().enumerate() { put(&fields.value, fields.coder, fields.count.wrapping_add(index as i32), *value)?; }
        fields.count = next; Ok(())
    }
    /// Original append(char[],off,len) for a borrowed non-null primitive array.
    /// Bounds precede growth. Latin-1 bytes remain physically written before the
    /// first non-Latin-1 character commits count and attempts inflation; an
    /// inflation failure therefore keeps that original committed prefix.
    pub fn append_chars(&self, source: &[u16], offset: i32, length: i32) -> Result<(), Error> {
        let end = offset.wrapping_add(length);
        bounds(offset, end, source.len() as i32, false)?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = fields.count.wrapping_add(length);
        fields.ensure(next)?;
        let mut position = fields.count;
        if fields.coder == 0 {
            for index in offset..end {
                let unit = source[index as usize];
                if unit <= 255 {
                    put(&fields.value, 0, position, unit)?; position = position.wrapping_add(1);
                } else {
                    fields.count = position;
                    fields.inflate()?;
                    for unit in &source[index as usize..end as usize] {
                        put(&fields.value, 1, position, *unit)?; position = position.wrapping_add(1);
                    }
                    fields.count = position;
                    return Ok(());
                }
            }
        } else {
            for unit in &source[offset as usize..end as usize] {
                put(&fields.value, 1, position, *unit)?; position = position.wrapping_add(1);
            }
        }
        fields.count = position; Ok(())
    }
    /// Generic Appendable append. The source owner remains borrowed by its
    /// caller; NO StringBuilder/array monitor crosses length/charAt callbacks.
    /// Old array aliases and original partial count/byte writes survive errors
    /// and reentrant appends, including the repeated high-char read on inflate.
    pub fn append_sequence<E>(&self, range: [i32; 2], mut length: impl FnMut() -> Result<i32, E>,
        mut char_at: impl FnMut(i32) -> Result<u16, E>) -> Result<(), AppendError<E>> {
        bounds(range[0], range[1], length().map_err(AppendError::Callback)?, false)?;
        let (array, coder, count) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let minimum = fields.count.wrapping_add(range[1].wrapping_sub(range[0])); fields.ensure(minimum)?;
            (fields.value.clone(), fields.coder, fields.count)
        };
        if coder == 0 {
            let mut position = count;
            for index in range[0]..range[1] {
                let value = char_at(index).map_err(AppendError::Callback)?;
                if value <= 255 { put(&array, 0, position, value)?; position = position.wrapping_add(1); }
                else {
                    let array = {
                        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        fields.count = position; fields.inflate()?; fields.value.clone()
                    };
                    self.append_utf16_sequence(&array, position, [index, range[1]], &mut char_at)?;
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.count = fields.count.wrapping_add(range[1].wrapping_sub(index));
                    return Ok(());
                }
            }
        } else { self.append_utf16_sequence(&array, count, range, &mut char_at)?; }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.count = fields.count.wrapping_add(range[1].wrapping_sub(range[0]));
        Ok(())
    }
    fn append_utf16_sequence<E>(&self, array: &Array, mut position: i32, range: [i32; 2],
        char_at: &mut impl FnMut(i32) -> Result<u16, E>) -> Result<(), AppendError<E>> {
        let capacity = (array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() >> 1) as i32;
        let end = position.wrapping_add(range[1].wrapping_sub(range[0]));
        if position < 0 || position > end || end > capacity {
            return Err(Error::StringBounds(format!("begin {position}, end {end}, length {capacity}")).into());
        }
        for index in range[0]..range[1] {
            let value = char_at(index).map_err(AppendError::Callback)?;
            put(array, 1, position, value)?; position = position.wrapping_add(1);
        }
        Ok(())
    }
}
