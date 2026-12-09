// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original nullable DisplayWindowPolicyController on its actual display.
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use crate::window_manager::display_content::DisplayContent;
use crate::display_service::local_service::DisplayManagerInternal;
use native_framework::native_handler_runtime::CallbackFailure;
use std::{any::Any, sync::{Arc, Weak, atomic::{AtomicBool, Ordering}}};
#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayWindowPolicyControllerHelper {
    display_content: Weak<DisplayContent>,
    top_running_activity: Option<Arc<dyn Any + Send + Sync>>,
    running_uids: Vec<i32>,
    controller_verified_absent: AtomicBool,
}
impl DisplayWindowPolicyControllerHelper {
    pub(in crate::window_manager) fn on_running_activity_changed(&self) -> Result<(), CallbackFailure> {
        if self.controller_verified_absent.load(Ordering::Relaxed) { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "DisplayWindowPolicyController live running-activity callbacks are not paired")))
    }
    pub(in crate::window_manager) fn new(display_content: &Arc<DisplayContent>, display_manager_internal: &DisplayManagerInternal,
        display_id: i32) -> Result<Arc<Self>, CallbackFailure> {
        let helper = Arc::new(Self { display_content: Arc::downgrade(display_content),
            top_running_activity: None, running_uids: Vec::new(), controller_verified_absent: AtomicBool::new(false) });
        display_manager_internal.require_absent_display_window_policy_controller(display_id)?;
        helper.controller_verified_absent.store(true, Ordering::Relaxed);
        Ok(helper)
    }
    pub(in crate::window_manager) fn has_controller(&self) -> Result<bool, CallbackFailure> {
        if self.controller_verified_absent.load(Ordering::Relaxed) { return Ok(false); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Actual non-null DisplayWindowPolicyController flag-change receiver is not paired")))
    }
    pub(in crate::window_manager) fn can_show_tasks_in_host_device_recents(&self) -> Result<bool, CallbackFailure> {
        // Construction already queries DMI and admits only displays without a
        // policy controller. This is the original helper's no-controller branch.
        self.has_controller().map(|present| !present)
    }
    pub(in crate::window_manager) fn can_activity_be_launched(&self,
        _info: &native_package_manager_internal_client::ResolvedActivity,
        _intent: &native_framework::native_intent::Intent, _windowing_mode: i32,
        _launching_from_display_id: i32, _new_task: bool) -> Result<bool, CallbackFailure> {
        if self.controller_verified_absent.load(Ordering::Relaxed) { return Ok(true); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Actual non-null DisplayWindowPolicyController launch policy is not paired")))
    }
}

impl DisplayWindowPolicyControllerHelper {
    pub(in crate::window_manager) fn dump_anr(&self,_writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        _prefix:&[u16])->Result<(),CallbackFailure>{
        // The original nullable controller is checked through its real DMI
        // constructor receipt. No null is inferred from a missing dump API.
        if self.has_controller()? {
            return Err(crate::window_manager::display_area::ordering_failure(
                "Actual non-null DisplayWindowPolicyController.dump receiver is not paired"));
        }
        Ok(())
    }
}
