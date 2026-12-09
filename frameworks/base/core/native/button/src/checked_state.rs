// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/CheckedTextView.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/java/android/widget/CompoundButton.java
//   Copyright (C) 2007 The Android Open Source Project

//! Shared Parcel encoding for the distinct CompoundButton and CheckedTextView saved states.
use native_handler_runtime::CallbackFailure;
type Result<T> = std::result::Result<T, CallbackFailure>;
use crate::{
    native_abs_saved_state::{
        AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject,
    },
    native_view::BaseSavedState,
};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use std::{any::Any, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Widget {
    CompoundButton,
    CheckedTextView,
}

impl Widget {
    fn class(self) -> &'static str {
        match self {
            Self::CompoundButton => "android.widget.CompoundButton$SavedState",
            Self::CheckedTextView => "android.widget.CheckedTextView$SavedState",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::CompoundButton => "CompoundButton",
            Self::CheckedTextView => "CheckedTextView",
        }
    }
}
const PARCEL_VALUE_NULL: i32 = -1;
const PARCEL_VALUE_BOOLEAN: i32 = 9;

struct CheckedState {
    base: BaseSavedState,
    widget: Widget,
    checked: bool,
}

impl SavedStateObject for CheckedState {
    fn class_name(&self) -> &'static str {
        self.widget.class()
    }
    fn describe_contents(&self) -> Result<i32> {
        Ok(self.base.describe_contents())
    }
    fn object_to_string_utf16(&self, identity: i32) -> Result<Vec<u16>> {
        Ok(format!(
            "{}.SavedState{{{identity:x} checked={}}}",
            self.widget.name(), self.checked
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
    fn checked_widget_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> {
        Some(self)
    }

    unsafe fn write_to_parcel(
        &self,
        destination: Option<&mut BorrowedParcel<'_>>,
        flags: i32,
    ) -> Result<()> {
        let out = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.base.write_to_parcel(Some(out), flags)? };
        proxy::write_int(out, PARCEL_VALUE_BOOLEAN).map_err(status_to_callback_failure)?;
        proxy::write_int(out, i32::from(self.checked)).map_err(status_to_callback_failure)
    }
}

pub(crate) fn create_from_parcel(
    widget: Widget,
    source: Option<&BorrowedParcel<'_>>,
    creator: &dyn SavedStateCreator,
) -> Result<SavedStateLease> {
    let (base, _bridge) = BaseSavedState::read_fields(source, creator)?;
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let tag = proxy::read_int(source);
    let checked = match tag {
        PARCEL_VALUE_BOOLEAN => proxy::read_int(source) == 1,
        PARCEL_VALUE_NULL => return Err(native_throwable_sdk::null_pointer_failure()),
        _ => return Err(native_throwable_sdk::class_cast_message(None)),
    };
    SavedState::new(Arc::new(CheckedState { base, widget, checked })).rooted()
}

pub(crate) fn save(widget: Widget, parent: Option<&SavedStateLease>,
    checked: impl FnOnce() -> Result<bool>) -> Result<SavedStateLease> {
    let base = BaseSavedState::new(parent)?;
    let checked = checked()?;
    SavedState::new(Arc::new(CheckedState { base, widget, checked })).rooted()
}

pub(crate) fn restore(widget: Widget, state: Option<&SavedStateLease>) -> Result<(Option<SavedStateLease>, bool)> {
    let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let state = state.object().checked_widget_saved_state()
        .and_then(|state| state.downcast_ref::<CheckedState>())
        .filter(|state| state.widget == widget)
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let parent = state.base.abs_saved_state().super_state().map(SavedState::rooted).transpose()?;
    Ok((parent, state.checked))
}
