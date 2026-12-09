// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Toolbar.java
// Copyright (C) 2014 The Android Open Source Project

//! android.widget.Toolbar.SavedState and its original deferred overflow reopening.
use super::Toolbar;
use crate::{
    native_abs_saved_state::{AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject},
    native_view::{BaseSavedState, QueuedActionRoot, QueuedViewAction},
};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::sync::{Arc, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

struct ToolbarState {
    base: BaseSavedState,
    expanded_item: i32,
    overflow_open: bool,
}

impl SavedStateObject for ToolbarState {
    fn class_name(&self) -> &'static str {
        "android.widget.Toolbar$SavedState"
    }

    fn describe_contents(&self) -> Result<i32> {
        Ok(self.base.describe_contents())
    }

    fn object_to_string_utf16(&self, identity: i32) -> Result<Vec<u16>> {
        self.base.abs_saved_state().default_object_to_string(self.class_name(), identity)
    }

    fn abs_saved_state(&self) -> Option<&AbsSavedState> {
        Some(self.base.abs_saved_state())
    }

    fn view_base_saved_state(&self) -> Option<&(dyn std::any::Any + Send + Sync)> {
        Some(&self.base)
    }

    fn toolbar_saved_state(&self) -> Option<(i32, bool)> {
        Some((self.expanded_item, self.overflow_open))
    }

    unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32) -> Result<()> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.base.write_to_parcel(Some(destination), flags)? };
        proxy::write_int(destination, self.expanded_item).map_err(status_to_callback_failure)?;
        proxy::write_int(destination, i32::from(self.overflow_open)).map_err(status_to_callback_failure)
    }
}

pub(crate) fn create_from_parcel(source: &BorrowedParcel<'_>, creator: &dyn SavedStateCreator)
    -> Result<SavedStateLease> {
    let (base, _super_state) = BaseSavedState::read_fields(Some(source), creator)?;
    let expanded_item = proxy::read_int(source);
    let overflow_open = proxy::read_int(source) != 0;
    SavedState::new(Arc::new(ToolbarState { base, expanded_item, overflow_open })).rooted()
}

impl Toolbar {
    pub(super) unsafe fn save_toolbar_state(&self) -> Result<SavedStateLease> {
        let parent = self.group.view().on_save_instance_state_super()?;
        let base = BaseSavedState::new(parent.as_ref())?;
        let presenter = self.fields.lock().unwrap_or_else(PoisonError::into_inner).expanded_presenter.clone();
        let expanded_item = presenter.and_then(|presenter| presenter.item()).map_or(0, |item| item.id());
        let overflow_open = self.is_overflow_menu_showing();
        SavedState::new(Arc::new(ToolbarState { base, expanded_item, overflow_open })).rooted()
    }

    pub(super) unsafe fn restore_toolbar_state(&self, state: Option<&SavedStateLease>) -> Result<()> {
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?.object();
        let (expanded_item, overflow_open) = state.toolbar_saved_state()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let parent = state.abs_saved_state().and_then(AbsSavedState::super_state)
            .map(SavedState::rooted).transpose()?;
        unsafe { self.group.view().on_restore_instance_state_super(self, parent.as_ref())? };

        let (menu_view, has_presenter) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.menu_view.clone(), fields.expanded_presenter.is_some())
        };
        if expanded_item != 0 && has_presenter {
            if let Some(item) = menu_view.and_then(|view| view.peek_menu())
                .and_then(|menu| menu.find_item(expanded_item))
            {
                item.expand_action_view()?;
            }
        }
        if overflow_open {
            unsafe { self.post_overflow_restore()? };
        }
        Ok(())
    }

    unsafe fn post_overflow_restore(&self) -> Result<()> {
        let request = self.fields.lock().unwrap_or_else(PoisonError::into_inner).restore_overflow
            .get_or_insert_with(|| RestoreOverflow::new(self.same.clone())).clone();
        let view = self.group.view().reference()?;
        view.remove_queued_action(request.as_ref())?;
        unsafe { view.post_queued_action(request, 0)? };
        Ok(())
    }

    pub(super) fn cancel_overflow_restore(&self) -> Result<()> {
        let request = self.fields.lock().unwrap_or_else(PoisonError::into_inner).restore_overflow.clone();
        if let Some(request) = request {
            self.group.view().reference()?.remove_queued_action(request.as_ref())?;
        }
        Ok(())
    }
}

/// Lazily created on restoration. The View queue owns the action through
/// execution or cancellation and its weak owner cannot retain a detached View.
pub(super) struct RestoreOverflow {
    same: Weak<Self>,
    toolbar: Weak<Toolbar>,
    token: CallbackToken,
}

impl RestoreOverflow {
    fn new(toolbar: Weak<Toolbar>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { same: same.clone(), toolbar, token: CallbackToken::new() })
    }
}

impl QueuedViewAction for RestoreOverflow {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        Ok(self.same.upgrade().map(|action| QueuedActionRoot::new(action, None)))
    }

    unsafe fn run(&self) -> Result<()> {
        if let Some(toolbar) = self.toolbar.upgrade() {
            unsafe { toolbar.show_overflow_menu()? };
        }
        Ok(())
    }
}
