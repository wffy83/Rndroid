/*
 * Copyright (c) 2009, 2013, Oracle and/or its affiliates. All rights reserved.
 * Copyright 2009 Google Inc.  All Rights Reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
// Ported from java/util/TimSort.java to Rust for the native Core library.

//! Arrays.sort for Stream.sorted's reference buffer. The caller owns the live
//! elements and their roots; an index is only a synchronous loan into that
//! same buffer, never a new object identity. All comparison, run, gallop and
//! temporary-array algorithms stay in CoreOj. In particular a thrown original
//! comparator stops at that exact comparison, without later callbacks.
use native_handler_runtime::CallbackFailure;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, ops::Range};
#[cfg(native_framework_libcore)]
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
type Result<T> = std::result::Result<T, CallbackFailure>;
type Compare<'a, T> = dyn FnMut(&T, &T) -> Result<i32> + 'a;

/// The original reference array, which can be observed from a comparison callback.
/// Each access ends its storage borrow before sorting can invoke caller code.
trait SortArray<T: Clone> {
    fn len(&self) -> usize;
    fn get(&self, index: usize) -> T;
    fn set(&mut self, index: usize, value: T);

    fn compare_pair<'c>(&self, left: usize, right: usize, compare: &mut Compare<'c, T>) -> Result<i32> {
        compare(&self.get(left), &self.get(right))
    }

    fn reverse(&mut self, range: Range<usize>);

    fn insert_pivot(&mut self, at: usize, start: usize, pivot: T) {
        self.copy_within(at..start, at + 1);
        self.set(at, pivot);
    }

    fn write_from(&mut self, destination: usize, source: usize) {
        self.set(destination, self.get(source));
    }

    fn copy_within(&mut self, source: Range<usize>, destination: usize) {
        let count = source.end - source.start;
        if destination > source.start && destination < source.end {
            for offset in (0..count).rev() {
                self.set(destination + offset, self.get(source.start + offset));
            }
        } else {
            for offset in 0..count {
                self.set(destination + offset, self.get(source.start + offset));
            }
        }
    }

    fn copy_from_slice(&mut self, destination: usize, source: &[T]) {
        for (index, value) in source.iter().enumerate() {
            self.set(destination + index, value.clone());
        }
    }

    fn copy_to_slice(&self, source: usize, destination: &mut [T]) {
        for (index, slot) in destination.iter_mut().enumerate() {
            *slot = self.get(source + index);
        }
    }
}

// Bound temporary roots without allocating a second merge buffer. Retiring
// overwritten values after the storage loan also keeps foreign Drop off-lock.
#[cfg(native_framework_libcore)]
const COPY_BATCH: usize = 32;

#[cfg(native_framework_libcore)]
struct LockedArray<'a, A> {
    slots: &'a Mutex<A>,
    length: usize,
}

#[cfg(native_framework_libcore)]
impl<A> LockedArray<'_, A> {
    fn slots(&self) -> MutexGuard<'_, A> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(native_framework_libcore)]
impl<E, A: AsRef<[Option<Arc<E>>]> + AsMut<[Option<Arc<E>>]>> SortArray<Option<Arc<E>>>
    for LockedArray<'_, A> {
    fn len(&self) -> usize {
        self.length
    }

    fn get(&self, index: usize) -> Option<Arc<E>> {
        self.slots().as_ref()[index].clone()
    }

    fn set(&mut self, index: usize, value: Option<Arc<E>>) {
        let retired = std::mem::replace(&mut self.slots().as_mut()[index], value);
        drop(retired);
    }

    fn compare_pair<'c>(&self, left: usize, right: usize,
        compare: &mut Compare<'c, Option<Arc<E>>>) -> Result<i32> {
        let (first, second) = {
            let slots = self.slots();
            (slots.as_ref()[left].clone(), slots.as_ref()[right].clone())
        };
        compare(&first, &second)
    }

    fn reverse(&mut self, range: Range<usize>) {
        self.slots().as_mut()[range].reverse();
    }

    fn insert_pivot(&mut self, at: usize, start: usize, pivot: Option<Arc<E>>) {
        let retired = {
            let mut slots = self.slots();
            let slots = slots.as_mut();
            slots[at..=start].rotate_right(1);
            // A reentrant comparison can replace the live pivot slot.
            std::mem::replace(&mut slots[at], pivot)
        };
        drop(retired);
    }

    fn write_from(&mut self, destination: usize, source: usize) {
        let retired = {
            let mut slots = self.slots();
            let slots = slots.as_mut();
            let value = slots[source].clone();
            std::mem::replace(&mut slots[destination], value)
        };
        drop(retired);
    }

    fn copy_within(&mut self, source: Range<usize>, destination: usize) {
        let count = source.len();
        if destination == source.start || count == 0 {
            return;
        }
        let backward = destination > source.start && destination < source.end;
        let mut copied = 0;
        while copied < count {
            let length = (count - copied).min(COPY_BATCH);
            let mut retired = [const { None }; COPY_BATCH];
            {
                let mut storage = self.slots();
                let slots = storage.as_mut();
                for (index, old) in retired[..length].iter_mut().enumerate() {
                    let offset = if backward { count - 1 - copied - index } else { copied + index };
                    let value = slots[source.start + offset].clone();
                    *old = std::mem::replace(&mut slots[destination + offset], value);
                }
            }
            drop(retired);
            copied += length;
        }
    }

    fn copy_from_slice(&mut self, destination: usize, source: &[Option<Arc<E>>]) {
        for (index, values) in source.chunks(COPY_BATCH).enumerate() {
            let mut retired = [const { None }; COPY_BATCH];
            {
                let mut storage = self.slots();
                let start = destination + index * COPY_BATCH;
                let slots = &mut storage.as_mut()[start..start + values.len()];
                for ((slot, value), old) in slots.iter_mut().zip(values).zip(&mut retired) {
                    *old = std::mem::replace(slot, value.clone());
                }
            }
            drop(retired);
        }
    }

    fn copy_to_slice(&self, source: usize, destination: &mut [Option<Arc<E>>]) {
        for (index, values) in destination.chunks_mut(COPY_BATCH).enumerate() {
            let mut retired = [const { None }; COPY_BATCH];
            {
                let storage = self.slots();
                let start = source + index * COPY_BATCH;
                let slots = &storage.as_ref()[start..start + values.len()];
                for ((slot, value), old) in slots.iter().zip(values).zip(&mut retired) {
                    *old = std::mem::replace(value, slot.clone());
                }
            }
            drop(retired);
        }
    }
}

/// Sorts the original array prefix. The caller pins the backing storage and
/// captures its length. Comparisons and value retirement happen outside its lock.
#[cfg(native_framework_libcore)]
pub(crate) fn sort_locked<E, A: AsRef<[Option<Arc<E>>]> + AsMut<[Option<Arc<E>>]>>(
    slots: &Mutex<A>,
    length: usize,
    compare: &mut Compare<'_, Option<Arc<E>>>,
) -> Result<()> {
    sort_live(&mut LockedArray { slots, length }, compare)
}

#[cfg(native_framework_libcore)]
impl<E> SortArray<Option<Arc<E>>> for &mut [Option<Arc<E>>] {
    fn len(&self) -> usize {
        (**self).len()
    }

    fn get(&self, index: usize) -> Option<Arc<E>> {
        self[index].clone()
    }

    fn set(&mut self, index: usize, value: Option<Arc<E>>) {
        self[index] = value;
    }

    fn compare_pair<'c>(&self, left: usize, right: usize,
        compare: &mut Compare<'c, Option<Arc<E>>>) -> Result<i32> {
        compare(&self[left], &self[right])
    }

    fn reverse(&mut self, range: Range<usize>) {
        self[range].reverse();
    }
}

/// Sorts the private toArray snapshot used by legacy Collections.sort.
#[cfg(native_framework_libcore)]
pub(crate) fn sort_snapshot<E>(mut values: &mut [Option<Arc<E>>],
    compare: &mut Compare<'_, Option<Arc<E>>>) -> Result<()> {
    sort_live(&mut values, compare)
}

impl SortArray<usize> for &mut [usize] {
    fn len(&self) -> usize {
        (**self).len()
    }

    fn get(&self, index: usize) -> usize {
        self[index]
    }

    fn set(&mut self, index: usize, value: usize) {
        self[index] = value;
    }

    fn reverse(&mut self, range: Range<usize>) {
        self[range].reverse();
    }

    fn copy_within(&mut self, source: Range<usize>, destination: usize) {
        (**self).copy_within(source, destination);
    }

    fn copy_from_slice(&mut self, destination: usize, source: &[usize]) {
        self[destination..destination + source.len()].copy_from_slice(source);
    }

    fn copy_to_slice(&self, source: usize, destination: &mut [usize]) {
        destination.copy_from_slice(&self[source..source + destination.len()]);
    }
}

impl<T: Clone> SortArray<T> for Vec<T> {
    fn len(&self) -> usize {
        self.len()
    }

    fn get(&self, index: usize) -> T {
        self[index].clone()
    }

    fn set(&mut self, index: usize, value: T) {
        self[index] = value;
    }

    fn reverse(&mut self, range: Range<usize>) {
        self[range].reverse();
    }
}

fn new_buffer<T: Default + Clone>(length: usize) -> Result<Vec<T>> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize_with(length, T::default);
    Ok(values)
}
fn contract() -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(
        &"Comparison method violates its general contract!".to_utf16_vec(),
    ))
}
fn count_run<T: Clone>(
    a: &mut dyn SortArray<T>,
    lo: usize,
    hi: usize,
    c: &mut Compare<'_, T>,
) -> Result<usize> {
    let mut end = lo + 1;
    if end == hi {
        return Ok(1);
    }
    if a.compare_pair(end, lo, c)? < 0 {
        end += 1;
        while end < hi && a.compare_pair(end, end - 1, c)? < 0 {
            end += 1;
        }
        a.reverse(lo..end);
    } else {
        end += 1;
        while end < hi && a.compare_pair(end, end - 1, c)? >= 0 {
            end += 1;
        }
    }
    Ok(end - lo)
}
fn binary_sort<T: Clone>(
    a: &mut dyn SortArray<T>,
    lo: usize,
    hi: usize,
    mut start: usize,
    c: &mut Compare<'_, T>,
) -> Result<()> {
    if start == lo {
        start += 1;
    }
    while start < hi {
        let pivot = a.get(start);
        let mut left = lo;
        let mut right = start;
        while left < right {
            let mid = (left + right) >> 1;
            if c(&pivot, &a.get(mid))? < 0 {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        a.insert_pivot(left, start, pivot);
        start += 1;
    }
    Ok(())
}
fn min_run(mut n: usize) -> usize {
    let mut r = 0;
    while n >= 32 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}
fn gallop_left<T: Clone>(
    key: T,
    a: &dyn SortArray<T>,
    base: usize,
    len: usize,
    hint: usize,
    c: &mut Compare<'_, T>,
) -> Result<usize> {
    let mut last = 0_i64;
    let mut offset = 1_i64;
    let hint = hint as i64;
    let len = len as i64;
    if c(&key, &a.get(base + hint as usize))? > 0 {
        let max = len - hint;
        while offset < max && c(&key, &a.get(base + (hint + offset) as usize))? > 0 {
            last = offset;
            offset = (offset << 1) + 1;
        }
        offset = offset.min(max);
        last += hint;
        offset += hint;
    } else {
        let max = hint + 1;
        while offset < max && c(&key, &a.get(base + (hint - offset) as usize))? <= 0 {
            last = offset;
            offset = (offset << 1) + 1;
        }
        offset = offset.min(max);
        let old = last;
        last = hint - offset;
        offset = hint - old;
    }
    last += 1;
    while last < offset {
        let mid = last + ((offset - last) >> 1);
        if c(&key, &a.get(base + mid as usize))? > 0 {
            last = mid + 1;
        } else {
            offset = mid;
        }
    }
    Ok(offset as usize)
}
fn gallop_right<T: Clone>(
    key: T,
    a: &dyn SortArray<T>,
    base: usize,
    len: usize,
    hint: usize,
    c: &mut Compare<'_, T>,
) -> Result<usize> {
    let mut last = 0_i64;
    let mut offset = 1_i64;
    let hint = hint as i64;
    let len = len as i64;
    if c(&key, &a.get(base + hint as usize))? < 0 {
        let max = hint + 1;
        while offset < max && c(&key, &a.get(base + (hint - offset) as usize))? < 0 {
            last = offset;
            offset = (offset << 1) + 1;
        }
        offset = offset.min(max);
        let old = last;
        last = hint - offset;
        offset = hint - old;
    } else {
        let max = len - hint;
        while offset < max && c(&key, &a.get(base + (hint + offset) as usize))? >= 0 {
            last = offset;
            offset = (offset << 1) + 1;
        }
        offset = offset.min(max);
        last += hint;
        offset += hint;
    }
    last += 1;
    while last < offset {
        let mid = last + ((offset - last) >> 1);
        if c(&key, &a.get(base + mid as usize))? < 0 {
            offset = mid;
        } else {
            last = mid + 1;
        }
    }
    Ok(offset as usize)
}
struct TimSort<'a, 'b, 'c, T> {
    a: &'a mut dyn SortArray<T>,
    c: &'b mut Compare<'c, T>,
    tmp: Vec<T>,
    min_gallop: i32,
    bases: [usize; 49],
    lengths: [usize; 49],
    stack: usize,
}
impl<T: Default + Clone> TimSort<'_, '_, '_, T> {
    fn capacity(&mut self, min: usize) -> Result<()> {
        if self.tmp.len() < min {
            // Original smallest power of two strictly greater than min.
            let next = (min + 1).next_power_of_two().min(self.a.len() >> 1);
            self.tmp = new_buffer(next)?;
        }
        Ok(())
    }
    fn collapse(&mut self) -> Result<()> {
        while self.stack > 1 {
            let mut n = self.stack - 2;
            if (n > 0 && self.lengths[n - 1] <= self.lengths[n] + self.lengths[n + 1])
                || (n > 1 && self.lengths[n - 2] <= self.lengths[n] + self.lengths[n - 1])
            {
                if self.lengths[n - 1] < self.lengths[n + 1] {
                    n -= 1;
                }
            } else if self.lengths[n] > self.lengths[n + 1] {
                break;
            }
            self.merge(n)?;
        }
        Ok(())
    }
    fn force_collapse(&mut self) -> Result<()> {
        while self.stack > 1 {
            let mut n = self.stack - 2;
            if n > 0 && self.lengths[n - 1] < self.lengths[n + 1] {
                n -= 1;
            }
            self.merge(n)?;
        }
        Ok(())
    }
    fn merge(&mut self, index: usize) -> Result<()> {
        let mut base1 = self.bases[index];
        let mut len1 = self.lengths[index];
        let base2 = self.bases[index + 1];
        let mut len2 = self.lengths[index + 1];
        self.lengths[index] = len1 + len2;
        if index + 3 == self.stack {
            self.bases[index + 1] = self.bases[index + 2];
            self.lengths[index + 1] = self.lengths[index + 2];
        }
        self.stack -= 1;
        let k = gallop_right(self.a.get(base2), self.a, base1, len1, 0, self.c)?;
        base1 += k;
        len1 -= k;
        if len1 == 0 {
            return Ok(());
        }
        len2 = gallop_left(
            self.a.get(base1 + len1 - 1),
            self.a,
            base2,
            len2,
            len2 - 1,
            self.c,
        )?;
        if len2 == 0 {
            return Ok(());
        }
        if len1 <= len2 {
            self.merge_lo(base1, len1, base2, len2)
        } else {
            self.merge_hi(base1, len1, base2, len2)
        }
    }
    fn merge_lo(
        &mut self,
        base1: usize,
        mut len1: usize,
        base2: usize,
        mut len2: usize,
    ) -> Result<()> {
        self.capacity(len1)?;
        self.a.copy_to_slice(base1, &mut self.tmp[..len1]);
        let mut cursor1 = 0;
        let mut cursor2 = base2;
        let mut dest = base1;
        self.a.write_from(dest, cursor2);
        dest += 1;
        cursor2 += 1;
        len2 -= 1;
        if len2 == 0 {
            self.a.copy_from_slice(dest, &self.tmp[cursor1..cursor1 + len1]);
            return Ok(());
        }
        if len1 == 1 {
            self.a.copy_within(cursor2..cursor2 + len2, dest);
            self.a.set(dest + len2, self.tmp.get(cursor1));
            return Ok(());
        }
        let mut min = self.min_gallop;
        'outer: loop {
            let mut count1 = 0;
            let mut count2 = 0;
            loop {
                if (self.c)(&self.a.get(cursor2), &self.tmp.get(cursor1))? < 0 {
                    self.a.write_from(dest, cursor2);
                    dest += 1;
                    cursor2 += 1;
                    count2 += 1;
                    count1 = 0;
                    len2 -= 1;
                    if len2 == 0 {
                        break 'outer;
                    }
                } else {
                    self.a.set(dest, self.tmp.get(cursor1));
                    dest += 1;
                    cursor1 += 1;
                    count1 += 1;
                    count2 = 0;
                    len1 -= 1;
                    if len1 == 1 {
                        break 'outer;
                    }
                }
                if (count1 | count2) >= min {
                    break;
                }
            }
            loop {
                count1 =
                    gallop_right(self.a.get(cursor2), &self.tmp, cursor1, len1, 0, self.c)? as i32;
                if count1 != 0 {
                    let count = count1 as usize;
                    self.a.copy_from_slice(dest, &self.tmp[cursor1..cursor1 + count]);
                    dest += count;
                    cursor1 += count;
                    len1 -= count;
                    if len1 <= 1 {
                        break 'outer;
                    }
                }
                self.a.write_from(dest, cursor2);
                dest += 1;
                cursor2 += 1;
                len2 -= 1;
                if len2 == 0 {
                    break 'outer;
                }
                count2 =
                    gallop_left(self.tmp.get(cursor1), self.a, cursor2, len2, 0, self.c)? as i32;
                if count2 != 0 {
                    let count = count2 as usize;
                    self.a.copy_within(cursor2..cursor2 + count, dest);
                    dest += count;
                    cursor2 += count;
                    len2 -= count;
                    if len2 == 0 {
                        break 'outer;
                    }
                }
                self.a.set(dest, self.tmp.get(cursor1));
                dest += 1;
                cursor1 += 1;
                len1 -= 1;
                if len1 == 1 {
                    break 'outer;
                }
                min -= 1;
                if count1 < 7 && count2 < 7 {
                    break;
                }
            }
            if min < 0 {
                min = 0;
            }
            min += 2;
        }
        self.min_gallop = min.max(1);
        if len1 == 1 {
            self.a.copy_within(cursor2..cursor2 + len2, dest);
            self.a.set(dest + len2, self.tmp.get(cursor1));
        } else if len1 == 0 {
            return Err(contract());
        } else {
            self.a.copy_from_slice(dest, &self.tmp[cursor1..cursor1 + len1]);
        }
        Ok(())
    }
    fn merge_hi(
        &mut self,
        base1: usize,
        mut len1: usize,
        base2: usize,
        mut len2: usize,
    ) -> Result<()> {
        self.capacity(len2)?;
        self.a.copy_to_slice(base2, &mut self.tmp[..len2]);
        // Signed cursors preserve Java's legal -1 after a final decrement.
        let mut cursor1 = (base1 + len1 - 1) as isize;
        let mut cursor2 = (len2 - 1) as isize;
        let mut dest = (base2 + len2 - 1) as isize;
        self.a.write_from(dest as usize, cursor1 as usize);
        dest -= 1;
        cursor1 -= 1;
        len1 -= 1;
        if len1 == 0 {
            let start = (dest - (len2 as isize - 1)) as usize;
            self.a.copy_from_slice(start, &self.tmp[..len2]);
            return Ok(());
        }
        if len2 == 1 {
            dest -= len1 as isize;
            cursor1 -= len1 as isize;
            self.a.copy_within(
                (cursor1 + 1) as usize..(cursor1 + 1) as usize + len1,
                (dest + 1) as usize,
            );
            self.a.set(dest as usize, self.tmp.get(cursor2 as usize));
            return Ok(());
        }
        let mut min = self.min_gallop;
        'outer: loop {
            let mut count1 = 0;
            let mut count2 = 0;
            loop {
                if (self.c)(
                    &self.tmp.get(cursor2 as usize),
                    &self.a.get(cursor1 as usize),
                )? < 0
                {
                    self.a.write_from(dest as usize, cursor1 as usize);
                    dest -= 1;
                    cursor1 -= 1;
                    count1 += 1;
                    count2 = 0;
                    len1 -= 1;
                    if len1 == 0 {
                        break 'outer;
                    }
                } else {
                    self.a.set(dest as usize, self.tmp.get(cursor2 as usize));
                    dest -= 1;
                    cursor2 -= 1;
                    count2 += 1;
                    count1 = 0;
                    len2 -= 1;
                    if len2 == 1 {
                        break 'outer;
                    }
                }
                if (count1 | count2) >= min {
                    break;
                }
            }
            loop {
                count1 = (len1
                    - gallop_right(
                        self.tmp.get(cursor2 as usize),
                        self.a,
                        base1,
                        len1,
                        len1 - 1,
                        self.c,
                    )?) as i32;
                if count1 != 0 {
                    let count = count1 as usize;
                    dest -= count as isize;
                    cursor1 -= count as isize;
                    len1 -= count;
                    self.a.copy_within(
                        (cursor1 + 1) as usize..(cursor1 + 1) as usize + count,
                        (dest + 1) as usize,
                    );
                    if len1 == 0 {
                        break 'outer;
                    }
                }
                self.a.set(dest as usize, self.tmp.get(cursor2 as usize));
                dest -= 1;
                cursor2 -= 1;
                len2 -= 1;
                if len2 == 1 {
                    break 'outer;
                }
                count2 = (len2
                    - gallop_left(
                        self.a.get(cursor1 as usize),
                        &self.tmp,
                        0,
                        len2,
                        len2 - 1,
                        self.c,
                    )?) as i32;
                if count2 != 0 {
                    let count = count2 as usize;
                    dest -= count as isize;
                    cursor2 -= count as isize;
                    len2 -= count;
                    self.a.copy_from_slice(
                        (dest + 1) as usize,
                        &self.tmp[(cursor2 + 1) as usize..(cursor2 + 1) as usize + count],
                    );
                    if len2 <= 1 {
                        break 'outer;
                    }
                }
                self.a.write_from(dest as usize, cursor1 as usize);
                dest -= 1;
                cursor1 -= 1;
                len1 -= 1;
                if len1 == 0 {
                    break 'outer;
                }
                min -= 1;
                if count1 < 7 && count2 < 7 {
                    break;
                }
            }
            if min < 0 {
                min = 0;
            }
            min += 2;
        }
        self.min_gallop = min.max(1);
        if len2 == 1 {
            dest -= len1 as isize;
            cursor1 -= len1 as isize;
            self.a.copy_within(
                (cursor1 + 1) as usize..(cursor1 + 1) as usize + len1,
                (dest + 1) as usize,
            );
            self.a.set(dest as usize, self.tmp.get(cursor2 as usize));
        } else if len2 == 0 {
            return Err(contract());
        } else {
            let start = (dest - (len2 as isize - 1)) as usize;
            self.a.copy_from_slice(start, &self.tmp[..len2]);
        }
        Ok(())
    }
}
fn sort_live<T: Default + Clone>(
    a: &mut dyn SortArray<T>,
    c: &mut Compare<'_, T>,
) -> Result<()> {
    let hi = a.len();
    if hi < 2 {
        return Ok(());
    }
    if hi < 32 {
        let run = count_run(a, 0, hi, c)?;
        return binary_sort(a, 0, hi, run, c);
    }
    let tmp = new_buffer(if hi < 512 { hi >> 1 } else { 256 })?;
    let mut sort = TimSort {
        a,
        c,
        tmp,
        min_gallop: 7,
        bases: [0; 49],
        lengths: [0; 49],
        stack: 0,
    };
    let min = min_run(hi);
    let mut lo = 0;
    while lo < hi {
        let mut run = count_run(sort.a, lo, hi, sort.c)?;
        if run < min {
            let force = (hi - lo).min(min);
            binary_sort(sort.a, lo, lo + force, lo + run, sort.c)?;
            run = force;
        }
        sort.bases[sort.stack] = lo;
        sort.lengths[sort.stack] = run;
        sort.stack += 1;
        sort.collapse()?;
        lo += run;
    }
    sort.force_collapse()
}
fn apply_reference_permutation(a: &mut [usize], exchange: &mut dyn FnMut(usize, usize)) {
    for start in 0..a.len() {
        if a[start] == start {
            continue;
        }
        let mut current = start;
        while a[current] != start {
            let next = a[current];
            exchange(current, next);
            a[current] = current;
            current = next;
        }
        a[current] = current;
    }
}

pub(crate) fn sort_indices(mut indices: &mut [usize], compare: &mut Compare<'_, usize>) -> Result<()> {
    sort_live(&mut indices, compare)
}

/// # Safety
/// Synchronous loan of the same stream buffer's original element indices.
/// The real elements, comparator and all roots/code outlive every callback and
/// the returned failure. No index refers to a temporary capability identity.
// API: M:java.util.Arrays#sort(T[],java.util.Comparator<?superT>)
#[no_mangle]
pub unsafe extern "C" fn native_arrays_sdk_sort_stream_indices(
    values: *mut usize,
    length: usize,
    context: *mut c_void,
    compare: unsafe extern "C" fn(*mut c_void, usize, usize, *mut i32) -> *mut c_void,
    exchange: Option<unsafe extern "C" fn(*mut c_void, usize, usize)>,
) -> *mut c_void {
    let a = if length == 0 {
        &mut []
    } else {
        std::slice::from_raw_parts_mut(values, length)
    };
    let result = {
        let mut comparator = |&left: &usize, &right: &usize| {
            let mut output = 0;
            let failure = compare(context, left, right, &mut output);
            if failure.is_null() {
                Ok(output)
            } else {
                Err(CallbackFailure::from_owned_handle(failure))
            }
        };
        sort_indices(a, &mut comparator)
    };
    if let Err(error) = result {
        return error.into_owned_handle();
    }
    if let Some(exchange) = exchange {
        // Native reference-buffer projection: exchange actual array slots,
        // not another array allocation/publication. All elements remain rooted
        // by that original array and swap cannot release a foreign value.
        apply_reference_permutation(a, &mut |left, right| exchange(context, left, right));
    }
    std::ptr::null_mut()
}
