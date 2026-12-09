// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/NotificationChannel.java
// Copyright (C) 2016 The Android Open Source Project

//! Reached NotificationChannel API operations on the original Framework-owned object.
//! Mutable Channel fields, AudioAttributes decoding and XML remain in that producer.

use binder::{binder_impl::Parcel, unstable_api::AsNative};
use native_audio_attributes_sdk::{AudioAttributes, AudioAttributesReference};
use native_context_sdk_abi::StatusRef;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeNotificationChannelValue::NativeNotificationChannelValue;
use std::ffi::c_void;

/// Synchronous getId result, borrowed under the original Channel lock.
pub type IdResult = unsafe extern "C" fn(*mut c_void, bool, *const u16, usize);
/// Synchronous operation result retaining the original producer's local exception.
pub type ParcelResult = unsafe extern "C" fn(*mut c_void, StatusRef);

/// Stable API table. Its data is never interpreted by an APP or another producer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ChannelReference {
    /// One retained reference to the original mutable Channel and its original lock.
    pub data: *const c_void,
    /// Retains that same original object.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one retained original object reference.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original nullable getId, read at the synchronous call position.
    pub id: unsafe extern "C" fn(*const c_void, IdResult, *mut c_void),
    /// Original nullable getAudioAttributes, transferring one immutable object reference.
    pub audio_attributes: unsafe extern "C" fn(*const c_void) -> AudioAttributesReference,
    /// Original getImportance.
    pub importance: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original system getUserLockedFields.
    pub user_locked_fields: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original writeToParcel on the stable Native Parcel at the actual serialization point.
    pub write_to_parcel: unsafe extern "C" fn(*const c_void, *mut c_void, i32, ParcelResult, *mut c_void),
}

/// CREATOR's synchronous createFromParcel result; success transfers one original object.
pub type ChannelResult = unsafe extern "C" fn(*mut c_void, *const ChannelReference, StatusRef);

/// One lease to the original Channel. Clone preserves object identity and field visibility.
pub struct NotificationChannel(ChannelReference);
unsafe impl Send for NotificationChannel {}
unsafe impl Sync for NotificationChannel {}
impl NotificationChannel {
    /// Constructs an original Channel, retaining nullable/empty String units and defaults.
    pub fn new(id: Option<&[u16]>, name: Option<&[u16]>, importance: i32)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_notification_channel_sdk_new(native_uri_abi::Text::new(id),
            native_uri_abi::Text::new(name), importance, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original setSound, retaining both same immutable Android objects in Frame.
    pub fn set_sound(&self, sound: Option<&native_uri_client::Uri>, audio: Option<&AudioAttributes>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        complete(unsafe { native_notification_channel_sdk_set_sound(self.0.data,
            sound.map_or(std::ptr::null(), |sound| sound.as_reference()),
            audio.map_or(AudioAttributesReference::ABSENT, AudioAttributes::as_reference)) })
    }
    /// Original setBlockable assignment; no NMS registration or policy is simulated.
    pub fn set_blockable(&self, value: bool) {
        unsafe { native_notification_channel_sdk_set_blockable(self.0.data, value); }
    }
    /// Borrows the existing descriptor for one synchronous public API callback.
    pub fn as_reference(&self) -> &ChannelReference { &self.0 }
    /// Retains the same mutable Channel delivered by the original Framework.
    /// # Safety
    /// The descriptor and original producer remain live through this retain.
    pub unsafe fn retain_borrowed(reference: &ChannelReference) -> Self {
        (reference.retain)(reference.data); Self(*reference)
    }
    /// Adopts exactly one original object reference issued by its Framework producer.
    /// # Safety
    /// The original object and all paired operations remain live until the reference is released.
    pub unsafe fn from_owned_reference(reference: ChannelReference) -> Self { Self(reference) }

    /// Calls this class's original CREATOR through a stable Native Parcel, without passing
    /// Rust AIDL/container layouts or copying the Channel owner into the caller.
    pub fn from_native_value(value: &NativeNotificationChannelValue) -> binder::Result<Self> {
        let mut parcel = Parcel::new();
        parcel.write(value)?;
        unsafe { parcel.set_data_position(0)?; }
        let mut result: Option<binder::Result<ChannelReference>> = None;
        unsafe { native_notification_channel_sdk_from_parcel(parcel.as_native_mut().cast(),
            receive_channel, (&mut result as *mut Option<binder::Result<ChannelReference>>).cast()); }
        result.expect("synchronous Channel CREATOR").map(Self)
    }

    /// Retains every typed wire field while the original producer takes its Channel lock at
    /// the actual outgoing write position. No mutable Channel snapshot is held by this SDK.
    pub fn to_native_value(&self) -> binder::Result<NativeNotificationChannelValue> {
        let mut parcel = Parcel::new();
        let mut result: Option<binder::Result<()>> = None;
        unsafe { (self.0.write_to_parcel)(self.0.data, parcel.as_native_mut().cast(), 0,
            receive_parcel_result, (&mut result as *mut Option<binder::Result<()>>).cast()); }
        result.expect("synchronous Channel writeToParcel")?;
        unsafe { parcel.set_data_position(0)?; }
        parcel.read().map_err(binder::Status::from)
    }

    /// Original nullable getId, including exact UTF-16 units and the null/empty distinction.
    pub fn id(&self) -> Option<Vec<u16>> {
        let mut result = None;
        unsafe { (self.0.id)(self.0.data, receive_id,
            (&mut result as *mut Option<Vec<u16>>).cast()); }
        result
    }
    /// Original nullable getAudioAttributes; no value reconstruction or getter engine is used.
    pub fn audio_attributes(&self) -> Option<AudioAttributes> {
        unsafe { AudioAttributes::from_owned_reference((self.0.audio_attributes)(self.0.data)) }
    }
    /// Original getImportance.
    pub fn importance(&self) -> i32 { unsafe { (self.0.importance)(self.0.data) } }
    /// Original system getUserLockedFields.
    pub fn user_locked_fields(&self) -> i32 { unsafe { (self.0.user_locked_fields)(self.0.data) } }
}
impl Clone for NotificationChannel {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data); } Self(self.0) }
}
impl Drop for NotificationChannel {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
impl std::fmt::Debug for NotificationChannel {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("NotificationChannel").finish_non_exhaustive()
    }
}

// API: M:android.app.NotificationChannel#getId()
unsafe extern "C" fn receive_id(output: *mut c_void, present: bool, units: *const u16, length: usize) {
    *output.cast::<Option<Vec<u16>>>() = if present {
        Some(if length == 0 { Vec::new() } else { std::slice::from_raw_parts(units, length).to_vec() })
    } else { None };
}
// API: M:android.app.NotificationChannel#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn receive_parcel_result(output: *mut c_void, status: StatusRef) {
    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn receive_channel(output: *mut c_void, reference: *const ChannelReference, status: StatusRef) {
    *output.cast::<Option<binder::Result<ChannelReference>>>() = Some(status.copy_result()
        .map(|()| *reference.as_ref().expect("successful Channel CREATOR")));
}
extern "C" {
    fn native_notification_channel_sdk_new(id: native_uri_abi::Text, name: native_uri_abi::Text,
        importance: i32, output: *mut ChannelReference) -> *mut c_void;
    fn native_notification_channel_sdk_set_sound(data: *const c_void, sound: *const native_uri_abi::UriReference,
        audio: AudioAttributesReference) -> *mut c_void;
    fn native_notification_channel_sdk_set_blockable(data: *const c_void, value: bool);
    fn native_notification_channel_sdk_from_parcel(parcel: *mut c_void, receive: ChannelResult, output: *mut c_void);
}
fn complete(failure: *mut c_void) -> Result<(), native_handler_runtime::CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
