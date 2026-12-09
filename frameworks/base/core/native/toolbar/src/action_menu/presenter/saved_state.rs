// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ActionMenuPresenter.java
//   Copyright (C) 2011 The Android Open Source Project

//! Original ActionMenuPresenter.SavedState containing the open submenu ID.
use super::Result;
use crate::native_abs_saved_state::{SavedState, SavedStateLease, SavedStateObject};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use std::sync::Arc;

struct PresenterState {
    open_submenu: i32,
}

impl SavedStateObject for PresenterState {
    fn class_name(&self) -> &'static str {
        "android.widget.ActionMenuPresenter$SavedState"
    }
    fn describe_contents(&self) -> Result<i32> {
        Ok(0)
    }

    fn object_to_string_utf16(&self, identity: i32) -> Result<Vec<u16>> {
        crate::native_java_lang_object::default_to_string(self.class_name(), identity)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }

    fn action_menu_presenter_state(&self) -> Option<i32> {
        Some(self.open_submenu)
    }

    unsafe fn write_to_parcel(
        &self,
        destination: Option<&mut BorrowedParcel<'_>>,
        _flags: i32,
    ) -> Result<()> {
        let out = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proxy::write_int(out, self.open_submenu).map_err(status_to_callback_failure)
    }
}

pub(super) fn new(open_submenu: i32) -> SavedState {
    SavedState::new(Arc::new(PresenterState { open_submenu }))
}

pub(crate) fn create_from_parcel(source: &BorrowedParcel<'_>) -> Result<SavedStateLease> {
    new(proxy::read_int(source)).rooted()
}

pub(super) fn id(state: &SavedStateLease) -> Result<i32> {
    state
        .object()
        .action_menu_presenter_state()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}
