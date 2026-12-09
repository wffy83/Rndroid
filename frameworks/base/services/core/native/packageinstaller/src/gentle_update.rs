// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageInstaller-owned API-34 `GentleUpdateHelper` boot lifecycle.
//!
//! The current matched boot has no install-constraint request.  Its reached behavior is still to
//! register two UID-importance listeners with ActivityManager on `systemReady`; callbacks resolve
//! the UID through Package and return to PackageInstaller's existing owner Handler.  The later
//! AppStateHelper/JobScheduler constraint path remains an explicit operation dependency.

use super::{
    PackageInstallerConstraintEffectsSource, PackageInstallerPackageEnvironmentSource,
};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallConstraints::NativeInstallConstraints;
use std::sync::{Arc, Mutex, Weak};

const PROCESS_STATE_TOP: i32 = 2;
const PROCESS_STATE_FOREGROUND_SERVICE: i32 = 4;

/// AMS-owned registration callback corresponding to ActivityManager's private `MyUidObserver`.
pub trait PackageInstallerUidImportanceCallback: Send + Sync {
    fn on_uid_state_changed(&self, uid: i32, proc_state: i32) -> Result<(), String>;
    fn on_uid_gone(&self, uid: i32) -> Result<(), String>;
}

/// Opaque AMS-owned registration lifetime. Dropping it unregisters the observer.
pub trait PackageInstallerUidImportanceRegistration: Send + Sync {}

/// Narrow ActivityManager authority used by `GentleUpdateHelper.systemReady()`.
pub trait PackageInstallerUidImportanceSource: Send + Sync {
    fn register_uid_importance_listener(
        &self,
        proc_state_cutpoint: i32,
        callback: Arc<dyn PackageInstallerUidImportanceCallback>,
    ) -> Result<Arc<dyn PackageInstallerUidImportanceRegistration>, String>;
}

pub struct NativeGentleUpdateConstraintEffects {
    activity_manager: Arc<dyn PackageInstallerUidImportanceSource>,
    packages: Arc<dyn PackageInstallerPackageEnvironmentSource>,
    owner_executor: HandlerExecutor,
    registrations: Mutex<[Option<Arc<dyn PackageInstallerUidImportanceRegistration>>; 2]>,
    weak_self: Weak<Self>,
}

impl NativeGentleUpdateConstraintEffects {
    pub fn new(
        activity_manager: Arc<dyn PackageInstallerUidImportanceSource>,
        packages: Arc<dyn PackageInstallerPackageEnvironmentSource>,
        owner_handler: &Handler,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak_self| Self {
            activity_manager,
            packages,
            owner_executor: HandlerExecutor::new(owner_handler),
            registrations: Mutex::new([None, None]),
            weak_self: weak_self.clone(),
        })
    }

    fn register_listener(&self, index: usize, cutpoint: i32) -> Result<(), String> {
        {
            let registrations = self
                .registrations
                .lock()
                .map_err(|_| "GentleUpdate registration lock is poisoned".to_owned())?;
            if registrations[index].is_some() {
                return Ok(());
            }
        }
        let callback: Arc<dyn PackageInstallerUidImportanceCallback> =
            Arc::new(GentleUpdateUidImportanceCallback {
                owner: self.weak_self.clone(),
            });
        let registration = self
            .activity_manager
            .register_uid_importance_listener(cutpoint, callback)?;
        let mut registrations = self
            .registrations
            .lock()
            .map_err(|_| "GentleUpdate registration lock is poisoned".to_owned())?;
        if registrations[index].is_some() {
            return Err(format!(
                "GentleUpdate importance listener {index} was concurrently registered"
            ));
        }
        registrations[index] = Some(registration);
        Ok(())
    }

    fn on_uid_importance(&self, uid: i32, proc_state: i32) -> Result<(), String> {
        // ActivityManager.MyUidObserver invokes PackageManager.getNameForUid on android.ui's
        // callback before posting GentleUpdate work to PackageInstaller's Handler. Preserve that
        // owner/thread order even though the matched boot has no pending constraint checks.
        let package_name = self
            .packages
            .fresh_snapshot()?
            .package_name_for_uid(uid)?;
        self.owner_executor
            .execute(Box::new(move || {
                let _reached_event = (package_name, proc_state);
            }))
            .map_err(|error| format!("PackageInstaller Handler rejected UID importance: {error}"))
    }
}

struct GentleUpdateUidImportanceCallback {
    owner: Weak<NativeGentleUpdateConstraintEffects>,
}

impl PackageInstallerUidImportanceCallback for GentleUpdateUidImportanceCallback {
    fn on_uid_state_changed(&self, uid: i32, proc_state: i32) -> Result<(), String> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        owner.on_uid_importance(uid, proc_state)
    }

    fn on_uid_gone(&self, uid: i32) -> Result<(), String> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        owner.on_uid_importance(uid, i32::MAX)
    }
}

impl PackageInstallerConstraintEffectsSource for NativeGentleUpdateConstraintEffects {
    fn on_system_ready(&self) -> Result<(), String> {
        // ActivityManager.importanceToProcState maps IMPORTANCE_FOREGROUND to TOP and
        // IMPORTANCE_FOREGROUND_SERVICE to FOREGROUND_SERVICE, in this order.
        self.register_listener(0, PROCESS_STATE_TOP)?;
        self.register_listener(1, PROCESS_STATE_FOREGROUND_SERVICE)
    }

    fn check_install_constraints(
        &self,
        _request_id: u64,
        _package_names: Vec<String>,
        _constraints: NativeInstallConstraints,
        _timeout_millis: i64,
        _completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        Err("GentleUpdate constraint requests are outside the matched empty-session boot path"
            .to_owned())
    }
}
