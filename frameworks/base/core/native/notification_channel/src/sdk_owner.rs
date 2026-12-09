// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original constructor and two selected setters on the same Channel owner.
use super::NotificationChannel;
use native_audio_attributes_sdk::AudioAttributesReference;
use native_notification_channel_sdk::ChannelReference;
use native_uri_abi::{Text, UriReference};
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Original String/CharSequence (selected String) constructor and field defaults.
/// # Safety
/// Both nullable UTF-16 spans and output are borrowed for this synchronous call.
// API: C:android.app.NotificationChannel#<init>(String,CharSequence,int)
#[no_mangle]
pub unsafe extern "C" fn native_notification_channel_sdk_new(id: Text, name: Text,
    importance: i32, output: *mut ChannelReference) -> *mut c_void {
    let channel = NotificationChannel::from_utf16(id.borrowed().map(<[u16]>::to_vec),
        name.borrowed().map(<[u16]>::to_vec), importance);
    output.write(super::sdk_reference(Arc::new(Mutex::new(channel))));
    std::ptr::null_mut()
}
/// Original setSound field order, retaining the actual reached StringUri and attributes.
/// # Safety
/// Channel belongs to this owner. Uri/attributes are the same owners' live API references;
/// nullable arguments remain absent and are not normalized to notification defaults.
// API: M:android.app.NotificationChannel#setSound(android.net.Uri,android.media.AudioAttributes)
#[no_mangle]
pub unsafe extern "C" fn native_notification_channel_sdk_set_sound(data: *const c_void,
    sound: *const UriReference, audio: AudioAttributesReference) -> *mut c_void {
    let sound = match sound.as_ref() {
        Some(reference) => {
            let uri = crate::native_uri::retain_reference(reference);
            let Some(value) = uri.string_reference() else {
                return native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, "NotificationChannel sound HierarchicalUri field is not paired"))
                    .into_owned_handle();
            };
            Some(value)
        }
        None => None,
    };
    let audio = if audio.data.is_null() { None } else {
        Some(crate::native_audio_attributes::AudioAttributes::from_borrowed_reference(audio))
    };
    let retired = {
        let mut fields = (*data.cast::<Mutex<NotificationChannel>>()).lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous_sound = std::mem::replace(&mut fields.sound, sound);
        let previous_audio = std::mem::replace(&mut fields.audio_attributes, audio);
        (previous_sound, previous_audio)
    };
    drop(retired);
    std::ptr::null_mut()
}
/// Original unconditional blockable-system field assignment; policy remains in NMS.
/// # Safety
/// data is this Frame owner's genuine live Channel allocation.
// API: M:android.app.NotificationChannel#setBlockable(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_notification_channel_sdk_set_blockable(data: *const c_void, value: bool) {
    (*data.cast::<Mutex<NotificationChannel>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).blockable_system = value;
}
