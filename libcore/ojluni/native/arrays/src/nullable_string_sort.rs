// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Arrays.sort(String[]) behavior needed by SystemProperties.digestOf.
//! Normal total UTF-16 ordering uses Rust's stable sort. A null String comparison
//! throws: preserve ComparableTimSort's committed prefix instead of rejecting nulls
//! before sorting, or inventing a total null ordering. No VM/class metadata is needed.
use native_handler_runtime::CallbackFailure;
use std::cmp::Ordering;
type Key = Option<Vec<u16>>;
/// Same in-place ordering, stable equal keys, and original null-comparison failure prefix.
pub fn sort_nullable_strings(keys: &mut [Key]) -> Result<(), CallbackFailure> {
    if keys.len() < 2 {
        return Ok(());
    }
    if keys.iter().all(Option::is_some) {
        keys.sort_by(|a, b| a.as_deref().cmp(&b.as_deref()));
        return Ok(());
    }
    if keys.len() < 32 {
        let run = count_run(keys, 0)?;
        return binary_sort(keys, 0, keys.len(), run);
    }
    let mut minimum = keys.len();
    let mut remainder = 0;
    while minimum >= 32 {
        remainder |= minimum & 1;
        minimum >>= 1;
    }
    minimum += remainder;
    let mut runs = [Run::default(); 49];
    let mut count = 0;
    let mut low = 0;
    while low < keys.len() {
        let mut length = count_run(keys, low)?;
        let forced = minimum.min(keys.len() - low);
        if length < forced {
            binary_sort(keys, low, low + forced, low + length)?;
            length = forced;
        }
        // The same 49-entry bound as the original largest Java-array TimSort stack.
        runs[count] = Run { base: low, length };
        count += 1;
        while count > 1 {
            let mut n = count - 2;
            if (n > 0 && runs[n - 1].length <= runs[n].length + runs[n + 1].length)
                || (n > 1 && runs[n - 2].length <= runs[n].length + runs[n - 1].length)
            {
                if runs[n - 1].length < runs[n + 1].length {
                    n -= 1;
                }
            } else if runs[n].length > runs[n + 1].length {
                break;
            }
            merge_at(keys, &mut runs, &mut count, n)?;
        }
        low += length;
    }
    while count > 1 {
        let mut n = count - 2;
        if n > 0 && runs[n - 1].length < runs[n + 1].length {
            n -= 1
        }
        merge_at(keys, &mut runs, &mut count, n)?;
    }
    Ok(())
}
#[derive(Clone, Copy, Default)]
struct Run {
    base: usize,
    length: usize,
}
fn compare(a: &Key, b: &Key) -> Result<Ordering, CallbackFailure> {
    let a = a
        .as_deref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let b = b
        .as_deref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(a.cmp(b))
}
fn count_run(keys: &mut [Key], low: usize) -> Result<usize, CallbackFailure> {
    let mut high = low + 1;
    if high == keys.len() {
        return Ok(1);
    }
    let descending = compare(&keys[high], &keys[low])? == Ordering::Less;
    high += 1;
    while high < keys.len() {
        let order = compare(&keys[high], &keys[high - 1])?;
        if if descending {
            order != Ordering::Less
        } else {
            order == Ordering::Less
        } {
            break;
        }
        high += 1;
    }
    // countRun does not reverse a descending prefix if its next comparison throws.
    if descending {
        keys[low..high].reverse();
    }
    Ok(high - low)
}
fn binary_sort(
    keys: &mut [Key],
    low: usize,
    high: usize,
    start: usize,
) -> Result<(), CallbackFailure> {
    for start in start.max(low + 1)..high {
        let mut left = low;
        let mut right = start;
        while left < right {
            let middle = (left + right) >> 1;
            if compare(&keys[start], &keys[middle])? == Ordering::Less {
                right = middle
            } else {
                left = middle + 1
            }
        }
        // Pivot comparison finishes before any writes; rotate preserves stable equal keys.
        keys[left..=start].rotate_right(1);
    }
    Ok(())
}
fn merge_at(
    keys: &mut [Key],
    runs: &mut [Run; 49],
    count: &mut usize,
    index: usize,
) -> Result<(), CallbackFailure> {
    let first = runs[index];
    let second = runs[index + 1];
    runs[index].length += second.length;
    if *count >= 3 && index == *count - 3 {
        runs[index + 1] = runs[index + 2];
    }
    *count -= 1;
    // A null can never enter a completed multi-element natural/forced run: it throws
    // during countRun/binarySort. The only pending null run is a final singleton;
    // original gallopRight throws on its first comparison, before changing the array.
    compare(&keys[second.base], &keys[first.base])?;
    // Earlier runs contain only Strings. Allocation-free stable merge has the same
    // complete result; comparator order has no effects for immutable String values.
    let mut left = first.base;
    let mut middle = second.base;
    let end = second.base + second.length;
    while left < middle && middle < end {
        if compare(&keys[left], &keys[middle])? != Ordering::Greater {
            left += 1;
            continue;
        }
        let mut limit = middle + 1;
        while limit < end && compare(&keys[limit], &keys[left])? == Ordering::Less {
            limit += 1;
        }
        let moved = limit - middle;
        keys[left..limit].rotate_left(middle - left);
        left += moved;
        middle = limit;
    }
    Ok(())
}
