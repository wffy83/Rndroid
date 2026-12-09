// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/ContentObserverController.java
// Copyright (C) 2016 The Android Open Source Project

//! ContentObserverController's original allocation-only constructor.
//! URI observers are registered only when an actual JobStatus begins tracking.

use crate::native_job_store::{job_status::CONTENT_TRIGGER, service::ServiceError, StoredJob};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_handler_runtime::Handler;

/// Controller slot after BackgroundJobsController and before DeviceIdleJobsController.
pub struct ContentObserverController {
    _handler: Handler,
}
impl ContentObserverController {
    /// Creates one non-shared Handler on AppSchedulingModuleThread's existing Looper.
    pub fn new(app_thread: &AppSchedulingModuleThread) -> Result<Self, ServiceError> {
        let handler = app_thread.new_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        Ok(Self { _handler: handler })
    }

    pub(crate) fn track_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let required = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before ContentObserverController"))?.required;
        if required & CONTENT_TRIGGER != 0 {
            Err(ServiceError::Incomplete(
                "ContentObserverController trigger URI registration and pending URI transfer"))
        } else { Ok(()) }
    }
}
