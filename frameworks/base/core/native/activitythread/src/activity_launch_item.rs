// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LaunchActivityItem, using the same ClientTransaction/preExecute/main-H.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::activity_client_record::{ActivityClientRecord, LaunchRecordData};
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::activity_transaction::ClientTransactionItem;
use super::activity_transaction_actions::PendingTransactionActions;
use super::ActivityThreadDispatcher;
use binder::SpIBinder;
use crate::native_application_thread_client::launch_activity_transport::LaunchActivityData;
use native_handler_runtime::CallbackFailure;
use std::{fmt, sync::Arc};

pub(super) struct LaunchActivityItem {
    data: LaunchActivityData,
}

impl LaunchActivityItem {
    pub(super) fn from_read(data: LaunchActivityData) -> Self {
        Self { data }
    }
}
impl fmt::Debug for LaunchActivityItem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("LaunchActivityItem").field("ident", &self.data.ident)
            .field("package", &self.data.info.package_name)
            .field("activity", &self.data.info.class_name).finish()
    }
}
impl ClientTransactionItem for LaunchActivityItem {
    fn pre_execute(self: Arc<Self>, client: &ActivityThreadDispatcher,
        _token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        client.count_launching_activities(1);
        client.update_process_state(self.data.process_state, false);
        let current:Arc<dyn crate::native_configuration::ConfigurationFieldAccess+Send+Sync>=Arc::new(self.data.current_configuration.clone());
        super::configuration_controller::apply_override_to_configuration(&current)?;
        let override_configuration:Arc<dyn crate::native_configuration::ConfigurationFieldAccess+Send+Sync>=Arc::new(self.data.override_configuration.clone());
        super::configuration_controller::apply_override_to_configuration(&override_configuration)?;
        client.pre_execute_configuration_change(current)?;
        if let Some(controller) = self.data.activity_client_controller.as_ref() {
            use crate::native_activity_task_manager_framework::activity_client::{
                ActivityClient, ActivityClientControllerReference};
            ActivityClient::set_activity_client_controller(Some(
                ActivityClientControllerReference::from_binder(controller.clone())));
        }
        Ok(())
    }

    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(native_trace_client::TAG_ACTIVITY_MANAGER,
            Some("activityStart"));
        let token = token.cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let record = ActivityClientRecord::new(token, &client.main_reference(), LaunchRecordData {
            intent: self.data.intent.clone(), ident: self.data.ident,
            activity_info: self.data.info.clone(),
            override_configuration: Some(self.data.override_configuration.clone()),
            referrer: self.data.referrer.clone(), voice_interactor: self.data.voice_interactor.clone(),
            state: self.data.state.clone(),
            persistent_state: self.data.persistent_state.clone(),
            pending_results: self.data.pending_results.clone(),
            pending_new_intents: self.data.pending_new_intents.clone(),
            profiler_info: self.data.profiler_info.clone(),
            activity_options: self.data.activity_options.clone(), is_forward: self.data.is_forward,
            assist_token: self.data.assist_token.clone(),
            shareable_activity_token: self.data.shareable_activity_token.clone(),
            task_fragment_token: self.data.task_fragment_token.clone(),
            launched_from_bubble: self.data.launched_from_bubble,
        })?;
        client.handle_launch_activity(&record, Some(pending), self.data.device_id, None)?;
        // Original traceEnd is reached only when handleLaunch returns normally.
        native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
        Ok(())
    }

    fn post_execute(&self, client: &MainActivityThreadDispatcher, _token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> {
        // Executor calls this after execute success, not as rollback on any failure.
        client.owner().count_launching_activities(-1);
        Ok(())
    }
}
