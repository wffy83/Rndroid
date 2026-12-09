// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppHibernationService owner. Constructor, LocalService, onStart and phase callbacks
//! are not published until the same state/executor/UsageStats/Package/User consumer chain closes.
//! These modules are the service's reached CE/global persisted-state mechanics, not a fallback.

#![allow(dead_code)] // Unpublished owner prefix: no successful service entry is exposed yet.

#[cfg(not(native_services_image))]
extern crate self as native_app_hibernation_service;

mod disk_store;
mod disk_exception;
mod executor;
mod binder_service;
mod initialize;
mod live_state;
mod local_service;
mod phase500;
mod state;
mod stats_executor;
mod stats_pull;
mod usage_listener;

mod resource_ids {
    include!(concat!(env!("OUT_DIR"), "/app_hibernation_resource_ids.rs"));
}

mod service;

pub use service::{AppHibernationActivityManager, AppHibernationService,
    SystemUserProfileSource};

/// Constructor's Resources.getBoolean call on the same Context, preserving RRO and
/// Resources.NotFoundException instead of taking the framework default as a constant.
pub(in crate::native_app_hibernation_service) fn oat_artifact_deletion_enabled(
    context: &native_framework::native_context_impl::NativeApplicationContext,
) -> Result<bool, native_framework::native_system_resources_client::ResourceReadError> {
    context.context_boolean_classified(
        resource_ids::CONFIG_HIBERNATIONDELETESOATARTIFACTSENABLED,
    )
}

/// Original ActivityMetricsLogger gate reads this same process-wide phase-500 value.
/// This projection neither performs a LocalServices lookup nor creates another cache.
pub fn is_app_hibernation_enabled() -> bool { phase500::is_service_enabled() }
