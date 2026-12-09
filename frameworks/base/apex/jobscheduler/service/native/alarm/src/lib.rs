// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 AlarmManager owner.
//!
//! Rust owns AlarmManagerService policy, store, delivery/in-flight state, permission decisions,
//! and LocalService semantics. The mature AOSP timerfd/epoll backend remains C++ behind one narrow
//! C ABI. Integration supplies the existing system_server Handler, Binder parcelable adapters,
//! PendingIntent/ActivityManager, DeviceIdle, Power, AppOps/Permission, Package/User, UsageStats,
//! TARE, and time authorities. Calls consult these owners at their own original operation sites,
//! not through a global readiness barrier. Real Context/phase/Binder integration is incomplete;
//! the algorithm factory is not an Android lifecycle or readiness receipt.

mod binder_service;
mod binder_transport;
mod local_service;
mod local_interface;
use native_framework::{native_context_abi, native_pending_intent_client};
mod alarm_thread;
mod handler;
mod kernel;
mod listener;
mod model;
mod metrics;
mod options;
mod policy;
mod removal;
mod service;
mod store;
mod stats;
mod system_server;
mod time_zone;

pub use time_zone::TimeZoneFailure;
pub use alarm_thread::AlarmThreadStartFailure;

pub use binder_service::{NativeAlarmBinderService, NativeAlarmManagerInternal};
pub use binder_transport::alarm_status;
pub use model::{
    Alarm, AlarmClockInfo, AlarmError, AlarmResourceFailure, AlarmType, CallerIdentity,
    DeliveryTarget, ExactAllowReason, IdleOptions,
    PendingIntentTarget, SetAlarmRequest, FLAG_ALLOW_WHILE_IDLE,
};
pub use policy::{AlarmConstants, StandbyBucket};
pub use service::{
    AlarmActivityEffects,
    AlarmHandlerEffects,
    AlarmPermissionEffects,
    NativeAlarmDependencies, NativeAlarmManagerService, NativeAlarmOperationalDependencies,
    ALARM_SERVICE_NAME, ALARM_THREAD_NAME,
};
pub use system_server::{compose_native_alarm, UnpublishedNativeAlarmOwner};
