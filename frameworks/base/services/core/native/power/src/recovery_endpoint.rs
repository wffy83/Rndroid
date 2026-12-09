// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecoverySystem's process-local client of the sole API-34 Power authority.
//!
//! RecoverySystem and PowerManagerService both live in system_server. The adapter captures the
//! current Binder identity at the call boundary and forwards it to Power's ordinary reboot path;
//! it owns no reboot state, permission decision, Handler, worker, or fallback mechanism.

use binder::ThreadState;
use super::{Caller, NativePowerAuthority, ShutdownEffects};
use crate::native_recovery_system::RecoveryPowerAuthority;
use std::convert::Infallible;
use std::sync::Arc;

/// Narrow production implementation of RecoverySystem's Power dependency.
pub struct NativePowerRecoveryEndpoint {
    authority: Arc<NativePowerAuthority>,
    shutdown: Arc<dyn ShutdownEffects>,
}

impl NativePowerRecoveryEndpoint {
    /// Retains the published Power authority and the existing process-owned shutdown edge.
    /// Composition must share that edge with other Power callers, never create a coordinator
    /// per consumer. Neither object is constructed or invoked here.
    pub fn new(authority: Arc<NativePowerAuthority>, shutdown: Arc<dyn ShutdownEffects>) -> Self {
        Self { authority, shutdown }
    }
}

impl RecoveryPowerAuthority for NativePowerRecoveryEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        match self.authority.snapshot() {
            Ok(snapshot) if snapshot.system_ready => Ok(()),
            Ok(_) => Err("PowerManagerService.systemReady has not completed".to_owned()),
            Err(error) => Err(format!("Power readiness query failed: {error}")),
        }
    }

    fn reboot_and_wait(&self, reason: &str) -> Result<Infallible, String> {
        let caller = Caller {
            uid: ThreadState::get_calling_uid(),
            pid: ThreadState::get_calling_pid(),
            package_name: None,
        };
        match self.authority.reboot(&caller, Some(self.shutdown.as_ref()), false, Some(reason), true) {
            Err(error) => Err(format!("Power reboot failed: {error}")),
            Ok(()) => Err("Power reboot(wait=true) returned unexpectedly".to_owned()),
        }
    }
}
