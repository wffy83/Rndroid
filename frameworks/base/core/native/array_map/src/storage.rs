// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArrayMap.java
// Copyright (C) 2013 The Android Open Source Project

//! The actual ArrayMap element and hash arrays, owned by their current Arc loans.
//! Small-array VM cache headers and cross-Map reuse are removed. A retired
//! backing never changes Native K/V representation underneath an older reader.
use super::element::{Element, Result};
use super::raw_map::failure_bounds;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub(super) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn length(value: i32) -> Result<usize> {
    if value < 0 {
        Err(native_throwable_sdk::negative_array_size_message(Some(
            &value.to_string().encode_utf16().collect::<Vec<_>>(),
        )))
    } else {
        Ok(value as usize)
    }
}
fn slots<T>(size: i32, mut empty: impl FnMut() -> T) -> Result<Box<[T]>> {
    let size = length(size)?;
    let mut slots = Vec::new();
    slots
        .try_reserve_exact(size)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    slots.resize_with(size, &mut empty);
    Ok(slots.into_boxed_slice())
}
/// values / members / this fixed original int[] / last array loan.
pub(super) struct Ints {
    values: Mutex<Box<[i32]>>,
}
impl Ints {
    fn empty() -> Arc<Self> {
        Arc::new(Self {
            values: Mutex::new(Box::new([])),
        })
    }
    pub fn new(size: i32) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            values: Mutex::new(slots(size, || 0)?),
        }))
    }
    pub fn len(&self) -> usize {
        lock(&self.values).len()
    }
    pub fn get(&self, index: i32) -> Result<i32> {
        let values = lock(&self.values);
        let outcome = values.get(index as usize).copied().ok_or(values.len());
        drop(values);
        outcome.map_err(|n| failure_bounds(n, index))
    }
    pub fn set(&self, index: i32, value: i32) -> Result<()> {
        let mut values = lock(&self.values);
        let n = values.len();
        let outcome = match values.get_mut(index as usize) {
            Some(slot) => {
                *slot = value;
                Ok(())
            }
            None => Err(n),
        };
        drop(values);
        outcome.map_err(|n| failure_bounds(n, index))
    }
    pub fn search(&self, size: i32, value: i32) -> Result<i32> {
        let mut lo = 0i32;
        let mut hi = size.wrapping_sub(1);
        while lo <= hi {
            let mid = ((lo.wrapping_add(hi) as u32) >> 1) as i32;
            match self.get(mid)?.cmp(&value) {
                std::cmp::Ordering::Less => lo = mid.wrapping_add(1),
                std::cmp::Ordering::Greater => hi = mid.wrapping_sub(1),
                std::cmp::Ordering::Equal => return Ok(mid),
            }
        }
        Ok(!lo)
    }
    pub fn copy(
        source: &Arc<Self>,
        from: i32,
        target: &Arc<Self>,
        to: i32,
        count: i32,
    ) -> Result<()> {
        check_copy(source.len(), from, target.len(), to, count)?;
        if Arc::ptr_eq(source, target) && to > from {
            for i in (0..count).rev() {
                target.set(to.wrapping_add(i), source.get(from.wrapping_add(i))?)?;
            }
        } else {
            for i in 0..count {
                target.set(to.wrapping_add(i), source.get(from.wrapping_add(i))?)?;
            }
        }
        Ok(())
    }
}
/// values / members / nullable original values / last actual array loan.
/// Every member is a resident Reference or a validated LocalFieldValue capability;
/// Typed handles preserve the actual K/V thread constraints; this erased backing
/// deliberately has no blanket Send/Sync implementation.
pub(super) struct Elements {
    values: Mutex<Box<[Option<Element>]>>,
}
impl Elements {
    fn empty() -> Arc<Self> {
        Arc::new(Self {
            values: Mutex::new(Box::new([])),
        })
    }
    pub fn new(size: i32) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            values: Mutex::new(slots(size, || None)?),
        }))
    }
    pub fn len(&self) -> usize {
        lock(&self.values).len()
    }
    pub fn get(&self, index: i32) -> Result<Option<Element>> {
        let values = lock(&self.values);
        // MapData/Input admission proves these are only existing ownership
        // count increments. MAIN admission, callbacks and final retirement
        // happen after this guard, not through Reference's general Clone API.
        let outcome = values.get(index as usize).cloned().ok_or(values.len());
        drop(values);
        outcome
            .map_err(|n| failure_bounds(n, index))?
            .map(Element::outward)
            .transpose()
    }
    /// The replaced member retires after the data guard, including on reentry.
    pub fn set(&self, index: i32, value: Option<Element>) -> Result<Option<Element>> {
        let mut value = Some(value.map(|value| value.inward_array(self)));
        let mut values = lock(&self.values);
        let n = values.len();
        let outcome = match values.get_mut(index as usize) {
            Some(slot) => Ok(std::mem::replace(slot, value.take().unwrap())),
            None => Err(n),
        };
        drop(values);
        outcome.map_err(|n| failure_bounds(n, index))
    }
    /// Source and destination are captured actual allocations, never each next
    /// current mArray. Cloning a handle only retains its object, without virtuals.
    pub fn copy(
        source: &Arc<Self>,
        from: i32,
        target: &Arc<Self>,
        to: i32,
        count: i32,
    ) -> Result<()> {
        check_copy(source.len(), from, target.len(), to, count)?;
        if Arc::ptr_eq(source, target) && to > from {
            for i in (0..count).rev() {
                drop(target.set(to.wrapping_add(i), source.get(from.wrapping_add(i))?)?);
            }
        } else {
            for i in 0..count {
                drop(target.set(to.wrapping_add(i), source.get(from.wrapping_add(i))?)?);
            }
        }
        Ok(())
    }
}
fn check_copy(a: usize, from: i32, b: usize, to: i32, count: i32) -> Result<()> {
    if from < 0
        || to < 0
        || count < 0
        || i64::from(from) + i64::from(count) > a as i64
        || i64::from(to) + i64::from(count) > b as i64
    {
        Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(
                &format!("src.length={a} srcPos={from} dst.length={b} dstPos={to} length={count}")
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ),
        ))
    } else {
        Ok(())
    }
}
/// The original class already refers to EmptyArray before an instance escapes.
/// All later clear/removeAt transitions clone these handles without allocating.
pub(super) fn empty() -> (Arc<Ints>, Arc<Elements>) {
    // This exact zero-length allocation cannot accept any Element: all set/
    // copy accesses check its fixed length, and no API can replace its backing.
    // Only this payload-free singleton is shared independently of typed K/V.
    struct EmptyElements(Arc<Elements>);
    unsafe impl Send for EmptyElements {}
    unsafe impl Sync for EmptyElements {}
    static EMPTY: OnceLock<(Arc<Ints>, EmptyElements)> = OnceLock::new();
    let (hashes, values) = EMPTY.get_or_init(|| (Ints::empty(), EmptyElements(Elements::empty())));
    (hashes.clone(), values.0.clone())
}
/// The immutable sentinel has a distinct original int[0] allocation. It is
/// not the ordinary EmptyArray.INT even though both have zero length.
pub(super) fn immutable_empty() -> (Arc<Ints>, Arc<Elements>) {
    static SENTINEL: OnceLock<Arc<Ints>> = OnceLock::new();
    (SENTINEL.get_or_init(Ints::empty).clone(), empty().1)
}
