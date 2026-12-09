// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/DisplayAreaInfo.java
// Copyright (C) 2020 The Android Open Source Project

//! Original android.window.DisplayAreaInfo fields/CREATOR. The token and final
//! Configuration remain original Framework objects, shared on a local invocation.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use crate::native_configuration::ConfigurationReference;
use native_handler_runtime::CallbackFailure;
use crate::native_window_container_token_client::WindowContainerToken;
use std::{sync::{Arc, Mutex}, ffi::c_void};
use native_application_abi::Reference;

/// Same original mutable object; configuration is the constructor's final member.
pub struct DisplayAreaInfo {
    /// Same WindowContainerToken object, including its nullable inner interface.
    pub token: Arc<WindowContainerToken>,
    /// Original new Configuration() final member.
    pub configuration: ConfigurationReference,
    /// Original immutable display identifier.
    pub display_id: i32,
    /// Original immutable feature identifier.
    pub feature_id: i32,
    /// Original mutable rootDisplayAreaId, initially FEATURE_UNDEFINED (-1).
    pub root_display_area_id: Mutex<i32>,
}
impl DisplayAreaInfo {
    /// Original toString: token virtual precedes the same final Configuration virtual.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut text = "DisplayAreaInfo{token=".to_utf16_vec();
        text.extend(self.token.object_to_string()?);
        text.extend(" config=".encode_utf16());
        text.extend(self.configuration.snapshot().diagnostic_text()?);
        text.push('}' as u16); Ok(text)
    }
    /// Original public constructor, after the Configuration field initializer.
    pub fn new(token: Arc<WindowContainerToken>, display_id: i32, feature_id: i32) -> Arc<Self> {
        Arc::new(Self { configuration: ConfigurationReference::new(), token,
            display_id, feature_id, root_display_area_id: Mutex::new(-1) })
    }
    /// Original Parcel constructor: field initializer precedes token and readFromParcel.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let configuration = ConfigurationReference::new();
        let token = WindowContainerToken::read_from_parcel(parcel);
        configuration.read_from_parcel(parcel)?;
        let display_id = native_binder_death::proxy::read_int(parcel);
        let feature_id = native_binder_death::proxy::read_int(parcel);
        let root_display_area_id = native_binder_death::proxy::read_int(parcel);
        Ok(Arc::new(Self { token, configuration, display_id, feature_id,
            root_display_area_id: Mutex::new(root_display_area_id) }))
    }
    /// Original direct body, preserving token dereference before Configuration.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        self.token.write_to_parcel(parcel)?;
        self.configuration.write_to_parcel(parcel, flags)?;
        native_binder_failure_sdk::write_int(parcel, self.display_id)?;
        native_binder_failure_sdk::write_int(parcel, self.feature_id)?;
        let root = *self.root_display_area_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        native_binder_failure_sdk::write_int(parcel, root)?;
        Ok(())
    }
    /// Same allocating-owner lease, not a configuration/token snapshot.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
    /// Adopts only this owner-issued live object, never APP layout.
    /// # Safety
    /// reference is live through the synchronous retain and belongs to this version.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "DisplayAreaInfo reference has another allocating owner")));
        }
        retain(reference.as_ptr());
        Ok(Arc::from_raw(reference.as_ptr().cast()))
    }
}
// API: M:android.view.IDisplayChangeWindowController#onDisplayChange(int,int,int,android.window.DisplayAreaInfo,android.view.IDisplayChangeWindowCallback)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<DisplayAreaInfo>()); }
// API: M:android.view.IDisplayChangeWindowController#onDisplayChange(int,int,int,android.window.DisplayAreaInfo,android.view.IDisplayChangeWindowCallback)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<DisplayAreaInfo>())); }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
