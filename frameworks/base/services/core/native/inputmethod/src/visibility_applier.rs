// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DefaultImeVisibilityApplier's original three-member constructor.
use crate::input_method::service::InputMethodManagerService;
use crate::input_method::visibility::InteractiveVisibility;
use crate::window_manager::ime_target_visibility_policy::ImeTargetVisibilityPolicy;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime;
use native_handler_runtime::CallbackFailure;
use native_framework::native_ime_tracker_token::Token;
use std::sync::{Arc, Weak};

pub(super) struct DefaultImeVisibilityApplier {
    service: Weak<InputMethodManagerService>,
    window_manager: Option<crate::window_manager::window_manager_local_service::WindowManagerInternalBinding>,
    policy: Option<Weak<ImeTargetVisibilityPolicy>>,
}
impl DefaultImeVisibilityApplier {
    pub(super) fn new(service: &Arc<InputMethodManagerService>) -> Self {
        // Preserve both fresh original LocalServices lookups and their legal nulls.
        Self { service: Arc::downgrade(service),
            window_manager: crate::window_manager::window_manager_local_service::WindowManagerInternal::get()
                .map(crate::window_manager::window_manager_local_service::WindowManagerInternal::into_binding),
            policy: ImeTargetVisibilityPolicy::get().map(|policy| Arc::downgrade(&policy)) }
    }
    pub(super) fn hide_explicit(&self, token: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().expect("actual visibility callback retains IMMS");
        service.hide_current_input_locked(token, 0, 37).map(|_| ())
    }

    pub(super) fn apply_ime_visibility(&self, window: Option<&binder::SpIBinder>, visible: bool,
        attached: bool, display: i32, stats: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        let logger = native_framework::native_ime_tracker::for_logging()?;
        if !visible && !attached { return logger.on_failed(stats.as_deref(), 17); }
        logger.on_progress(stats.as_deref(), 17)?;
        let wms = self.window_manager.as_ref().and_then(|binding| binding.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if visible { wms.show_ime_post_layout(window, stats) }
        else { wms.hide_ime(window, display, stats) }
    }

    pub(super) fn apply_interactive_visibility(&self, operation: InteractiveVisibility,
        target: Option<&binder::SpIBinder>, display_id: i32) -> Result<(), CallbackFailure> {
        let policy = self.policy.as_ref().and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match operation {
            InteractiveVisibility::ShowSnapshot => {
                let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                policy.show_ime_screenshot(target, display_id)?;
            }
            InteractiveVisibility::RemoveSnapshot => {
                policy.remove_ime_screenshot(display_id)?;
            }
        }
        Ok(())
    }
}
