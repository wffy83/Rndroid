// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Construction shared by AMS's original BaseAppStateTracker and policy subclasses.
//! No listener is registered and no DeviceConfig value is read until onSystemReady.
#![allow(missing_docs, dead_code)]

use super::app_restriction_controller::AppRestrictionContext;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use parking_lot::ReentrantMutex;
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Clone)]
pub struct BaseAppStateTracker {
    pub context: Arc<dyn AppRestrictionContext>,
    pub background: Handler,
    pub lock: Arc<ReentrantMutex<()>>,
}

pub struct BaseAppStatePolicy {
    pub key_enabled: &'static str,
    pub default_enabled: bool,
    // BaseAppStatePolicy's constructor does NOT copy the default into mTrackerEnabled.
    pub enabled: AtomicBool,
}
impl BaseAppStatePolicy {
    pub fn new(key_enabled: &'static str, default_enabled: bool) -> Self {
        Self { key_enabled, default_enabled, enabled: AtomicBool::new(false) }
    }
}

pub struct BaseAppStateEventsPolicy {
    pub base: BaseAppStatePolicy,
    pub key_max_duration: &'static str,
    pub default_max_duration: i64,
    pub max_duration: std::sync::atomic::AtomicI64,
}
impl BaseAppStateEventsPolicy {
    fn new(key_enabled: &'static str, key_max_duration: &'static str, duration: i64) -> Self {
        Self {
            base: BaseAppStatePolicy::new(key_enabled, true), key_max_duration,
            default_max_duration: duration, max_duration: std::sync::atomic::AtomicI64::new(0),
        }
    }
}

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

// These are the six other original trackers, not a replacement tracker or combined policy.
// Event collections start empty in AOSP. Their event APIs and concrete entries are admitted
// with the corresponding real callback paths, not manufactured by constructor registration.
pub struct AppBatteryExemptionTracker {
    pub base: BaseAppStateTracker,
    pub policy: BaseAppStateEventsPolicy,
}
impl AppBatteryExemptionTracker {
    pub fn new(base: BaseAppStateTracker) -> Result<Self, String> {
        // AppBatteryExemptionPolicy525 passes seconds directly, unlike AppBatteryPolicy.
        let window = base.context.integer(super::app_battery_tracker::window_resource_id())?;
        Ok(Self { base, policy: BaseAppStateEventsPolicy::new(
            "bg_battery_exemption_enabled", "bg_current_drain_window", i64::from(window)) })
    }
}

pub struct AppFGSTracker {
    pub base: BaseAppStateTracker,
    pub handler: Handler,
    pub policy: BaseAppStateEventsPolicy,
    pub long_running_threshold: std::sync::atomic::AtomicI64,
    pub media_playback_threshold: std::sync::atomic::AtomicI64,
    pub location_threshold: std::sync::atomic::AtomicI64,
}
impl AppFGSTracker {
    pub fn new(base: BaseAppStateTracker) -> Self {
        let handler = base.background.create_handler(false, false);
        Self { base, handler,
            policy: BaseAppStateEventsPolicy::new("bg_fgs_monitor_enabled", "bg_fgs_long_running_window", DAY),
            long_running_threshold: std::sync::atomic::AtomicI64::new(20 * HOUR),
            media_playback_threshold: std::sync::atomic::AtomicI64::new(4 * HOUR),
            location_threshold: std::sync::atomic::AtomicI64::new(4 * HOUR),
        }
    }
}

pub struct AppMediaSessionTracker {
    pub base: BaseAppStateTracker,
    pub executor: HandlerExecutor,
    pub policy: BaseAppStateEventsPolicy,
}
impl AppMediaSessionTracker {
    pub fn new(base: BaseAppStateTracker) -> Self {
        let executor = HandlerExecutor::new(&base.background);
        Self { base, executor, policy: BaseAppStateEventsPolicy::new(
            "bg_media_session_monitor_enabled", "bg_media_session_monitor_max_tracking_duration", 4 * DAY) }
    }
}

pub struct AppPermissionTracker {
    pub base: BaseAppStateTracker,
    pub handler: Handler,
    pub policy: BaseAppStatePolicy,
    pub permissions: [Option<(&'static str, i32)>; 3],
    pub locked_boot_completed: AtomicBool,
}
impl AppPermissionTracker {
    pub fn new(base: BaseAppStateTracker) -> Self {
        let handler = base.background.create_handler(false, false);
        // AppPermissionPolicy537's fixed constructor input: all three op strings are
        // permission-bearing entries of the original shared Framework metadata. This does
        // not implement strOpToOp for arbitrary DeviceConfig values. Missing/invalid entries
        // leave that pair null, matching parsePermissionConfig's per-pair catch.
        let permissions = [
            ("android.permission.ACCESS_FINE_LOCATION", "android:fine_location"),
            ("android.permission.CAMERA", "android:camera"),
            ("android.permission.RECORD_AUDIO", "android:record_audio"),
        ].map(|(permission, op)| {
            native_framework::native_appops_framework_metadata_client::permission_op_code(op)
                .map(|code| (permission, code as i32))
        });
        Self { base, handler, permissions,
            policy: BaseAppStatePolicy::new("bg_permission_monitor_enabled", true),
            locked_boot_completed: AtomicBool::new(false),
        }
    }
}

pub struct BaseAppStateTimeSlotEventsPolicy {
    pub base: BaseAppStateEventsPolicy,
    pub key_threshold: &'static str,
    pub default_threshold: i32,
    pub threshold: std::sync::atomic::AtomicI32,
    pub time_slot_size: i64,
}
impl BaseAppStateTimeSlotEventsPolicy {
    fn new(enabled: &'static str, window: &'static str, threshold: &'static str) -> Self {
        Self { base: BaseAppStateEventsPolicy::new(enabled, window, DAY), key_threshold: threshold,
            default_threshold: 10_000, threshold: std::sync::atomic::AtomicI32::new(0),
            time_slot_size: 15 * MINUTE }
    }
}
pub struct AppBroadcastEventsTracker {
    pub base: BaseAppStateTracker,
    pub handler: Handler,
    pub policy: BaseAppStateTimeSlotEventsPolicy,
}
impl AppBroadcastEventsTracker {
    pub fn new(base: BaseAppStateTracker) -> Self {
        let handler = base.background.create_handler(false, false);
        Self { base, handler, policy: BaseAppStateTimeSlotEventsPolicy::new(
            "bg_broadcast_monitor_enabled", "bg_broadcast_window", "bg_ex_broadcast_threshold") }
    }
}
pub struct AppBindServiceEventsTracker {
    pub base: BaseAppStateTracker,
    pub handler: Handler,
    pub policy: BaseAppStateTimeSlotEventsPolicy,
}
impl AppBindServiceEventsTracker {
    pub fn new(base: BaseAppStateTracker) -> Self {
        let handler = base.background.create_handler(false, false);
        Self { base, handler, policy: BaseAppStateTimeSlotEventsPolicy::new(
            "bg_bind_svc_monitor_enabled", "bg_bind_svc_window", "bg_ex_bind_svc_threshold") }
    }
}
