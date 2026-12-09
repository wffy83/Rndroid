// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IAlarmCompleteListener endpoint owned by AlarmManager's DeliveryTracker.

use crate::native_alarm::NativeAlarmManagerService;
use native_alarm_listener_aidl::aidl::android::app::IAlarmCompleteListener::IAlarmCompleteListener;
use std::sync::{Arc, Weak};

/// Original onStart anonymous direct listener; delivery posts to the existing AlarmHandler.
pub(crate) struct TimeTickListener(pub(crate) Arc<NativeAlarmManagerService>);
impl binder::Interface for TimeTickListener {}
impl native_alarm_listener_aidl::aidl::android::app::IAlarmListener::IAlarmListener for TimeTickListener {
    fn r#doAlarm(&self, callback: &binder::Strong<dyn IAlarmCompleteListener>) -> binder::Result<()> {
        self.0.time_tick_received(callback.clone()).map_err(|error| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(&error.to_string())))
    }
}

pub(crate) struct AlarmCompleteListener(pub(crate) Weak<NativeAlarmManagerService>);

impl binder::Interface for AlarmCompleteListener {}

impl IAlarmCompleteListener for AlarmCompleteListener {
    fn r#alarmComplete(&self, who: Option<&binder::SpIBinder>) -> binder::Result<()> {
        let owner = self.0.upgrade().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some("Alarm owner was released")))?;
        owner.complete_listener(who).map_err(|error| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(&error.to_string())))
    }
}
