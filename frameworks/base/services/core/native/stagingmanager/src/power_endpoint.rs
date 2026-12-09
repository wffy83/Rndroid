// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/StagingManager.java
// Copyright (C) 2018 The Android Open Source Project

//! In-process staged-install client of Android 14's sole Power authority.
//!
//! `StagingManager` and `PowerManagerService` live in `system_server`. The Java implementation
//! reaches the local `IPowerManager` object through `PowerManager`, but there is no independently
//! dying remote service to reconnect. Native composition therefore forwards to the one published
//! `NativePowerAuthority` and retains no reboot, shutdown, APEX, or boot-success state.

#[cfg(not(test))]
use crate::native_power::{Caller, NativePowerAuthority, ShutdownEffects, SYSTEM_UID};
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../power/src/caller.rs"]
mod caller;
#[cfg(test)]
use caller::{Caller, SYSTEM_UID};
use crate::native_staging_manager::StagingManagerPowerEndpoint;
use std::sync::Arc;

#[cfg(test)]
trait PowerBackend: Send + Sync {
    fn system_ready(&self) -> Result<bool, String>;
    fn reboot(
        &self,
        caller: &Caller,
        confirm: bool,
        reason: Option<&str>,
        wait: bool,
    ) -> Result<(), String>;
}

#[cfg(not(test))]
struct NativePowerBackend {
    authority: Arc<NativePowerAuthority>,
    shutdown: Arc<dyn ShutdownEffects>,
}

#[cfg(not(test))]
impl NativePowerBackend {
    fn system_ready(&self) -> Result<bool, String> {
        self.authority
            .snapshot()
            .map(|snapshot| snapshot.system_ready)
            .map_err(|error| format!("Power readiness query failed: {error}"))
    }

    fn reboot(
        &self,
        caller: &Caller,
        confirm: bool,
        reason: Option<&str>,
        wait: bool,
    ) -> Result<(), String> {
        self.authority
            .reboot(caller, Some(self.shutdown.as_ref()), confirm, reason, wait)
            .map_err(|error| format!("Power reboot failed: {error}"))
    }
}

/// Narrow `StagingManager` adapter over the already-composed in-process Power authority.
///
/// API 34's `PowerManager.reboot(reason)` fixes `confirm=false` and `wait=true`. A successful call
/// therefore does not return; an error is the synchronous permission/readiness/environment failure
/// from the Power owner. The system-server caller is still passed through Power's normal REBOOT
/// permission check rather than bypassing that authority.
pub struct NativePowerStagingEndpoint {
    #[cfg(not(test))]
    backend: NativePowerBackend,
    #[cfg(test)]
    backend: Arc<dyn PowerBackend>,
    caller: Caller,
}

impl NativePowerStagingEndpoint {
    /// The shutdown reference is the same process-owned edge used by other Power consumers;
    /// retaining it here does not construct a worker or move shutdown state into StagingManager.
    #[cfg(not(test))]
    pub fn new(authority: Arc<NativePowerAuthority>, shutdown: Arc<dyn ShutdownEffects>) -> Self {
        Self {
            backend: NativePowerBackend { authority, shutdown },
            caller: system_server_caller(),
        }
    }

    #[cfg(test)]
    fn with_backend(backend: Arc<dyn PowerBackend>) -> Self {
        Self {
            backend,
            caller: system_server_caller(),
        }
    }
}

impl StagingManagerPowerEndpoint for NativePowerStagingEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        match self.backend.system_ready()? {
            true => Ok(()),
            false => Err("PowerManagerService.systemReady has not completed".to_owned()),
        }
    }

    fn reboot(&self, reason: Option<&str>) -> Result<(), String> {
        self.backend.reboot(&self.caller, false, reason, true)
    }
}

fn system_server_caller() -> Caller {
    Caller {
        uid: SYSTEM_UID,
        pid: std::process::id() as i32,
        package_name: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct RebootCall {
        caller: Caller,
        confirm: bool,
        reason: Option<String>,
        wait: bool,
    }

    #[derive(Default)]
    struct FakePower {
        readiness: Mutex<VecDeque<Result<bool, String>>>,
        reboot_results: Mutex<VecDeque<Result<(), String>>>,
        calls: Mutex<Vec<RebootCall>>,
    }

    impl FakePower {
        fn calls(&self) -> MutexGuard<'_, Vec<RebootCall>> {
            self.calls.lock().unwrap()
        }
    }

    impl PowerBackend for FakePower {
        fn system_ready(&self) -> Result<bool, String> {
            self.readiness
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(true))
        }

        fn reboot(
            &self,
            caller: &Caller,
            confirm: bool,
            reason: Option<&str>,
            wait: bool,
        ) -> Result<(), String> {
            self.calls().push(RebootCall {
                caller: caller.clone(),
                confirm,
                reason: reason.map(str::to_owned),
                wait,
            });
            self.reboot_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(()))
        }
    }

    #[test]
    fn reboot_preserves_api34_flags_reason_and_system_identity() {
        let backend = Arc::new(FakePower::default());
        let endpoint = NativePowerStagingEndpoint::with_backend(backend.clone());

        endpoint.reboot(Some("Checkpoint commit failed")).unwrap();

        assert_eq!(
            backend.calls().as_slice(),
            [RebootCall {
                caller: Caller {
                    uid: SYSTEM_UID,
                    pid: std::process::id() as i32,
                    package_name: None,
                },
                confirm: false,
                reason: Some("Checkpoint commit failed".to_owned()),
                wait: true,
            }]
        );
    }

    #[test]
    fn readiness_and_synchronous_failure_are_not_latched() {
        let backend = Arc::new(FakePower::default());
        backend.readiness.lock().unwrap().extend([
            Ok(false),
            Err("authority unavailable".to_owned()),
            Ok(true),
        ]);
        backend
            .reboot_results
            .lock()
            .unwrap()
            .extend([Err("shutdown dispatch failed".to_owned()), Ok(())]);
        let endpoint = NativePowerStagingEndpoint::with_backend(backend);

        assert_eq!(
            endpoint.ensure_ready().unwrap_err(),
            "PowerManagerService.systemReady has not completed"
        );
        assert_eq!(
            endpoint.ensure_ready().unwrap_err(),
            "authority unavailable"
        );
        endpoint.ensure_ready().unwrap();
        assert_eq!(
            endpoint.reboot(None).unwrap_err(),
            "shutdown dispatch failed"
        );
        endpoint.reboot(None).unwrap();
    }
}
