// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/media/java/android/media/AudioAttributes.java
// Copyright (C) 2014 The Android Open Source Project

//! Opaque AudioAttributes lifetimes for the reached Channel and Notification API fields.
//! Immutable members, Builder rules and Parcel behavior stay in the Framework producer.
use std::ffi::c_void;

/// One producer reference to an original immutable AudioAttributes object.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AudioAttributesReference {
    /// Null for an absent field; otherwise opaque to every consumer.
    pub data: *const c_void,
    /// Retains the same original object, never a copy of its fields.
    pub retain: Option<unsafe extern "C" fn(*const c_void)>,
    /// Releases one original producer reference.
    pub release: Option<unsafe extern "C" fn(*const c_void)>,
}
impl AudioAttributesReference {
    /// The original null field, without a reference or operations to release.
    pub const ABSENT: Self = Self { data: std::ptr::null(), retain: None, release: None };
}

/// A retained original object. This SDK contains no AudioAttributes value or Builder engine.
pub struct AudioAttributes(AudioAttributesReference);
unsafe impl Send for AudioAttributes {}
unsafe impl Sync for AudioAttributes {}
impl AudioAttributes {
    /// Adopts an owned original reference; null retains its absent-field meaning.
    /// # Safety
    /// A non-null reference carries resident, paired producer retain/release operations.
    pub unsafe fn from_owned_reference(reference: AudioAttributesReference) -> Option<Self> {
        if reference.data.is_null() { None } else { Some(Self(reference)) }
    }
    /// Acquires an independent lease during the producer's synchronous borrowed view.
    /// # Safety
    /// The producer protects the object through this call and keeps its operations resident.
    pub unsafe fn from_borrowed_reference(reference: AudioAttributesReference) -> Option<Self> {
        if reference.data.is_null() { return None; }
        reference.retain.expect("original AudioAttributes retain")(reference.data);
        Some(Self(reference))
    }
    /// Transfers this unchanged producer reference without interpreting its data.
    pub fn into_reference(self) -> AudioAttributesReference {
        let reference = self.0;
        std::mem::forget(self);
        reference
    }
    /// Borrows this unchanged immutable object for the original Channel setter.
    pub fn as_reference(&self) -> AudioAttributesReference { self.0 }
    /// Reads Notification.AUDIO_ATTRIBUTES_DEFAULT from its original Framework field owner.
    pub fn notification_default() -> Self {
        unsafe { Self::from_owned_reference(native_notification_sdk_audio_attributes_default()) }
            .expect("nonnull Notification.AUDIO_ATTRIBUTES_DEFAULT")
    }
}
impl Clone for AudioAttributes {
    fn clone(&self) -> Self {
        unsafe { self.0.retain.expect("original AudioAttributes retain")(self.0.data) };
        Self(self.0)
    }
}
impl Drop for AudioAttributes {
    fn drop(&mut self) {
        unsafe { self.0.release.expect("original AudioAttributes release")(self.0.data) };
    }
}
impl std::fmt::Debug for AudioAttributes {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("AudioAttributes").finish_non_exhaustive()
    }
}
extern "C" {
    fn native_notification_sdk_audio_attributes_default() -> AudioAttributesReference;
    fn native_audio_attributes_sdk_builder_new(output: *mut AudioAttributesBuilderReference) -> *mut c_void;
}

/// Unique mutable original Builder object; no Builder state lives in the SDK.
#[repr(C)]
pub struct AudioAttributesBuilderReference {
    /// Same original Framework allocation.
    pub data: *mut c_void,
    /// Releases that allocation after the last selected synchronous call.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Original setUsage, with its original validation/partial state.
    pub usage: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void,
    /// Original setContentType, with its original validation/partial state.
    pub content_type: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void,
    /// Original build, transferring one immutable AudioAttributes reference.
    pub build: unsafe extern "C" fn(*const c_void, *mut AudioAttributesReference) -> *mut c_void,
}
/// Original AudioAttributes.Builder public operations used by NotificationChannels.
pub struct AudioAttributesBuilder(AudioAttributesBuilderReference);
impl AudioAttributesBuilder {
    /// Constructs the same original Builder with invalid usage/unknown content.
    pub fn new() -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_audio_attributes_sdk_builder_new(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Validates then commits original usage, returning this same Builder.
    pub fn set_usage(&mut self, value: i32) -> Result<&mut Self, native_handler_runtime::CallbackFailure> {
        complete(unsafe { (self.0.usage)(self.0.data, value) })?; Ok(self)
    }
    /// Validates then commits content type, returning this same Builder.
    pub fn set_content_type(&mut self, value: i32) -> Result<&mut Self, native_handler_runtime::CallbackFailure> {
        complete(unsafe { (self.0.content_type)(self.0.data, value) })?; Ok(self)
    }
    /// Builds one immutable original object; it is not the mutable Builder.
    pub fn build(&self) -> Result<AudioAttributes, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.0.build)(self.0.data, output.as_mut_ptr()) })?;
        Ok(unsafe { AudioAttributes::from_owned_reference(output.assume_init()) }
            .expect("successful original AudioAttributes build"))
    }
}
impl Drop for AudioAttributesBuilder {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
fn complete(failure: *mut c_void) -> Result<(), native_handler_runtime::CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
