// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsSpinner.java
//   Copyright (C) 2006 The Android Open Source Project

//! Parcelable bodies of android.widget.AbsSpinner.SavedState and Spinner.SavedState.

use super::super::Result;
use binder::binder_impl::BorrowedParcel;
use crate::{
    native_abs_saved_state::{AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject},
    native_view::BaseSavedState,
};
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use std::{any::Any, sync::Arc};

pub(crate) const ABS_CLASS: &str = "android.widget.AbsSpinner$SavedState";
pub(crate) const SPINNER_CLASS: &str = "android.widget.Spinner$SavedState";

struct SpinnerState {
    base: BaseSavedState,
    selected_id: i64,
    position: i32,
    popup: Option<bool>,
}

impl SavedStateObject for SpinnerState {
    fn class_name(&self) -> &'static str {
        if self.popup.is_some() { SPINNER_CLASS } else { ABS_CLASS }
    }

    fn describe_contents(&self) -> Result<i32> { Ok(self.base.describe_contents()) }

    fn object_to_string_utf16(&self, identity_hash_code: i32) -> Result<Vec<u16>> {
        Ok(format!("AbsSpinner.SavedState{{{identity_hash_code:x} selectedId={} position={}}}",
            self.selected_id, self.position).encode_utf16().collect())
    }

    fn abs_saved_state(&self) -> Option<&AbsSavedState> { Some(self.base.abs_saved_state()) }

    fn view_base_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { Some(&self.base) }

    fn spinner_saved_state(&self) -> Option<(i64, i32, Option<bool>)> {
        Some((self.selected_id, self.position, self.popup))
    }

    unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
        -> Result<()> {
        let out = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.base.write_to_parcel(Some(out), flags)? };
        proxy::write_long(out, self.selected_id).map_err(status_to_callback_failure)?;
        proxy::write_int(out, self.position).map_err(status_to_callback_failure)?;
        if let Some(popup) = self.popup {
            // Parcel.writeByte uses a widened signed slot.
            proxy::write_int(out, i32::from(popup)).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }
}

pub(in crate::native_adapter) fn new(parent: Option<&SavedStateLease>, selected_id: i64, position: i32, popup: Option<bool>)
    -> Result<SavedStateLease> {
    let base = BaseSavedState::new(parent)?;
    SavedState::new(Arc::new(SpinnerState { base, selected_id, position, popup })).rooted()
}

pub(crate) fn create_from_parcel(source: &BorrowedParcel<'_>, creator: &dyn SavedStateCreator,
    spinner: bool) -> Result<SavedStateLease> {
    let (base, _parent) = BaseSavedState::read_fields(Some(source), creator)?;
    let selected_id = source.read::<i64>().map_err(read_failure)?;
    let position = source.read::<i32>().map_err(read_failure)?;
    let popup = if spinner { Some((source.read::<i32>().map_err(read_failure)? as i8) != 0) } else { None };
    SavedState::new(Arc::new(SpinnerState { base, selected_id, position, popup })).rooted()
}

fn read_failure(status: binder::StatusCode) -> native_handler_runtime::CallbackFailure {
    status_to_callback_failure(status.into())
}
