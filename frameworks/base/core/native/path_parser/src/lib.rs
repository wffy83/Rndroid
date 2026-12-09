// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/PathParser.java
//   Copyright (C) 2014 The Android Open Source Project
// frameworks/base/libs/hwui/jni/android_util_PathParser.cpp
//   Copyright (C) 2015 The Android Open Source Project

//! Complete android.util.PathParser.java facade over the original shared HWUI owner.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_path_parser;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_path;

use std::ffi::{c_char, c_void, CString};
use std::ptr::NonNull;

type ErrorCallback = unsafe extern "C" fn(*mut c_void, *const c_char, usize);

extern "C" {
    fn native_hwui_path_data_empty() -> *mut c_void;
    fn native_hwui_path_data_parse(text: *const c_char, length: usize,
        context: *mut c_void, error: ErrorCallback) -> *mut c_void;
    fn native_hwui_path_data_copy(data: *const c_void) -> *mut c_void;
    fn native_hwui_path_data_destroy(data: *mut c_void);
    fn native_hwui_path_parse_string(path: *mut c_void, text: *const c_char, length: usize,
        context: *mut c_void, error: ErrorCallback) -> bool;
    fn native_hwui_path_from_data(path: *mut c_void, data: *const c_void);
    fn native_hwui_path_data_can_morph(from: *const c_void, to: *const c_void) -> bool;
    fn native_hwui_path_data_set(out: *mut c_void, source: *const c_void);
    fn native_hwui_path_data_interpolate(out: *mut c_void, from: *const c_void,
        to: *const c_void, fraction: f32) -> bool;
}

/// Original static LOGTAG; no Java Class/simple-name machinery is retained.
pub const LOG_TAG: &str = "PathParser";

/// Typed outcomes at the original PathParser failure points.
#[derive(Debug)]
pub enum PathParserError {
    /// Original IllegalArgumentException, including the parser's modified UTF-8 message.
    InvalidArgument(Vec<u16>),
    /// PathData(String) dereferences the input before entering native parsing.
    NullPointer,
    /// A native allocator did not produce its required allocation.
    NativeAllocation(&'static str),
}
impl std::fmt::Display for PathParserError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidArgument(message) => out.write_str(&String::from_utf16_lossy(message)),
            Self::NullPointer => out.write_str("null PathData string"),
            Self::NativeAllocation(message) => out.write_str(message),
        }
    }
}
impl std::error::Error for PathParserError {}
impl PathParserError {
    /// Converts at an existing Android callback/API boundary; ordinary calls stay typed.
    pub fn into_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::InvalidArgument(message) =>
                native_throwable_sdk::illegal_argument_message(Some(&message)),
            Self::NullPointer => native_throwable_sdk::null_pointer_failure(),
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

/// Original String overload: null is rejected before constructing a Path; parse failure
/// retires that same temporary Path after the original C++ call returns.
pub fn create_path_from_path_data(text: Option<&[u16]>)
    -> Result<crate::native_graphics_path::Path, PathParserError> {
    let text = text.ok_or_else(|| PathParserError::InvalidArgument(
        "Path string can not be null.".encode_utf16().collect()))?;
    let mut path = crate::native_graphics_path::Path::new()
        .map_err(|_| PathParserError::NativeAllocation("HWUI Path allocation failed"))?;
    let native = parser_string(text);
    let mut message = Vec::<u16>::new();
    // SAFETY: live unique SkPath, NUL-terminated input and writable output; no retained borrow.
    if unsafe { native_hwui_path_parse_string(path.as_native_handle(), native.as_ptr(),
        text.len(), (&mut message as *mut Vec<u16>).cast(), read_parse_error) } {
        Ok(path)
    } else {
        Err(PathParserError::InvalidArgument(message))
    }
}

/// Original Path/PathData overload: resets and fills the supplied SkPath, including
/// an empty PathData; it neither substitutes the Path nor keeps a reference to it.
pub fn create_path_from_data(out: &mut crate::native_graphics_path::Path, data: &PathData) {
    // SAFETY: both allocations stay live through the synchronous mature verbsToPath call.
    unsafe { native_hwui_path_from_data(out.as_native_handle(), data.0.as_ptr()); }
}

/// Original verb and per-verb arity comparison, independent of coordinate values.
pub fn can_morph(from: &PathData, to: &PathData) -> bool {
    unsafe { native_hwui_path_data_can_morph(from.0.as_ptr(), to.0.as_ptr()) }
}

/// Original interpolation, with no fraction clamping. A mismatch returns false and
/// leaves out unchanged. Any of the three objects may be the same original object.
pub fn interpolate_path_data(out: &PathData, from: &PathData, to: &PathData, fraction: f32) -> bool {
    // SAFETY: no Rust references into the foreign vectors exist. The original C++ operation
    // supports aliased objects and performs no callback/reentry; PathData is not Sync.
    unsafe { native_hwui_path_data_interpolate(out.0.as_ptr(), from.0.as_ptr(),
        to.0.as_ptr(), fraction) }
}

/// Android 14 GetStringUTFChars representation: modified UTF-8 for NUL and isolated
/// surrogates, but four-byte UTF-8 for a surrogate pair (the original ART extension).
/// Parser length remains the input UTF-16 count, never the encoded byte count.
pub fn parser_string(text: &[u16]) -> CString {
    // art/runtime/jni/jni_internal.cc GetUncompressedStringUTFChars and
    // art/libdexfile/dex/utf-inl.h ConvertUtf16ToUtf8<false, true, false>.
    let mut bytes = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let unit = text[i];
        match unit {
            1..=0x7f => bytes.push(unit as u8),
            0..=0x7ff => {
                bytes.push((0xc0 | (unit >> 6)) as u8);
                bytes.push((0x80 | (unit & 0x3f)) as u8);
            }
            0xd800..=0xdbff if i + 1 < text.len() && (0xdc00..=0xdfff).contains(&text[i + 1]) => {
                let scalar = 0x10000 + (((unit - 0xd800) as u32) << 10)
                    + (text[i + 1] - 0xdc00) as u32;
                bytes.push((0xf0 | (scalar >> 18)) as u8);
                bytes.push((0x80 | ((scalar >> 12) & 0x3f)) as u8);
                bytes.push((0x80 | ((scalar >> 6) & 0x3f)) as u8);
                bytes.push((0x80 | (scalar & 0x3f)) as u8);
                i += 1;
            }
            _ => {
                bytes.push((0xe0 | (unit >> 12)) as u8);
                bytes.push((0x80 | ((unit >> 6) & 0x3f)) as u8);
                bytes.push((0x80 | (unit & 0x3f)) as u8);
            }
        }
        i += 1;
    }
    // Construction invariant: U+0000 was encoded C0 80, every other byte is nonzero.
    CString::new(bytes).expect("modified UTF-8 contains no zero byte")
}

// ABI-INTEROP: parseStringForPath, createPathDataFromStringPath
unsafe extern "C" fn read_parse_error(context: *mut c_void, text: *const c_char, length: usize) {
    // The original C++ ParseResult owns the bytes through this synchronous callback. This
    // caller-owned Vec receives an independent message; no native error allocation/lease.
    let message = &mut *context.cast::<Vec<u16>>();
    // Exact Android 14 NewStringUTF conversion, including its deliberately permissive
    // continuation handling and '?' for a truncated terminal sequence. Source:
    // art/runtime/jni/platform_string.h VisitUtf8Chars/DecodeModifiedUtf8Character,
    // jni_internal.cc NewStringUTFVisitor. No ART runtime or string object is retained.
    let bytes = std::slice::from_raw_parts(text.cast::<u8>(), length);
    message.reserve(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let a = bytes[i];
        let count = if a & 0x80 == 0 { 1 } else if a & 0x20 == 0 { 2 }
            else if a & 0x10 == 0 { 3 } else { 4 };
        if bytes.len() - i < count {
            message.push(b'?' as u16);
            break;
        }
        match count {
            1 => message.push(a as u16),
            2 => message.push(((a & 0x1f) as u16) << 6 | (bytes[i + 1] & 0x3f) as u16),
            3 => message.push(((a & 0x0f) as u16) << 12 | ((bytes[i + 1] & 0x3f) as u16) << 6
                | (bytes[i + 2] & 0x3f) as u16),
            _ => {
                let scalar = ((a & 0x0f) as u32) << 18 | ((bytes[i + 1] & 0x3f) as u32) << 12
                    | ((bytes[i + 2] & 0x3f) as u32) << 6 | (bytes[i + 3] & 0x3f) as u32;
                let bits = scalar.wrapping_sub(0x10000);
                message.push(0xd800 | ((bits >> 10) & 0x3ff) as u16);
                message.push(0xdc00 | (bits & 0x3ff) as u16);
            }
        }
        i += count;
    }
}

/// One original HWUI PathData; it owns no SkPath, staging node, or parser cache.
///
/// Holding table:
/// - `0` -> original C++ PathData / member / owned verbs, verbSizes and points /
///   last legitimate Rust holder calls the original delete exactly once.
/// - `native_ptr()` -> the same allocation / synchronous borrow / original C++ consumer /
///   ends before this PathData is dropped; it never transfers or extends ownership.
///
/// Local lifetime difference: Java finalize/GC scheduling becomes deterministic Drop at
/// the last owner boundary (VectorDrawable VPath retirement/copy, or an independent caller).
/// No finalizer thread or implicit retention of a VPath/tree is retained. Deep copies remain
/// independent. Mutation through shared references is limited to synchronous foreign-vector
/// operations with no Rust references into their contents, preserving Java's self-alias cases.
#[derive(Debug)]
pub struct PathData(NonNull<c_void>);
// SAFETY: sole allocation owner; numeric vectors have no thread affinity. Shared mutation
// is never concurrent: NonNull prevents Sync, and Send does not allow moving a borrowed owner.
unsafe impl Send for PathData {}
impl PathData {
    /// Original empty constructor; an empty data object is valid, unlike an empty string.
    pub fn new() -> Result<Self, PathParserError> {
        NonNull::new(unsafe { native_hwui_path_data_empty() }).map(Self)
            .ok_or(PathParserError::NativeAllocation("PathData allocation failed"))
    }
    /// Original String constructor. Failure releases partially parsed data in the C++ owner;
    /// the original native IllegalArgumentException takes precedence over Java's zero fallback.
    pub fn parse(text: Option<&[u16]>) -> Result<Self, PathParserError> {
        let text = text.ok_or(PathParserError::NullPointer)?;
        let native = parser_string(text);
        let mut message = Vec::<u16>::new();
        let data = unsafe { native_hwui_path_data_parse(native.as_ptr(), text.len(),
            (&mut message as *mut Vec<u16>).cast(), read_parse_error) };
        NonNull::new(data).map(Self).ok_or(PathParserError::InvalidArgument(message))
    }
    /// Original copy constructor; all three native vectors are copied independently.
    pub fn copied(&self) -> Result<Self, PathParserError> {
        NonNull::new(unsafe { native_hwui_path_data_copy(self.0.as_ptr()) }).map(Self)
            .ok_or(PathParserError::NativeAllocation("PathData copy allocation failed"))
    }
    /// Original getNativePtr, borrowed only. Dereferencing or retaining it requires the
    /// caller to keep this exact owner live and obey its exclusive native access boundary.
    pub fn native_ptr(&self) -> *const c_void { self.0.as_ptr() }
    /// Original assignment does not enforce canMorph; self-assignment is legal.
    pub fn set_path_data(&self, source: &Self) {
        unsafe { native_hwui_path_data_set(self.0.as_ptr(), source.0.as_ptr()); }
    }
}
impl Drop for PathData {
    fn drop(&mut self) {
        unsafe { native_hwui_path_data_destroy(self.0.as_ptr()) };
    }
}
