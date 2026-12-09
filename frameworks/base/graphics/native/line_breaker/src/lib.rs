// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/text/LineBreaker.java
// Copyright (C) 2018 The Android Open Source Project

//! Original android.graphics.text.LineBreaker: mature Minikin builder/result responsibility.
//! Parameters retain the same mutable fixed-length arrays and are borrowed only for the call.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_measured_text::MeasuredText;
use std::{ffi::c_void, ops::{Deref, DerefMut}, ptr, sync::{Arc, Mutex, MutexGuard}};

/// Original mutable int[] language carrier, aliased by Builder.setIndents.
pub type Indents = Arc<IndentArray>;
/// Original nullable float[] tab-stop array, not copied by ParagraphConstraints.
pub type TabStops = Arc<TabStopArray>;

/// Scoped read-only primitive array elements; the array length cannot be replaced.
pub struct Elements<'a, T>(MutexGuard<'a, Box<[T]>>);
impl<T> Deref for Elements<'_, T> {
    type Target = [T];
    fn deref(&self) -> &Self::Target { &self.0 }
}
/// Scoped writable primitive array elements, not mutable ownership of the array storage.
pub struct ElementsMut<'a, T>(MutexGuard<'a, Box<[T]>>);
impl<T> Deref for ElementsMut<'_, T> {
    type Target = [T];
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl<T> DerefMut for ElementsMut<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}
macro_rules! primitive_array {
    ($name:ident, $element:ty) => {
        /// Same original fixed-length primitive array, folded to language-owned element storage.
        pub struct $name { elements: Mutex<Box<[$element]>> }
        impl $name {
            /// Adopts one actual primitive array without a snapshot or second array allocation.
            /// # Safety
            /// Element count represents the original Android array's nonnegative i32 length.
            pub unsafe fn from_owned_elements(elements: Box<[$element]>) -> Arc<Self> {
                Arc::new(Self { elements: Mutex::new(elements) })
            }
            /// Original same-array element view, with no permission to resize it.
            pub fn elements(&self) -> Elements<'_, $element> {
                Elements(self.elements.lock().unwrap_or_else(|e| e.into_inner()))
            }
            /// Writable elements retain the original array identity and fixed length.
            pub fn elements_mut(&self) -> ElementsMut<'_, $element> {
                ElementsMut(self.elements.lock().unwrap_or_else(|e| e.into_inner()))
            }
        }
    };
}
primitive_array!(IndentArray, i32);
primitive_array!(TabStopArray, f32);

/// Synchronous Rust/C++ parameters replacing the original JNI primitive/array arguments.
#[repr(C)]
struct NativeLineBreakParams {
    first_width: f32,
    first_line_count: i32,
    rest_width: f32,
    tab_stops: *const f32,
    tab_count: usize,
    default_tab_stop: f32,
    indents_offset: i32,
}
#[cfg(target_pointer_width = "64")]
const _: [(); 40] = [(); std::mem::size_of::<NativeLineBreakParams>()];
#[cfg(target_pointer_width = "32")]
const _: [(); 28] = [(); std::mem::size_of::<NativeLineBreakParams>()];

extern "C" {
    fn native_hwui_line_breaker_create(strategy: i32, hyphenation: i32, justified: bool,
        indents: *const i32, count: usize) -> *mut c_void;
    fn native_hwui_line_breaker_release(breaker: *mut c_void);
    fn native_hwui_line_breaker_compute(breaker: *mut c_void, chars: *const u16,
        length: usize, measured: *const c_void, constraints: *const NativeLineBreakParams) -> *mut c_void;
    fn native_hwui_line_breaker_line_count(result: *const c_void) -> i32;
    fn native_hwui_line_breaker_line_offset(result: *const c_void, index: i32) -> i32;
    fn native_hwui_line_breaker_line_width(result: *const c_void, index: i32) -> f32;
    fn native_hwui_line_breaker_line_ascent(result: *const c_void, index: i32) -> f32;
    fn native_hwui_line_breaker_line_descent(result: *const c_void, index: i32) -> f32;
    fn native_hwui_line_breaker_line_flags(result: *const c_void, index: i32) -> i32;
    fn native_hwui_line_breaker_result_release(result: *mut c_void);
}

/// Original reusable LineBreaker.Builder, including its constructor defaults.
#[derive(Default)]
pub struct Builder {
    strategy: i32,
    hyphenation: i32,
    justification: i32,
    indents: Option<Indents>,
}
impl Builder {
    /// Original simple/no-hyphen/no-justification/no-indents Builder.
    pub fn new() -> Self { Self::default() }
    /// Original field assignment; annotated enums do not introduce runtime validation.
    pub fn set_break_strategy(&mut self, strategy: i32) -> &mut Self {
        self.strategy = strategy;
        self
    }
    /// Original field assignment for Minikin's hyphenation frequency.
    pub fn set_hyphenation_frequency(&mut self, frequency: i32) -> &mut Self {
        self.hyphenation = frequency;
        self
    }
    /// Original justification field; only INTER_WORD == 1 becomes native true.
    pub fn set_justification_mode(&mut self, mode: i32) -> &mut Self {
        self.justification = mode;
        self
    }
    /// Original same-array assignment, with no cloning of its element values.
    pub fn set_indents(&mut self, indents: Option<Indents>) -> &mut Self {
        self.indents = indents;
        self
    }
    /// Original repeatable build. Native constructor snapshots indents at this point.
    pub fn build(&self) -> Result<LineBreaker, CallbackFailure> {
        let indents = self.indents.as_ref().map(|indents|
            indents.elements());
        let native = unsafe { native_hwui_line_breaker_create(self.strategy, self.hyphenation,
            self.justification == 1, indents.as_ref().map_or(ptr::null(), |values| values.as_ptr()),
            indents.as_ref().map_or(0, |values| values.len())) };
        if native.is_null() { return Err(null_native()); }
        Ok(LineBreaker { native })
    }
}

/// Original mutable paragraph constraints; all five Java field defaults are zero/null.
#[derive(Default)]
pub struct ParagraphConstraints {
    width: f32,
    first_width: f32,
    first_line_count: i32,
    tab_stops: Option<TabStops>,
    default_tab: f32,
}
impl ParagraphConstraints {
    /// Original empty constructor.
    pub fn new() -> Self { Self::default() }
    /// Original rest-line width assignment, without extra numeric validation.
    pub fn set_width(&mut self, width: f32) { self.width = width; }
    /// Original two-field first-line indent assignment.
    pub fn set_indent(&mut self, width: f32, line_count: i32) {
        self.first_width = width;
        self.first_line_count = line_count;
    }
    /// Original tab-stop array alias followed by default tab width assignment.
    pub fn set_tab_stops(&mut self, stops: Option<TabStops>, default: f32) {
        self.tab_stops = stops;
        self.default_tab = default;
    }
    /// Original rest-line width field.
    pub fn width(&self) -> f32 { self.width }
    /// Original first-line width field.
    pub fn first_width(&self) -> f32 { self.first_width }
    /// Original first-line count field.
    pub fn first_line_count(&self) -> i32 { self.first_line_count }
    /// Original same nullable tab-stop array reference.
    pub fn tab_stops(&self) -> Option<TabStops> { self.tab_stops.clone() }
    /// Original default tab-stop field.
    pub fn default_tab_stop(&self) -> f32 { self.default_tab }
}

/// Original native StaticLayoutNative object, released by its one Native allocation owner.
pub struct LineBreaker { native: *mut c_void }
// Original builder configuration is immutable after construction; computeBreaks is const.
unsafe impl Send for LineBreaker {}
unsafe impl Sync for LineBreaker {}
impl Drop for LineBreaker {
    fn drop(&mut self) { unsafe { native_hwui_line_breaker_release(self.native) }; }
}
impl LineBreaker {
    /// Original measured-text/constraints null dereference order and actual same-array borrow.
    pub fn compute_line_breaks(&self, measured: Option<&MeasuredText>,
        constraints: Option<&ParagraphConstraints>, line_number: i32)
        -> Result<LineBreakResult, CallbackFailure> {
        let measured = measured.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let chars = measured.chars();
        let chars = chars.elements();
        let constraints = constraints.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let tabs = constraints.tab_stops.as_ref().map(|tabs|
            tabs.elements());
        let arguments = NativeLineBreakParams {
            first_width: constraints.first_width,
            first_line_count: constraints.first_line_count,
            rest_width: constraints.width,
            tab_stops: tabs.as_ref().map_or(ptr::null(), |tabs| tabs.as_ptr()),
            tab_count: tabs.as_ref().map_or(0, |tabs| tabs.len()),
            default_tab_stop: constraints.default_tab,
            indents_offset: line_number,
        };
        let native = unsafe { native_hwui_line_breaker_compute(self.native, chars.as_ptr(),
            chars.len(), measured.native_handle(), &arguments) };
        if native.is_null() { return Err(null_native()); }
        Ok(LineBreakResult { native })
    }
}

/// Original LineBreaker.Result's independent native arrays, not a borrowed Builder result.
pub struct LineBreakResult { native: *mut c_void }
// Mature LineBreakResult fields are immutable; all getters only synchronously read them.
unsafe impl Send for LineBreakResult {}
unsafe impl Sync for LineBreakResult {}
impl Drop for LineBreakResult {
    fn drop(&mut self) { unsafe { native_hwui_line_breaker_result_release(self.native) }; }
}
impl LineBreakResult {
    /// Original line count, before any line-indexed access.
    pub fn line_count(&self) -> i32 { unsafe { native_hwui_line_breaker_line_count(self.native) } }
    /// Original native offset getter. Java has no index check beyond its range annotation.
    /// # Safety
    /// Index is a valid line in this live result; it is not checked by the mature C++ owner.
    pub unsafe fn line_offset(&self, index: i32) -> i32 {
        native_hwui_line_breaker_line_offset(self.native, index)
    }
    /// Original native line width getter.
    /// # Safety
    /// Index is in this result's actual line range.
    pub unsafe fn line_width(&self, index: i32) -> f32 {
        native_hwui_line_breaker_line_width(self.native, index)
    }
    /// Original native ascent getter.
    /// # Safety
    /// Index is in this result's actual line range.
    pub unsafe fn line_ascent(&self, index: i32) -> f32 {
        native_hwui_line_breaker_line_ascent(self.native, index)
    }
    /// Original native descent getter.
    /// # Safety
    /// Index is in this result's actual line range.
    pub unsafe fn line_descent(&self, index: i32) -> f32 {
        native_hwui_line_breaker_line_descent(self.native, index)
    }
    /// Original TAB_MASK bit, independent of the hyphen edits.
    /// # Safety
    /// Index is in this result's actual line range.
    pub unsafe fn has_line_tab(&self, index: i32) -> bool {
        native_hwui_line_breaker_line_flags(self.native, index) & 0x2000_0000 != 0
    }
    /// Original START_HYPHEN_MASK/SHIFT decoding.
    /// # Safety
    /// Index is in this result's actual line range.
    pub unsafe fn start_hyphen_edit(&self, index: i32) -> i32 {
        (native_hwui_line_breaker_line_flags(self.native, index) & 0x18) >> 3
    }
    /// Original END_HYPHEN_MASK decoding.
    /// # Safety
    /// Index is in this result's actual line range.
    pub unsafe fn end_hyphen_edit(&self, index: i32) -> i32 {
        native_hwui_line_breaker_line_flags(self.native, index) & 7
    }
}
fn null_native() -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&"nativePtr is null".to_utf16_vec()))
}
