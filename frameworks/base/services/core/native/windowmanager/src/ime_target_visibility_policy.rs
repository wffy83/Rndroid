// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS's distinct ImeTargetVisibilityPolicy instance in the original LocalServices registry.

use super::WindowManagerService;
use binder::SpIBinder;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::{add_typed_service, get_typed_service};
use native_framework::native_local_services::DuplicateService;
use std::sync::Arc;

const NAME: &str = "com.android.server.wm.ImeTargetVisibilityPolicy";

pub(crate) struct ImeTargetVisibilityPolicy {
    owner: Arc<WindowManagerService>,
}

impl ImeTargetVisibilityPolicy {
    pub(super) fn publish(owner: &Arc<WindowManagerService>) -> Result<(), DuplicateService> {
        let policy = Arc::new(Self { owner: Arc::clone(owner) });
        if add_typed_service(NAME, policy) == 0 {
            Ok(())
        } else {
            Err(DuplicateService)
        }
    }

    pub(crate) fn get() -> Option<Arc<Self>> {
        get_typed_service(NAME).map(|owner| owner.downcast::<Self>()
            .unwrap_or_else(|_| panic!("LocalServices provider {NAME} has the wrong type")))
    }

    pub(crate) fn show_ime_screenshot(&self, target: &SpIBinder, display_id: i32)
        -> Result<bool, CallbackFailure> {
        self.owner.global_lock_for_animator()?.with_lock(|| {
            let Some(window) = self.owner.window_for_client_token_locked(target) else { return Ok(false); };
            let root = self.owner.root_for_animator().map_err(super::display_area::ordering_failure)?;
            let Some(display) = root.display_content_for_window(display_id)? else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "WindowManager", &format!("Invalid displayId:{display_id}, fail to show ime screenshot"));
                return Ok(false);
            };
            display.attach_ime_screenshot_on_target(window, true)?;
            Ok(true)
        })
    }

    pub(crate) fn remove_ime_screenshot(&self, display_id: i32)
        -> Result<bool, CallbackFailure> {
        self.owner.global_lock_for_animator()?.with_lock(|| {
            let root = self.owner.root_for_animator().map_err(super::display_area::ordering_failure)?;
            let Some(display) = root.display_content_for_window(display_id)? else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "WindowManager", &format!("Invalid displayId:{display_id}, fail to remove ime screenshot"));
                return Ok(false);
            };
            display.remove_ime_surface_immediately()?;
            Ok(true)
        })
    }
}
