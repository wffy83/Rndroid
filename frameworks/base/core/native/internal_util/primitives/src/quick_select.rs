// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/QuickSelect.java
//   Copyright (C) 2023 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/QuickSelect.java.
//! The four original overloads share only their identical index-selection loop.
//! All reads/writes use the caller's actual list/array; no sorted copy or VM
//! collection is created here. Primitive exclusive borrows have no callbacks.
//!
//! Holding table (this stateless utility stores no reference fields):
//! list/array/comparator / synchronous external loan / original receiver and
//! virtual comparison / entire select call and its error return.
//! pivot / independent element loan / same original object / partition return.
//! tmp/current / independent element loans / same swap/compare arguments /
//! original swap or comparator return. Arc retains never clone object fields.
//! Native temporary holds retire at these boundaries rather than Java GC;
//! receivers remain borrowed and no data guard spans comparison or final Drop.
use super::array_utils::{Array, List};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

type Result<T> = std::result::Result<T, CallbackFailure>;
/// Actual Comparator.compare, including null operands and its original failure.
/// Captured class state stays with the caller's original comparator object.
pub type Comparator<'a, T> = dyn FnMut(Option<&T>, Option<&T>) -> Result<i32> + 'a;

/// Original stateless final utility; its implicit public constructor is empty.
#[derive(Default)]
pub struct QuickSelect;
impl QuickSelect {
    /// Original empty implicit constructor; no state or registration is created.
    pub const fn new() -> Self {
        Self
    }
}
fn invalid() -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(None)
}
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn select_index(
    mut left: i32,
    mut right: i32,
    k: i32,
    mut partition: impl FnMut(i32, i32, i32) -> Result<i32>,
) -> Result<i32> {
    loop {
        if left == right {
            return Ok(left);
        }
        // Original Java addition wraps BEFORE its signed arithmetic shift.
        let pivot = partition(left, right, left.wrapping_add(right) >> 1)?;
        if k == pivot {
            return Ok(k);
        }
        if k < pivot {
            right = pivot.wrapping_sub(1);
        } else {
            left = pivot.wrapping_add(1);
        }
    }
}
fn partition_objects<T>(
    left: i32,
    right: i32,
    pivot_index: i32,
    mut get: impl FnMut(i32) -> Result<Option<Arc<T>>>,
    mut swap: impl FnMut(i32, i32) -> Result<()>,
    comparator: &mut Option<&mut Comparator<'_, T>>,
) -> Result<i32> {
    let pivot_value = get(pivot_index)?;
    swap(right, pivot_index)?;
    let mut store = left;
    let mut i = left;
    while i < right {
        let compared = {
            // Java evaluates the get/array-access argument before a null
            // comparator receiver fails at invocation. End that loan on return.
            let value = get(i)?;
            let compare = comparator.as_deref_mut().ok_or_else(|| {
                native_throwable_sdk::null_pointer_message(Some(
                    &"Attempt to invoke interface method 'int java.util.Comparator.compare(java.lang.Object, java.lang.Object)' on a null object reference"
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            })?;
            compare(value.as_deref(), pivot_value.as_deref())?
        };
        if compared < 0 {
            swap(store, i)?;
            store = store.wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    swap(right, store)?;
    Ok(store)
}
fn swap_list<T, L: List<T> + ?Sized>(list: &L, left: i32, right: i32) -> Result<()> {
    let tmp = list.get(left)?;
    let value = list.get(right)?;
    // Each ignored set result retires before the next original expression.
    // tmp independently retains the original left object through both stores.
    drop(list.set(left, value)?);
    drop(list.set(right, tmp)?);
    Ok(())
}
fn swap_array<T, A: Array<T>>(array: &A, left: i32, right: i32) -> Result<()> {
    let tmp = array.get(left)?;
    let value = array.get(right)?;
    array.store(left, value)?;
    array.store(right, tmp)
}
/// Original select(List, start, length, k, Comparator). Validation calls the
/// actual size virtual only after null/start/length short circuits. The list's
/// get/set virtuals, comparison failures and every completed swap stay visible.
pub fn select_list<T, L: List<T> + ?Sized>(
    list: Option<&L>,
    start: i32,
    length: i32,
    k: i32,
    mut comparator: Option<&mut Comparator<'_, T>>,
) -> Result<Option<Arc<T>>> {
    let Some(list) = list else {
        return Err(invalid());
    };
    if start < 0 || length <= 0 || list.size()? < start.wrapping_add(length) || k < 0 || length <= k
    {
        return Err(invalid());
    }
    let index = select_index(
        start,
        start.wrapping_add(length).wrapping_sub(1),
        k.wrapping_add(start),
        |left, right, pivot| {
            partition_objects(
                left,
                right,
                pivot,
                |i| list.get(i),
                |left, right| swap_list(list, left, right),
                &mut comparator,
            )
        },
    )?;
    list.get(index)
}
/// Original select(T[], start, length, k, Comparator), on the same actual fixed
/// component array. Stores keep that array's ArrayStore/bounds failure prefix.
pub fn select_array<T, A: Array<T>>(
    array: Option<&A>,
    start: i32,
    length: i32,
    k: i32,
    mut comparator: Option<&mut Comparator<'_, T>>,
) -> Result<Option<Arc<T>>> {
    let Some(array) = array else {
        return Err(invalid());
    };
    if start < 0 || length <= 0 || array.len() < start.wrapping_add(length) || k < 0 || length <= k
    {
        return Err(invalid());
    }
    let index = select_index(
        start,
        start.wrapping_add(length).wrapping_sub(1),
        k.wrapping_add(start),
        |left, right, pivot| {
            partition_objects(
                left,
                right,
                pivot,
                |i| array.get(i),
                |left, right| swap_array(array, left, right),
                &mut comparator,
            )
        },
    )?;
    array.get(index)
}
fn read<T: Copy>(array: &[T], index: i32) -> Result<T> {
    array
        .get(index as usize)
        .copied()
        .ok_or_else(|| bounds(array.len(), index))
}
fn write<T>(array: &mut [T], index: i32, value: T) -> Result<()> {
    let length = array.len();
    let slot = array
        .get_mut(index as usize)
        .ok_or_else(|| bounds(length, index))?;
    *slot = value;
    Ok(())
}
fn swap_primitive<T: Copy>(array: &mut [T], left: i32, right: i32) -> Result<()> {
    let tmp = read(array, left)?;
    let value = read(array, right)?;
    write(array, left, value)?;
    write(array, right, tmp)
}
fn partition_primitive<T: Copy + Ord>(
    array: &mut [T],
    left: i32,
    right: i32,
    pivot_index: i32,
) -> Result<i32> {
    let pivot_value = read(array, pivot_index)?;
    swap_primitive(array, right, pivot_index)?;
    let mut store = left;
    let mut i = left;
    while i < right {
        if read(array, i)? < pivot_value {
            swap_primitive(array, store, i)?;
            store = store.wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    swap_primitive(array, right, store)?;
    Ok(store)
}
fn select_primitive<T: Copy + Ord>(
    array: Option<&mut [T]>,
    start: i32,
    length: i32,
    k: i32,
) -> Result<T> {
    let Some(array) = array else {
        return Err(invalid());
    };
    if start < 0
        || length <= 0
        || (array.len() as i32) < start.wrapping_add(length)
        || k < 0
        || length <= k
    {
        return Err(invalid());
    }
    let index = select_index(
        start,
        start.wrapping_add(length).wrapping_sub(1),
        k.wrapping_add(start),
        |left, right, pivot| partition_primitive(array, left, right, pivot),
    )?;
    read(array, index)
}
/// Original signed int[] overload, modifying the caller's same physical cells.
pub fn select_int(array: Option<&mut [i32]>, start: i32, length: i32, k: i32) -> Result<i32> {
    select_primitive(array, start, length, k)
}
/// Original signed long[] overload, modifying the caller's same physical cells.
pub fn select_long(array: Option<&mut [i64]>, start: i32, length: i32, k: i32) -> Result<i64> {
    select_primitive(array, start, length, k)
}
