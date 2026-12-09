// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Gravity.java
// Copyright (C) 2006 The Android Open Source Project

//! android.view.Gravity scalar placement used by original drawable owners.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_view_gravity;

/// Resolves START/END as in Gravity.getAbsoluteGravity, without changing vertical flags.
pub fn absolute(gravity: i32, rtl: bool) -> i32 {
    const RELATIVE: i32 = 0x0080_0000;
    const START: i32 = RELATIVE | 3;
    const END: i32 = RELATIVE | 5;
    let mut result = gravity;
    if result & RELATIVE > 0 {
        if result & START == START {
            result &= !START;
            result |= if rtl { 5 } else { 3 };
        } else if result & END == END {
            result &= !END;
            result |= if rtl { 3 } else { 5 };
        }
        result &= !RELATIVE;
    }
    result
}

/// Gravity.apply with the original zero-adjustment overload; bounds are left/top/right/bottom.
pub fn apply(gravity: i32, width: i32, height: i32, bounds: [i32; 4], rtl: bool) -> [i32; 4] {
    apply_with_adjustments(absolute(gravity, rtl), width, height, bounds, 0, 0)
}

/// Original raw-gravity, xAdj/yAdj overload used by WindowLayout. This overload does
/// not resolve START/END; callers needing layout direction use `absolute` first.
pub fn apply_with_adjustments(gravity: i32, width: i32, height: i32,
    bounds: [i32; 4], x_adjustment: i32, y_adjustment: i32) -> [i32; 4] {
    fn axis(flags: i32, extent: i32, start: i32, end: i32, adjustment: i32) -> (i32, i32) {
        let clip = flags & 8 != 0;
        match flags & 6 {
            0 => {
                let mut first =
                    start.wrapping_add(end.wrapping_sub(start).wrapping_sub(extent) / 2)
                        .wrapping_add(adjustment);
                let mut last = first.wrapping_add(extent);
                if clip {
                    first = first.max(start);
                    last = last.min(end);
                }
                (first, last)
            }
            2 => {
                let first = start.wrapping_add(adjustment);
                let last = first.wrapping_add(extent);
                (first, if clip { last.min(end) } else { last })
            }
            4 => {
                let last = end.wrapping_sub(adjustment);
                let first = last.wrapping_sub(extent);
                (if clip { first.max(start) } else { first }, last)
            }
            _ => (start.wrapping_add(adjustment), end.wrapping_add(adjustment)),
        }
    }
    let (left, right) = axis(gravity, width, bounds[0], bounds[2], x_adjustment);
    let (top, bottom) = axis(gravity >> 4, height, bounds[1], bounds[3], y_adjustment);
    [left, top, right, bottom]
}

/// Original Gravity.applyDisplay mutates the vertical coordinates before the horizontal
/// coordinates, using the signed Java-int differences even for inverted rectangles.
pub fn apply_display(gravity: i32, display: [i32; 4], frame: &mut [i32; 4]) {
    fn axis(clip: bool, start: i32, end: i32, first: &mut i32, last: &mut i32) {
        if clip {
            if *first < start { *first = start; }
            if *last > end { *last = end; }
        } else {
            let offset = if *first < start { start.wrapping_sub(*first) }
                else if *last > end { end.wrapping_sub(*last) } else { 0 };
            if offset != 0 {
                if last.wrapping_sub(*first) > end.wrapping_sub(start) {
                    *first = start;
                    *last = end;
                } else {
                    *first = first.wrapping_add(offset);
                    *last = last.wrapping_add(offset);
                }
            }
        }
    }
    let [mut left, mut top, mut right, mut bottom] = *frame;
    axis(gravity & 0x1000_0000 != 0, display[1], display[3], &mut top, &mut bottom);
    axis(gravity & 0x0100_0000 != 0, display[0], display[2], &mut left, &mut right);
    *frame = [left, top, right, bottom];
}

/// Original Gravity.toString in its bit-test/output order, including unknown
/// combinations, NO GRAVITY, and the two display-clipping suffixes.
pub fn to_string(gravity:i32)->String {
    let mut names=Vec::new();
    if gravity&0x77==0x77 {names.push("FILL");} else {
        if gravity&0x70==0x70 {names.push("FILL_VERTICAL");}else{
            if gravity&0x30==0x30 {names.push("TOP");}
            if gravity&0x50==0x50 {names.push("BOTTOM");}
        }
        if gravity&0x07==0x07 {names.push("FILL_HORIZONTAL");}else{
            if gravity&0x0080_0003==0x0080_0003 {names.push("START");}
            else if gravity&0x03==0x03 {names.push("LEFT");}
            if gravity&0x0080_0005==0x0080_0005 {names.push("END");}
            else if gravity&0x05==0x05 {names.push("RIGHT");}
        }
    }
    if gravity&0x11==0x11 {names.push("CENTER");}else{
        if gravity&0x10==0x10 {names.push("CENTER_VERTICAL");}
        if gravity&0x01==0x01 {names.push("CENTER_HORIZONTAL");}
    }
    if names.is_empty(){names.push("NO GRAVITY");}
    if gravity&0x1000_0000==0x1000_0000 {names.push("DISPLAY_CLIP_VERTICAL");}
    if gravity&0x0100_0000==0x0100_0000 {names.push("DISPLAY_CLIP_HORIZONTAL");}
    names.join(" ")
}
