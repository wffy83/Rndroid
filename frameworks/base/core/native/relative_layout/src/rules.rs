// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original RelativeLayout verbs and its private dependency filters.
/// Rule index placing this child's right edge at another child's left edge.
pub const LEFT_OF: usize = 0;
/// Rule index placing this child's left edge at another child's right edge.
pub const RIGHT_OF: usize = 1;
/// Rule index placing this child's bottom at another child's top.
pub const ABOVE: usize = 2;
/// Rule index placing this child's top at another child's bottom.
pub const BELOW: usize = 3;
/// Rule index aligning this child's baseline with an anchor's baseline.
pub const ALIGN_BASELINE: usize = 4;
/// Rule index aligning the child's left edge with its anchor's left edge.
pub const ALIGN_LEFT: usize = 5;
/// Rule index aligning the child's top edge with its anchor's top edge.
pub const ALIGN_TOP: usize = 6;
/// Rule index aligning the child's right edge with its anchor's right edge.
pub const ALIGN_RIGHT: usize = 7;
/// Rule index aligning the child's bottom edge with its anchor's bottom edge.
pub const ALIGN_BOTTOM: usize = 8;
/// Boolean rule index aligning the child with the parent's left edge.
pub const ALIGN_PARENT_LEFT: usize = 9;
/// Boolean rule index aligning the child with the parent's top edge.
pub const ALIGN_PARENT_TOP: usize = 10;
/// Boolean rule index aligning the child with the parent's right edge.
pub const ALIGN_PARENT_RIGHT: usize = 11;
/// Boolean rule index aligning the child with the parent's bottom edge.
pub const ALIGN_PARENT_BOTTOM: usize = 12;
/// Boolean rule index centering the child on both parent axes.
pub const CENTER_IN_PARENT: usize = 13;
/// Boolean rule index centering the child on its parent's horizontal axis.
pub const CENTER_HORIZONTAL: usize = 14;
/// Boolean rule index centering the child on its parent's vertical axis.
pub const CENTER_VERTICAL: usize = 15;
/// Relative rule index placing the child's end edge before its anchor's start edge.
pub const START_OF: usize = 16;
/// Relative rule index placing the child's start edge after its anchor's end edge.
pub const END_OF: usize = 17;
/// Relative rule index aligning the child's start edge with its anchor's start.
pub const ALIGN_START: usize = 18;
/// Relative rule index aligning the child's end edge with its anchor's end.
pub const ALIGN_END: usize = 19;
/// Boolean relative rule index aligning the child with its parent's start edge.
pub const ALIGN_PARENT_START: usize = 20;
/// Boolean relative rule index aligning the child with its parent's end edge.
pub const ALIGN_PARENT_END: usize = 21;
/// Original number of slots in each live and initial RelativeLayout rule array.
pub const VERB_COUNT: usize = 22;
/// Original anchor-dependency filter for horizontal sorting, including relative verbs.
pub const HORIZONTAL: [usize; 8] = [LEFT_OF, RIGHT_OF, ALIGN_LEFT, ALIGN_RIGHT,
    START_OF, END_OF, ALIGN_START, ALIGN_END];
/// Original anchor-dependency filter for vertical sorting, including baseline alignment.
pub const VERTICAL: [usize; 5] = [ABOVE, BELOW, ALIGN_BASELINE, ALIGN_TOP, ALIGN_BOTTOM];
/// Original sentinel for an edge inferred from constraints, distinct from coordinate zero.
pub const VALUE_NOT_SET: i32 = i32::MIN;
