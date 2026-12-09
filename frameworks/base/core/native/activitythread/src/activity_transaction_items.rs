// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Original lifecycle transaction requests on the same ActivityThread main H.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::activity_client_record::{ActivityClientRecord, ON_START, ON_RESUME, ON_PAUSE,
    ON_STOP, ON_DESTROY};
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::activity_transaction::{ActivityLifecycleItem, ClientTransactionItem};
use super::activity_transaction_actions::PendingTransactionActions;
use super::ActivityThreadDispatcher;
use binder::SpIBinder;
use crate::native_activity_options::ActivityOptionsReference;
use native_handler_runtime::CallbackFailure;
use std::{fmt, rc::Rc, sync::Arc};

// ActivityTransactionItem resolves the record and Activity in this order on H, never
// on Binder preExecute. A valid token does not by itself prove attached APP publication.
fn activity_record(client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
    item: &dyn fmt::Debug) -> Result<Rc<ActivityClientRecord>, CallbackFailure> {
    let record = token.and_then(|token| client.activity_record(token)).ok_or_else(|| {
        let message: Vec<u16> = format!(
            "Activity client record must not be null to execute transaction item: {item:?}")
            .to_utf16_vec();
        native_throwable_sdk::illegal_argument_message(Some(&message))
    })?;
    if record.activity().is_none() {
        let message: Vec<u16> = format!(
            "Activity must not be null to execute transaction item: {item:?}")
            .to_utf16_vec();
        return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
    }
    Ok(record)
}

fn begin(name: &str) {
    native_trace_client::trace_begin(native_trace_client::TAG_ACTIVITY_MANAGER, Some(name));
}

pub(super) struct NewIntentItem {
    pub(super) intents: Option<crate::native_application_thread_client::launch_activity_transport::PendingNewIntents>,
    pub(super) resume: bool,
}

impl fmt::Debug for NewIntentItem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("NewIntentItem").field("resume", &self.resume)
            .field("count", &self.intents.as_ref().map(Vec::len)).finish()
    }
}

impl ClientTransactionItem for NewIntentItem {
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin("activityNewIntent");
        client.check_and_block_for_network_access()?;
        client.deliver_new_intents(&record,
            self.intents.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
        Ok(())
    }

    fn post_execution_state(&self) -> i32 {
        if self.resume { ON_RESUME } else { super::activity_transaction_helper::UNDEFINED }
    }
}
fn end() {
    native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
}

// ConfigurationChange/MoveToDisplay are real ClientTransaction callbacks. Their
// same item passes the Executor's pre-destroyed guard before main-H record lookup.
pub(super) struct ActivityConfigurationChangeItem {
    pub configuration: crate::native_configuration::ConfigurationReference,
    pub display_id: i32,
}
impl fmt::Debug for ActivityConfigurationChangeItem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct(if self.display_id == -1 { "ActivityConfigurationChangeItem" }
            else { "MoveToDisplayItem" })
            .field("configuration", &self.configuration.snapshot())
            .field("display_id", &self.display_id).finish()
    }
}
impl ClientTransactionItem for ActivityConfigurationChangeItem {
    fn pre_execute(self: Arc<Self>, client: &ActivityThreadDispatcher,
        token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let mut configuration = self.configuration.snapshot();
        crate::native_default_compatibility_info_client::apply_override_scale_if_needed(&mut configuration);
        self.configuration.set_to(&configuration);
        let token = token.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        client.update_pending_activity_configuration(token, &self.configuration);
        Ok(())
    }
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin(if self.display_id == -1 { "activityConfigChanged" } else { "activityMovedToDisplay" });
        client.handle_activity_configuration_changed(&record, &self.configuration,
            self.display_id, true)?;
        end();
        Ok(())
    }
}

pub(super) struct TopResumedActivityChangeItem { pub on_top: bool }
impl fmt::Debug for TopResumedActivityChangeItem {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "TopResumedActivityChangeItem{{onTop={}}}", self.on_top)
    }
}
impl ClientTransactionItem for TopResumedActivityChangeItem {
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin("topResumedActivityChangeItem");
        client.handle_top_resumed_activity_changed(&record, self.on_top,
            "topResumedActivityChangeItem")?;
        // Original traceEnd is on normal return, not finally.
        end();
        Ok(())
    }
    fn post_execute(&self, _client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        if self.on_top { return Ok(()); }
        // Always ACK a loss after successful execute, including non-RESUMED records.
        super::activity_transaction_executor::activity_window_diag("top_resumed_loss_ack.enter", None,
            format_args!("token_present={}", token.is_some()), None);
        let result = crate::native_activity_task_manager_framework::activity_client::ActivityClient::
            get_instance().activity_top_resumed_state_lost();
        // Do not inspect or recapture a returned failure for this observation.
        super::activity_transaction_executor::activity_window_diag("top_resumed_loss_ack.return", None,
            format_args!("ok={} failure_readout=NOT_OBSERVED", result.is_ok()), None);
        result
    }
}

pub(super) struct StartActivityItem { pub activity_options: Option<ActivityOptionsReference> }
impl fmt::Debug for StartActivityItem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("StartActivityItem").field("options_present", &self.activity_options.is_some())
            .finish()
    }
}
impl ClientTransactionItem for StartActivityItem {
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin("startActivityItem");
        client.handle_start_activity(&record, Some(pending), self.activity_options.as_ref())?;
        // Original traceEnd is after normal dispatch, not a newly introduced finally.
        end();
        Ok(())
    }
}
impl ActivityLifecycleItem for StartActivityItem { fn target_state(&self) -> i32 { ON_START } }

#[derive(Debug)]
pub(super) struct ResumeActivityItem {
    pub process_state: i32,
    pub update_process_state: bool,
    pub is_forward: bool,
    pub should_send_compat_fake_focus: bool,
}
impl ClientTransactionItem for ResumeActivityItem {
    fn pre_execute(self: Arc<Self>, client: &ActivityThreadDispatcher, _token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        if self.update_process_state { client.update_process_state(self.process_state, false); }
        Ok(())
    }
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin("activityResume");
        client.handle_resume_activity(&record, true, self.is_forward,
            self.should_send_compat_fake_focus, "RESUME_ACTIVITY")?;
        end();
        Ok(())
    }
    fn post_execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let handles_exit = client.is_handle_splash_screen_exit(token)?;
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::
            get_instance().activity_resumed(token, handles_exit)
    }
}
impl ActivityLifecycleItem for ResumeActivityItem { fn target_state(&self) -> i32 { ON_RESUME } }

#[derive(Debug)]
pub(super) struct PauseActivityItem {
    pub finished: bool,
    pub user_leaving: bool,
    pub config_changes: i32,
    pub dont_report: bool,
    pub auto_entering_pip: bool,
}
impl ClientTransactionItem for PauseActivityItem {
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin("activityPause");
        client.handle_pause_activity(&record, self.finished, self.user_leaving,
            self.config_changes, self.auto_entering_pip, pending, "PAUSE_ACTIVITY_ITEM")?;
        end();
        Ok(())
    }
    fn post_execute(&self, _client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        if self.dont_report { return Ok(()); }
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::
            get_instance().activity_paused(token)
    }
}
impl ActivityLifecycleItem for PauseActivityItem { fn target_state(&self) -> i32 { ON_PAUSE } }

#[derive(Debug)]
pub(super) struct StopActivityItem { pub config_changes: i32 }
impl ClientTransactionItem for StopActivityItem {
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin("activityStop");
        client.handle_stop_activity(&record, self.config_changes, pending, true,
            "STOP_ACTIVITY_ITEM")?;
        end();
        Ok(())
    }
    fn post_execute(&self, client: &MainActivityThreadDispatcher, _token: Option<&SpIBinder>,
        pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        client.report_stop(pending)
    }
}
impl ActivityLifecycleItem for StopActivityItem { fn target_state(&self) -> i32 { ON_STOP } }

#[derive(Debug)]
pub(super) struct DestroyActivityItem { pub finished: bool, pub config_changes: i32 }
impl ClientTransactionItem for DestroyActivityItem {
    fn pre_execute(self: Arc<Self>, client: &ActivityThreadDispatcher, token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        // Keep this exact item allocation in mActivitiesToBeDestroyed. No newly wrapped
        // item can replace its identity when TransactionExecutor sees the final request.
        client.put_activity_destroy_item(token, self);
        Ok(())
    }
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        let record = activity_record(client, token, self)?;
        begin("activityDestroy");
        client.handle_destroy_activity(&record, self.finished, self.config_changes, false,
            "DestroyActivityItem")?;
        end();
        Ok(())
    }
}
impl ActivityLifecycleItem for DestroyActivityItem { fn target_state(&self) -> i32 { ON_DESTROY } }
