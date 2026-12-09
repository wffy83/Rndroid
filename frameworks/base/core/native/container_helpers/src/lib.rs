// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/ContainerHelpers.java
//   Copyright (C) 2013 The Android Open Source Project

//! frameworks/base/core/java/android/util/ContainerHelpers.java.
//! Both overloads search the active prefix and return ~insertion_point on a miss.

#[cfg(not(native_framework_libcore))]
extern crate self as native_container_helpers;

use std::cmp::Ordering;

/// Searches the sorted active prefix using the original signed-index binary search.
/// Returns a matching index, or the bitwise complement of the insertion index.
pub fn binary_search_int(array: &[i32], size: i32, value: i32) -> i32 {
    let mut low = 0i32; let mut high = size.wrapping_sub(1);
    while low <= high {
        let middle = ((low.wrapping_add(high) as u32) >> 1) as i32;
        let candidate = array[middle as usize];
        match candidate.cmp(&value) {
            Ordering::Less => low = middle.wrapping_add(1),
            Ordering::Greater => high = middle.wrapping_sub(1),
            Ordering::Equal => return middle,
        }
    }
    !low
}

/// Original long[] overload; duplicates return the first midpoint encountered,
/// rather than the leftmost equal entry of a different search algorithm.
pub fn binary_search_long(array: &[i64], size: i32, value: i64) -> i32 {
    let mut low = 0i32;
    let mut high = size.wrapping_sub(1);
    while low <= high {
        let middle = ((low.wrapping_add(high) as u32) >> 1) as i32;
        match array[middle as usize].cmp(&value) {
            Ordering::Less => low = middle.wrapping_add(1),
            Ordering::Greater => high = middle.wrapping_sub(1),
            Ordering::Equal => return middle,
        }
    }
    !low
}
