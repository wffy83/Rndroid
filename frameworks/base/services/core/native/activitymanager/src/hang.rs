// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AMS.hang: the real AMS monitor, caller-owned Binder and Watchdog instance.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::managed_crash_ingress::ManagedCrashBridgeContext;
use binder::{binder_impl::IBinderInternal, DeathRecipient, IBinder, SpIBinder, Status};
use native_framework::{native_handler_runtime::CallbackFailure,
    native_monitor_client::{Monitor, WaitError}, native_throwable_sdk as throwable};
use std::sync::Arc;

#[derive(Debug)]
struct PermissionReadFailure(String);
impl std::fmt::Display for PermissionReadFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(&self.0) }
}
impl std::error::Error for PermissionReadFailure {}
fn watchdog_failure(error: std::io::Error) -> CallbackFailure {
    // The Watchdog constructor's real Thread failure is already carried by io::Error.
    if let Some(original) = error.get_ref().and_then(|error| error.downcast_ref::<CallbackFailure>()) {
        original.clone()
    } else { CallbackFailure::new(error) }
}

pub(super) fn hang(context: &ManagedCrashBridgeContext, who: Option<SpIBinder>,
    allow_restart: bool) -> Result<(), CallbackFailure> {
    // AMS.checkCallingPermission delegates to its own checkPermission, including its
    // service-PID short circuit. It is not ContextImpl.checkCallingPermission's rule.
    let pid = native_framework::native_binder_process::calling_pid();
    let uid = native_framework::native_binder_process::calling_uid() as i32;
    if !context.permissions.check_permission(Some("android.permission.SET_ACTIVITY_WATCHER"), pid, uid)
        .map_err(|error| CallbackFailure::new(PermissionReadFailure(error)))? {
        return Err(throwable::security_message(Some(&
            "Requires permission android.permission.SET_ACTIVITY_WATCHER".to_utf16_vec())));
    }
    // The original new DeathRecipient precedes who.linkToDeath, outside the AMS monitor.
    let death_monitor = Arc::new(Monitor::new());
    let notified = death_monitor.clone();
    let mut recipient = DeathRecipient::new(move || {
        let guard = notified.enter();
        guard.notify_all();
    });
    let mut who = who.ok_or_else(throwable::null_pointer_failure)?;
    // Java Binder.linkToDeath is a no-op for an actual local Binder. NDK's local
    // INVALID_OPERATION must not be reinterpreted as an already-dead remote caller.
    if who.is_remote() {
        if let Err(status) = who.link_to_death(&mut recipient) {
            let original = native_framework::native_binder_death::failure::status_to_callback_failure(Status::from(status));
            if !native_framework::native_binder_death::is_remote_callback_failure(&original) {
                return Err(original);
            }
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityManager",
                "hang: given caller IBinder is already dead.");
            return Ok(());
        }
    }
    context.processes.with_activity_manager_monitor(|| {
        crate::native_watchdog::Watchdog::process_shared().map_err(watchdog_failure)?
            .set_allow_restart(allow_restart);
        let mut bytes = [0u8; 96];
        let mut rest = &mut bytes[..];
        std::io::Write::write_fmt(&mut rest, format_args!("Hanging system process at request of pid {}",
            native_framework::native_binder_process::calling_pid())).expect("fixed PID log capacity");
        let length = 96 - rest.len();
        let text = std::str::from_utf8(&bytes[..length]).expect("ASCII PID log");
        native_framework::native_log_output::info_record(
            native_framework::native_log_output::SYSTEM, "ActivityManager", text);
        let guard = death_monitor.enter();
        while who.is_binder_alive() {
            match guard.wait(0, 0) {
                Ok(()) | Err(WaitError::Interrupted) => {},
                Err(WaitError::InvalidTimeout) => unreachable!("constant Object.wait(0,0)"),
            }
        }
        drop(guard);
        // Original normal suffix, not an unconditional finally or an early-release hook.
        crate::native_watchdog::Watchdog::process_shared().map_err(watchdog_failure)?
            .set_allow_restart(true);
        Ok(())
    })
}
