// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original RelativeLayout.getChildMeasureSpec and horizontal first-pass spec.
use crate::native_view::MeasureSpec;
use crate::native_relative_layout::rules::VALUE_NOT_SET;

pub(super) fn child_spec(start: i32, end: i32, size: i32,
    margins: [i32; 2], padding: [i32; 2], parent_size: i32, allow_broken: bool) -> i32 {
    let [start_margin, end_margin] = margins;
    let [start_padding, end_padding] = padding;
    let unspecified = parent_size < 0;
    if unspecified && !allow_broken {
        let (size, mode) = if start != VALUE_NOT_SET && end != VALUE_NOT_SET {
            (end.wrapping_sub(start).max(0), MeasureSpec::EXACTLY)
        } else if size >= 0 { (size, MeasureSpec::EXACTLY) }
        else { (0, MeasureSpec::UNSPECIFIED) };
        return MeasureSpec::make(size, mode);
    }
    let actual_start = if start == VALUE_NOT_SET { start_padding.wrapping_add(start_margin) } else { start };
    let actual_end = if end == VALUE_NOT_SET {
        parent_size.wrapping_sub(end_padding).wrapping_sub(end_margin)
    } else { end };
    let available = actual_end.wrapping_sub(actual_start);
    let (result_size, mode) = if start != VALUE_NOT_SET && end != VALUE_NOT_SET {
        (available.max(0), if unspecified { MeasureSpec::UNSPECIFIED } else { MeasureSpec::EXACTLY })
    } else if size >= 0 {
        (if available >= 0 { available.min(size) } else { size }, MeasureSpec::EXACTLY)
    } else if size == -1 {
        (available.max(0), if unspecified { MeasureSpec::UNSPECIFIED } else { MeasureSpec::EXACTLY })
    } else if size == -2 && available >= 0 { (available, MeasureSpec::AT_MOST) }
    else { (0, MeasureSpec::UNSPECIFIED) };
    MeasureSpec::make(result_size, mode)
}

pub(super) fn first_height(parent_height: i32, child_height: i32, margins: [i32; 4],
    padding: [i32; 4], allow_broken: bool, with_padding_margin: bool) -> i32 {
    if parent_height < 0 && !allow_broken {
        return if child_height >= 0 { MeasureSpec::make(child_height, MeasureSpec::EXACTLY) }
        else { MeasureSpec::make(0, MeasureSpec::UNSPECIFIED) };
    }
    let maximum = if with_padding_margin {
        parent_height.wrapping_sub(padding[1]).wrapping_sub(padding[3])
            .wrapping_sub(margins[1]).wrapping_sub(margins[3]).max(0)
    } else { parent_height.max(0) };
    MeasureSpec::make(maximum, if child_height == -1 { MeasureSpec::EXACTLY } else { MeasureSpec::AT_MOST })
}
