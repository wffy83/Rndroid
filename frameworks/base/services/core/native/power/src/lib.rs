// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 PowerManagerService owner.
//!
//! This module is the in-process `power` authority.  It deliberately does not own Display,
//! Dream, BatteryStats, Settings, Alarm, DeviceIdle, ActivityManager, NetworkPolicy, Permission,
//! AppOps, system-suspend, or the power HAL.  Those AOSP owners are represented by narrow live
//! interfaces in [`effects`].  No fallback state is used when one of those owners is unavailable.

#![allow(missing_docs)]

mod authority;
mod attention_detector;
mod battery_saver;
mod battery_saver_controller;
mod battery_saver_policy;
mod battery_saving_stats;
mod binder_service;
mod caller;
mod constructor_resources;
mod effects;
mod face_down_detector;
mod handler;
mod local_service;
#[path = "manager_internal_types.rs"]
mod internal_types;
pub(crate) use internal_types::{LowPowerModeListener, LowPowerState, SleepData, WakeData};
pub(crate) use local_service::PowerManagerInternal;
mod low_power_standby;
mod low_power_standby_controller;
mod model;
mod native_bridge;
mod notifier;
mod persistence;
mod pms_shutdown_runnable;
mod quiescent;
#[allow(dead_code)]
mod recovery_endpoint;
mod screen_undim_detector;
mod shutdown;
mod shutdown_checkpoint_dump;
mod shutdown_diagnostics;
mod shutdown_metrics;
mod shutdown_pre_reboot;
mod shutdown_worker;
mod suspend_blocker;
mod system_server;
mod wireless_charger_detector;
mod wake_lock_log;

pub(crate) use authority::NativePowerAuthority;
pub use binder_service::UnpublishedPowerBinder;
pub use effects::*;
pub use model::*;
pub use system_server::NativePowerSystemServer;

pub const POWER_SERVICE_NAME: &str = "power";
pub const POWER_HANDLER_THREAD_NAME: &str = "PowerManagerService";
pub const POWER_HANDLER_THREAD_PRIORITY_DISPLAY: i32 = -4;
pub const POWER_HANDLER_ALLOW_IO: bool = false;
