// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManagerService's concrete Framework PackageMonitor assembly.
//!
//! Kept out of the Storage process-consumer crate because ActivityThread's Backup wiring
//! itself consumes Storage through Package install effects. Both Storage crates are linked
//! into the same system_server image. This adapter owns no map, Handler, policy snapshot or
//! Storage authority; it retains the original Lifecycle, Context and Framework registration.
#![allow(missing_docs)]

use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeSystemActivityThread,
    ReceiverCallbackError};
use native_framework::native_handler_runtime::Handler;
use native_framework::native_package_monitor::{PackageMonitorContext, PackageMonitorRegistration};
use crate::native_storage_process::{StorageLegacyPackageMonitorFactory,
    StorageLegacyPackageMonitorRegistration, StorageManagerLifecycle};
use std::sync::Arc;

const USER_NULL: i32 = -10_000;

/// Constructs the Storage-owned registration capability at Lifecycle assembly. Creating it
/// does not register, query Package/AppOps or alter lifecycle readiness.
pub fn package_monitor_factory(activity_thread: Arc<NativeSystemActivityThread>)
    -> Arc<dyn StorageLegacyPackageMonitorFactory> {
    Arc::new(FrameworkPackageMonitorFactory { activity_thread })
}

struct FrameworkPackageMonitorFactory { activity_thread: Arc<NativeSystemActivityThread> }

impl StorageLegacyPackageMonitorFactory for FrameworkPackageMonitorFactory {
    fn register(&self, owner: Arc<StorageManagerLifecycle>, context: NativeApplicationContext,
        handler: &Handler, user_id: i32, process_uid: u32)
        -> Result<Box<dyn StorageLegacyPackageMonitorRegistration>, String> {
        let package_context = PackageMonitorContext {
            package_name: context.package_name(),
            feature_id: context.attribution_tag().map(str::to_owned),
            user_id: context.registration_user_id(),
            application_context: context,
        };
        let mut monitor = PackageMonitorRegistration::new(process_uid);
        monitor.register(&self.activity_thread, &package_context,
            Box::new(LegacyStoragePackageMonitor { owner }), handler, Some(user_id), true)?;
        // A failed register drops the local handle but does not unregister any already
        // accepted dispatcher/filter. Only success is returned for Lifecycle's map insertion.
        Ok(Box::new(FrameworkPackageMonitorRegistration(monitor)))
    }
}

struct FrameworkPackageMonitorRegistration(PackageMonitorRegistration);
impl StorageLegacyPackageMonitorRegistration for FrameworkPackageMonitorRegistration {
    fn unregister(&mut self) -> Result<(), String> { self.0.unregister() }
}

struct LegacyStoragePackageMonitor { owner: Arc<StorageManagerLifecycle> }
impl NativeBroadcastReceiver for LegacyStoragePackageMonitor {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        if delivery.intent.extra_user_handle.unwrap_or(USER_NULL) == USER_NULL {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageMonitor",
                &format!("Intent broadcast does not contain user handle: {}", delivery.intent));
            return Ok(());
        }
        if delivery.intent.action.as_deref() != Some("android.intent.action.PACKAGE_REMOVED")
            || delivery.intent.extra_replacing.unwrap_or(false) {
            return Ok(());
        }
        if let Some(package) = delivery.intent.data.scheme_specific_part.as_deref() {
            self.owner.on_legacy_storage_package_removed(package, delivery.intent.extra_uid.unwrap_or(0));
        }
        Ok(())
    }
}
