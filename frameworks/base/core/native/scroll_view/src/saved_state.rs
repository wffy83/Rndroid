// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ScrollView.java
// Copyright (C) 2006 The Android Open Source Project

//! ScrollView.SavedState on the original View and Window Parcelable path.

use super::ScrollView;
use crate::native_abs_saved_state::{
    AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject,
};
use crate::native_view::BaseSavedState;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use std::{
    any::Any,
    sync::{Arc, PoisonError},
};

const CLASS: &str = "android.widget.ScrollView$SavedState";
const JELLY_BEAN_MR2: i32 = 18;

struct ScrollSavedState {
    base: BaseSavedState,
    position: i32,
}

impl SavedStateObject for ScrollSavedState {
    fn class_name(&self) -> &'static str {
        CLASS
    }

    fn describe_contents(&self) -> Result<i32, CallbackFailure> {
        Ok(self.base.describe_contents())
    }

    fn object_to_string_utf16(&self, identity: i32) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!(
            "ScrollView.SavedState{{{identity:x} scrollPosition={}}}",
            self.position
        )
        .encode_utf16()
        .collect())
    }

    fn abs_saved_state(&self) -> Option<&AbsSavedState> {
        Some(self.base.abs_saved_state())
    }

    fn view_base_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> {
        Some(&self.base)
    }

    fn scroll_view_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> {
        Some(self)
    }

    unsafe fn write_to_parcel(
        &self,
        destination: Option<&mut BorrowedParcel<'_>>,
        flags: i32,
    ) -> Result<(), CallbackFailure> {
        let out = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.base.write_to_parcel(Some(out), flags)? };
        proxy::write_int(out, self.position).map_err(status_to_callback_failure)
    }
}

/// Original ScrollView.SavedState.CREATOR after its class header has been consumed.
pub(crate) fn create_from_parcel(
    source: Option<&BorrowedParcel<'_>>,
    creator: &dyn SavedStateCreator,
) -> Result<SavedStateLease, CallbackFailure> {
    let (base, _super_state_lease) = BaseSavedState::read_fields(source, creator)?;
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    SavedState::new(Arc::new(ScrollSavedState {
        base,
        position: proxy::read_int(source),
    }))
    .rooted()
}

fn fields(state: &SavedStateLease) -> Result<&ScrollSavedState, CallbackFailure> {
    state
        .object()
        .scroll_view_saved_state()
        .and_then(|state| state.downcast_ref::<ScrollSavedState>())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

pub(super) fn position(state: &SavedStateLease) -> Result<i32, CallbackFailure> {
    Ok(fields(state)?.position)
}

impl ScrollView {
    fn saves_scroll_position(&self) -> Result<bool, CallbackFailure> {
        let context = self
            .frame
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(context.application_target_sdk()? > JELLY_BEAN_MR2)
    }

    pub(super) unsafe fn save_scroll_state(
        &self,
    ) -> Result<Option<SavedStateLease>, CallbackFailure> {
        let saves_position = self.saves_scroll_position()?;
        let view = self.frame.view();
        let parent = view.on_save_instance_state_super()?;
        if !saves_position {
            return Ok(parent);
        }
        let base = BaseSavedState::new(parent.as_ref())?;
        SavedState::new(Arc::new(ScrollSavedState {
            base,
            position: view.scroll()[1],
        }))
        .rooted()
        .map(Some)
    }

    pub(super) unsafe fn restore_scroll_state(
        &self,
        state: Option<&SavedStateLease>,
    ) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        if !self.saves_scroll_position()? {
            return unsafe { view.on_restore_instance_state_super(self, state) };
        }
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let parent = fields(state)?
            .base
            .abs_saved_state()
            .super_state()
            .map(SavedState::rooted)
            .transpose()?;
        unsafe { view.on_restore_instance_state_super(self, parent.as_ref())? };
        let retired = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .saved_state
            .replace(state.clone());
        drop(retired);
        view.request_layout()
    }
}
