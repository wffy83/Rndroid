// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-specific Binder and `AlarmManagerInternal` facades.
//!
//! The generated API-34 `android.app.IAlarmManager` adapter maps Binder parcelables to the opaque
//! capabilities in `model` and invokes this facade. This file intentionally contains no generic
//! RPC or duplicated Java signature layer.

use crate::native_alarm::model::{AlarmClockInfo, AlarmError, CallerIdentity, SetAlarmRequest};
use crate::native_alarm::service::{AlarmInFlightListener, NativeAlarmManagerService};
use std::sync::Arc;

/// Transport-neutral API-34 `IAlarmManager` facade for generated Binder glue.
pub struct NativeAlarmBinderService {
    owner: Arc<NativeAlarmManagerService>,
}

impl NativeAlarmBinderService {
    /// Binds the facade to the single AlarmManager authority.
    pub fn new(owner: Arc<NativeAlarmManagerService>) -> Self {
        Self { owner }
    }

    /// Forwards a captured-caller `set` transaction.
    pub fn set(&self, caller: CallerIdentity, request: SetAlarmRequest) -> Result<(), AlarmError> {
        self.owner.set(caller, request)
    }

    /// Forwards a captured-caller `setTime` transaction.
    pub fn set_time(&self, caller: CallerIdentity, millis: i64) -> Result<bool, AlarmError> {
        self.owner.set_time(caller, millis)
    }

    /// Forwards a captured-caller `setTimeZone` transaction.
    pub fn set_time_zone(&self, caller: CallerIdentity, zone: &str) -> Result<(), AlarmError> {
        self.owner.set_time_zone(caller, zone)
    }

    /// Removes alarms matching either original nullable AIDL argument under one owner lock.
    pub fn remove(&self, operation: Option<binder::SpIBinder>,
        listener: Option<binder::SpIBinder>) -> Result<(), AlarmError> {
        self.owner.remove_pair(operation, listener)
    }

    /// Removes every alarm created by the verified calling package.
    pub fn remove_all(&self, caller: CallerIdentity) -> Result<(), AlarmError> {
        self.owner.remove_all_for_package(caller)
    }

    /// Returns the next elapsed wake-from-idle boundary.
    pub fn get_next_wake_from_idle_time(&self) -> Result<i64, AlarmError> {
        self.owner.get_next_wake_from_idle_time()
    }

    /// Resolves incoming-user access and returns that user's next alarm clock.
    pub fn get_next_alarm_clock(
        &self,
        caller: CallerIdentity,
        user: i32,
    ) -> Result<Option<AlarmClockInfo>, AlarmError> {
        self.owner.next_alarm_clock_for_caller(caller, user)
    }

    /// Returns exact-alarm scheduling access for the verified calling package.
    pub fn can_schedule_exact_alarms(&self, caller: CallerIdentity) -> Result<bool, AlarmError> {
        self.owner.can_schedule_exact_alarms(caller)
    }

    /// Performs the privileged exact-alarm access query for a package and user.
    pub fn has_schedule_exact_alarm(
        &self,
        caller: CallerIdentity,
        package: Option<&str>,
        user: i32,
    ) -> Result<bool, AlarmError> {
        self.owner.has_schedule_exact_alarm(caller, package, user)
    }

    /// Enforces `DUMP` and returns the current DeviceConfig version.
    pub fn get_config_version(&self, caller: CallerIdentity) -> Result<i32, AlarmError> {
        self.owner.config_version(caller)
    }
}

/// In-process API-34 `AlarmManagerInternal` surface. Consumers receive this facade from the native
/// LocalServices registry; it neither publishes a second Binder service nor moves authority.
#[derive(Clone)]
pub struct NativeAlarmManagerInternal {
    owner: Arc<NativeAlarmManagerService>,
}

impl NativeAlarmManagerInternal {
    /// Binds the LocalServices facade to the single AlarmManager authority.
    pub fn new(owner: Arc<NativeAlarmManagerService>) -> Self {
        Self { owner }
    }

    /// Returns whether idle-until currently gates ordinary alarms.
    pub fn is_idling(&self) -> Result<bool, AlarmError> {
        self.owner.is_idling()
    }

    /// Removes alarms after a UID is stopped or cleared.
    pub fn remove_alarms_for_uid(&self, uid: i32) -> Result<(), AlarmError> {
        self.owner.remove_for_uid(uid)
    }

    /// Removes alarms matching a PendingIntent capability.
    pub fn remove_pending_intent(&self,
        operation: Option<&native_framework::native_pending_intent_client::NativePendingIntent>) -> Result<(), AlarmError> {
        self.owner.remove_pending_intent(operation)
    }

    /// Returns the exact-alarm standby-bucket elevation decision.
    pub fn should_get_bucket_elevation(&self, package: &str, uid: i32) -> Result<bool, AlarmError> {
        self.owner.should_get_bucket_elevation(package, uid)
    }

    /// Registers the process-local broadcast in-flight observer.
    pub fn register_in_flight_listener(
        &self,
        listener: Arc<dyn AlarmInFlightListener>,
    ) -> Result<(), AlarmError> {
        self.owner.register_in_flight_listener(listener)
    }

    /// Forwards a trusted wall-time suggestion.
    pub fn set_time(&self, millis: i64, confidence: i32, log: &str) -> Result<(), AlarmError> {
        self.owner.set_time_internal(millis, confidence, log)
    }

    /// Forwards a trusted time-zone suggestion.
    pub fn set_time_zone(&self, zone: &str, confidence: i32, log: &str) -> Result<(), AlarmError> {
        self.owner.set_time_zone_internal(zone, confidence, log)
    }
}
