// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/text/MeasuredText.java
// Copyright (C) 2010 The Android Open Source Project

//! Original android.graphics.text.MeasuredText and its Builder over mature Minikin.
//! Character storage is the same fixed-length array allocation, including getChars aliases.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_measured_text;
#[cfg(not(native_framework_libcore))]
extern crate native_line_break_config;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_graphics_paint::{borrow_native, font_metrics_int, FontMetricsInt, Paint};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ops::{Deref, DerefMut}, ptr, sync::{Arc, Mutex, MutexGuard}};

/// The original char[] language carrier; length cannot be changed through its element view.
pub struct CharArray { elements: Arc<Mutex<Box<[u16]>>> }
impl CharArray {
    /// Adopts the same fixed-length array issued by the original paragraph/SDK producer.
    /// # Safety
    /// Element count represents the original Android array's nonnegative i32 length.
    pub unsafe fn from_owned_elements(elements: Box<[u16]>) -> Arc<Self> {
        Arc::new(Self { elements: Arc::new(Mutex::new(elements)) })
    }
    /// Read-only synchronous element borrow; no caller can replace or resize the array.
    pub fn elements(&self) -> CharArrayRead<'_> {
        CharArrayRead(self.elements.lock().unwrap_or_else(|e| e.into_inner()))
    }
    /// Original mutable elements, with the same allocation and fixed array length.
    pub fn elements_mut(&self) -> CharArrayWrite<'_> {
        CharArrayWrite(self.elements.lock().unwrap_or_else(|e| e.into_inner()))
    }
    /// SAME original fixed array for a virtual TextUtils.getChars destination.
    /// This owner-local language borrow does not create/copy an Android object.
    /// # Safety
    /// The caller may mutate elements only. It must not replace the Box or resize
    /// storage, and no element guard may span a virtual source callback.
    pub unsafe fn shared_elements(&self) -> Arc<Mutex<Box<[u16]>>> { self.elements.clone() }
}
/// Scoped read-only element view, not ownership of the fixed array storage.
pub struct CharArrayRead<'a>(MutexGuard<'a, Box<[u16]>>);
impl Deref for CharArrayRead<'_> {
    type Target = [u16];
    fn deref(&self) -> &Self::Target { &self.0 }
}
/// Scoped writable element view; mutable dereference cannot replace the Box or array length.
pub struct CharArrayWrite<'a>(MutexGuard<'a, Box<[u16]>>);
impl Deref for CharArrayWrite<'_> {
    type Target = [u16];
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl DerefMut for CharArrayWrite<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}

extern "C" {
    fn native_hwui_measured_text_builder_create() -> *mut c_void;
    fn native_hwui_measured_text_builder_add_style(builder: *mut c_void, paint: *mut c_void,
        line_break_style: i32, line_break_word_style: i32, start: i32, end: i32, rtl: bool);
    fn native_hwui_measured_text_builder_add_replacement(builder: *mut c_void,
        paint: *mut c_void, start: i32, end: i32, width: f32);
    fn native_hwui_measured_text_builder_build(builder: *mut c_void, hint: *mut c_void,
        text: *const u16, length: usize, hyphenation: bool, layout: bool, fast: bool) -> *mut c_void;
    fn native_hwui_measured_text_builder_release(builder: *mut c_void);
    fn native_hwui_measured_text_get_width(text: *const c_void, start: i32, end: i32) -> f32;
    fn native_hwui_measured_text_get_char_width(text: *const c_void, offset: i32) -> f32;
    fn native_hwui_measured_text_get_bounds(text: *const c_void, chars: *const u16,
        length: usize, start: i32, end: i32, bounds: *mut i32);
    fn native_hwui_measured_text_get_extent(text: *const c_void, chars: *const u16,
        length: usize, start: i32, end: i32) -> i64;
    fn native_hwui_measured_text_get_memory_usage(text: *const c_void) -> i32;
    fn native_hwui_measured_text_release(text: *mut c_void);
}

/// Same measured paragraph: native immutable runs, same char array and original metric extrema.
pub struct MeasuredText {
    native: *mut c_void,
    chars: Arc<CharArray>,
    compute_hyphenation: bool,
    compute_layout: bool,
    top: i32,
    bottom: i32,
}
// Minikin's built MeasuredText is immutable. Only the original shared char array
// can change, and every actual native borrower pins that same array's element view.
unsafe impl Send for MeasuredText {}
unsafe impl Sync for MeasuredText {}

impl Drop for MeasuredText {
    fn drop(&mut self) { unsafe { native_hwui_measured_text_release(self.native) }; }
}
impl crate::native_canvas::CanvasMeasuredText for MeasuredText {
    fn with_characters(&self,
        draw: &mut dyn FnMut(&[u16]) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        // Use the same array as getChars. Measurement and drawing both lock
        // primitive arrays before Paint; Shader preparation runs no APP code.
        let characters = self.chars();
        let elements = characters.elements();
        let result = draw(&elements);
        // JNI releases its array elements before returning pending failures;
        // the caller's error/source readout likewise runs after this release.
        drop(elements);
        result
    }
    unsafe fn native_measured_text(&self) -> *mut c_void { self.native }
}
impl MeasuredText {
    /// Original getChars, returning the same array rather than a text snapshot.
    pub fn chars(&self) -> Arc<CharArray> { self.chars.clone() }
    /// Original getNativePtr; borrowed only while this exact measured object remains alive.
    pub fn native_handle(&self) -> *const c_void { self.native }
    /// Original memory accounting of the mature measured paragraph, not Rust buffer size.
    pub fn memory_usage(&self) -> i32 {
        unsafe { native_hwui_measured_text_get_memory_usage(self.native) }
    }
    fn check_range(&self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        let length = self.chars.elements().len() as i32;
        if start < 0 || start > length {
            return Err(formatted_argument("start(%d) must be 0 <= start <= %d", &[start, length])?);
        }
        if end < 0 || end > length {
            return Err(formatted_argument("end(%d) must be 0 <= end <= %d", &[end, length])?);
        }
        if start > end {
            return Err(formatted_argument("start(%d) is larger than end(%d)", &[start, end])?);
        }
        Ok(())
    }
    /// Original range width with start/end/order checks at their original points.
    pub fn width(&self, start: i32, end: i32) -> Result<f32, CallbackFailure> {
        self.check_range(start, end)?;
        Ok(unsafe { native_hwui_measured_text_get_width(self.native, start, end) })
    }
    /// Original bounds: range checks precede the nullable output check, then native writes.
    pub fn bounds(&self, start: i32, end: i32, output: Option<&mut [i32; 4]>)
        -> Result<(), CallbackFailure> {
        self.check_range(start, end)?;
        let output = output.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let chars = self.chars.elements();
        unsafe { native_hwui_measured_text_get_bounds(self.native, chars.as_ptr(), chars.len(),
            start, end, output.as_mut_ptr()) };
        Ok(())
    }
    /// Original extent writes only ascent/descent/top/bottom, preserving output.leading.
    pub fn font_metrics(&self, start: i32, end: i32, output: Option<&mut FontMetricsInt>)
        -> Result<(), CallbackFailure> {
        self.check_range(start, end)?;
        let output = output.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let chars = self.chars.elements();
        let packed = unsafe { native_hwui_measured_text_get_extent(self.native, chars.as_ptr(),
            chars.len(), start, end) };
        output.ascent = (packed >> 32) as i32;
        output.descent = packed as i32;
        output.top = output.ascent.min(self.top);
        output.bottom = output.descent.max(self.bottom);
        Ok(())
    }
    /// Original getCharWidthAt, including its baseline formatted validation message.
    pub fn char_width(&self, offset: i32) -> Result<f32, CallbackFailure> {
        let length = self.chars.elements().len() as i32;
        if offset < 0 || offset >= length {
            // Keep the original malformed two-specifier/one-argument template.
            // String.format itself throws MissingFormatArgumentException before
            // Preconditions can construct the IllegalArgumentException.
            let pattern = format!("offset(%d) is larger than text length %d{offset}");
            return Err(formatted_argument(&pattern, &[length])?);
        }
        Ok(unsafe { native_hwui_measured_text_get_char_width(self.native, offset) })
    }
}

/// Original Builder; pre-build validation failures leave the same builder reusable.
pub struct Builder {
    native: *mut c_void,
    text: Arc<CharArray>,
    compute_hyphenation: bool,
    compute_layout: bool,
    fast_hyphenation: bool,
    current_offset: i32,
    hint: Option<Arc<MeasuredText>>,
    top: i32,
    bottom: i32,
}
// A Builder can move between Android callers; mutable access remains exclusive.
unsafe impl Send for Builder {}
impl Drop for Builder {
    fn drop(&mut self) {
        if !self.native.is_null() { unsafe { native_hwui_measured_text_builder_release(self.native) }; }
    }
}
impl Builder {
    /// Original char[] constructor. The fixed-array carrier is issued with Android's i32 length.
    pub fn new(text: Option<Arc<CharArray>>) -> Result<Self, CallbackFailure> {
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let native = unsafe { native_hwui_measured_text_builder_create() };
        Ok(Self { native, text, compute_hyphenation: false, compute_layout: true,
            fast_hyphenation: false, current_offset: 0, hint: None, top: 0, bottom: 0 })
    }
    /// Original hint constructor: creates the native builder before testing computeLayout.
    pub fn from_hint(hint: Option<Arc<MeasuredText>>) -> Result<Self, CallbackFailure> {
        let hint = hint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut builder = Self::new(Some(hint.chars()))?;
        if !hint.compute_layout {
            return Err(argument("The input MeasuredText must not be created with setComputeLayout(false).".into()));
        }
        builder.compute_hyphenation = hint.compute_hyphenation;
        builder.compute_layout = hint.compute_layout;
        builder.hint = Some(hint);
        Ok(builder)
    }
    /// Original appendStyleRun: Paint check precedes length/range; offset commits before metrics.
    /// # Safety
    /// Native builder is live and original run counts do not overflow the i32 array domain.
    pub unsafe fn append_style(&mut self, paint: Option<&mut Paint>, line_break: Option<&crate::native_line_break_config::LineBreakConfig>,
        length: i32, rtl: bool) -> Result<&mut Self, CallbackFailure> {
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if length <= 0 { return Err(argument("length can not be negative".into())); }
        let end = self.current_offset.wrapping_add(length);
        if end > self.text.elements().len() as i32 {
            return Err(argument("Style exceeds the text length".into()));
        }
        let line_break = line_break.map_or([0, 0], |config|
            [config.line_break_style(), config.line_break_word_style()]);
        {
            let native_paint = unsafe { borrow_native(paint.as_borrowed_native_handle()) }?;
            unsafe { native_hwui_measured_text_builder_add_style(self.native, native_paint.as_ptr().cast_mut(),
                line_break[0], line_break[1], self.current_offset, end, rtl) };
        }
        self.current_offset = end;
        // Font metrics acquire the same Paint independently after HWUI capture.
        let metrics = unsafe { font_metrics_int(paint.as_native_handle(), None) };
        self.top = self.top.min(metrics.top);
        self.bottom = self.bottom.max(metrics.bottom);
        Ok(self)
    }
    /// Original replacement run: length/range checks precede Paint dereference and native getter.
    /// # Safety
    /// Native builder is live and original run counts do not overflow the i32 array domain.
    pub unsafe fn append_replacement(&mut self, paint: Option<&mut Paint>, length: i32, width: f32)
        -> Result<&mut Self, CallbackFailure> {
        if length <= 0 { return Err(argument("length can not be negative".into())); }
        let end = self.current_offset.wrapping_add(length);
        if end > self.text.elements().len() as i32 {
            return Err(argument("Replacement exceeds the text length".into()));
        }
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let native_paint = unsafe { borrow_native(paint.as_borrowed_native_handle()) }?;
        unsafe { native_hwui_measured_text_builder_add_replacement(self.native, native_paint.as_ptr().cast_mut(),
            self.current_offset, end, width) };
        self.current_offset = end;
        Ok(self)
    }
    /// Original boolean hyphenation overload delegates to modes NONE/NORMAL.
    pub fn set_compute_hyphenation(&mut self, value: bool) -> &mut Self {
        self.set_hyphenation_mode(i32::from(value))
    }
    /// Original mode setting: unknown values log, then reset both booleans instead of throwing.
    pub fn set_hyphenation_mode(&mut self, mode: i32) -> &mut Self {
        match mode {
            0 => { self.compute_hyphenation = false; self.fast_hyphenation = false; }
            1 => { self.compute_hyphenation = true; self.fast_hyphenation = false; }
            2 => { self.compute_hyphenation = true; self.fast_hyphenation = true; }
            _ => {
                crate::native_log_output::error(crate::native_log_output::MAIN, "MeasuredText",
                    &format!("Unknown hyphenation mode: {mode}"));
                self.compute_hyphenation = false;
                self.fast_hyphenation = false;
            }
        }
        self
    }
    /// Original layout flag, independent of the inherited hint configuration.
    pub fn set_compute_layout(&mut self, value: bool) -> &mut Self {
        self.compute_layout = value;
        self
    }
    /// Original build: validation outside finally; entered build always frees/zeros the builder.
    pub fn build(&mut self) -> Result<Arc<MeasuredText>, CallbackFailure> {
        if self.native.is_null() {
            return Err(state("Builder can not be reused."));
        }
        if self.current_offset != self.text.elements().len() as i32 {
            return Err(state("Style info has not been provided for all text."));
        }
        if self.hint.as_ref().map_or(false, |hint| hint.compute_hyphenation != self.compute_hyphenation) {
            return Err(argument("The hyphenation configuration is different from given hint MeasuredText".into()));
        }
        let text = self.text.elements();
        let native = unsafe { native_hwui_measured_text_builder_build(self.native,
            self.hint.as_ref().map_or(ptr::null_mut(), |hint| hint.native_handle().cast_mut()),
            text.as_ptr(), text.len(), self.compute_hyphenation, self.compute_layout,
            self.fast_hyphenation) };
        drop(text);
        let result = if native.is_null() { Err(argument("nativePtr is null".into())) } else {
            Ok(Arc::new(MeasuredText { native, chars: self.text.clone(),
                compute_hyphenation: self.compute_hyphenation, compute_layout: self.compute_layout,
                top: self.top, bottom: self.bottom }))
        };
        unsafe { native_hwui_measured_text_builder_release(self.native) };
        self.native = ptr::null_mut();
        result
    }
}
fn argument(message: String) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn formatted_argument(pattern: &str, arguments: &[i32]) -> Result<CallbackFailure, CallbackFailure> {
    let pattern = pattern.to_utf16_vec();
    let arguments = arguments.iter().map(|argument| Some(*argument)).collect::<Vec<_>>();
    let formatted = native_core_oj::native_formatter_string_argument::format_default_integers(
        &pattern, &arguments)?;
    Ok(native_throwable_sdk::illegal_argument_message(Some(&formatted)))
}
fn state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}
