// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/media/java/android/media/AudioSystem.java
// Copyright (C) 2006 The Android Open Source Project

//! Reached Java AudioSystem state; existing C++ AudioSystem/audio services remain untouched.
//! One array per process in this shared image, not a Settings/AudioService copy or daemon.
use std::sync::atomic::{AtomicI32, Ordering};

// API-34 AudioSystem.DEFAULT_STREAM_VOLUME. AudioService subsequently updates these same
// elements. Relaxed word loads/stores retain the non-volatile Java array's per-element access;
// there is no invented coherent snapshot, lock, thread or notification policy.
static DEFAULT_STREAM_VOLUME: [AtomicI32; 12] = [
    AtomicI32::new(4), AtomicI32::new(7), AtomicI32::new(5), AtomicI32::new(5),
    AtomicI32::new(6), AtomicI32::new(5), AtomicI32::new(7), AtomicI32::new(7),
    AtomicI32::new(5), AtomicI32::new(5), AtomicI32::new(5), AtomicI32::new(5),
];

/// Reads an array element. False denotes an invalid array index or output pointer.
/// # Safety
/// A non-null output must designate a writable i32 for the call.
#[no_mangle]
pub unsafe extern "C" fn native_audio_system_default_volume(stream: i32, output: *mut i32) -> bool {
    let Some(value) = DEFAULT_STREAM_VOLUME.get(stream as usize) else { return false; };
    let Some(output) = output.as_mut() else { return false; };
    *output = value.load(Ordering::Relaxed);
    true
}

/// Writes the original mutable array element; values are not clamped by AudioSystem.
#[no_mangle]
pub extern "C" fn native_audio_system_set_default_volume(stream: i32, value: i32) -> bool {
    let Some(slot) = DEFAULT_STREAM_VOLUME.get(stream as usize) else { return false; };
    slot.store(value, Ordering::Relaxed);
    true
}
