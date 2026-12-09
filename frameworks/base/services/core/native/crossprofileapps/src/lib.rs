// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 CrossProfileApps owner.
//!
//! This crate contains the one Package-side CrossProfileApps authority, its coarse typed Binder
//! surface, and its one direct DevicePolicy projection. Package, User, Permission, AppOps,
//! DevicePolicy, ActivityManager and ActivityTaskManager remain separate mandatory owners.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_cross_profile_apps_owner;

mod authority;
mod binder_service;
mod metrics;
pub mod model;
mod system_server;
pub mod wire;

pub use binder_service::{NativeCrossProfileAppsAppOpsResetEndpoint};
#[cfg(not(native_services_image))]
pub use binder_service::{NativeCrossProfileAppsLocalAdapter, NativeCrossProfileAppsProfileBroadcastEndpoint};
pub use metrics::NativeCrossProfileAppsMetricsSource;
pub use model::*;
pub use system_server::{
    compose_native_cross_profile_apps, NativeCrossProfileAppsSystemServerDependencies,
    UnpublishedNativeCrossProfileAppsService,
};
