// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager-owned UID-observer endpoint for PackageInstaller GentleUpdate.

use crate::native_activity_manager_runtime::uid_observer::{
    UidObserverCallbacks, UidObserverCallbackFailure, UidObserverConfig, UidObserverController, UidObserverHandle,
    UID_OBSERVER_GONE, UID_OBSERVER_PROCSTATE,
};
use crate::native_package_installer::{
    PackageInstallerUidImportanceCallback, PackageInstallerUidImportanceRegistration,
    PackageInstallerUidImportanceSource,
};
use std::sync::Arc;

const SYSTEM_UID: i32 = 1_000;
const SYSTEM_PACKAGE_NAME: &str = "android";

/// Process-local form of ActivityManager.addOnUidImportanceListener for the system_server
/// PackageInstaller owner. Registration and callback dispatch remain in AMS's one
/// UidObserverController on its asynchronous `android.ui` Handler.
pub struct ActivityManagerGentleUpdateUidImportanceSource {
    controller: UidObserverController,
}

impl ActivityManagerGentleUpdateUidImportanceSource {
    /// Binds the endpoint to AMS's already-created UID observer authority.
    pub fn new(controller: UidObserverController) -> Self {
        Self { controller }
    }
}

struct GentleUpdateUidObserverCallback {
    callback: Arc<dyn PackageInstallerUidImportanceCallback>,
}

impl UidObserverCallbacks for GentleUpdateUidObserverCallback {
    fn on_uid_gone(&self, uid: i32, _disabled: bool) -> Result<(), String> {
        self.callback.on_uid_gone(uid)
    }

    fn on_uid_state_changed(
        &self,
        uid: i32,
        proc_state: i32,
        _proc_state_seq: i64,
        _capability: i32,
    ) -> Result<(), UidObserverCallbackFailure> {
        self.callback.on_uid_state_changed(uid, proc_state).map_err(Into::into)
    }
}

struct ActivityManagerGentleUpdateRegistration {
    controller: UidObserverController,
    handle: UidObserverHandle,
}

impl PackageInstallerUidImportanceRegistration for ActivityManagerGentleUpdateRegistration {}

impl Drop for ActivityManagerGentleUpdateRegistration {
    fn drop(&mut self) {
        self.controller.unregister(self.handle);
    }
}

impl PackageInstallerUidImportanceSource for ActivityManagerGentleUpdateUidImportanceSource {
    fn register_uid_importance_listener(
        &self,
        proc_state_cutpoint: i32,
        callback: Arc<dyn PackageInstallerUidImportanceCallback>,
    ) -> Result<Arc<dyn PackageInstallerUidImportanceRegistration>, String> {
        let handle = self
            .controller
            .register(
                Arc::new(GentleUpdateUidObserverCallback { callback }),
                UidObserverConfig {
                    calling_uid: SYSTEM_UID,
                    calling_package: Some(SYSTEM_PACKAGE_NAME.to_owned()),
                    which: UID_OBSERVER_PROCSTATE | UID_OBSERVER_GONE,
                    cutpoint: proc_state_cutpoint,
                    can_interact_across_users: true,
                    uids: None,
                },
            )
            .map_err(|error| format!("ActivityManager UID observer registration failed: {error}"))?;
        Ok(Arc::new(ActivityManagerGentleUpdateRegistration {
            controller: self.controller.clone(),
            handle,
        }))
    }
}
