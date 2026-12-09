// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Same fixed char[] storage across Core Writer and XML owners. No IO,
//! monitor, converter, singleton, process state or virtual callback lives here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_char_array_storage;

use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// One original fixed-size char[]. Cloning retains the same array, including unused elements.
/// Array storage / owned fixed allocation / virtual write argument and Writer cache / last holder.
#[derive(Clone)]
pub struct CharArray(Arc<Mutex<Box<[u16]>>>);
impl CharArray {
    /// Original zeroed fixed char[] allocation and signed length check.
    pub fn new(length: i32) -> Result<Self, CallbackFailure> {
        if length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &length.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let mut units = Vec::new();
        units
            .try_reserve_exact(length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.resize(length as usize, 0);
        Ok(Self(Arc::new(Mutex::new(units.into_boxed_slice()))))
    }
    /// Copies an immutable UTF-16 value into one new fixed character array.
    pub fn from_units(units: &[u16]) -> Result<Self, CallbackFailure> {
        let array = Self::new(units.len() as i32)?;
        array
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .copy_from_slice(units);
        Ok(array)
    }
    /// Original fixed physical array length, independent of aliases.
    pub fn len(&self) -> i32 {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() as i32
    }
    /// Original indexed primitive load; its loan ends before constructing errors.
    pub fn get(&self, index: i32) -> Result<u16, CallbackFailure> {
        let value = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(index as usize)
            .copied();
        value.ok_or_else(|| array_index(index, self.len()))
    }
    /// Borrows the same primitive storage without a temporary allocation. The
    /// body stays in primitive/immutable-String operations and their concrete
    /// allocation/range failures. It must not invoke virtual/user callbacks,
    /// retain the slice, or reenter this array. JsonReader uses it for StringPool
    /// probes and char[] appends; no input call runs under this storage lock.
    pub fn with_units<T>(&self, body: impl FnOnce(&[u16]) -> T) -> T {
        let units = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        body(&units)
    }
    /// Mutable primitive counterpart. The body must neither call user/virtual
    /// operations or error factories, nor reenter this array or retain a loan.
    pub fn with_units_mut<T>(&self, body: impl FnOnce(&mut [u16]) -> T) -> T {
        let mut units = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        body(&mut units)
    }
    /// Original indexed primitive store into this same array allocation.
    pub fn set(&self, index: i32, value: u16) -> Result<(), CallbackFailure> {
        let written = {
            let mut units = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match units.get_mut(index as usize) {
                Some(slot) => {
                    *slot = value;
                    true
                }
                None => false,
            }
        };
        if written {
            Ok(())
        } else {
            Err(array_index(index, self.len()))
        }
    }
    /// Copy/read primitive storage only. No reference operation or callback runs under its lock.
    pub fn snapshot(&self, off: i32, len: i32) -> Result<Vec<u16>, CallbackFailure> {
        check_copy(self.len(), off, self.len(), 0, len)?;
        let mut result = Vec::new();
        result
            .try_reserve_exact(len as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend_from_slice(
            &self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                [off as usize..off as usize + len as usize],
        );
        Ok(result)
    }
    /// Original System.arraycopy(char[],...) overlap and range checks.
    pub fn copy_from(
        &self,
        dst: i32,
        source: Option<&Self>,
        off: i32,
        len: i32,
    ) -> Result<(), CallbackFailure> {
        let source = source.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"src == null".encode_utf16().collect::<Vec<_>>(),
            ))
        })?;
        check_copy(source.len(), off, self.len(), dst, len)?;
        if Arc::ptr_eq(&source.0, &self.0) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .copy_within(off as usize..off as usize + len as usize, dst as usize);
        } else {
            // Primitive copy only; stable address order prevents reversed array-copy deadlock.
            if Arc::as_ptr(&source.0) < Arc::as_ptr(&self.0) {
                let source = source
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut target = self
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                target[dst as usize..dst as usize + len as usize]
                    .copy_from_slice(&source[off as usize..off as usize + len as usize]);
            } else {
                let mut target = self
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let source = source
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                target[dst as usize..dst as usize + len as usize]
                    .copy_from_slice(&source[off as usize..off as usize + len as usize]);
            }
        }
        Ok(())
    }
    /// Original String.getChars: source bounds precede destination bounds.
    pub fn copy_string(
        &self,
        dst: i32,
        source: Option<&[u16]>,
        begin: i32,
        end: i32,
    ) -> Result<(), CallbackFailure> {
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let size = source.len() as i32;
        if begin < 0 || begin > end || end > size {
            return Err(native_throwable_sdk::string_index_out_of_bounds_message(
                Some(
                    &format!("begin {begin}, end {end}, length {size}")
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ),
            ));
        }
        let length = self.len();
        let count = end - begin;
        let invalid = if dst < 0 {
            Some(format!("dstBegin < 0. dstBegin={dst}"))
        } else if dst > length {
            Some(format!(
                "dstBegin > dst.length. dstBegin={dst}, dst.length={length}"
            ))
        } else if count > length - dst {
            Some(format!(
                "n > dst.length - dstBegin. n={count}, dst.length={length}dstBegin={dst}"
            ))
        } else {
            None
        };
        if let Some(message) = invalid {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&message.encode_utf16().collect::<Vec<_>>()),
            ));
        }
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            [dst as usize..dst as usize + count as usize]
            .copy_from_slice(&source[begin as usize..end as usize]);
        Ok(())
    }
    /// Original Arrays.copyOf allocation, retained prefix and zeroed extension.
    pub fn copy_of(&self, new_length: i32) -> Result<Self, CallbackFailure> {
        let target = Self::new(new_length)?;
        target.copy_from(0, Some(self), 0, self.len().min(new_length))?;
        Ok(target)
    }
}
fn check_copy(
    source: i32,
    off: i32,
    target: i32,
    dst: i32,
    len: i32,
) -> Result<(), CallbackFailure> {
    if off < 0
        || dst < 0
        || len < 0
        || off > source.wrapping_sub(len)
        || dst > target.wrapping_sub(len)
    {
        Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("src.length={source} srcPos={off} dst.length={target} dstPos={dst} length={len}")
                .encode_utf16().collect::<Vec<_>>())))
    } else {
        Ok(())
    }
}
fn array_index(index: i32, length: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
