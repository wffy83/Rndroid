// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original H handleLaunchActivity and its success-only Record/pending-action suffix.
//! Unapproved Native receivers remain explicit at their actual invocation points;
//! they are neither skipped nor represented by a successful bootstrap/empty value.
use super::activity_client_record::{ActivityClientRecord, LaunchedActivityReference};
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::activity_transaction_actions::PendingTransactionActions;
use native_handler_runtime::CallbackFailure;
use std::{rc::Rc, sync::{Arc, Mutex}};

fn unpaired(detail: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, detail))
}

impl MainActivityThreadDispatcher {
    pub(super) fn handle_launch_activity(&self, record: &Rc<ActivityClientRecord>,
        pending: Option<&PendingTransactionActions>, device_id: i32,
        custom_intent: Option<Arc<Mutex<crate::native_intent::ParcelledIntent>>>)
        -> Result<Option<LaunchedActivityReference>, CallbackFailure> {
        // unscheduleGcIdler is the removed VM's GC mechanism, not PurgeIdler or Android
        // trim/idle work. The following original Android state write is still performed.
        self.set_some_activities_changed();
        if record.profiler_info().is_some() {
            // The actual nonnull producer is retained in r; it may not be replaced by
            // Inactive/null just to get past mProfiler.setProfiler/startProfiling.
            return Err(unpaired("ActivityThread nonnull ProfilerInfo setProfiler/startProfiling owner is not paired"));
        }
        let owner = self.owner();
        owner.handle_configuration_changed_for_launch()?;
        owner.update_device_id_for_non_ui_contexts_for_launch(device_id)?;

        if record.activity_info().flags & 0x200 != 0 {
            // ThreadedRenderer.sRendererEnabled initializes true. Its only Java writer
            // is initForSystemProcess; the actual non-system APP never executes that
            // writer. System-process launch still needs that original initializer/state.
            if self.is_system() {
                return Err(unpaired("ThreadedRenderer system-process sRendererEnabled initialization is not paired"));
            }
            crate::native_hardware_renderer::preload();
        }
        // initialize() calls getWindowManagerService, including legitimate null and its
        // original cached partial state. Do not call getWindowSession or fabricate roots.
        crate::native_window_manager_global::get_window_manager_service_platform()
            .map_err(|error| match error {
                crate::native_window_manager_global_client::Error::Binder(status) =>
                    native_binder_death::failure::status_to_callback_failure(status),
                crate::native_window_manager_global_client::Error::Animation(failure) => failure,
            })?;

        crate::native_graphics_environment::hint_activity_launch();

        // H retains this same Rc and owner-thread capability throughout factory/APP calls.
        let activity = unsafe { self.perform_launch_activity(record, custom_intent)? };
        if activity.is_some() {
            record.set_created_configuration(owner.configuration_after_launch()?);
            self.report_size_configurations_after_launch(record)?;
            let resident = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let finished = resident.base_reference().is_finished();
            if !finished {
                if let Some(pending) = pending {
                    pending.set_old_state(record.state());
                    pending.set_restore_instance_state(true);
                    pending.set_call_on_post_create(true);
                }
            }
        } else {
            crate::native_activity_task_manager_framework::activity_client::
                ActivityClient::get_instance().finish_activity(Some(record.token()), 0, None, 0)?;
        }
        Ok(activity)
    }

    fn report_size_configurations_after_launch(&self, record: &Rc<ActivityClientRecord>)
        -> Result<(), CallbackFailure> {
        if self.owner().activity_destroy_item(record.token()).is_some() { return Ok(()); }
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // getResources is an actual virtual call before the original AssetManager size
        // query. Its lease/image stays live across that receiver and any returned CF.
        let resources = unsafe { activity.callbacks().resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(configurations) = (unsafe { crate::native_system_resources::reference_size_configurations(
            resources.borrowed_handle())? }) else { return Ok(()); };
        record.set_size_configurations(Some(&configurations));
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .report_size_configurations(Some(record.token()), record.size_configurations())
    }
}
