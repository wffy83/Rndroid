// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 JobScheduler service-owned persistence. No readiness is published here.

mod store;
mod service;
mod binder_service;
mod binding;
mod quota_policy;
mod quota_controller;
mod prefetch;
mod flexibility;
mod standby;
mod time_controller;
mod idle_controller;
mod content_observer_controller;
mod connectivity_controller;
mod storage_controller;
mod battery;
mod background_jobs;
mod device_idle_jobs;
mod cloud_media;
mod constants_observer;
mod state_controller;
mod component_controller;
mod constants;
mod concurrency_manager;
mod notification_coordinator;
mod job_status;
mod tare_controller;
mod job_package_tracker;
mod job_service_context;
mod pending_job_queue;
mod resource_ids { include!(concat!(env!("OUT_DIR"), "/job_idle_resource_ids.rs")); }
pub use store::{JobKey, JobStore, PersistStats, StoreError, StoredJob};
pub use service::{JobPackageUidSource, JobSchedulerCallerSource, JobSchedulerService,
    JobSchedulerSourceInputs, JobServiceInfoForCaller};
pub(crate) use service::JobSchedulerInternal;
pub use binding::{JobBindError, JobServiceBindRequest, JobServiceBinding,
    JobServiceBindingSource, JobServiceConnection};
