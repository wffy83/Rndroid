// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View.BaseSavedState data. This same-package leaf is embedded by
//! derived saved states; it does not implement View lifecycle or field stores.
#![deny(warnings)]
#![deny(missing_docs)]
use binder::binder_impl::BorrowedParcel;
use crate::native_abs_saved_state::{AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Original START_ACTIVITY_REQUESTED_WHO_SAVED valid-field bit.
pub const START_ACTIVITY_REQUESTED_WHO_SAVED: i32 = 1;
/// Original IS_AUTOFILLED valid-field bit.
pub const IS_AUTOFILLED: i32 = 2;
/// Original AUTOFILL_ID valid-field bit (cleared in THIS state by restore).
pub const AUTOFILL_ID: i32 = 4;

/// Original five mutable fields, with Java's null/zero/false defaults.
#[derive(Default)]
pub struct BaseSavedStateFields {
    /// Original mSavedData valid-field flags.
    pub saved_data: i32,
    /// Original nullable String, retaining the same String allocation.
    pub start_activity_request_who_saved: Option<Arc<Vec<u16>>>,
    /// Original mIsAutofilled.
    pub is_autofilled: bool,
    /// Original mHideHighlight.
    pub hide_highlight: bool,
    /// Original mAutofillViewId, independent of the valid-field bit.
    pub autofill_view_id: i32,
}
/// Actual inherited BaseSavedState fields, not another state object/Arc when
/// embedded by TextView.SavedState. All class facts refer to this exact field.
pub struct BaseSavedState { inherited: AbsSavedState, fields: Mutex<BaseSavedStateFields> }
impl BaseSavedState {
    /// Original derived constructor, including AbsSavedState's null/EMPTY rule.
    pub fn new(super_state: Option<&SavedStateLease>) -> Result<Self, CallbackFailure> {
        Self::with_initial_fields(super_state, BaseSavedStateFields::default())
    }
    pub(super) fn with_initial_fields(super_state: Option<&SavedStateLease>,
        fields: BaseSavedStateFields) -> Result<Self, CallbackFailure> {
        Ok(Self { inherited: AbsSavedState::new(super_state)?, fields: Mutex::new(fields) })
    }
    /// Original inherited AbsSavedState field on this same allocation.
    pub fn abs_saved_state(&self) -> &AbsSavedState { &self.inherited }
    /// Original short field access; no callbacks while the mutable field loan
    /// is held, and no copied state is written back after external calls.
    /// # Safety
    /// Original serialized View/state consumer. The action may read/write only
    /// these five fields, not call Parcelable/View/APP or retire foreign state.
    pub unsafe fn with_fields<R>(&self, action: impl FnOnce(&mut BaseSavedStateFields) -> R) -> R {
        action(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    /// Original superclass first, then five body fields. The returned original
    /// superclass lease bridges all later subclass reads and output rooting.
    pub fn read_fields(source: Option<&BorrowedParcel<'_>>, creator: &dyn SavedStateCreator)
        -> Result<(Self, Option<SavedStateLease>), CallbackFailure> {
        let (inherited, bridge) = AbsSavedState::from_parcel(source, creator)?;
        let state = {
            let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let saved_data = proxy::read_int(source);
            let who = proxy::read_string16_original(source)?.map(Arc::new);
            let is_autofilled = proxy::read_int(source) != 0;
            let hide_highlight = proxy::read_int(source) != 0;
            let autofill_view_id = proxy::read_int(source);
            Ok(Self { inherited, fields: Mutex::new(BaseSavedStateFields { saved_data,
                start_activity_request_who_saved: who, is_autofilled, hide_highlight, autofill_view_id }) })?
        };
        Ok((state, bridge))
    }
    /// Original CREATOR result, preserving super-state sources until the whole
    /// returned object has acquired its own outward roots.
    pub fn create_from_parcel(source: Option<&BorrowedParcel<'_>>, creator: &dyn SavedStateCreator)
        -> Result<SavedStateLease, CallbackFailure> {
        let (state, _bridge) = Self::read_fields(source, creator)?;
        let state = SavedState::new(Arc::new(state));
        state.rooted()
    }
    /// Original superclass body before the live five-field writes. No field
    /// guard spans a superclass Parcelable write or a Parcel string operation.
    /// # Safety
    /// Caller retains the complete containing saved-state/source lease and the
    /// original Parcel for this whole synchronous operation/failure readout.
    pub unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
        -> Result<(), CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.inherited.write_to_parcel(Some(&mut *destination), flags)?;
        write_int(destination, self.with_fields(|fields| fields.saved_data))?;
        let who = self.with_fields(|fields| fields.start_activity_request_who_saved.clone());
        proxy::write_string16(destination, who.as_deref().map(Vec::as_slice))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        write_int(destination, i32::from(self.with_fields(|fields| fields.is_autofilled)))?;
        write_int(destination, i32::from(self.with_fields(|fields| fields.hide_highlight)))?;
        write_int(destination, self.with_fields(|fields| fields.autofill_view_id))
    }
    /// Original no-file-descriptor declaration inherited from AbsSavedState.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl SavedStateObject for BaseSavedState {
    fn class_name(&self) -> &'static str { "android.view.View$BaseSavedState" }
    fn describe_contents(&self) -> Result<i32, CallbackFailure> { Ok(self.inherited.describe_contents()) }
    fn object_to_string_utf16(&self, identity_hash_code: i32) -> Result<Vec<u16>, CallbackFailure> {
        self.inherited.default_object_to_string(self.class_name(), identity_hash_code)
    }
    fn abs_saved_state(&self) -> Option<&AbsSavedState> { Some(&self.inherited) }
    fn view_base_saved_state(&self) -> Option<&(dyn std::any::Any + Send + Sync)> { Some(self) }
    unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
        -> Result<(), CallbackFailure> { BaseSavedState::write_to_parcel(self, destination, flags) }
}
fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}
