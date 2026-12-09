// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 RecoverySystem prompt-and-wipe authority.
//!
//! The owner mechanically preserves `RecoverySystem.rebootPromptAndWipeUserData`: a live vold
//! checkpoint probe, checkpoint abort when applicable, setup-BCB through the existing init-managed
//! uncrypt service, and a non-returning Power reboot. It never wipes current data itself and does
//! not absorb ordinary factory-reset policy, broadcasts, FRP, eSIM, User, Storage, or Power state.

#[cfg(not(native_services_image))]
extern crate self as native_recovery_system;
#[cfg(not(native_services_image))]
extern crate native_storage_process;

use crate::native_storage_process::VoldCheckpointClient;
#[cfg(target_os = "android")]
mod lifecycle;
#[cfg(target_os = "android")]
pub use lifecycle::RecoverySystemLifecycle;
use std::convert::Infallible;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::sync::{Arc, Mutex};

const BCB_ERROR_CAPACITY: usize = 512;
const CHECKPOINT_ABORT_REASON: &str = "rescueparty";
const POWER_RESCUE_REASON: &str = "rescueparty";
const POWER_RECOVERY_REASON: &str = "recovery";

extern "C" {
    fn native_recovery_bcb_ensure_ready(error: *mut c_char, error_size: usize) -> c_int;
    fn native_recovery_setup_bcb(
        command: *const c_char,
        error: *mut c_char,
        error_size: usize,
    ) -> c_int;
}

/// Permission owner edge matching RecoverySystemService's `RECOVERY` enforcement.
pub trait RecoveryPermissionAuthority: Send + Sync + 'static {
    /// Fails until the live Permission authority can answer Binder identity checks.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Enforces `android.permission.RECOVERY` against the current Binder calling identity.
    ///
    /// The adapter must capture the identity at this call; Recovery does not accept a caller UID
    /// supplied as data and does not clear identity before the service-equivalent check.
    fn enforce_recovery_permission(&self) -> Result<(), String>;
}

/// D04 locale projection used for the recovery command's `--locale` argument.
pub trait RecoveryLocaleAuthority: Send + Sync + 'static {
    /// Fails until the final framework locale projection is available.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Returns API-34 `Locale.getDefault().toString()` from the live locale owner.
    fn default_locale_string(&self) -> Result<String, String>;
}

/// D06 Power edge for a reboot which cannot return successfully.
pub trait RecoveryPowerAuthority: Send + Sync + 'static {
    /// Fails until Power's clean-shutdown authority is fully composed.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Calls Power with `confirm=false`, the exact reason, and `wait=true`.
    fn reboot_and_wait(&self, reason: &str) -> Result<Infallible, String>;
}

trait CheckpointAuthority: Send + Sync {
    fn needs_checkpoint(&self) -> Result<bool, String>;
    fn abort_changes(&self, reason: &str, retry: bool) -> Result<(), String>;
}

#[derive(Default)]
struct NativeCheckpointAuthority(VoldCheckpointClient);

impl CheckpointAuthority for NativeCheckpointAuthority {
    fn needs_checkpoint(&self) -> Result<bool, String> {
        self.0.needs().map_err(|error| error.to_string())
    }

    fn abort_changes(&self, reason: &str, retry: bool) -> Result<(), String> {
        self.0
            .abort(reason, retry)
            .map_err(|error| error.to_string())
    }
}

trait BcbAuthority: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn setup(&self, command: &str) -> Result<(), String>;
}

/// RecoverySystem capability consumed by UserDataPreparer's unrecoverable system-user path.
///
/// This is a process-local owner seam, not a second recovery service. The call retains the
/// current Binder identity through vold, Permission and Power and blocks until it either returns
/// an error, successfully aborts a checkpoint, or the non-returning reboot completes the process.
pub trait UserDataRecoveryAuthority: Send + Sync + 'static {
    /// Fails until the mandatory Permission, locale, Power and setup-BCB owners are ready.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Requests API-34 prompt-and-wipe recovery after UserDataPreparer's final failed retry.
    fn reboot_prompt_and_wipe_user_data(&self, reason: &str) -> Result<(), String>;
}

#[derive(Default)]
struct NativeBcbAuthority;

impl BcbAuthority for NativeBcbAuthority {
    fn ensure_ready(&self) -> Result<(), String> {
        bcb_call(|error, size| unsafe { native_recovery_bcb_ensure_ready(error, size) })
    }

    fn setup(&self, command: &str) -> Result<(), String> {
        let command = CString::new(command)
            .map_err(|_| "Recovery command contains an embedded NUL".to_owned())?;
        bcb_call(|error, size| unsafe { native_recovery_setup_bcb(command.as_ptr(), error, size) })
    }
}

/// Production process-local RecoverySystem authority.
///
/// Requests are serialized like RecoverySystemService's `sRequestLock`. The authority owns no
/// checkpoint, permission, locale, or Power state and creates no worker thread. Consumers invoke
/// it synchronously on their existing AOSP call path and retain their Binder calling identity.
pub struct NativeRecoverySystemAuthority {
    permissions: Arc<dyn RecoveryPermissionAuthority>,
    locale: Arc<dyn RecoveryLocaleAuthority>,
    power: Arc<dyn RecoveryPowerAuthority>,
    checkpoint: Arc<dyn CheckpointAuthority>,
    bcb: Arc<dyn BcbAuthority>,
    request_lock: Mutex<()>,
}

impl NativeRecoverySystemAuthority {
    /// Composes the endpoint with live Permission, locale, Power, vold, and setup-BCB owners.
    pub fn new(
        permissions: Arc<dyn RecoveryPermissionAuthority>,
        locale: Arc<dyn RecoveryLocaleAuthority>,
        power: Arc<dyn RecoveryPowerAuthority>,
    ) -> Self {
        Self {
            permissions,
            locale,
            power,
            checkpoint: Arc::new(NativeCheckpointAuthority::default()),
            bcb: Arc::new(NativeBcbAuthority),
            request_lock: Mutex::new(()),
        }
    }

    #[cfg(test)]
    fn with_backends(
        permissions: Arc<dyn RecoveryPermissionAuthority>,
        locale: Arc<dyn RecoveryLocaleAuthority>,
        power: Arc<dyn RecoveryPowerAuthority>,
        checkpoint: Arc<dyn CheckpointAuthority>,
        bcb: Arc<dyn BcbAuthority>,
    ) -> Self {
        Self {
            permissions,
            locale,
            power,
            checkpoint,
            bcb,
            request_lock: Mutex::new(()),
        }
    }

    fn ensure_owner_ready(&self) -> Result<(), String> {
        self.permissions.ensure_ready()?;
        self.locale.ensure_ready()?;
        self.power.ensure_ready()?;
        self.bcb.ensure_ready()
    }

    fn prompt_and_wipe(&self, reason: &str) -> Result<(), String> {
        // RecoverySystem performs this client-side vold branch before entering the recovery
        // service and therefore before its RECOVERY permission check or sRequestLock.
        match self.checkpoint.needs_checkpoint() {
            Ok(true) => {
                match self
                    .checkpoint
                    .abort_changes(CHECKPOINT_ABORT_REASON, false)
                {
                    Ok(()) => return Ok(()),
                    Err(abort_error) => {
                        log::warn!(
                            "RecoverySystem: checkpoint abort failed; rebooting normally: {abort_error}"
                        );
                        return match self.power.reboot_and_wait(POWER_RESCUE_REASON) {
                            Ok(never) => match never {},
                            Err(error) => Err(format!(
                                "checkpoint abort failed ({abort_error}); rescue reboot failed: {error}"
                            )),
                        };
                    }
                }
            }
            Ok(false) => {}
            Err(error) => {
                // API 34 deliberately treats a missing/dead vold probe as non-checkpointing and
                // continues toward recovery after logging the failure.
                log::warn!("RecoverySystem: failed to check vold checkpoint state: {error}");
            }
        }

        let locale = self.locale.default_locale_string()?;
        let command = prompt_and_wipe_command(reason, &locale)?;
        // This critical section is RecoverySystemService.rebootRecoveryWithCommand: permission,
        // setup-BCB, and the non-returning Power reboot are serialized by the one request lock.
        let _request = self
            .request_lock
            .lock()
            .map_err(|_| "RecoverySystem request lock poisoned".to_owned())?;
        self.permissions.enforce_recovery_permission()?;
        self.bcb.setup(&command)?;
        match self.power.reboot_and_wait(POWER_RECOVERY_REASON) {
            Ok(never) => match never {},
            Err(error) => Err(format!(
                "Recovery BCB was persisted but Power reboot(recovery) failed: {error}"
            )),
        }
    }
}

impl UserDataRecoveryAuthority for NativeRecoverySystemAuthority {
    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_owner_ready()
    }

    fn reboot_prompt_and_wipe_user_data(&self, reason: &str) -> Result<(), String> {
        self.prompt_and_wipe(reason)
    }
}

fn prompt_and_wipe_command(reason: &str, locale: &str) -> Result<String, String> {
    if locale.contains('\0') || locale.contains('\n') {
        return Err("Recovery locale contains a command delimiter".to_owned());
    }
    let mut arguments = vec!["--prompt_and_wipe_data".to_owned()];
    if !reason.is_empty() {
        arguments.push(format!("--reason={}", sanitize_argument(reason)));
    }
    arguments.push(format!("--locale={locale}"));
    Ok(arguments.join("\n") + "\n")
}

fn sanitize_argument(argument: &str) -> String {
    argument
        .chars()
        .map(|character| match character {
            '\0' | '\n' => '?',
            other => other,
        })
        .collect()
}

fn bcb_call(call: impl FnOnce(*mut c_char, usize) -> c_int) -> Result<(), String> {
    let mut error = [0 as c_char; BCB_ERROR_CAPACITY];
    let status = call(error.as_mut_ptr(), error.len());
    if status == 0 {
        return Ok(());
    }
    let detail = unsafe { CStr::from_ptr(error.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    if detail.is_empty() {
        Err(format!("Recovery BCB bridge failed with status {status}"))
    } else {
        Err(format!("Recovery BCB bridge failed ({status}): {detail}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct ReadyPermission;

    impl RecoveryPermissionAuthority for ReadyPermission {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn enforce_recovery_permission(&self) -> Result<(), String> {
            Ok(())
        }
    }

    struct Locale;

    impl RecoveryLocaleAuthority for Locale {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn default_locale_string(&self) -> Result<String, String> {
            Ok("en_US".to_owned())
        }
    }

    struct FakeCheckpoint {
        calls: Arc<Mutex<Vec<String>>>,
        needed: Result<bool, String>,
        abort: Result<(), String>,
    }

    impl CheckpointAuthority for FakeCheckpoint {
        fn needs_checkpoint(&self) -> Result<bool, String> {
            self.calls.lock().unwrap().push("needs".to_owned());
            self.needed.clone()
        }

        fn abort_changes(&self, reason: &str, retry: bool) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("abort:{reason}:{retry}"));
            self.abort.clone()
        }
    }

    struct FakeBcb(Arc<Mutex<Vec<String>>>);

    impl BcbAuthority for FakeBcb {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn setup(&self, command: &str) -> Result<(), String> {
            self.0.lock().unwrap().push(format!("bcb:{command}"));
            Ok(())
        }
    }

    struct FakePower(Arc<Mutex<Vec<String>>>);

    impl RecoveryPowerAuthority for FakePower {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn reboot_and_wait(&self, reason: &str) -> Result<Infallible, String> {
            self.0.lock().unwrap().push(format!("power:{reason}"));
            Err("reboot returned".to_owned())
        }
    }

    fn authority(
        calls: Arc<Mutex<Vec<String>>>,
        needed: Result<bool, String>,
        abort: Result<(), String>,
    ) -> NativeRecoverySystemAuthority {
        NativeRecoverySystemAuthority::with_backends(
            Arc::new(ReadyPermission),
            Arc::new(Locale),
            Arc::new(FakePower(calls.clone())),
            Arc::new(FakeCheckpoint {
                calls: calls.clone(),
                needed,
                abort,
            }),
            Arc::new(FakeBcb(calls)),
        )
    }

    #[test]
    fn checkpoint_abort_success_returns_without_bcb_or_reboot() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        assert!(authority(calls.clone(), Ok(true), Ok(()))
            .prompt_and_wipe("RescueParty")
            .is_ok());
        assert_eq!(*calls.lock().unwrap(), ["needs", "abort:rescueparty:false"]);
    }

    #[test]
    fn checkpoint_abort_failure_requests_normal_rescue_reboot() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        assert!(
            authority(calls.clone(), Ok(true), Err("abort failed".to_owned()))
                .prompt_and_wipe("RescueParty")
                .unwrap_err()
                .contains("rescue reboot failed")
        );
        assert_eq!(
            *calls.lock().unwrap(),
            ["needs", "abort:rescueparty:false", "power:rescueparty"]
        );
    }

    #[test]
    fn non_checkpoint_path_persists_command_before_recovery_reboot() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        assert!(authority(calls.clone(), Ok(false), Ok(()))
            .prompt_and_wipe("bad\nreason")
            .unwrap_err()
            .contains("Power reboot(recovery) failed"));
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "needs",
                "bcb:--prompt_and_wipe_data\n--reason=bad?reason\n--locale=en_US\n",
                "power:recovery"
            ]
        );
    }

    #[test]
    fn vold_probe_failure_preserves_api34_continue_to_recovery_behavior() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        assert!(
            authority(calls.clone(), Err("vold dead".to_owned()), Ok(()))
                .prompt_and_wipe("")
                .is_err()
        );
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "needs",
                "bcb:--prompt_and_wipe_data\n--locale=en_US\n",
                "power:recovery"
            ]
        );
    }
}
