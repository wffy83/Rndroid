// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/GrowingArrayUtils.java
//   Copyright (C) 2014 The Android Open Source Project

//! Complete com.android.internal.util.GrowingArrayUtils.java.
//! Primitive owned arrays use Vec's length as Java capacity, not its allocator capacity.
//! Object arrays use a shared fixed array so aliases survive in-place writes and growth
//! returns a different array. Component types are Rust static types, not a Java Class layer.
//! Holding table: object array -> nullable Arc elements, members until replacement/final
//! array drop; growth clones actual element references, not objects. Retired slots are
//! released outside the array data lock. Callers end their own data loans before entry.
//! The disabled Java assertion switch/reflective array allocation are VM mechanisms;
//! actual checked copies, zero fill, overflow and failure prefixes are retained.

#[cfg(not(native_framework_libcore))]
extern crate self as native_growing_array_utils;

use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
/// Original shared, fixed-length reference array.
pub type ObjectArray<T> = Arc<Mutex<Box<[Option<Arc<T>>]>>>;
/// Original growSize, including signed wrapping multiplication.
pub fn grow_size(size: i32) -> i32 {
    if size <= 4 {
        8
    } else {
        size.wrapping_mul(2)
    }
}
fn allocate<T: Default>(length: i32) -> Result<Vec<T>, CallbackFailure> {
    if length < 0 {
        let text: Vec<u16> = length.to_string().encode_utf16().collect();
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &text,
        )));
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(length as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.resize_with(length as usize, T::default);
    Ok(result)
}
fn index(length: usize, index: i32) -> Result<usize, CallbackFailure> {
    if index < 0 || index as usize >= length {
        let text: Vec<u16> = format!("length={length}; index={index}")
            .encode_utf16()
            .collect();
        Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&text),
        ))
    } else {
        Ok(index as usize)
    }
}
fn copy_range(
    source_len: usize,
    source: i32,
    dest_len: usize,
    dest: i32,
    count: i32,
) -> Result<(usize, usize, usize), CallbackFailure> {
    if source < 0
        || dest < 0
        || count < 0
        || i64::from(source) + i64::from(count) > source_len as i64
        || i64::from(dest) + i64::from(count) > dest_len as i64
    {
        let text: Vec<u16> = format!("src.length={source_len} srcPos={source} dst.length={dest_len} dstPos={dest} length={count}").encode_utf16().collect();
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&text),
        ));
    }
    Ok((source as usize, dest as usize, count as usize))
}
fn append_value<T: Copy + Default>(
    array: &mut Vec<T>,
    size: i32,
    value: T,
) -> Result<(), CallbackFailure> {
    if size.wrapping_add(1) > array.len() as i32 {
        let mut next = allocate(grow_size(size))?;
        let (_, _, count) = copy_range(array.len(), 0, next.len(), 0, size)?;
        next[..count].copy_from_slice(&array[..count]);
        // Original assignment to the local array precedes the final indexed write, but
        // the caller's field is updated only when the whole helper returns successfully.
        let at = index(next.len(), size)?;
        next[at] = value;
        *array = next;
    } else {
        let at = index(array.len(), size)?;
        array[at] = value;
    }
    Ok(())
}
fn insert_value<T: Copy + Default>(
    array: &mut Vec<T>,
    size: i32,
    at: i32,
    value: T,
) -> Result<(), CallbackFailure> {
    if size.wrapping_add(1) <= array.len() as i32 {
        let (source, dest, count) = copy_range(
            array.len(),
            at,
            array.len(),
            at.wrapping_add(1),
            size.wrapping_sub(at),
        )?;
        array.copy_within(source..source + count, dest);
        let at = index(array.len(), at)?;
        array[at] = value;
    } else {
        let mut next = allocate(grow_size(size))?;
        let (_, _, count) = copy_range(array.len(), 0, next.len(), 0, at)?;
        next[..count].copy_from_slice(&array[..count]);
        let position = index(next.len(), at)?;
        next[position] = value;
        let (source, dest, count) = copy_range(
            array.len(),
            at,
            next.len(),
            at.wrapping_add(1),
            (array.len() as i32).wrapping_sub(at),
        )?;
        next[dest..dest + count].copy_from_slice(&array[source..source + count]);
        *array = next;
    }
    Ok(())
}
/// Original int append; array replacement commits only on successful return.
pub fn append_int(a: &mut Vec<i32>, size: i32, v: i32) -> Result<(), CallbackFailure> {
    append_value(a, size, v)
}
/// Original long append.
pub fn append_long(a: &mut Vec<i64>, size: i32, v: i64) -> Result<(), CallbackFailure> {
    append_value(a, size, v)
}
/// Original boolean append.
pub fn append_boolean(a: &mut Vec<bool>, size: i32, v: bool) -> Result<(), CallbackFailure> {
    append_value(a, size, v)
}
/// Original float append; preserves all bits including NaN and signed zero.
pub fn append_float(a: &mut Vec<f32>, size: i32, v: f32) -> Result<(), CallbackFailure> {
    append_value(a, size, v)
}
/// Original int insert.
pub fn insert_int(a: &mut Vec<i32>, size: i32, at: i32, v: i32) -> Result<(), CallbackFailure> {
    insert_value(a, size, at, v)
}
/// Original long insert.
pub fn insert_long(a: &mut Vec<i64>, size: i32, at: i32, v: i64) -> Result<(), CallbackFailure> {
    insert_value(a, size, at, v)
}
/// Original boolean insert.
pub fn insert_boolean(
    a: &mut Vec<bool>,
    size: i32,
    at: i32,
    v: bool,
) -> Result<(), CallbackFailure> {
    insert_value(a, size, at, v)
}
/// Original object append: same array if it fits, independent grown array otherwise.
pub fn append_object<T>(
    array: &ObjectArray<T>,
    size: i32,
    value: Option<Arc<T>>,
) -> Result<ObjectArray<T>, CallbackFailure> {
    let length = array
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    if size.wrapping_add(1) > length as i32 {
        // Declared before the source guard: partial output (including the incoming object)
        // always retires after that guard, even when copy or final indexing fails.
        let mut next: Vec<Option<Arc<T>>> = allocate(grow_size(size))?;
        {
            let source = array
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (_, _, count) = copy_range(length, 0, next.len(), 0, size)?;
            next[..count].clone_from_slice(&source[..count]);
        }
        let at = index(next.len(), size)?;
        next[at] = value;
        Ok(Arc::new(Mutex::new(next.into_boxed_slice())))
    } else {
        let retired = {
            let mut values = array
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let at = index(length, size)?;
            std::mem::replace(&mut values[at], value)
        };
        drop(retired);
        Ok(Arc::clone(array))
    }
}
/// Original object insert. Rotation implements overlap-safe reference movement without
/// temporary per-element retention; only the overwritten end slot retires, outside the lock.
pub fn insert_object<T>(
    array: &ObjectArray<T>,
    size: i32,
    at: i32,
    value: Option<Arc<T>>,
) -> Result<ObjectArray<T>, CallbackFailure> {
    let length = array
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    if size.wrapping_add(1) <= length as i32 {
        let retired = {
            let mut values = array
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (source, dest, count) = copy_range(
                length,
                at,
                length,
                at.wrapping_add(1),
                size.wrapping_sub(at),
            )?;
            let at = index(length, at)?;
            values[source..dest + count].rotate_right(1);
            std::mem::replace(&mut values[at], value)
        };
        drop(retired);
        Ok(Arc::clone(array))
    } else {
        let mut next: Vec<Option<Arc<T>>> = allocate(grow_size(size))?;
        {
            let source = array
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (_, _, count) = copy_range(length, 0, next.len(), 0, at)?;
            next[..count].clone_from_slice(&source[..count]);
            let position = index(next.len(), at)?;
            next[position] = value;
            let (start, dest, count) = copy_range(
                length,
                at,
                next.len(),
                at.wrapping_add(1),
                (length as i32).wrapping_sub(at),
            )?;
            next[dest..dest + count].clone_from_slice(&source[start..start + count]);
        }
        Ok(Arc::new(Mutex::new(next.into_boxed_slice())))
    }
}
