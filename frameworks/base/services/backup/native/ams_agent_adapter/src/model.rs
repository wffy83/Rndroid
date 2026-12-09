// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure API-34 Backup-agent boundary invariants.
//!
//! This module intentionally owns no AMS `ProcessRecord`, Backup `OperationStorage`, Package
//! state, or application component registry.  It validates immutable hand-off snapshots and
//! suppresses duplicate/late terminal delivery at the one operation boundary.

use std::sync::{Mutex, MutexGuard};

/// API-34's fixed `UserBackupManagerService` bind wait.
pub const BIND_TIMEOUT_MILLIS: u64 = 10_000;
/// API-34's fixed synchronous clear-data wait.
pub const CLEAR_DATA_TIMEOUT_MILLIS: u64 = 30_000;
/// API-34 default non-core restore-agent timeout.
pub const DEFAULT_RESTORE_AGENT_TIMEOUT_MILLIS: u64 = 60_000;
/// API-34 default core/system restore-agent timeout.
pub const DEFAULT_RESTORE_SYSTEM_AGENT_TIMEOUT_MILLIS: u64 = 180_000;
/// API-34 default `doRestoreFinished` timeout.
pub const DEFAULT_RESTORE_FINISHED_TIMEOUT_MILLIS: u64 = 30_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub use native_framework::native_backup_agent_framework::model::{
    AgentBackupDestination,
    AgentBindRequest,
    AgentBindSpec,
    AgentOperationMode,
    AgentPackageFacts,
};
#[cfg(not(native_services_image))]
pub use native_framework::native_backup_agent_framework::model::{
    ANDROID_USER_RANGE,
    FIRST_APPLICATION_UID,
    SYSTEM_USER_ID,
    BACKUP_MODE_INCREMENTAL,
    BACKUP_MODE_FULL,
    BACKUP_MODE_RESTORE,
    BACKUP_MODE_RESTORE_FULL,
};

/// Terminal cause accepted from Backup's operation authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationTerminalCause {
    AgentAcknowledged,
    AgentInvocationFailed,
    TimedOut,
    BinderDied,
    ProcessDied,
    UserStopped,
    Cancelled,
}

impl OperationTerminalCause {
    pub fn success(self) -> bool {
        self == Self::AgentAcknowledged
    }

    pub fn timed_out(self) -> bool {
        self == Self::TimedOut
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GateState {
    Pending,
    Terminal(OperationTerminalCause),
}

/// Per-call one-shot gate. `OperationStorage` remains the token/timeout authority; this gate only
/// prevents a raced death/timeout/ACK from invoking an adapter terminal twice.
#[derive(Debug)]
pub struct ExactlyOnceTerminalGate {
    state: Mutex<GateState>,
}

impl ExactlyOnceTerminalGate {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(GateState::Pending),
        }
    }

    /// Returns true only for the first terminal cause. Later ACK, death, timeout and cancel events
    /// are rejected without replacing the published result.
    pub fn accept(&self, cause: OperationTerminalCause) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        if *state != GateState::Pending {
            return false;
        }
        *state = GateState::Terminal(cause);
        true
    }

    pub fn terminal_cause(&self) -> Option<OperationTerminalCause> {
        match *lock_unpoisoned(&self.state) {
            GateState::Pending => None,
            GateState::Terminal(cause) => Some(cause),
        }
    }
}

impl Default for ExactlyOnceTerminalGate {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordinary_package() -> AgentPackageFacts {
        AgentPackageFacts {
            package_name: "com.example".to_owned(),
            process_name: "com.example".to_owned(),
            package_uid: 1_010_001,
            target_user_id: 10,
            instantiated_user_id: 10,
            backup_agent_name: Some(".Agent".to_owned()),
            se_info: "default:targetSdkVersion=34:complete".to_owned(),
            component_enabled: true,
            shared_uid: false,
            direct_boot_aware: false,
            platform_or_system_ui_singleton: false,
            target_user_running: true,
            target_user_unlocked: true,
            device_encrypted_storage_ready: true,
            credential_encrypted_storage_ready: true,
            process_isolated: false,
            sdk_sandbox: false,
            core_uid: false,
            kill_after_backup: true,
            kill_after_restore: true,
            allow_clear_user_data: true,
            allow_clear_user_data_on_failed_restore: true,
        }
    }

    #[test]
    fn backup_and_restore_modes_preserve_application_thread_rules() {
        assert_eq!(
            AgentOperationMode::KeyValueBackup.application_thread_mode(),
            0
        );
        assert!(!AgentOperationMode::KeyValueBackup.restricted_if_new_process());
        assert!(AgentOperationMode::KeyValueBackup.requires_declared_agent());
        assert_eq!(AgentOperationMode::FullBackup.application_thread_mode(), 1);
        assert!(AgentOperationMode::FullBackup.restricted_if_new_process());
        assert_eq!(
            AgentOperationMode::KeyValueRestore.application_thread_mode(),
            2
        );
        assert!(!AgentOperationMode::KeyValueRestore.restricted_if_new_process());
        assert_eq!(AgentOperationMode::FullRestore.application_thread_mode(), 3);
        assert!(AgentOperationMode::FullRestore.restricted_if_new_process());
    }

    #[test]
    fn locked_or_isolated_target_fails_closed() {
        let mut package = ordinary_package();
        package.target_user_unlocked = false;
        assert!(package.validate_for_agent(10).is_err());
        package.target_user_unlocked = true;
        package.process_isolated = true;
        assert!(package.validate_for_agent(10).is_err());
    }

    #[test]
    fn singleton_process_is_instantiated_as_system_user_but_targets_requested_user() {
        let mut package = ordinary_package();
        package.package_uid = 1_000;
        package.core_uid = true;
        package.platform_or_system_ui_singleton = true;
        package.instantiated_user_id = 0;
        assert_eq!(package.validate_for_agent(10), Ok(()));
    }

    #[test]
    fn shared_uid_does_not_relax_package_or_process_validation() {
        let mut package = ordinary_package();
        package.shared_uid = true;
        package.process_name = String::new();
        assert!(package.validate_for_agent(10).is_err());
    }

    #[test]
    fn ams_alone_issues_the_connection_generation() {
        let request = AgentBindRequest {
            package: ordinary_package(),
            mode: AgentOperationMode::KeyValueBackup,
            destination: AgentBackupDestination::Cloud,
        };
        assert_eq!(request.validate(), Ok(()));
        let issued = AgentBindSpec {
            connection_generation: 17,
            package: request.package.clone(),
            mode: request.mode,
            destination: request.destination,
        };
        assert_eq!(issued.validate(), Ok(()));
        assert!(issued.matches_request(&request));
    }

    #[test]
    fn full_backup_uses_the_framework_agent_when_no_declared_agent_exists() {
        let mut package = ordinary_package();
        package.backup_agent_name = None;
        let key_value = AgentBindRequest {
            package: package.clone(),
            mode: AgentOperationMode::KeyValueBackup,
            destination: AgentBackupDestination::Cloud,
        };
        assert!(key_value.validate().is_err());

        let full = AgentBindRequest {
            package,
            mode: AgentOperationMode::FullBackup,
            destination: AgentBackupDestination::Cloud,
        };
        assert_eq!(full.validate(), Ok(()));
    }

    #[test]
    fn late_ack_after_timeout_is_rejected_exactly_once() {
        let gate = ExactlyOnceTerminalGate::new();
        assert!(gate.accept(OperationTerminalCause::TimedOut));
        assert!(!gate.accept(OperationTerminalCause::AgentAcknowledged));
        assert_eq!(
            gate.terminal_cause(),
            Some(OperationTerminalCause::TimedOut)
        );
    }

    #[test]
    fn duplicate_death_and_user_stop_are_rejected() {
        let gate = ExactlyOnceTerminalGate::new();
        assert!(gate.accept(OperationTerminalCause::BinderDied));
        assert!(!gate.accept(OperationTerminalCause::ProcessDied));
        assert!(!gate.accept(OperationTerminalCause::UserStopped));
    }
}
