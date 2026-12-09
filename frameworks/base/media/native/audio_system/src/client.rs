// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/media/java/android/media/AudioSystem.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless client of the process's shared Java AudioSystem default-volume state.

#[cfg(not(native_framework_libcore))]
extern crate self as native_audio_system_client;

extern "C" {
    fn native_audio_system_default_volume(stream: i32, output: *mut i32) -> bool;
    fn native_audio_system_set_default_volume(stream: i32, value: i32) -> bool;
}

/// Original voice-call stream index.
pub const STREAM_VOICE_CALL: i32 = 0;
/// Original system stream index.
pub const STREAM_SYSTEM: i32 = 1;
/// Original ring stream index.
pub const STREAM_RING: i32 = 2;
/// Original music stream index.
pub const STREAM_MUSIC: i32 = 3;
/// Original alarm stream index.
pub const STREAM_ALARM: i32 = 4;
/// Original notification stream index.
pub const STREAM_NOTIFICATION: i32 = 5;
/// Original Bluetooth SCO stream index.
pub const STREAM_BLUETOOTH_SCO: i32 = 6;
/// Original enforced-system stream index.
pub const STREAM_SYSTEM_ENFORCED: i32 = 7;
/// Original compile-time constant, not a mutable Settings-owned default.
pub const DEFAULT_MUTE_STREAMS_AFFECTED: i32 = (1 << STREAM_MUSIC) | (1 << STREAM_RING)
    | (1 << STREAM_NOTIFICATION) | (1 << STREAM_SYSTEM) | (1 << STREAM_VOICE_CALL)
    | (1 << STREAM_BLUETOOTH_SCO);

/// Original AudioSystem platform with neither voice calls nor a television feature.
pub const PLATFORM_DEFAULT: i32 = 0;
/// Original AudioSystem voice-capable platform.
pub const PLATFORM_VOICE: i32 = 1;
/// Original AudioSystem leanback television platform.
pub const PLATFORM_TELEVISION: i32 = 2;

/// `AudioSystem.getPlatformType(context)`: query the Context's TelephonyManager first,
/// then its PackageManager only on the non-voice branch. The two closures retain the
/// same caller Context without making the shared AudioSystem owner depend on a Context DSO.
pub fn get_platform_type<E>(is_voice_capable: impl FnOnce() -> Result<bool, E>,
    has_leanback_feature: impl FnOnce() -> Result<bool, E>) -> Result<i32, E> {
    if is_voice_capable()? { Ok(PLATFORM_VOICE) }
    else if has_leanback_feature()? { Ok(PLATFORM_TELEVISION) }
    else { Ok(PLATFORM_DEFAULT) }
}

fn bounds(stream: i32) -> String {
    format!("AudioSystem default stream index {stream} out of bounds for length 12")
}

/// AudioSystem.getDefaultStreamVolume, read at the time of each original call.
pub fn get_default_stream_volume(stream: i32) -> Result<i32, String> {
    let mut value = 0;
    if unsafe { native_audio_system_default_volume(stream, &mut value) } { Ok(value) }
    else { Err(bounds(stream)) }
}

/// AudioService array assignment targets the same state as every client read.
pub fn set_default_stream_volume(stream: i32, value: i32) -> Result<(), String> {
    if unsafe { native_audio_system_set_default_volume(stream, value) } { Ok(()) }
    else { Err(bounds(stream)) }
}
