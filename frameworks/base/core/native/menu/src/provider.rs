// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ActionProvider.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/android/view/ActionProvider.java
use super::{popup::lock, MenuBuilder, MenuItem, Result};
use crate::native_view::ViewBinding;
use native_handler_runtime::{CallbackFailure, LooperError};
use std::sync::{Arc, Mutex};

pub(crate) type VisibilityListener = dyn Fn(bool) -> Result<()> + Send + Sync;

/// Virtual behavior supplied by the actual subclass on the constructing owner.
pub(super) trait Operations: Send + Sync {
    fn create_view(&self, item: Option<&Arc<MenuItem>>) -> Result<Option<ViewBinding>>;
    fn perform_default_action(&self) -> Result<bool>;
    fn has_submenu(&self) -> Result<bool>;
    fn prepare_submenu(&self, submenu: &Arc<MenuBuilder>) -> Result<()>;
    fn overrides_item_visibility(&self) -> Result<bool>;
    fn is_visible(&self) -> Result<bool>;
}

#[derive(Default)]
struct Listeners {
    // The item-side notification contains a weak edge back to its Menu.
    visibility: Option<Arc<VisibilityListener>>,
    sub_ui: Option<Arc<VisibilityListener>>,
}

pub(crate) struct ActionProvider {
    operations: Box<dyn Operations>,
    listeners: Mutex<Listeners>,
    owner: std::thread::ThreadId,
}

impl ActionProvider {
    pub(super) fn new(operations: Box<dyn Operations>) -> Arc<Self> {
        Arc::new(Self {
            operations,
            listeners: Mutex::new(Listeners::default()),
            owner: std::thread::current().id(),
        })
    }

    pub(super) fn check_owner(&self) -> Result<()> {
        if self.owner == std::thread::current().id() {
            Ok(())
        } else {
            Err(CallbackFailure::new(LooperError::WrongThread))
        }
    }

    pub(super) fn create_action_view(
        &self,
        item: Option<&Arc<MenuItem>>,
    ) -> Result<Option<ViewBinding>> {
        self.operations.create_view(item)
    }

    pub(super) fn perform_default_action(&self) -> Result<bool> {
        self.operations.perform_default_action()
    }

    pub(super) fn has_submenu(&self) -> Result<bool> {
        self.operations.has_submenu()
    }

    pub(super) fn prepare_submenu(&self, submenu: &Arc<MenuBuilder>) -> Result<()> {
        self.operations.prepare_submenu(submenu)
    }

    pub(super) fn overrides_item_visibility(&self) -> Result<bool> {
        self.operations.overrides_item_visibility()
    }

    pub(super) fn is_visible(&self) -> Result<bool> {
        self.operations.is_visible()
    }

    pub(super) fn refresh_visibility(&self) -> Result<()> {
        let has_listener = lock(&self.listeners).visibility.is_some();
        if has_listener && self.overrides_item_visibility()? {
            let listener = lock(&self.listeners)
                .visibility
                .clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            listener(self.is_visible()?)?;
        }
        Ok(())
    }

    pub(super) fn set_visibility_listener(&self, listener: Option<Arc<VisibilityListener>>) {
        let previous = std::mem::replace(&mut lock(&self.listeners).visibility, listener);
        if previous.is_some() {
            crate::native_log_output::warning(
                crate::native_log_output::MAIN,
                "ActionProvider",
                "setVisibilityListener: Replacing a live ActionProvider.VisibilityListener",
            );
        }
        drop(previous);
    }

    pub(crate) fn set_sub_ui_visibility_listener(&self, listener: Option<Arc<VisibilityListener>>) {
        let previous = std::mem::replace(&mut lock(&self.listeners).sub_ui, listener);
        drop(previous);
    }

    pub(crate) fn sub_ui_visibility_changed(&self, visible: bool) -> Result<()> {
        let listener = lock(&self.listeners).sub_ui.clone();
        listener.map_or(Ok(()), |listener| listener(visible))
    }

    pub(super) fn reset(&self) {
        let previous = std::mem::take(&mut *lock(&self.listeners));
        drop(previous);
    }
}
