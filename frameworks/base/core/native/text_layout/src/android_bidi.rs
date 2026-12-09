// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/AndroidBidi.java
// Copyright (C) 2010 The Android Open Source Project

//! Original AndroidBidi: ICU paragraph levels and Layout.Directions run packing.
//! The mature shared ICU engine/data remain in their original owner.
use native_handler_runtime::CallbackFailure;
use std::sync::LazyLock;
use std::{ffi::{c_char, CStr}, sync::Arc};

extern "C" {
    fn native_hwui_android_bidi(chars: *const u16, length: i32, paragraph_level: u8,
        levels: *mut u8, resolved_level: *mut u8) -> i32;
    fn native_hwui_android_bidi_error_name(error: i32) -> *const c_char;
}

/// Original packed run length mask.
pub const RUN_LENGTH_MASK: i32 = 0x03ff_ffff;
/// Original packed embedding-level bit offset.
pub const RUN_LEVEL_SHIFT: u32 = 26;
/// Original RTL bit in each run's packed length/level.
pub const RUN_RTL_FLAG: i32 = 1 << RUN_LEVEL_SHIFT;

/// Original Layout.Directions: start/packed-length-level pairs in visual order.
pub struct Directions { runs: Vec<i32> }
impl Directions {
    /// The same actual immutable directions array, not a recomputed bidi result.
    pub fn runs(&self) -> &[i32] { &self.runs }
    /// Original number of start/length pairs.
    pub fn run_count(&self) -> usize { self.runs.len() / 2 }
    /// Original run start field.
    pub fn run_start(&self, index: usize) -> i32 { self.runs[index * 2] }
    /// Original masked run length.
    pub fn run_length(&self, index: usize) -> i32 { self.runs[index * 2 + 1] & RUN_LENGTH_MASK }
    /// Original masked embedding level.
    pub fn run_level(&self, index: usize) -> i32 {
        ((self.runs[index * 2 + 1] as u32 >> RUN_LEVEL_SHIFT) & 0x3f) as i32
    }
    /// Original run direction, independent of the paragraph base level.
    pub fn is_run_rtl(&self, index: usize) -> bool {
        self.runs[index * 2 + 1] & RUN_RTL_FLAG != 0
    }
}
static ALL_LTR: LazyLock<Arc<Directions>> = LazyLock::new(|| Arc::new(Directions { runs: vec![0, RUN_LENGTH_MASK] }));
static ALL_RTL: LazyLock<Arc<Directions>> = LazyLock::new(|| Arc::new(Directions { runs: vec![0, RUN_LENGTH_MASK | RUN_RTL_FLAG] }));
/// Original process-class DIRS_ALL_LEFT_TO_RIGHT constant object.
pub fn all_ltr() -> Arc<Directions> {
    ALL_LTR.clone()
}
/// Original process-class DIRS_ALL_RIGHT_TO_LEFT constant object.
pub fn all_rtl() -> Arc<Directions> {
    ALL_RTL.clone()
}

/// Original AndroidBidi.bidi null and output-size checks before constructing ICU Bidi.
pub fn bidi(direction: i32, chars: Option<&[u16]>, levels: Option<&mut [u8]>)
    -> Result<i32, CallbackFailure> {
    let chars = chars.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let levels = levels.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if levels.len() < chars.len() { return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
    // Original Layout requests: ±1 explicit, ±2 default. ICU4J defaults
    // 126/127 are translated to ICU4C defaults 254/255 by the actual CPP seam.
    let paragraph = match direction { -1 => 1, 2 => 126, -2 => 127, _ => 0 };
    let mut resolved = 0;
    let status = unsafe { native_hwui_android_bidi(chars.as_ptr(), chars.len() as i32, paragraph,
        levels.as_mut_ptr(), &mut resolved) };
    if status > 0 {
        if status == 7 { return Err(native_throwable_sdk::out_of_memory_failure()); }
        let name = unsafe { native_hwui_android_bidi_error_name(status) };
        let name = if name.is_null() { String::new() }
            else { unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned() };
        return Err(CallbackFailure::new(BidiFailure { status, name }));
    }
    Ok(if resolved & 1 == 0 { 1 } else { -1 })
}

/// Original AndroidBidi.directions, including trailing counter-direction whitespace and run swaps.
/// # Safety
/// The original MeasuredParagraph caller supplies valid array ranges and resolved ICU levels.
/// This hidden owner-local leaf, like its original array accesses, performs no preflight range check.
pub unsafe fn directions(direction: i32, levels: &[u8], level_start: usize,
    chars: &[u16], char_start: usize, length: usize) -> Arc<Directions> {
    if length == 0 { return all_ltr(); }
    let base_level = i32::from(direction != 1);
    let mut current_level = i32::from(levels[level_start]);
    let mut minimum_level = current_level;
    let mut run_count = 1;
    for &level in &levels[level_start + 1..level_start + length] {
        if i32::from(level) != current_level {
            current_level = i32::from(level);
            run_count += 1;
        }
    }
    let mut visible_length = length as i32;
    if current_level & 1 != base_level & 1 {
        loop {
            visible_length -= 1;
            if visible_length < 0 { break; }
            match chars[char_start + visible_length as usize] {
                10 => { visible_length -= 1; break; }
                32 | 9 => {},
                _ => break,
            }
        }
        visible_length += 1;
        if visible_length as usize != length { run_count += 1; }
    }
    if run_count == 1 && minimum_level == base_level {
        return if minimum_level & 1 != 0 { all_rtl() } else { all_ltr() };
    }
    let mut runs = vec![0_i32; run_count * 2];
    let mut maximum_level = minimum_level;
    let mut level_bits = minimum_level << RUN_LEVEL_SHIFT;
    let mut next = 1;
    let mut previous = level_start;
    current_level = minimum_level;
    for (index, &level) in levels.iter().enumerate().skip(level_start).take(visible_length as usize) {
        let level = i32::from(level);
        if level != current_level {
            current_level = level;
            maximum_level = maximum_level.max(level);
            minimum_level = minimum_level.min(level);
            runs[next] = (index - previous) as i32 | level_bits;
            next += 1;
            runs[next] = (index - level_start) as i32;
            next += 1;
            level_bits = current_level << RUN_LEVEL_SHIFT;
            previous = index;
        }
    }
    runs[next] = (level_start + visible_length as usize - previous) as i32 | level_bits;
    if visible_length as usize != length {
        next += 1;
        runs[next] = visible_length;
        next += 1;
        runs[next] = (length as i32 - visible_length) | base_level << RUN_LEVEL_SHIFT;
    }
    let swap = if minimum_level & 1 == base_level {
        minimum_level += 1;
        maximum_level > minimum_level
    } else { run_count > 1 };
    if swap {
        for level in (minimum_level..maximum_level).rev() {
            let mut index = 0;
            while index < runs.len() {
                // Keep the original indexing into levels and original loop advance.
                if i32::from(levels[runs[index] as usize]) >= level {
                    let mut end = index + 2;
                    while end < runs.len() && i32::from(levels[runs[end] as usize]) >= level { end += 2; }
                    let mut low = index;
                    let mut high = end - 2;
                    while low < high {
                        runs.swap(low, high);
                        runs.swap(low + 1, high + 1);
                        low += 2;
                        high -= 2;
                    }
                    index = end + 2;
                }
                index += 2;
            }
        }
    }
    Arc::new(Directions { runs })
}

#[derive(Debug)]
struct BidiFailure { status: i32, name: String }
impl std::fmt::Display for BidiFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "original shared ICU Bidi call failed: {} ({})", self.name, self.status)
    }
}
impl std::error::Error for BidiFailure {}
