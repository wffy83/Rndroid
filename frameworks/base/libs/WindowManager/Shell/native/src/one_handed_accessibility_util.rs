// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedAccessibilityUtil constructor reads, without future announcement UI.
use crate::one_handed_settings_util::resources;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Same original helper fields and process-shared AccessibilityManager input.
pub struct OneHandedAccessibilityUtil {
    _manager: native_accessibility_manager_client::AccessibilityManager,
    _start_description: Arc<Vec<u16>>,
    _stop_description: Arc<Vec<u16>>,
    _package_name: String,
    _description: Option<Arc<Vec<u16>>>,
}
impl OneHandedAccessibilityUtil {
    /// Original getInstance, package name, start string, then stop string order.
    pub fn new(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let actual = context.rooted()?;
        let view = Context::from_borrowed(actual.as_abi());
        let manager = native_accessibility_manager_client::AccessibilityManager::get_instance_from_context(
            view.as_abi())?;
        let package = view.package_name();
        let start = crate::display_layout::context_resources(&view)?
            .text(resources::ACCESSIBILITY_ACTION_START_ONE_HANDED)
            .map_err(|original| original.into_callback_failure())?;
        let stop = crate::display_layout::context_resources(&view)?
            .text(resources::ACCESSIBILITY_ACTION_STOP_ONE_HANDED)
            .map_err(|original| original.into_callback_failure())?;
        Ok(Arc::new(Self { _manager: manager, _package_name: package,
            _start_description: Arc::new(start), _stop_description: Arc::new(stop), _description: None }))
    }
}
