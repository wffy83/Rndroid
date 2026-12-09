// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ProgressBar.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ProgressBar.SavedState and its onSave/onRestore bodies. The
//! indeterminate setter short circuits remain in the existing ProgressBar owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ProgressBar, CallbackFailure};
use binder::binder_impl::BorrowedParcel;
use crate::native_abs_saved_state::{AbsSavedState, SavedState, SavedStateCreator, SavedStateLease,
    SavedStateObject};
use native_binder_death::proxy;
use crate::native_view::BaseSavedState;
use std::sync::Arc;

struct ProgressSavedState {
    base: BaseSavedState,
    progress: i32,
    secondary_progress: i32,
}
impl SavedStateObject for ProgressSavedState {
    fn class_name(&self) -> &'static str { "android.widget.ProgressBar$SavedState" }
    fn describe_contents(&self) -> Result<i32, CallbackFailure> { Ok(self.base.describe_contents()) }
    fn object_to_string_utf16(&self, identity_hash_code: i32) -> Result<Vec<u16>, CallbackFailure> {
        self.base.abs_saved_state().default_object_to_string(self.class_name(), identity_hash_code)
    }
    fn abs_saved_state(&self) -> Option<&AbsSavedState> { Some(self.base.abs_saved_state()) }
    fn view_base_saved_state(&self) -> Option<&(dyn std::any::Any + Send + Sync)> { Some(&self.base) }
    fn progress_bar_saved_state(&self) -> Option<&(dyn std::any::Any + Send + Sync)> { Some(self) }
    unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
        -> Result<(), CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.base.write_to_parcel(Some(&mut *destination), flags)?;
        proxy::write_int(destination, self.progress)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        proxy::write_int(destination, self.secondary_progress)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}

/// Original concrete ProgressBar.SavedState.CREATOR. Nested superclass creator
/// resolution remains with the original containing Parcelable consumer.
pub fn create_saved_state_from_parcel(source: Option<&BorrowedParcel<'_>>, creator: &dyn SavedStateCreator)
    -> Result<SavedStateLease, CallbackFailure> {
    let (base, _bridge) = BaseSavedState::read_fields(source, creator)?;
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let state = SavedState::new(Arc::new(ProgressSavedState { base,
        progress: proxy::read_int(source), secondary_progress: proxy::read_int(source) }));
    state.rooted()
}

impl ProgressBar {
    pub(super) unsafe fn save_progress_state(&self) -> Result<Option<SavedStateLease>, CallbackFailure> {
        let parent = self.view.on_save_instance_state_super()?;
        let base = BaseSavedState::new(parent.as_ref())?;
        let progress = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).progress;
        let secondary_progress = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).secondary;
        SavedState::new(Arc::new(ProgressSavedState { base, progress, secondary_progress })).rooted().map(Some)
    }

    pub(super) unsafe fn restore_progress_state(&self, state: Option<&SavedStateLease>)
        -> Result<(), CallbackFailure> {
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fields = state.object().progress_bar_saved_state()
            .and_then(|fields| fields.downcast_ref::<ProgressSavedState>())
            .ok_or_else(|| native_throwable_sdk::class_cast_message(Some(
                &format!("{} cannot be cast to android.widget.ProgressBar$SavedState", state.class_name())
                    .to_utf16_vec())) )?;
        let parent = fields.base.abs_saved_state().super_state().map(SavedState::rooted).transpose()?;
        self.view.on_restore_instance_state_super(self, parent.as_ref())?;
        self.set_progress(fields.progress)?;
        self.set_secondary(fields.secondary_progress)
    }
}
