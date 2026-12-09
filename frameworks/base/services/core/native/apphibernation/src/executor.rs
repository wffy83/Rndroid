// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppHibernation scheduled executor and its returned FutureTask.
#[cfg(native_services_image)]
pub(super) use native_framework::native_thread_pool_executor::{
    ExecuteError, FutureTask as ScheduledFuture, RustScheduledPool as ScheduledPool,
};
#[cfg(not(native_services_image))]
pub(super) use native_thread_pool_executor_client::{
    ExecuteError, ScheduledFuture, ScheduledThreadPool as ScheduledPool,
};
