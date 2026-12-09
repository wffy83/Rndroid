// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/media/java/android/media/AudioAttributes.java
// Copyright (C) 2014 The Android Open Source Project

//! Original ordinary AudioAttributes.Builder fields and the actual SystemUI calls.
//! Capture/playback, AudioService, systemUsage and unused Builder APIs are not supplied.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_audio_attributes_sdk::{AudioAttributesBuilderReference, AudioAttributesReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

struct Builder { usage: i32, content_type: i32 }
// API: C:android.media.AudioAttributes.Builder#<init>()
unsafe extern "C" fn release(data: *mut c_void) { drop(Box::from_raw(data.cast::<Builder>())); }
// API: M:android.media.AudioAttributes.Builder#setUsage(int)
unsafe extern "C" fn usage(data: *mut c_void, value: i32) -> *mut c_void {
    if !(0..=16).contains(&value) { return invalid("Invalid usage", value).into_owned_handle(); }
    (*data.cast::<Builder>()).usage = value;
    std::ptr::null_mut()
}
// API: M:android.media.AudioAttributes.Builder#setContentType(int)
unsafe extern "C" fn content_type(data: *mut c_void, value: i32) -> *mut c_void {
    if !(0..=4).contains(&value) { return invalid("Invalid content type", value).into_owned_handle(); }
    (*data.cast::<Builder>()).content_type = value;
    std::ptr::null_mut()
}
fn invalid(prefix: &str, value: i32) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(
        &format!("{prefix} {value}").to_utf16_vec()))
}
// API: M:android.media.AudioAttributes.Builder#build()
unsafe extern "C" fn build(data: *const c_void, output: *mut AudioAttributesReference) -> *mut c_void {
    let fields = &*data.cast::<Builder>();
    // No selected producer exposes systemUsage/capture/tags/Bundle. Those
    // original constructor fields remain invalid/-1/empty/null, not queried.
    let value = super::AudioAttributes(std::sync::Arc::new(super::AudioAttributesFields {
        usage: match fields.usage { -1 => 0, 7..=9 => 5, value => value },
        content_type: fields.content_type, source: -1, flags: 0x800,
    }));
    output.write(value.owned_sdk_reference());
    std::ptr::null_mut()
}
/// Original empty Builder constructor, in its same Framework class owner.
/// # Safety
/// Output is uninitialized storage for one uniquely owned Builder reference.
// API: C:android.media.AudioAttributes.Builder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_audio_attributes_sdk_builder_new(
    output: *mut AudioAttributesBuilderReference) -> *mut c_void {
    output.write(AudioAttributesBuilderReference {
        data: Box::into_raw(Box::new(Builder { usage: -1, content_type: 0 })).cast(),
        release, usage, content_type, build,
    });
    std::ptr::null_mut()
}
