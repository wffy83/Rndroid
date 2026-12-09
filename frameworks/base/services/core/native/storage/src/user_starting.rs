// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManagerService's original per-user legacy-storage scan and PackageMonitor.
use super::{lock_unpoisoned, StorageManagerLifecycle};
use crate::native_system_service::SystemServicePhaseFailure;

const MATCH_FLAGS: i64 = 0x004c2000;
const OP_LEGACY_STORAGE: i32 = 87;
const MODE_ALLOWED: i32 = 0;
extern "C" { fn getuid() -> u32; }

impl StorageManagerLifecycle {
    pub(super) fn on_stop_user(&self, user_id: i32) -> Result<(), String> {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "StorageManagerService",
            &format!("onStopUser {user_id}"));
        if let Err(error) = self.producer.storage_session_user_stopping(user_id) {
            // Original catch(Exception) records the failure, then still removes/unregisters
            // the PackageMonitor. This does not turn a failed controller operation into proof
            // of session removal.
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "StorageManagerService", &error, None);
        }
        let monitor = lock_unpoisoned(&self.package_monitors).remove(&user_id);
        if let Some(mut monitor) = monitor { monitor.unregister()?; }
        Ok(())
    }

    pub(super) fn snapshot_and_monitor_legacy_storage_app_op(&self, user_id: i32)
        -> Result<(), SystemServicePhaseFailure> {
        let package = self.producer.package_manager_internal()
            .ok_or_else(|| SystemServicePhaseFailure::Diagnostic(
                "Storage mPmInternal is null (original NullPointerException not implemented)".to_owned()))?;
        let process_uid = unsafe { getuid() };
        let applications = package.installed_applications(MATCH_FLAGS, user_id, process_uid as i32)
            .map_err(original_status_failure)?;
        for application in applications {
            match self.check_storage_op(OP_LEGACY_STORAGE, application.uid, &application.package_name) {
                Ok(mode) => self.endpoint.owner.update_legacy_storage_apps(
                    &application.package_name, application.uid, mode == MODE_ALLOWED),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "StorageManagerService",
                        &format!("Failed to check legacy op for package {}: {error}",
                            application.package_name));
                }
                Err(error) => return Err(original_status_failure(error)),
            }
        }
        // Java checks this map after repeating the snapshot on every start. Registration
        // performs Binder calls; do not hold an additional Rust map lock across those calls.
        if lock_unpoisoned(&self.package_monitors).contains_key(&user_id) {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "StorageManagerService",
                &format!("PackageMonitor is already registered for: {user_id}"));
            return Ok(());
        }
        let owner = self.self_reference.upgrade().expect("live Storage Lifecycle receiver owner");
        let monitor = self.package_monitor_factory.register(owner, self.producer.context(),
            &self.endpoint.handler, user_id, process_uid)
            .map_err(|message| SystemServicePhaseFailure::Diagnostic(
                format!("PackageMonitor.register original exception not retained: {message}")))?;
        // Only a completed register reaches SparseArray.put. A partial failure leaves any
        // accepted dispatcher/filters held by the original ActivityThread Context registry.
        lock_unpoisoned(&self.package_monitors).insert(user_id, monitor);
        Ok(())
    }

    /// The existing Storage-owned PackageMonitor.onPackageRemoved callback, on the exact
    /// Handler supplied at registration. No post, cloned state, or substitute Storage owner.
    pub fn on_legacy_storage_package_removed(&self, package: &str, uid: i32) {
        self.endpoint.owner.update_legacy_storage_apps(package, uid, false);
    }
}

fn original_status_failure(error: binder::Status) -> SystemServicePhaseFailure {
    SystemServicePhaseFailure::Original(
        native_framework::native_binder_death::failure::status_to_callback_failure(error))
}
