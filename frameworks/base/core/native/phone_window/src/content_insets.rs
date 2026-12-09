// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
// Copyright (C) 2006 The Android Open Source Project

//! Same PhoneWindow static default content Insets listener and its original
//! mDecorFitsSystemWindows writer. It never constructs or attaches a Decor/Root.
use crate::native_phone_window::PhoneWindow;
use crate::native_graphics_insets::Insets;
use native_handler_runtime::CallbackFailure;
use crate::native_window_content_insets::{ContentInsetsResult, ContentInsetsView,
    OnContentApplyWindowInsetsListener};
use crate::native_window_insets::WindowInsets;
use once_cell::sync::OnceCell;
use std::sync::Arc;

struct DefaultContentInsetsApplier;
static DEFAULT_APPLIER: OnceCell<Arc<DefaultContentInsetsApplier>> = OnceCell::new();
fn default_applier() -> Arc<dyn OnContentApplyWindowInsetsListener> {
    DEFAULT_APPLIER.get_or_init(|| Arc::new(DefaultContentInsetsApplier)).clone()
}
impl OnContentApplyWindowInsetsListener for DefaultContentInsetsApplier {
    unsafe fn on_content_apply_window_insets(&self, view: Option<Arc<dyn ContentInsetsView>>,
        insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<ContentInsetsResult>>, CallbackFailure> {
        if view.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_system_ui_visibility()? & 0x600 != 0 {
            return Ok(Some(Arc::new(ContentInsetsResult {
                first: Some(Insets::none()), second: insets,
            })));
        }
        let insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let local = insets.system_window_insets();
        let propagated = Arc::new(insets.inset(local.values())?.consume_system_window_insets());
        Ok(Some(Arc::new(ContentInsetsResult { first: Some(local), second: Some(propagated) })))
    }
}

impl PhoneWindow {
    /// Original setter commits before querying the existing Decor/Root. A
    /// subsequent callback/traversal failure does not undo this Window field.
    /// # Safety
    /// This actual PhoneWindow/Context/component is retained on its main owner.
    pub unsafe fn set_decor_fits_system_windows(&self, decor_fits: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .decor_fits_system_windows = decor_fits;
        self.apply_decor_fits_system_windows()
    }
    /// Reads the same Window's original decor-fitting flag.
    pub fn decor_fits_system_windows(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .decor_fits_system_windows
    }
    pub(super) unsafe fn apply_decor_fits_system_windows(&self) -> Result<(), CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        let root = match decor {
            Some(decor) => decor.view().get_view_root_impl()?,
            None => None,
        };
        if let Some(root) = root {
            let listener = self.decor_fits_system_windows().then(default_applier);
            root.set_on_content_apply_window_insets_listener(listener)?;
        }
        Ok(())
    }
}
