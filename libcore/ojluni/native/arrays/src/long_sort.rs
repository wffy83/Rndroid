/*
 * Copyright (c) 2009, 2019, Oracle and/or its affiliates. All rights reserved.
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
// Ported from java/util/DualPivotQuicksort.java to Rust for the native Core library.

//! Same Core Arrays.sort(long[]) authority. No Framework sort, worker pool or
//! substitute comparator is introduced; parallelism is the original zero.
use native_handler_runtime::CallbackFailure;
type Result<T> = std::result::Result<T, CallbackFailure>;
fn zeros<T: Default + Clone>(length: usize) -> Result<Vec<T>> {
    let mut array = Vec::new();
    array.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    array.resize(length, T::default()); Ok(array)
}
/// Original whole-array sort, including adaptive runs/workspace allocation and
/// the same partial array mutation when that allocation fails.
pub fn sort_longs(array: &mut [i64]) -> Result<()> { let high = array.len(); sort(array, 0, 0, high) }
fn sort(a: &mut [i64], mut bits: usize, low: usize, mut high: usize) -> Result<()> {
    loop {
        let size = high - low;
        if size < 65 + bits && bits & 1 != 0 {
            mixed_insertion(a, low, high - 3 * ((size >> 5) << 3), high); return Ok(());
        }
        if size < 44 { insertion(a, low, high); return Ok(()); }
        if (bits == 0 || size > 4 << 10 && bits & 1 != 0) && try_merge_runs(a, low, size)? {
            return Ok(());
        }
        bits += 6;
        if bits > 384 { heap(a, low, high); return Ok(()); }
        let end = high - 1;
        let step = (size >> 3) * 3 + 3;
        let e1 = low + step; let e5 = end - step;
        let e3 = (e1 + e5) >> 1; let e2 = (e1 + e3) >> 1; let e4 = (e3 + e5) >> 1;
        let a3 = a[e3];
        if a[e5] < a[e2] { a.swap(e5, e2); }
        if a[e4] < a[e1] { a.swap(e4, e1); }
        if a[e5] < a[e4] { a.swap(e5, e4); }
        if a[e2] < a[e1] { a.swap(e2, e1); }
        if a[e4] < a[e2] { a.swap(e4, e2); }
        if a3 < a[e2] {
            if a3 < a[e1] { a[e3] = a[e2]; a[e2] = a[e1]; a[e1] = a3; }
            else { a[e3] = a[e2]; a[e2] = a3; }
        } else if a3 > a[e4] {
            if a3 > a[e5] { a[e3] = a[e4]; a[e4] = a[e5]; a[e5] = a3; }
            else { a[e3] = a[e4]; a[e4] = a3; }
        }
        let mut lower = low; let mut upper = end;
        if a[e1] < a[e2] && a[e2] < a[e3] && a[e3] < a[e4] && a[e4] < a[e5] {
            let pivot1 = a[e1]; let pivot2 = a[e5];
            a[e1] = a[lower]; a[e5] = a[upper];
            loop { lower += 1; if a[lower] >= pivot1 { break; } }
            loop { upper -= 1; if a[upper] <= pivot2 { break; } }
            lower -= 1; upper += 1;
            let mut k = upper;
            loop {
                k -= 1; if k <= lower { break; }
                let ak = a[k];
                if ak < pivot1 {
                    while lower < k {
                        lower += 1;
                        if a[lower] >= pivot1 {
                            if a[lower] > pivot2 { upper -= 1; a[k] = a[upper]; a[upper] = a[lower]; }
                            else { a[k] = a[lower]; }
                            a[lower] = ak; break;
                        }
                    }
                } else if ak > pivot2 { upper -= 1; a[k] = a[upper]; a[upper] = ak; }
            }
            a[low] = a[lower]; a[lower] = pivot1;
            a[end] = a[upper]; a[upper] = pivot2;
            sort(a, bits | 1, lower + 1, upper)?;
            sort(a, bits | 1, upper + 1, high)?;
        } else {
            let pivot = a[e3]; a[e3] = a[lower]; upper += 1;
            let mut k = upper;
            loop {
                k -= 1; if k <= lower { break; }
                let ak = a[k];
                if ak != pivot {
                    a[k] = pivot;
                    if ak < pivot {
                        loop { lower += 1; if a[lower] >= pivot { break; } }
                        if a[lower] > pivot { upper -= 1; a[upper] = a[lower]; }
                        a[lower] = ak;
                    } else { upper -= 1; a[upper] = ak; }
                }
            }
            a[low] = a[lower]; a[lower] = pivot;
            sort(a, bits | 1, upper, high)?;
        }
        high = lower;
    }
}
fn insertion(a: &mut [i64], low: usize, high: usize) {
    for k in low.saturating_add(1)..high {
        let ai = a[k]; let mut i = k;
        if ai < a[i - 1] {
            while i > low && ai < a[i - 1] { a[i] = a[i - 1]; i -= 1; }
            a[i] = ai;
        }
    }
}
fn mixed_insertion(a: &mut [i64], mut low: usize, end: usize, high: usize) {
    if end == high {
        low += 1;
        while low < end {
            let ai = a[low]; let mut i = low;
            while ai < a[i - 1] { a[i] = a[i - 1]; i -= 1; }
            a[i] = ai; low += 1;
        }
    } else {
        let pin = a[end]; let mut p = high;
        low += 1;
        while low < end {
            let mut i = low; let mut ai = a[i];
            if ai < a[i - 1] {
                while ai < a[i - 1] { a[i] = a[i - 1]; i -= 1; }
                a[i] = ai;
            } else if p > i && ai > pin {
                loop { p -= 1; if a[p] <= pin { break; } }
                if p > i { ai = a[p]; a[p] = a[i]; }
                while ai < a[i - 1] { a[i] = a[i - 1]; i -= 1; }
                a[i] = ai;
            }
            low += 1;
        }
        while low < high {
            let mut i = low; let a1 = a[i]; low += 1; let a2 = a[low];
            if a1 > a2 {
                while a1 < a[i - 1] { a[i + 1] = a[i - 1]; i -= 1; }
                a[i + 1] = a1;
                while a2 < a[i - 1] { a[i] = a[i - 1]; i -= 1; }
                a[i] = a2;
            } else if a1 < a[i - 1] {
                while a2 < a[i - 1] { a[i + 1] = a[i - 1]; i -= 1; }
                a[i + 1] = a2;
                while a1 < a[i - 1] { a[i] = a[i - 1]; i -= 1; }
                a[i] = a1;
            }
            low += 1;
        }
    }
}
fn heap(a: &mut [i64], low: usize, mut high: usize) {
    let mut k = (low + high) >> 1;
    while k > low { k -= 1; let value = a[k]; push_down(a, k, value, low, high); }
    high -= 1;
    while high > low {
        let max = a[low]; let value = a[high];
        push_down(a, low, value, low, high); a[high] = max; high -= 1;
    }
}
fn push_down(a: &mut [i64], mut p: usize, value: i64, low: usize, high: usize) {
    loop {
        let mut k = (p << 1) - low + 2;
        if k > high { break; }
        if k == high || a[k] < a[k - 1] { k -= 1; }
        if a[k] <= value { break; }
        a[p] = a[k]; p = k;
    }
    a[p] = value;
}
fn try_merge_runs(a: &mut [i64], low: usize, size: usize) -> Result<bool> {
    let mut runs: Option<Vec<i32>> = None;
    let high = low + size; let mut count = 1; let mut last = low; let mut k = low + 1;
    while k < high {
        match a[k - 1].cmp(&a[k]) {
            std::cmp::Ordering::Less => {
                loop { k += 1; if k >= high || a[k - 1] > a[k] { break; } }
            }
            std::cmp::Ordering::Greater => {
                loop { k += 1; if k >= high || a[k - 1] < a[k] { break; } }
                let mut i = last; let mut j = k - 1;
                while i < j && a[i] > a[j] { a.swap(i, j); i += 1; j -= 1; }
            }
            std::cmp::Ordering::Equal => {
                let ak = a[k];
                loop { k += 1; if k >= high || ak != a[k] { break; } }
                if k < high { continue; }
            }
        }
        if runs.is_none() {
            if k == high { return Ok(true); }
            if k - low < 16 { return Ok(false); }
            let mut run = zeros(((size >> 10) | 0x7f) & 0x3ff)?;
            run[0] = low as i32; runs = Some(run);
        } else if a[last - 1] > a[last] {
            if count > (k - low) >> 7 { return Ok(false); }
            count += 1;
            if count == 5 << 10 { return Ok(false); }
            if count == runs.as_ref().unwrap().len() {
                // Arrays.copyOf allocates/copies before replacing the old run array.
                let old = runs.as_ref().unwrap(); let mut run = zeros(count << 1)?;
                run[..old.len()].copy_from_slice(old); runs = Some(run);
            }
        }
        last = k; runs.as_mut().unwrap()[count] = last as i32;
    }
    if count > 1 {
        let mut b = zeros(size)?;
        merge_runs(a, &mut b, low, 1, runs.as_ref().unwrap(), 0, count);
    }
    Ok(true)
}
// Return true only for the SAME temporary b array, not an allocated array copy.
fn merge_runs(a: &mut [i64], b: &mut [i64], offset: usize, aim: i32,
    run: &[i32], lo: usize, hi: usize) -> bool {
    if hi - lo == 1 {
        if aim >= 0 { return false; }
        for i in (run[lo] as usize..run[hi] as usize).rev() { b[i - offset] = a[i]; }
        return true;
    }
    let mut mi = lo; let middle = (run[lo] as usize + run[hi] as usize) >> 1;
    loop { mi += 1; if run[mi + 1] as usize > middle { break; } }
    let a1 = merge_runs(a, b, offset, -aim, run, lo, mi);
    let a2 = merge_runs(a, b, offset, 0, run, mi, hi);
    let dst = !a1;
    let mut k = run[lo] as usize - if dst { offset } else { 0 };
    let mut lo1 = run[lo] as usize - if a1 { offset } else { 0 };
    let hi1 = run[mi] as usize - if a1 { offset } else { 0 };
    let mut lo2 = run[mi] as usize - if a2 { offset } else { 0 };
    let hi2 = run[hi] as usize - if a2 { offset } else { 0 };
    while lo1 < hi1 && lo2 < hi2 {
        let first = at(a, b, a1, lo1); let second = at(a, b, a2, lo2);
        let value = if first < second { lo1 += 1; first } else { lo2 += 1; second };
        store(a, b, dst, k, value); k += 1;
    }
    if dst != a1 || k < lo1 {
        while lo1 < hi1 { let value = at(a, b, a1, lo1); store(a, b, dst, k, value); k += 1; lo1 += 1; }
    }
    if dst != a2 || k < lo2 {
        while lo2 < hi2 { let value = at(a, b, a2, lo2); store(a, b, dst, k, value); k += 1; lo2 += 1; }
    }
    dst
}
fn at(a: &[i64], b: &[i64], temporary: bool, index: usize) -> i64 { if temporary { b[index] } else { a[index] } }
fn store(a: &mut [i64], b: &mut [i64], temporary: bool, index: usize, value: i64) {
    if temporary { b[index] = value; } else { a[index] = value; }
}
