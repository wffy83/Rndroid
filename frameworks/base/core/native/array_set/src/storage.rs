// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/ArraySet.java
//   Copyright (C) 2013 The Android Open Source Project

//! ArraySet's own two small-array caches. Only cleared allocations cross the
//! cache lock/thread boundary; typed members never enter a global cache.
use super::{lock, CallbackFailure};
use std::{
    mem::{align_of, size_of, MaybeUninit},
    sync::{Arc, Mutex},
};
pub(super) type Result<T> = std::result::Result<T, CallbackFailure>;
/// hashes / member / original cached int[] allocation / reuse or process end.
/// slots / member / CLEARED Object[] allocation, with no T left / reuse or process end.
struct Vacant {
    hashes: Box<[i32]>,
    slots: Box<[MaybeUninit<usize>]>,
}
/// arrays / members / at most ten paired, physically cleared buffers for this class / reuse or process end.
struct Pool {
    arrays: [Option<Vacant>; 10],
    size: usize,
}
static BASE: Mutex<Pool> = Mutex::new(Pool {
    arrays: [const { None }; 10],
    size: 0,
});
static TWICE: Mutex<Pool> = Mutex::new(Pool {
    arrays: [const { None }; 10],
    size: 0,
});
fn pool(capacity: usize) -> Option<&'static Mutex<Pool>> {
    match capacity {
        4 => Some(&BASE),
        8 => Some(&TWICE),
        _ => None,
    }
}
fn layout<T>() {
    // Only allocation storage is erased. We never interpret an Arc's bits as
    // usize or assume the bit pattern of None. The new typed owner initializes
    // every slot before any typed read. Both Box deallocations use this layout.
    assert_eq!(size_of::<Option<Arc<T>>>(), size_of::<usize>());
    assert_eq!(align_of::<Option<Arc<T>>>(), align_of::<usize>());
}
fn take<T>(capacity: usize) -> Option<(Box<[i32]>, Box<[Option<Arc<T>>]>)> {
    let cache = pool(capacity)?;
    let cached = {
        let mut cache = lock(cache);
        if cache.size == 0 {
            return None;
        }
        cache.size -= 1;
        let n = cache.size;
        cache.arrays[n].take()?
    };
    layout::<T>();
    let n = cached.slots.len();
    let raw = Box::into_raw(cached.slots).cast::<Option<Arc<T>>>();
    // SAFETY: allocation has the checked layout and contains no members. Every
    // target slot is initialized to a valid None before creating the typed Box.
    unsafe {
        for i in 0..n {
            raw.add(i).write(None);
        }
        Some((
            cached.hashes,
            Box::from_raw(std::ptr::slice_from_raw_parts_mut(raw, n)),
        ))
    }
}
fn boxed<T>(length: i32, mut value: impl FnMut() -> T) -> Result<Box<[T]>> {
    if length < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &length.to_string().encode_utf16().collect::<Vec<_>>(),
        )));
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(length as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize_with(length as usize, &mut value);
    Ok(values.into_boxed_slice())
}
/// hashes / member / same original physical int array / replacement or owner end.
/// slots / members / same original nullable element array / replacement or owner end.
/// size / scalar / independent original mSize (including spare initialized slots).
pub(super) struct Fields<T> {
    pub hashes: Box<[i32]>,
    pub slots: Box<[Option<Arc<T>>]>,
    pub size: i32,
}
impl<T> Fields<T> {
    pub fn empty() -> Self {
        Self {
            hashes: Box::new([]),
            slots: Box::new([]),
            size: 0,
        }
    }
    /// Publish fresh hashes before allocating Object[], preserving allocArrays'
    /// failure prefix. Replaced typed arrays are returned to the OUTER caller.
    pub fn alloc(&mut self, capacity: i32, old: &mut Option<Self>) -> Result<()> {
        if capacity < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &capacity.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let (hashes, slots) = match take(capacity as usize) {
            Some(v) => v,
            None => {
                let hashes = boxed(capacity, || 0)?;
                let prior = std::mem::replace(&mut self.hashes, hashes);
                let slots = boxed(capacity, || None)?;
                let replaced = Self {
                    hashes: prior,
                    slots: std::mem::replace(&mut self.slots, slots),
                    size: self.size,
                };
                *old = Some(replaced);
                return Ok(());
            }
        };
        *old = Some(Self {
            hashes: std::mem::replace(&mut self.hashes, hashes),
            slots: std::mem::replace(&mut self.slots, slots),
            size: self.size,
        });
        Ok(())
    }
}
/// Called only after all owner data loans end. Small-array members retire AFTER
/// the cleared allocation has entered its original class cache, outside locks.
pub(super) fn retire<T>(old: Option<Fields<T>>) {
    let Some(mut old) = old else {
        return;
    };
    let Some(cache) = pool(old.hashes.len()) else {
        return;
    };
    // A failed Object[] allocation may leave differently sized physical fields.
    // Such pairs are destroyed, never admitted as cleared cache allocations.
    if old.slots.len() != old.hashes.len() {
        return;
    }
    // Java freeArrays replaces header slots 0/1 and clears only [2,size).
    // This pool admits ONLY completely cleared physical buffers. After an
    // already-failed reentrant removeIf produced negative size, Java could
    // retain a spare-slot object through clear/cache reuse and expose it to
    // valueAtUnchecked; this implementation releases that residual object.
    // That unsupported failure+spare-index combination is a disclosed P2
    // observable difference, not generic equivalence or undefined behavior.
    let mut members: [Option<Arc<T>>; 8] = std::array::from_fn(|_| None);
    for (i, slot) in old.slots.iter_mut().enumerate() {
        members[i] = slot.take();
    }
    layout::<T>();
    let n = old.slots.len();
    let raw = Box::into_raw(old.slots).cast::<MaybeUninit<usize>>();
    // SAFETY: each typed slot was taken above, leaving no T/member to drop.
    // Only the allocation is transferred; its checked size/alignment matches.
    let slots = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(raw, n)) };
    let mut vacant = Some(Vacant {
        hashes: old.hashes,
        slots,
    });
    {
        let mut cache = lock(cache);
        if cache.size < 10 {
            let n = cache.size;
            cache.arrays[n] = vacant.take();
            cache.size += 1;
        }
    }
    drop(vacant);
    drop(members);
}
