// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/CursorAnchorInfo.java
// Copyright (C) 2014 The Android Open Source Project

//! CursorAnchorInfo.Builder's original field initialization, used by Editor's
//! notifier before it has an InputMethodState or any cursor update request.
//! No CursorAnchorInfo result or layout/geometry snapshot is fabricated here.
/// Original CursorAnchorInfo builder fields, before any cursor update is requested.
#[allow(dead_code)]
pub struct Builder {
    selection_start: i32, selection_end: i32,
    composing_start: i32,
    composing_text: Option<crate::native_spannable::TextRef>,
    insertion_flags: i32,
    insertion_horizontal: f32, insertion_top: f32,
    insertion_baseline: f32, insertion_bottom: f32,
    character_bounds: Option<native_application_abi::SharedReference>,
    editor_bounds: Option<native_application_abi::SharedReference>,
    matrix: Option<[f32; 9]>, matrix_initialized: bool,
    text_appearance: Option<native_application_abi::SharedReference>,
    visible_line_bounds: [f32; 16], visible_line_bounds_count: i32,
}
impl Builder {
    /// Constructs the original unset selections, nullable fields and NaN insertion coordinates.
    pub fn new() -> Self {
        Self { selection_start: -1, selection_end: -1, composing_start: -1,
            composing_text: None, insertion_flags: 0, insertion_horizontal: f32::NAN,
            insertion_top: f32::NAN, insertion_baseline: f32::NAN,
            insertion_bottom: f32::NAN, character_bounds: None, editor_bounds: None,
            matrix: None, matrix_initialized: false, text_appearance: None,
            visible_line_bounds: [0.0; 16], visible_line_bounds_count: 0 }
    }
}
impl Default for Builder { fn default() -> Self { Self::new() } }
