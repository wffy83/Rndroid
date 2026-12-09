// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/OnBackInvokedCallbackInfo.java
// Copyright (C) 2022 The Android Open Source Project

//! Original android.window.OnBackInvokedCallbackInfo value. It retains the same
//! typed callback Binder; there is no back-navigation state or dispatcher here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_on_back_invoked_callback_info;
#[cfg(not(native_framework_libcore))]
extern crate native_ime_on_back_invoked_dispatcher;

use binder::Strong;
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;
use crate::native_ime_on_back_invoked_dispatcher::IOnBackInvokedCallback;

/// The actual immutable callback-info allocation stored by WindowState.
/// Java's @NonNull annotation does not check the constructor argument; the
/// nullable member also preserves Stub.asInterface(null) after Parcel decoding.
pub struct OnBackInvokedCallbackInfo {
    callback: Option<Strong<dyn IOnBackInvokedCallback>>,
    priority: i32,
    is_animation_callback: bool,
}
impl OnBackInvokedCallbackInfo {
    /// Original typed constructor, with no added null check or Binder lookup.
    pub fn new(callback: Option<Strong<dyn IOnBackInvokedCallback>>, priority: i32,
        is_animation_callback: bool) -> Self {
        Self { callback, priority, is_animation_callback }
    }
    /// Returns the same retained callback, not a reconstructed Binder identity.
    pub fn callback(&self) -> Option<&Strong<dyn IOnBackInvokedCallback>> {
        self.callback.as_ref()
    }
    /// Original priority field, independent of the animation-callback flag.
    pub fn priority(&self) -> i32 { self.priority }
    /// Original OnBackInvokedDispatcher.PRIORITY_SYSTEM comparison.
    pub fn is_system_callback(&self) -> bool { self.priority == -1 }
    /// Original immutable animation-callback flag.
    pub fn is_animation_callback(&self) -> bool { self.is_animation_callback }

    /// Original Parcelable body: strong callback Binder, priority, then boolean.
    /// The original flags argument does not affect these immutable fields.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let callback = self.callback.as_ref().map(|callback| callback.as_binder());
        native_binder_death::proxy::write_strong_binder(parcel, callback.as_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_death::proxy::write_int(parcel, self.priority)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_death::proxy::write_int(parcel, i32::from(self.is_animation_callback))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    /// Original CREATOR invokes Stub.asInterface immediately after readStrongBinder,
    /// before reading priority and animation flag; null callback remains a field value.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let callback = native_binder_death::proxy::read_strong_binder(parcel)
            .map(crate::native_ime_on_back_invoked_dispatcher::interface_from_binder).transpose()?;
        let priority = native_binder_death::proxy::read_int(parcel);
        let is_animation_callback = native_binder_death::proxy::read_int(parcel) != 0;
        Ok(Self { callback, priority, is_animation_callback })
    }
}
