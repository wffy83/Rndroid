// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ActivityRelaunchItem and its same-token recreation on ActivityThread MAIN.

#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::{
    activity_client_record::{ActivityClientRecord, ON_PAUSE, ON_START, ON_STOP},
    activity_main_dispatcher::MainActivityThreadDispatcher,
    activity_transaction::{ActivityLifecycleItem, ClientTransaction, ClientTransactionItem},
    activity_transaction_actions::PendingTransactionActions,
    activity_transaction_items::{PauseActivityItem, ResumeActivityItem, StartActivityItem, StopActivityItem},
    lock_unpoisoned, ActivityThreadDispatcher, ActivityThreadEvent,
};
use binder::SpIBinder;
use crate::native_activity_task_manager_framework::activity_client::ActivityClient;
use crate::native_application_thread_client::launch_activity_transport::ActivityRelaunchData;
use crate::native_configuration::ConfigurationReference;
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions};
use std::fmt;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

pub(super) struct ActivityRelaunchItem {
    data: ActivityRelaunchData,
    schedule: AtomicBool,
    already_scaled: bool,
}

impl ActivityRelaunchItem {
    pub(super) fn new(data: ActivityRelaunchData) -> Self {
        Self { data, schedule: AtomicBool::new(false), already_scaled: false }
    }
}

impl fmt::Debug for ActivityRelaunchItem {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_struct("ActivityRelaunchItem")
            .field("config_changes", &self.data.config_changes)
            .field("preserve_window", &self.data.preserve_window)
            .finish()
    }
}

impl ClientTransactionItem for ActivityRelaunchItem {
    fn pre_execute(self: Arc<Self>, client: &ActivityThreadDispatcher,
        token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let token = token.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut data = self.data.clone();
        if !self.already_scaled {
            for configuration in [&mut data.global_configuration, &mut data.override_configuration] {
                let mut value = configuration.snapshot();
                crate::native_default_compatibility_info_client::apply_override_scale_if_needed(&mut value);
                *configuration = ConfigurationReference::from_value(value);
            }
        }
        let schedule = crate::native_resources_manager::with_object_monitor(|| {
            let mut requests = lock_unpoisoned(&client.relaunching_activities);
            if let Some(pending) = requests.get_mut(token) {
                append(&mut pending.pending_results, data.pending_results);
                append(&mut pending.pending_new_intents, data.pending_new_intents);
                pending.config_changes |= data.config_changes;
                pending.global_configuration = data.global_configuration;
                pending.override_configuration = data.override_configuration;
                Ok::<_, CallbackFailure>(false)
            } else {
                requests.insert(token.clone(), data);
                Ok(true)
            }
        })?;
        self.schedule.store(schedule, Ordering::Release);
        Ok(())
    }

    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        if !self.schedule.load(Ordering::Acquire) { return Ok(()); }
        let token = token.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_trace_client::trace_begin(native_trace_client::TAG_ACTIVITY_MANAGER, Some("activityRestart"));
        client.relaunch_activity(token, pending)?;
        native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
        Ok(())
    }

    fn post_execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let token = token.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let record = client.activity_record(token).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        ActivityClient::get_instance().activity_relaunched(Some(record.token()))
    }
}

fn append<T>(target: &mut Option<Vec<T>>, incoming: Option<Vec<T>>) {
    if let Some(incoming) = incoming {
        target.get_or_insert_with(Vec::new).extend(incoming);
    }
}

impl ActivityThreadDispatcher {
    pub(super) fn take_relaunch_request(&self, token: &SpIBinder)
        -> Result<Option<ActivityRelaunchData>, CallbackFailure> {
        crate::native_resources_manager::with_object_monitor(|| {
            let retired = lock_unpoisoned(&self.relaunching_activities).remove(token);
            Ok(retired)
        })
    }
}

impl MainActivityThreadDispatcher {
    pub(super) fn schedule_relaunch_activity_if_possible(&self, record: &ActivityClientRecord,
        preserve_window: bool) -> Result<(), CallbackFailure> {
        if record.activity().is_some_and(|activity| activity.base_reference().is_finished())
            || !record.token().is_remote() {
            return Ok(());
        }
        if preserve_window && record.window().is_some() {
            record.set_preserve_window(true);
        }
        const RELAUNCH_ACTIVITY: i32 = 160;
        let owner = self.owner();
        let handler = lock_unpoisoned(&owner.main_handler).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let object = Some(record.relaunch_message_token);
        handler.handler().remove_messages_with_token(RELAUNCH_ACTIVITY, object)
            .map_err(CallbackFailure::new)?;
        match handler.send(ActivityThreadEvent::RelaunchActivity(record.token().clone()),
            MessageOptions { what: RELAUNCH_ACTIVITY, object_token: object, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(super) fn handle_relaunch_activity_locally(&self, token: &SpIBinder) -> Result<(), CallbackFailure> {
        let Some(record) = self.activity_record(token) else {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "ActivityThread",
                "Activity to relaunch no longer exists");
            return Ok(());
        };
        let previous = record.lifecycle_state();
        if !(ON_START..=ON_STOP).contains(&previous) {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "ActivityThread",
                &format!("Activity state must be in [ON_START..ON_STOP] in order to be relaunched, current state is {previous}"));
            return Ok(());
        }
        ActivityClient::get_instance().activity_local_relaunch(Some(token))?;
        let global = match record.created_configuration() {
            Some(configuration) => configuration,
            None => self.owner().configuration_after_launch()?,
        };
        let callback = Arc::new(ActivityRelaunchItem {
            data: ActivityRelaunchData {
                pending_results: None,
                pending_new_intents: None,
                config_changes: 0,
                global_configuration: ConfigurationReference::from_value(global),
                override_configuration: record.override_configuration().unwrap_or_else(ConfigurationReference::new),
                preserve_window: record.preserve_window(),
            },
            schedule: AtomicBool::new(false),
            // Client-side configuration has already had compatibility scaling applied.
            already_scaled: true,
        });
        let request: Arc<dyn ActivityLifecycleItem> = match previous {
            ON_START => Arc::new(StartActivityItem { activity_options: None }),
            ON_PAUSE => Arc::new(PauseActivityItem {
                finished: false, user_leaving: false, config_changes: 0,
                dont_report: true, auto_entering_pip: false,
            }),
            ON_STOP => Arc::new(StopActivityItem { config_changes: 0 }),
            _ => Arc::new(ResumeActivityItem {
                process_state: 0, update_process_state: false, is_forward: false,
                should_send_compat_fake_focus: false,
            }),
        };
        self.execute_local_transaction(ClientTransaction::new(
            Some(token.clone()), Some(vec![Some(callback)]), Some(request)))
    }

    fn relaunch_activity(&self, token: &SpIBinder, pending: &PendingTransactionActions)
        -> Result<(), CallbackFailure> {
        self.set_some_activities_changed();
        let data = self.owner().take_relaunch_request(token)?;
        let Some(data) = data else { return Ok(()); };
        let device_id = self.owner().update_configuration_before_relaunch(data.global_configuration.snapshot())?;
        let Some(record) = self.activity_record(token) else { return Ok(()); };
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        let custom_intent = base.launch_intent();
        base.add_configuration_change_flags(data.config_changes);
        record.set_preserve_window(data.preserve_window);
        base.set_changing_configurations();
        if !record.paused() {
            self.perform_pause_activity(&record, false, "handleRelaunchActivity", None)?;
        }
        if !record.stopped() {
            self.call_activity_on_stop(&record, true, "handleRelaunchActivity")?;
        }
        self.handle_destroy_activity(&record, false, data.config_changes, true, "handleRelaunchActivity")?;
        record.prepare_instance_replacement(data);
        drop(activity);
        self.handle_launch_activity(&record, Some(pending), device_id, custom_intent)?;
        Ok(())
    }
}
