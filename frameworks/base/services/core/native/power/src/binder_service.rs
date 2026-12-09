// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PowerManagerService BinderService; protocol/types live with Framework IPowerManager.
use crate::native_power::{Caller, NativePowerAuthority, PowerError, ShutdownEffects, SleepReason, UserActivityEvent,
    WakeLockRequest, WakeReason, WorkSource};
use binder::{BinderFeatures, Interface, SpIBinder, Status, Strong};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_power_manager_interface::{PowerManagerBinder, BnPowerManagerBinder, PowerSaveState};
use once_cell::sync::OnceCell;
use std::sync::Arc;

pub(in crate::native_power) fn power_status(error: PowerError) -> Status {
    let error = match error {
        PowerError::Notifier(failure) | PowerError::Shutdown(failure) =>
            return native_framework::native_binder_death::failure::callback_failure_to_status(failure),
        other => other,
    };
    let exception = match error {
        PowerError::Context(status) => return status,
        PowerError::Notifier(_) | PowerError::Shutdown(_) =>
            unreachable!("callback failure handled above"),
        PowerError::DeathLink(error) => return error.link_exception_status(),
        // BatterySaverController broadcasts run only on android.bg, outside this Binder edge.
        PowerError::Broadcast(_) => unreachable!("broadcast failure on Power Binder entry"),
        PowerError::Security(_) => binder::ExceptionCode::SECURITY,
        PowerError::IllegalArgument(_) => binder::ExceptionCode::ILLEGAL_ARGUMENT,
        PowerError::NullPointer(_) => binder::ExceptionCode::NULL_POINTER,
        // This Binder edge has no standby-port transactions. Do not invent a wire
        // exception mapping for the Controller's retained link/unlink failures.
        PowerError::DeathUnlink(_) | PowerError::Persistence(_)
            | PowerError::Settings(_) | PowerError::Construction(_) => {
            unreachable!("standby exception on unpublished Binder edge")
        }
        PowerError::IllegalState(_) | PowerError::NotReady(_) | PowerError::Environment(_)
            | PowerError::LocalService(_) => {
            binder::ExceptionCode::ILLEGAL_STATE
        }
    };
    Status::new_exception_str(exception, Some(error.to_string()))
}

struct PowerManagerService(Arc<NativePowerAuthority>, Arc<OnceCell<Arc<dyn ShutdownEffects>>>);
impl Interface for PowerManagerService {}

impl PowerManagerBinder for PowerManagerService {
    fn shutdown(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller { uid: transaction.calling_uid(), pid: transaction.calling_pid(),
            package_name: None };
        self.0.shutdown(&caller, self.1.get().map(|shutdown| shutdown.as_ref()),
            confirm, reason.as_deref(), wait).map_err(power_status)
    }
    fn user_activity(&self, display_id: i32, time: i64, event: i32, flags: i32)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller { uid: transaction.calling_uid(), pid: transaction.calling_pid(),
            package_name: None };
        self.0.user_activity(&caller, display_id, time, UserActivityEvent::from_raw(event),
            flags as u32).map_err(power_status)
    }

    fn wake_up(&self, time: i64, reason: i32, details: Option<String>,
        op_package_name: Option<String>) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller { uid: transaction.calling_uid(), pid: transaction.calling_pid(),
            package_name: None };
        self.0.wake_up(&caller, time, WakeReason::from_raw(reason), details.as_deref(),
            op_package_name.as_deref()).map_err(power_status)
    }

    fn go_to_sleep(&self, time: i64, reason: i32, flags: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller { uid: transaction.calling_uid(), pid: transaction.calling_pid(),
            package_name: None };
        self.0.go_to_sleep_default(&caller, time, SleepReason::from_raw(reason), flags as u32)
            .map_err(power_status)
    }

    fn reboot(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller { uid: transaction.calling_uid(), pid: transaction.calling_pid(),
            package_name: None };
        // Resolve the process-owned ShutdownThread only on this reached Binder method.
        // NativePowerAuthority checks REBOOT (and RECOVERY if applicable) before using it.
        self.0.reboot(&caller, self.1.get().map(|shutdown| shutdown.as_ref()),
            confirm, reason.as_deref(), wait).map_err(power_status)
    }

    fn get_brightness_constraint(&self, constraint: i32) -> binder::Result<f32> {
        // Original BinderService has no permission, identity clear or mLock on this read.
        Ok(self.0.brightness_constraint(constraint))
    }
    fn acquire_wake_lock(
        &self,
        token: SpIBinder,
        flags: u32,
        tag: String,
        package_name: String,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
        display_id: i32,
        callback: Option<SpIBinder>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
            package_name: Some(package_name.clone()),
        };
        self.0
            .acquire_wake_lock(
                caller,
                WakeLockRequest {
                    token,
                    display_id,
                    flags,
                    tag,
                    package_name,
                    work_source,
                    history_tag,
                    callback,
                },
            )
            .map_err(power_status)
    }

    fn release_wake_lock(&self, token: SpIBinder, flags: u32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
            package_name: None,
        };
        self.0
            .release_wake_lock(&caller, &token, flags)
            .map_err(power_status)
    }

    fn update_wake_lock_work_source(
        &self,
        token: SpIBinder,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Caller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
            package_name: None,
        };
        self.0
            .update_wake_lock_work_source(&caller, &token, work_source, history_tag)
            .map_err(power_status)
    }

    fn is_interactive(&self) -> binder::Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        self.0.is_interactive().map_err(power_status)
    }

    fn is_power_save_mode(&self) -> binder::Result<bool> {
        // BinderService.isPowerSaveMode clears identity before reading BatterySaverController;
        // the typed local asInterface branch invokes this same method without a Parcel hop.
        let _identity = BinderCallingIdentity::clear();
        self.0.is_power_save_mode().map_err(power_status)
    }

    fn set_power_save_mode_enabled(&self, mode: bool) -> binder::Result<bool> {
        // BinderService.setPowerSaveModeEnabled; the authority clears identity after the check.
        let transaction = BinderTransactionContext::capture();
        let caller = Caller { uid: transaction.calling_uid(), pid: transaction.calling_pid(),
            package_name: None };
        self.0.set_power_save_mode_enabled(&caller, mode).map_err(power_status)
    }

    fn power_save_state(&self, service_type: i32) -> binder::Result<Option<PowerSaveState>> {
        let _identity = BinderCallingIdentity::clear();
        self.0.power_save_state(service_type).map(Some).map_err(power_status)
    }

    fn is_device_idle_mode(&self) -> binder::Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        self.0.is_device_idle_mode().map_err(power_status)
    }

    fn is_light_device_idle_mode(&self) -> binder::Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        self.0.is_light_device_idle_mode().map_err(power_status)
    }
}

/// Unpublished Binder for the one Power authority.  SystemServer publishes this exact handle as
/// `power`; `local_service()` continues to return the same authority for original local clients.
pub struct UnpublishedPowerBinder {
    binder: Strong<dyn PowerManagerBinder>,
    shutdown: Arc<OnceCell<Arc<dyn ShutdownEffects>>>,
}

impl UnpublishedPowerBinder {
    pub(in crate::native_power) fn new(authority: Arc<NativePowerAuthority>) -> Self {
        let shutdown = Arc::new(OnceCell::new());
        Self {
            binder: BnPowerManagerBinder::new_binder(
                PowerManagerService(authority, shutdown.clone()),
                BinderFeatures::default(),
            ),
            shutdown,
        }
    }

    pub fn as_binder(&self) -> SpIBinder { self.binder.as_binder() }

    /// Install the same process-owned ShutdownThread once, after its original
    /// dependencies exist. Normal Power construction/onStart never queries it.
    pub fn install_shutdown(&self, shutdown: Arc<dyn ShutdownEffects>) -> Result<(), &'static str> {
        self.shutdown.set(shutdown).map_err(|_| "Power ShutdownThread already installed")
    }
}
