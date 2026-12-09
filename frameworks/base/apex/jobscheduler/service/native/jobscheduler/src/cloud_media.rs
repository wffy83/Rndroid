// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService's original Storage cloud-provider listener and JobHandler messages.
//! Storage owns callback registration/replay on its HandlerThread; this module only keeps the
//! Job-owned listener object and dispatches MSG_CHECK_MEDIA_EXEMPTION then MSG_CHECK_CHANGED_JOB_LIST
//! on the process-shared AppSchedulingModuleThread Handler.

use crate::native_job_store::service::JobSchedulerService;
use native_handler_runtime::{CallbackFailure, TypedEventDispatcher};
use crate::native_storage_process::cloud_media_provider::CloudProviderChangeListener;
use std::sync::Arc;

pub(crate) enum MediaMessage {
    CheckMediaExemption { user_id: i32, old_package: Option<String>,
        new_package: Option<String> },
    CheckChangedJobList,
}

impl MediaMessage {
    pub(crate) fn what(&self) -> i32 {
        match self { Self::CheckMediaExemption { .. } => 9,
            Self::CheckChangedJobList => 8 }
    }
}

/// Original non-static inner listener keeps JobSchedulerService alive while Storage retains it.
pub(crate) struct JobCloudProviderListener(pub(crate) Arc<JobSchedulerService>);

impl CloudProviderChangeListener for JobCloudProviderListener {
    fn on_cloud_provider_changed(&self, user_id: i32, authority: Option<&str>)
        -> Result<(), CallbackFailure> {
        self.0.on_cloud_provider_changed(user_id, authority)
            .map_err(CallbackFailure::new)
    }
}

/// Each queued Handler payload retains the non-static JobHandler's outer service. The service
/// itself retains only the Handler identity, avoiding a service/dispatcher reference cycle.
pub(crate) struct MediaDispatcher(pub(crate) Arc<JobSchedulerService>);

impl TypedEventDispatcher<MediaMessage> for MediaDispatcher {
    fn dispatch(&self, message: MediaMessage) {
        self.try_dispatch(message).expect("JobHandler media message uses fallible Runtime entry");
    }

    fn try_dispatch(&self, message: MediaMessage) -> Result<(), CallbackFailure> {
        self.0.handle_media_message(message)
            .map_err(crate::native_job_store::service::ServiceError::into_callback_failure)
    }
}
