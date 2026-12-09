// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
//   Copyright (C) 2006 The Android Open Source Project

//! The original PhoneWindow.PanelFeatureState.SavedState Parcelable.
use crate::{
    native_abs_saved_state::{SavedState, SavedStateLease, SavedStateObject},
    native_bundle_object::BundleReference,
};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub(super) const CLASS: &str =
    "com.android.internal.policy.PhoneWindow$PanelFeatureState$SavedState";

pub(super) struct PanelSavedState {
    pub(super) feature_id: i32,
    pub(super) open: bool,
    pub(super) expanded: bool,
    pub(super) menu: Option<BundleReference>,
}

impl SavedStateObject for PanelSavedState {
    fn class_name(&self) -> &'static str { CLASS }

    fn describe_contents(&self) -> Result<i32, CallbackFailure> { Ok(0) }

    fn object_to_string_utf16(&self, identity: i32) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{CLASS}@{identity:x}").encode_utf16().collect())
    }

    fn panel_saved_state(&self) -> Option<&(dyn std::any::Any + Send + Sync)> { Some(self) }

    unsafe fn write_to_parcel(
        &self, destination: Option<&mut BorrowedParcel<'_>>, _flags: i32,
    ) -> Result<(), CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proxy::write_int(destination, self.feature_id).map_err(status_to_callback_failure)?;
        proxy::write_int(destination, i32::from(self.open)).map_err(status_to_callback_failure)?;
        proxy::write_int(destination, i32::from(self.expanded)).map_err(status_to_callback_failure)?;
        if self.open {
            BundleReference::write_nullable(destination, self.menu.as_ref())?;
        }
        Ok(())
    }
}

pub(super) fn new(feature_id: i32, open: bool, expanded: bool, menu: Option<BundleReference>) -> SavedState {
    SavedState::new(Arc::new(PanelSavedState { feature_id, open, expanded, menu }))
}

pub(super) fn fields(saved: Option<&SavedState>) -> Result<&PanelSavedState, CallbackFailure> {
    let saved = saved.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    saved.object().panel_saved_state().and_then(|fields| fields.downcast_ref())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

pub(super) fn create_from_parcel(source: &BorrowedParcel<'_>) -> Result<SavedStateLease, CallbackFailure> {
    let feature_id = proxy::read_int(source);
    let open = proxy::read_int(source) == 1;
    let expanded = proxy::read_int(source) == 1;
    let menu = if open { BundleReference::read_nullable(source)? } else { None };
    new(feature_id, open, expanded, menu).rooted()
}
