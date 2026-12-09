// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The policy GlobalActionsProvider registration and listener.
use crate::native_statusbar::service::StatusBarManagerService;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original LocalServices key.
pub const NAME: &str = "com.android.server.policy.GlobalActionsProvider";

/// Actual policy listener supplied to the same StatusBar provider.
pub trait GlobalActionsListener: Send + Sync {
    /// Called on registration/death with the actual current bar availability.
    fn on_global_actions_available_changed(&self, available: bool) -> Result<(), CallbackFailure>;
    /// Original SystemUI notification that the dialog is shown.
    fn on_global_actions_shown(&self) -> Result<(), CallbackFailure>;
    /// Original notification that the user dismissed the dialog.
    fn on_global_actions_dismissed(&self) -> Result<(), CallbackFailure>;
}

/// Looks up the same StatusBarManagerService published for GlobalActions.
pub(crate) fn get() -> Option<Arc<StatusBarManagerService>> {
    native_framework::native_local_services::get_typed_service(NAME).map(|owner| {
        owner.downcast().expect("GlobalActionsProvider provider type")
    })
}
