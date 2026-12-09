// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ShortcutInfo.java
// Copyright (C) 2016 The Android Open Source Project

//! Stateless ShortcutInfo/Intent NativeSDK client for the SettingsInitialize value loop.
//! Values are caller-owned snapshots from the original ShortcutManager Binder operation.

#[cfg(not(native_framework_libcore))]
extern crate self as native_shortcut_info_client;
#[cfg(not(native_framework_libcore))]
extern crate native_initialize_sdk_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::Parcel, unstable_api::AsNative, StatusCode};
use native_handler_runtime::CallbackFailure;
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::{
    NativeIntent::NativeIntent, NativeShortcutInfo::NativeShortcutInfo,
};
use std::ffi::c_void;

extern "C" {
    fn native_shortcut_info_is_immutable(flags: i32) -> bool;
    fn native_shortcut_info_get_id(snapshot: *mut c_void, output: *mut c_void) -> *mut c_void;
    fn native_shortcut_info_get_intent(snapshot: *mut c_void, output: *mut c_void) -> *mut c_void;
    fn native_intent_set_flags(current_flags: *mut i32, flags: i32);
    fn native_shortcut_info_builder_new(id: *const u16, len: usize, present: bool) -> *mut c_void;
    fn native_shortcut_info_builder_set_intent(input: *mut c_void, output: *mut c_void)
        -> *mut c_void;
    fn native_shortcut_info_builder_build(context: *const native_application_abi::Context,
        id: *const u16, len: usize, present: bool, input: *mut c_void, output: *mut c_void)
        -> *mut c_void;
}

/// ShortcutInfo.Builder's ephemeral value state. Context is the original strong captured
/// receiver view; no service, authority, manager cache or package metadata is reconstructed.
pub struct Builder {
    context: crate::native_initialize_sdk_client::ReceiverContext,
    id: Vec<u16>,
    intents: Vec<NativeIntent>,
}
impl Builder {
    /// Retains the selected receiver Context, then validates the supplied ID at the value owner.
    pub fn new(context: &crate::native_initialize_sdk_client::ReceiverContext, id: Option<&str>)
        -> Result<Self, CallbackFailure> {
        // Original mContext assignment precedes ID validation. A constructor failure releases
        // this reference once; it never releases the caller's independently-owned Context.
        let builder = Self { context: context.clone(),
            id: id.map_or_else(Vec::new, |value| value.to_utf16_vec()),
            intents: Vec::new() };
        unsafe { failure(native_shortcut_info_builder_new(builder.id.as_ptr(),
            builder.id.len(), id.is_some()))?; }
        Ok(builder)
    }

    /// Validates and copies this Intent; failure leaves the previous builder intents unchanged.
    pub fn set_intent(&mut self, intent: Option<&Intent>) -> Result<&mut Self, CallbackFailure> {
        let mut input = Parcel::new();
        input.write(&intent.map(|intent| intent.snapshot().clone())).map_err(transport)?;
        let mut output = Parcel::new();
        unsafe {
            input.set_data_position(0).map_err(transport)?;
            failure(native_shortcut_info_builder_set_intent(input.as_native_mut().cast(),
                output.as_native_mut().cast()))?;
            output.set_data_position(0).map_err(transport)?;
        }
        let intent: NativeIntent = output.read().map_err(transport)?;
        // As in setIntents, validation/clone failure leaves the previous intents unchanged.
        self.intents = vec![intent];
        Ok(self)
    }

    /// Constructs the actual partial update value from the retained Context and current fields.
    pub fn build(&self) -> Result<ShortcutInfo, CallbackFailure> {
        let mut input = Parcel::new();
        input.write(&self.intents).map_err(transport)?;
        let mut output = Parcel::new();
        unsafe {
            input.set_data_position(0).map_err(transport)?;
            failure(native_shortcut_info_builder_build(self.context.borrowed_sdk_view(),
                self.id.as_ptr(), self.id.len(), true, input.as_native_mut().cast(),
                output.as_native_mut().cast()))?;
            output.set_data_position(0).map_err(transport)?;
        }
        output.read().map(ShortcutInfo::from_snapshot).map_err(transport)
    }
}

#[derive(Debug)]
struct ValueTransportFailure(StatusCode);
impl std::fmt::Display for ValueTransportFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "NativeSDK ShortcutInfo value transport failed: {}", self.0)
    }
}
impl std::error::Error for ValueTransportFailure {}
fn transport(error: StatusCode) -> CallbackFailure {
    CallbackFailure::new(ValueTransportFailure(error))
}
unsafe fn failure(handle: *mut c_void) -> Result<(), CallbackFailure> {
    if handle.is_null() { Ok(()) }
    else { Err(CallbackFailure::from_owned_handle(handle)) }
}

/// Original immutable value received by this APP; no service or loaded-package lookup occurs.
#[derive(Clone)]
pub struct ShortcutInfo(NativeShortcutInfo);
impl ShortcutInfo {
    /// Adopts the actual Binder value. No role, flags, Intent or ID is inferred or filled in.
    pub fn from_snapshot(snapshot: NativeShortcutInfo) -> Self { Self(snapshot) }

    /// Reads the immutable flag from this original Binder value without another service query.
    pub fn is_immutable(&self) -> bool {
        unsafe { native_shortcut_info_is_immutable(self.0.r#flags) }
    }

    fn scratch(&self) -> Result<Parcel, CallbackFailure> {
        let mut parcel = Parcel::new();
        parcel.write(&self.0).map_err(transport)?;
        unsafe { parcel.set_data_position(0).map_err(transport)?; }
        Ok(parcel)
    }

    /// Reads the ID through the original value owner, preserving its failure and output value.
    pub fn get_id(&self) -> Result<String, CallbackFailure> {
        let mut snapshot = self.scratch()?;
        let mut output = Parcel::new();
        unsafe {
            failure(native_shortcut_info_get_id(snapshot.as_native_mut().cast(),
                output.as_native_mut().cast()))?;
            output.set_data_position(0).map_err(transport)?;
        }
        output.read().map_err(transport)
    }

    /// Returns the original independently copied last Intent, preserving the nullable result.
    pub fn get_intent(&self) -> Result<Option<Intent>, CallbackFailure> {
        let mut snapshot = self.scratch()?;
        let mut output = Parcel::new();
        unsafe {
            failure(native_shortcut_info_get_intent(snapshot.as_native_mut().cast(),
                output.as_native_mut().cast()))?;
            output.set_data_position(0).map_err(transport)?;
        }
        let intent: Option<NativeIntent> = output.read().map_err(transport)?;
        Ok(intent.map(Intent))
    }

    /// The same original complete value projection for the existing Shortcut owner IPC.
    pub fn into_snapshot(self) -> NativeShortcutInfo { self.0 }
}

/// Independent Intent returned by getIntent; extras are the original cloned value contents.
#[derive(Clone)]
pub struct Intent(NativeIntent);
impl Intent {
    /// A null getIntent result throws at setFlags, before Builder construction or ID reading.
    /// Replaces flags and leaves every other field/extras unchanged on this same Intent value.
    pub fn set_flags(intent: Option<&mut Self>, flags: i32) -> Result<(), CallbackFailure> {
        let intent = intent.ok_or_else(crate::native_initialize_sdk_client::null_instance_failure)?;
        unsafe { native_intent_set_flags(&mut intent.0.r#flags, flags); }
        Ok(())
    }

    /// Borrowed original Intent projection for Builder.setIntent's independent copy.
    pub(in crate::native_shortcut_info_client) fn snapshot(&self) -> &NativeIntent { &self.0 }
}
