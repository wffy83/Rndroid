// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/IconMenuView.java
//   Copyright (C) 2006 The Android Open Source Project

//! IconMenuView.SavedState keeps the original View state and focused child index.
use super::Result;
use crate::native_abs_saved_state::{
    AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject,
};
use crate::native_view::BaseSavedState;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use std::{any::Any, sync::Arc};

pub(crate) const CLASS: &str = "com.android.internal.view.menu.IconMenuView$SavedState";

struct IconMenuSavedState {
    base: BaseSavedState,
    focused_position: i32,
}

impl SavedStateObject for IconMenuSavedState {
    fn class_name(&self) -> &'static str {
        CLASS
    }
    fn describe_contents(&self) -> Result<i32> {
        Ok(self.base.describe_contents())
    }
    fn object_to_string_utf16(&self, identity: i32) -> Result<Vec<u16>> {
        Ok(format!("{CLASS}@{identity:x}").encode_utf16().collect())
    }
    fn abs_saved_state(&self) -> Option<&AbsSavedState> {
        Some(self.base.abs_saved_state())
    }
    fn view_base_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> {
        Some(&self.base)
    }
    fn icon_menu_focused_position(&self) -> Option<i32> {
        Some(self.focused_position)
    }

    unsafe fn write_to_parcel(
        &self,
        destination: Option<&mut BorrowedParcel<'_>>,
        flags: i32,
    ) -> Result<()> {
        let destination = destination.ok_or_else(null_pointer_failure)?;
        unsafe { self.base.write_to_parcel(Some(destination), flags)? };
        proxy::write_int(destination, self.focused_position).map_err(status_to_callback_failure)
    }
}

pub(super) fn save(
    parent: Option<&SavedStateLease>,
    focused_position: i32,
) -> Result<SavedStateLease> {
    SavedState::new(Arc::new(IconMenuSavedState {
        base: BaseSavedState::new(parent)?,
        focused_position,
    }))
    .rooted()
}

pub(super) fn restore(state: Option<&SavedStateLease>) -> Result<(Option<SavedStateLease>, i32)> {
    let state = state.ok_or_else(null_pointer_failure)?;
    let object = state.object();
    let position = object
        .icon_menu_focused_position()
        .ok_or_else(|| class_cast_message(None))?;
    let parent = object
        .abs_saved_state()
        .and_then(AbsSavedState::super_state)
        .map(SavedState::rooted)
        .transpose()?;
    Ok((parent, position))
}

pub(crate) fn create_from_parcel(
    source: &BorrowedParcel<'_>,
    creator: &dyn SavedStateCreator,
) -> Result<SavedStateLease> {
    let (base, _lease) = BaseSavedState::read_fields(Some(source), creator)?;
    let focused_position = proxy::read_int(source);
    SavedState::new(Arc::new(IconMenuSavedState {
        base,
        focused_position,
    }))
    .rooted()
}
