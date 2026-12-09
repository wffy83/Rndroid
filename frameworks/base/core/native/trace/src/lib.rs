// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Trace.java
//   Copyright (C) 2012 The Android Open Source Project
// frameworks/base/core/jni/android_os_Trace.cpp
//   Copyright (C) 2012 The Android Open Source Project

//! android.os.Trace native string projection over the original shared libcutils owner.
//! The complete Java class/API owner is owner.rs; no tracing state is copied here.
#![allow(missing_docs)]
use std::ffi::c_char;
pub const TAG_POWER: u64 = 1 << 17;
pub const TAG_NETWORK: u64 = 1 << 21;
pub const TAG_VIBRATOR: u64 = 1 << 23;
pub const TAG_ACTIVITY_MANAGER: u64 = 1 << 6;
pub const TRACE_TAG_NEVER: u64 = 0;
pub const TRACE_TAG_ALWAYS: u64 = 1;
pub const TRACE_TAG_GRAPHICS: u64 = 1 << 1;
pub const TRACE_TAG_INPUT: u64 = 1 << 2;
pub const TRACE_TAG_VIEW: u64 = 1 << 3;
pub const TRACE_TAG_WEBVIEW: u64 = 1 << 4;
pub const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
pub const TRACE_TAG_ACTIVITY_MANAGER: u64 = TAG_ACTIVITY_MANAGER;
pub const TRACE_TAG_SYNC_MANAGER: u64 = 1 << 7;
pub const TRACE_TAG_AUDIO: u64 = 1 << 8;
pub const TRACE_TAG_VIDEO: u64 = 1 << 9;
pub const TRACE_TAG_CAMERA: u64 = 1 << 10;
pub const TRACE_TAG_HAL: u64 = 1 << 11;
pub const TRACE_TAG_APP: u64 = 1 << 12;
pub const TRACE_TAG_RESOURCES: u64 = 1 << 13;
pub const TRACE_TAG_DALVIK: u64 = 1 << 14;
pub const TRACE_TAG_RS: u64 = 1 << 15;
pub const TRACE_TAG_BIONIC: u64 = 1 << 16;
pub const TRACE_TAG_POWER: u64 = TAG_POWER;
pub const TRACE_TAG_PACKAGE_MANAGER: u64 = 1 << 18;
pub const TRACE_TAG_SYSTEM_SERVER: u64 = 1 << 19;
pub const TRACE_TAG_DATABASE: u64 = 1 << 20;
pub const TRACE_TAG_NETWORK: u64 = TAG_NETWORK;
pub const TRACE_TAG_ADB: u64 = 1 << 22;
pub const TRACE_TAG_VIBRATOR: u64 = TAG_VIBRATOR;
pub const TRACE_TAG_AIDL: u64 = 1 << 24;
pub const TRACE_TAG_NNAPI: u64 = 1 << 25;
pub const TRACE_TAG_RRO: u64 = 1 << 26;
pub const TRACE_TAG_THERMAL: u64 = 1 << 27;
extern "C" {
    fn native_trace_is_tag_enabled(tag: u64) -> bool;
    fn native_trace_track_begin(tag: u64, track: *const c_char, name: *const c_char, cookie: i32);
    fn native_trace_track_end(tag: u64, track: *const c_char, cookie: i32);
    fn native_trace_begin(tag: u64, name: *const c_char);
    fn native_trace_end(tag: u64);
    fn native_trace_async_begin(tag: u64, name: *const c_char, cookie: i32);
    fn native_trace_async_end(tag: u64, name: *const c_char, cookie: i32);
    fn native_trace_instant(tag: u64, name: *const c_char);
    fn native_trace_instant_for_track(tag: u64, track: *const c_char, name: *const c_char);
    fn native_trace_counter(tag: u64, name: *const c_char, value: i64);
}

/// Original `Trace.isTagEnabled`, including a fresh read of the process-shared trace tags.
pub fn is_tag_enabled(tag: u64) -> bool {
    unsafe { native_trace_is_tag_enabled(tag) }
}

/// Original non-track `Trace.asyncTraceBegin`; name conversion and enabled-tag recheck occur
/// at this call, even if the caller checked the tag before constructing its trace state.
pub fn async_trace_begin(tag: u64, name: Option<&str>, cookie: i32) {
    if is_tag_enabled(tag) {
        with_name(name, |name| unsafe { native_trace_async_begin(tag, name, cookie); });
    }
}

/// Original non-track `Trace.asyncTraceEnd`, independently checking the current tag state.
pub fn async_trace_end(tag: u64, name: Option<&str>, cookie: i32) {
    if is_tag_enabled(tag) {
        with_name(name, |name| unsafe { native_trace_async_end(tag, name, cookie); });
    }
}

/// Original `Trace.instant`, used after a launch trace ends to describe its result.
pub fn instant(tag: u64, name: Option<&str>) {
    if is_tag_enabled(tag) {
        with_name(name, |name| unsafe { native_trace_instant(tag, name); });
    }
}

pub fn trace_counter(tag: u64, name: Option<&str>, value: i64) {
    if unsafe { native_trace_is_tag_enabled(tag) } {
        with_name(name, |name| unsafe { native_trace_counter(tag, name, value); });
    }
}

/// The same Trace.traceCounter overload with its original UTF-16 name. Window
/// titles can contain unpaired surrogates: they are not first converted to a
/// lossy Rust String, nor truncated before the original 1024-unit boundary.
pub fn trace_counter_utf16(tag: u64, name: Option<&[u16]>, value: i64) {
    if unsafe { native_trace_is_tag_enabled(tag) } {
        match name {
            Some(name) => with_units(name.iter().copied(), |name| unsafe {
                native_trace_counter(tag, name, value);
            }),
            None => with_name(None, |name| unsafe { native_trace_counter(tag, name, value); }),
        }
    }
}

/// Original Trace.traceBegin with the same raw UTF-16 window tag. Conversion
/// uses the original 1024-unit limit, surrogate treatment and delimiter cleanup.
pub fn trace_begin_utf16(tag: u64, name: Option<&[u16]>) {
    if unsafe { native_trace_is_tag_enabled(tag) } {
        trace_begin_enabled_utf16(tag, name);
    }
}
/// Original JNI entry after the Java caller already checked the tag. libcutils
/// still performs its own live check; this does not cache or force enabled tags.
pub fn trace_begin_enabled_utf16(tag: u64, name: Option<&[u16]>) {
    with_utf16(name, |name| unsafe { native_trace_begin(tag, name) });
}

pub fn trace_begin(tag: u64, name: Option<&str>) {
    if unsafe { native_trace_is_tag_enabled(tag) } {
        with_name(name, |name| unsafe { native_trace_begin(tag, name); });
    }
}
pub fn trace_end(tag: u64) {
    if unsafe { native_trace_is_tag_enabled(tag) } {
        unsafe { native_trace_end(tag); }
    }
}

// android_os_Trace.cpp withString: truncate to 1024 UTF-16 code units BEFORE conversion,
// replace LF and pipe, and use a zero-terminated 4097-byte temporary buffer. Android 14's
// GetStringUTFRegion uses four-byte pairs, modified NUL, and unreplaced unpaired surrogates
// (jni_internal.cc kUtfUse{ShortZero,4ByteSequence}/kUtfReplaceBadSurrogates). Even a valid Rust
// string can end in a lone high surrogate after the original UTF-16 truncation boundary.
fn with_name(name: Option<&str>, call: impl FnOnce(*const c_char)) {
    with_units(name.unwrap_or("(null)").encode_utf16(), call);
}

fn with_units(units: impl Iterator<Item = u16>, call: impl FnOnce(*const c_char)) {
    let mut buffer = [0u8; 4097];
    let mut length = 0;
    let mut units = units.take(1024).peekable();
    while let Some(unit) = units.next() {
        let mut value = u32::from(unit);
        if (0xd800..=0xdbff).contains(&unit) {
            if let Some(&low) = units.peek() {
                if (0xdc00..=0xdfff).contains(&low) {
                    units.next();
                    value = 0x10000 + ((value - 0xd800) << 10) + u32::from(low - 0xdc00);
                }
            }
        }
        if value == b'\n' as u32 || value == b'|' as u32 { value = b' ' as u32; }
        let mut put = |byte| { buffer[length] = byte; length += 1; };
        match value {
            1..=0x7f => put(value as u8),
            0 | 0x80..=0x7ff => { put(0xc0 | (value >> 6) as u8); put(0x80 | (value & 0x3f) as u8); },
            0x800..=0xffff => {
                put(0xe0 | (value >> 12) as u8); put(0x80 | ((value >> 6) & 0x3f) as u8);
                put(0x80 | (value & 0x3f) as u8);
            },
            _ => {
                put(0xf0 | (value >> 18) as u8); put(0x80 | ((value >> 12) & 0x3f) as u8);
                put(0x80 | ((value >> 6) & 0x3f) as u8); put(0x80 | (value & 0x3f) as u8);
            },
        }
    }
    call(buffer.as_ptr().cast());
}

pub fn async_trace_for_track_begin(tag: u64, track: Option<&str>, name: Option<&str>, cookie: i32) {
    if unsafe { native_trace_is_tag_enabled(tag) } {
        with_name(track, |track| with_name(name, |name| unsafe {
            native_trace_track_begin(tag, track, name, cookie);
        }));
    }
}
pub fn async_trace_for_track_end(tag: u64, track: Option<&str>, cookie: i32) {
    if unsafe { native_trace_is_tag_enabled(tag) } {
        with_name(track, |track| unsafe { native_trace_track_end(tag, track, cookie); });
    }
}

// The raw UTF-16 overloads share the original JNI name projection above.
// SSG/Root tags may contain unpaired surrogates and must not pass through a
// lossy String before the original 1024-code-unit truncation.
fn with_utf16(name: Option<&[u16]>, call: impl FnOnce(*const c_char)) {
    match name {
        Some(name) => with_units(name.iter().copied(), call),
        None => with_name(None, call),
    }
}
/// Original asynchronous Trace overload retaining raw UTF-16 names through the JNI projection.
pub fn async_trace_begin_utf16(tag: u64, name: Option<&[u16]>, cookie: i32) {
    if is_tag_enabled(tag) {
        with_utf16(name, |name| unsafe { native_trace_async_begin(tag, name, cookie); });
    }
}
/// Original asyncTraceEnd with the same name projection and independent live tag check.
pub fn async_trace_end_utf16(tag: u64, name: Option<&[u16]>, cookie: i32) {
    if is_tag_enabled(tag) {
        with_utf16(name, |name| unsafe { native_trace_async_end(tag, name, cookie); });
    }
}
pub fn instant_utf16(tag: u64, name: Option<&[u16]>) {
    if is_tag_enabled(tag) {
        with_utf16(name, |name| unsafe { native_trace_instant(tag, name); });
    }
}
pub fn instant_for_track_utf16(tag: u64, track: Option<&[u16]>, name: Option<&[u16]>) {
    if is_tag_enabled(tag) {
        with_utf16(track, |track| with_utf16(name, |name| unsafe {
            native_trace_instant_for_track(tag, track, name);
        }));
    }
}
pub fn async_trace_for_track_begin_utf16(tag: u64, track: Option<&[u16]>,
    name: Option<&[u16]>, cookie: i32) {
    if is_tag_enabled(tag) {
        with_utf16(track, |track| with_utf16(name, |name| unsafe {
            native_trace_track_begin(tag, track, name, cookie);
        }));
    }
}
pub fn async_trace_for_track_end_utf16(tag: u64, track: Option<&[u16]>, cookie: i32) {
    if is_tag_enabled(tag) {
        with_utf16(track, |track| unsafe { native_trace_track_end(tag, track, cookie); });
    }
}
