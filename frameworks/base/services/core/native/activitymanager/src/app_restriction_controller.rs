// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/AppRestrictionController.java
// Copyright (C) 2022 The Android Open Source Project

//! AMS's original AppRestrictionController, not an ActiveServices-local exemption policy.
//! The original systemReady entry begins config observation and SysConfig initialization;
//! restriction restoration and subsequent tracker/listener paths remain unfinished.
#![allow(missing_docs, dead_code)]

use native_framework::native_activity_manager_internal_client::AppBackgroundRestrictionListener;
use super::app_battery_tracker::{ids, AppBatteryPolicyResources, AppBatteryTracker};
use super::app_state_tracker::*;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor, HandlerThread};
use parking_lot::ReentrantMutex;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{atomic::{AtomicBool, AtomicI64}, Arc, Mutex};
#[cfg(target_os = "android")]
use std::sync::atomic::Ordering;
#[cfg(target_os = "android")]
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;

/// Retains the actual Context-cached NotificationManager constructed by NotificationHelper.
/// It exposes no notification operation until the corresponding original path is implemented.
pub trait AppRestrictionNotificationManager: Send + Sync {}

pub trait AppRestrictionContext: AppBatteryPolicyResources {
    fn notification_manager(&self) -> Result<Option<Arc<dyn AppRestrictionNotificationManager>>, String>;
    fn system_application_uid(&self, package: &str) -> Result<Option<i32>, String>;
}

#[cfg(target_os = "android")]
const CONSTANT_KEYS: [&str; 9] = [
    "bg_auto_restricted_bucket_on_bg_restricted", "bg_auto_restrict_abusive_apps",
    "bg_abusive_notification_minimal_interval", "bg_long_fgs_notification_minimal_interval",
    "bg_prompt_fgs_with_noti_to_bg_restricted", "bg_prompt_fgs_with_noti_on_long_running",
    "bg_prompt_fgs_on_long_running", "bg_prompt_abusive_apps_to_bg_restricted",
    "bg_restriction_exempted_packages",
];

#[cfg(target_os = "android")]
fn unfinished(message: &str) -> native_framework::native_handler_runtime::CallbackFailure {
    native_framework::native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

#[derive(Default)]
struct SystemExemptions {
    // Retain the one immutable SystemConfig owner; do not manufacture a second global cache.
    config: Option<Arc<crate::native_system_config::SystemConfig>>,
    device_idle_except_idle: BTreeSet<i32>,
    device_idle: BTreeSet<i32>,
}

pub struct ConstantsObserver {
    pub default_prompt_fgs_with_notification: bool,
    pub default_prompt_abusive_app: bool,
    pub auto_restricted_bucket: AtomicBool,
    pub auto_restrict_abusive_apps: AtomicBool,
    pub abusive_notification_min_interval_ms: AtomicI64,
    pub long_fgs_notification_min_interval_ms: AtomicI64,
    pub exempted_packages: std::sync::RwLock<Arc<HashSet<String>>>,
    pub prompt_fgs_with_notification: AtomicBool,
    pub prompt_fgs_with_notification_on_long_running: AtomicBool,
    pub prompt_fgs_on_long_running: AtomicBool,
    pub prompt_abusive_app: AtomicBool,
}
impl ConstantsObserver {
    fn new(context: &dyn AppRestrictionContext) -> Result<Self, String> {
        let default_prompt_fgs_with_notification = context.boolean(
            ids::CONFIG_BG_PROMPT_FGS_WITH_NOTI_TO_BG_RESTRICTED)?;
        let default_prompt_abusive_app = context.boolean(
            ids::CONFIG_BG_PROMPT_ABUSIVE_APPS_TO_BG_RESTRICTED)?;
        Ok(Self {
            default_prompt_fgs_with_notification, default_prompt_abusive_app,
            auto_restricted_bucket: AtomicBool::new(false),
            auto_restrict_abusive_apps: AtomicBool::new(false),
            abusive_notification_min_interval_ms: AtomicI64::new(0),
            long_fgs_notification_min_interval_ms: AtomicI64::new(0),
            exempted_packages: std::sync::RwLock::new(Arc::new(HashSet::new())),
            prompt_fgs_with_notification: AtomicBool::new(false),
            prompt_fgs_with_notification_on_long_running: AtomicBool::new(false),
            prompt_fgs_on_long_running: AtomicBool::new(false),
            prompt_abusive_app: AtomicBool::new(false),
        })
    }
}

pub struct NotificationHelper {
    context: Arc<dyn AppRestrictionContext>,
    manager: Option<Arc<dyn AppRestrictionNotificationManager>>,
    lock: Arc<ReentrantMutex<()>>,
    settings_lock: Arc<ReentrantMutex<()>>,
    // Original SystemMessage.NOTE_ABUSIVE_BG_APPS_BASE + 1; protected by settings_lock
    // when the notification path is introduced. No receiver is registered in construction.
    notification_id_stepper: i32,
}

pub enum AppStateTracker {
    Battery(AppBatteryTracker),
    BatteryExemption(AppBatteryExemptionTracker),
    Fgs(AppFGSTracker),
    MediaSession(AppMediaSessionTracker),
    Permission(AppPermissionTracker),
    BroadcastEvents(AppBroadcastEventsTracker),
    BindServiceEvents(AppBindServiceEventsTracker),
}

pub struct AppRestrictionController {
    pub context: Arc<dyn AppRestrictionContext>,
    background_thread: HandlerThread,
    pub background: Handler,
    pub executor: HandlerExecutor,
    pub lock: Arc<ReentrantMutex<()>>,
    pub settings_lock: Arc<ReentrantMutex<()>>,
    pub constants: ConstantsObserver,
    pub notification: NotificationHelper,
    pub trackers: Vec<AppStateTracker>,
    system_exemptions: Mutex<SystemExemptions>,
    restriction_listeners: Mutex<Vec<Arc<dyn AppBackgroundRestrictionListener>>>,
    // RestrictionSettings.mRestrictionLevels is constructed before systemReady. Values are
    // the per-package current levels, read under the original mSettingsLock. Restoration and
    // updates must populate this same owner; on_system_ready still reports its missing path.
    // Each UID's entries retain ArrayMap.valueAt order (including hash collisions), rather
    // than imposing package-name order; the UNKNOWN accumulator makes order observable.
    restriction_levels: Mutex<BTreeMap<i32, Vec<(String, i32)>>>,
    #[cfg(target_os = "android")]
    config_observer: Mutex<Option<ConfigObserver>>,
}
#[cfg(target_os = "android")]
type ConfigListener = dyn Fn(NativeDeviceConfigProperties)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> + Send + Sync;
#[cfg(target_os = "android")]
struct ConfigObserver {
    listener: Arc<ConfigListener>,
    registration: NativeDeviceConfigListenerRegistration,
}
impl AppRestrictionController {
    pub fn new(context: Arc<dyn AppRestrictionContext>) -> Result<Self, String> {
        // Original independent mLock/mSettingsLock, not AMS.mProcLock or a per-tracker lock.
        let lock = Arc::new(ReentrantMutex::new(()));
        let settings_lock = Arc::new(ReentrantMutex::new(()));
        let background_thread = HandlerThread::start("bgres-controller", 10)
            .map_err(|error| format!("AppRestrictionController HandlerThread: {error}"))?;
        let queue = background_thread.looper_queue()
            .ok_or_else(|| "AppRestrictionController HandlerThread has no live Looper".to_owned())?;
        let background = queue.create_handler(false, false);
        let executor = HandlerExecutor::new(&background);
        let constants = ConstantsObserver::new(context.as_ref())?;
        let notification = NotificationHelper {
            manager: context.notification_manager()?, context: context.clone(),
            lock: lock.clone(), settings_lock: settings_lock.clone(),
            notification_id_stepper: 0x0c1b2508 + 1,
        };
        let base = BaseAppStateTracker {
            context: context.clone(), background: background.clone(), lock: lock.clone(),
        };
        // Injector.initAppStateTrackers' exact construction and list order. No reflective
        // test Injector, eager LocalServices lookup or future onSystemReady work is admitted.
        let battery = AppBatteryTracker::new(base.clone())?;
        let battery_exemption = AppBatteryExemptionTracker::new(base.clone())?;
        let fgs = AppFGSTracker::new(base.clone());
        let media = AppMediaSessionTracker::new(base.clone());
        let permission = AppPermissionTracker::new(base.clone());
        let mut trackers = vec![
            AppStateTracker::Battery(battery), AppStateTracker::BatteryExemption(battery_exemption),
            AppStateTracker::Fgs(fgs), AppStateTracker::MediaSession(media),
            AppStateTracker::Permission(permission),
        ];
        trackers.push(AppStateTracker::BroadcastEvents(AppBroadcastEventsTracker::new(base.clone())));
        trackers.push(AppStateTracker::BindServiceEvents(AppBindServiceEventsTracker::new(base)));
        Ok(Self { context, background_thread, background, executor, lock, settings_lock,
            constants, notification, trackers, system_exemptions: Mutex::new(SystemExemptions::default()),
            restriction_listeners: Mutex::new(Vec::new()),
            restriction_levels: Mutex::new(BTreeMap::new()),
            #[cfg(target_os = "android")]
            config_observer: Mutex::new(None),
        })
    }

    pub fn add_app_background_restriction_listener(&self,
        listener: Arc<dyn AppBackgroundRestrictionListener>) {
        let mut listeners = self.restriction_listeners.lock().unwrap_or_else(|e| e.into_inner());
        if !listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) {
            listeners.push(listener);
        }
    }

    /// RestrictionSettings.getRestrictionLevel(uid), including its real pre-systemReady state.
    pub fn restriction_level(&self, uid: i32) -> i32 {
        let _settings = self.settings_lock.lock();
        let levels = self.restriction_levels.lock().unwrap_or_else(|error| error.into_inner());
        let Some(packages) = levels.get(&uid) else { return 0; };
        packages.iter().fold(0, |level, (_, next)| {
            if level == 0 { *next } else { level.min(*next) }
        })
    }

    pub fn is_bg_auto_restricted_bucket_feature_flag_enabled(&self) -> bool {
        self.constants.auto_restricted_bucket.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[cfg(target_os = "android")]
    pub fn on_system_ready(self: &Arc<Self>, config: &SystemServerDeviceConfig) -> Result<(), String> {
        // Keep ConstantsObserver's identity across a repeated original onSystemReady call.
        let listener = {
            let observer = self.config_observer.lock().unwrap_or_else(|error| error.into_inner());
            observer.as_ref().map(|observer| observer.listener.clone())
        }.unwrap_or_else(|| {
            let owner = Arc::downgrade(self);
            let config = config.clone();
            Arc::new(move |properties: NativeDeviceConfigProperties| {
                let Some(owner) = owner.upgrade() else { return Ok(()); };
                owner.on_properties_changed(&config, properties)
            })
        });
        let registration = config.register_handler_namespace_listener("activity_manager",
            HandlerExecutor::new(&self.background), listener.clone()).map_err(|error| error.to_string())?;
        *self.config_observer.lock().unwrap_or_else(|error| error.into_inner()) =
            Some(ConfigObserver { listener, registration });
        // Original start() getter order; read each current DeviceConfig value, not the changed
        // callback payload or a new host snapshot. Observer registration precedes these reads.
        for key in CONSTANT_KEYS { self.update_constant(config, key).map_err(|error| error.to_string())?; }
        self.init_bg_restriction_exemption_from_sysconfig()?;
        // This is the next original call, not readiness. Existing user history is nonempty in
        // the recovery input. Its AppStandby/Hibernation/AppStateTracker edges must be closed.
        Err("AppRestrictionController.initRestrictionStates: shared AppStandby buckets, restriction calculation and XML recovery are unfinished".to_owned())
    }

    #[cfg(target_os = "android")]
    fn init_bg_restriction_exemption_from_sysconfig(&self) -> Result<(), String> {
        let config = crate::native_system_config::android_system_config().map_err(|error| error.to_string())?;
        self.system_exemptions.lock().unwrap_or_else(|error| error.into_inner()).config = Some(config.clone());
        for (packages, except_idle) in [(config.allow_in_power_save_except_idle(), true),
            (config.allow_in_power_save(), false)] {
            // AOSP iterates ArraySet backwards. Queries can fail, so preserve that order and
            // accepted-prefix state rather than collecting an all-or-nothing replacement.
            let mut packages: Vec<_> = packages.iter().collect();
            packages.sort_by_key(|package| package.encode_utf16()
                .fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit))));
            for package in packages.into_iter().rev() {
                if let Some(uid) = self.context.system_application_uid(package)? {
                    let mut exemptions = self.system_exemptions.lock().unwrap_or_else(|error| error.into_inner());
                    let apps = if except_idle { &mut exemptions.device_idle_except_idle } else { &mut exemptions.device_idle };
                    apps.insert(uid % 100_000);
                }
            }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn update_constant(&self, config: &SystemServerDeviceConfig, key: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let constants = &self.constants;
        let boolean = |default| config.get_boolean("activity_manager", key, default)
            .map_err(CallbackFailure::new);
        let interval = || config.get_long("activity_manager", key, 30 * 86_400_000)
            .map_err(CallbackFailure::new);
        match key {
            "bg_auto_restricted_bucket_on_bg_restricted" => {
                let value = boolean(false)?;
                if constants.auto_restricted_bucket.swap(value, Ordering::SeqCst) != value {
                    // Do not swallow the real AppStandby operations/listener dispatch when this
                    // flag changes. They join the restriction-state batch before readiness.
                    return Err(unfinished("AppRestriction auto-restricted bucket state/listener dispatch unfinished"));
                }
            }
            "bg_auto_restrict_abusive_apps" => constants.auto_restrict_abusive_apps.store(boolean(true)?, Ordering::SeqCst),
            "bg_abusive_notification_minimal_interval" => constants.abusive_notification_min_interval_ms.store(interval()?, Ordering::SeqCst),
            "bg_long_fgs_notification_minimal_interval" => constants.long_fgs_notification_min_interval_ms.store(interval()?, Ordering::SeqCst),
            "bg_prompt_fgs_with_noti_to_bg_restricted" => constants.prompt_fgs_with_notification.store(boolean(constants.default_prompt_fgs_with_notification)?, Ordering::SeqCst),
            "bg_prompt_fgs_with_noti_on_long_running" => constants.prompt_fgs_with_notification_on_long_running.store(boolean(false)?, Ordering::SeqCst),
            "bg_prompt_fgs_on_long_running" => constants.prompt_fgs_on_long_running.store(boolean(true)?, Ordering::SeqCst),
            "bg_prompt_abusive_apps_to_bg_restricted" => constants.prompt_abusive_app.store(boolean(constants.default_prompt_abusive_app)?, Ordering::SeqCst),
            "bg_restriction_exempted_packages" => {
                let value = config.get_string("activity_manager", key).map_err(CallbackFailure::new)?;
                // Java String.split(",") drops trailing empty elements, but the empty input
                // itself yields one empty string. No trimming or package-name validation.
                let packages = value.map(|value| {
                    let mut entries: Vec<_> = value.split(',').collect();
                    if !value.is_empty() { while entries.last() == Some(&"") { entries.pop(); } }
                    entries.into_iter().map(str::to_owned).collect()
                }).unwrap_or_default();
                *constants.exempted_packages.write().unwrap_or_else(|error| error.into_inner()) = Arc::new(packages);
            }
            _ => {}
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn on_properties_changed(&self, config: &SystemServerDeviceConfig,
        properties: NativeDeviceConfigProperties) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // Properties.getKeyset exposes HashMap traversal. The present shared payload only
        // carries a sorted map; don't silently change this method's early-return behavior for
        // bulk callbacks until that observable order is retained by DeviceConfig itself.
        if properties.properties.len() > 1 {
            return Err(unfinished("AppRestriction bulk DeviceConfig key traversal unfinished"));
        }
        for name in properties.properties.keys() {
            if !name.starts_with("bg_") { return Ok(()); }
            self.update_constant(config, name)?;
            // These nine controller keys match none of the seven trackers' policy switches.
            // Other bg_ keys still require the original tracker event/state implementation;
            // don't silently accept those changes while that work is incomplete.
            if !CONSTANT_KEYS.contains(&name.as_str()) {
                return Err(unfinished("AppRestriction tracker onPropertiesChanged dispatch unfinished"));
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
impl Drop for AppRestrictionController {
    fn drop(&mut self) {
        if let Some(observer) = self.config_observer.get_mut().unwrap_or_else(|error| error.into_inner()).take() {
            if let Err(error) = observer.registration.unregister() {
                log::error!("AppRestriction DeviceConfig listener removal failed: {error}");
            }
        }
    }
}

// The shared FGS custom retains this original controller, not an ActiveServices-local policy.
// Installation does not call these methods. Only the original core-UID branch is closed here;
// other queries remain explicit diagnostic boundaries until their actual consumer is reached.
impl super::services::AppRestrictionControllerExemptions for AppRestrictionController {
    fn potential_system_exemption_reason(&self, uid: i32) -> Result<i32, String> {
        if native_framework::native_user_handle::is_core(uid) {
            return Ok(51); // PowerExemptionManager.REASON_SYSTEM_UID
        }
        Err("AppRestrictionController non-core system exemption query unfinished".to_owned())
    }

    fn potential_system_exemption_reason_for_package(&self, _uid: i32, _package: &str)
        -> Result<i32, String> {
        Err("AppRestrictionController package system exemption query unfinished".to_owned())
    }

    fn potential_user_allowed_exemption_reason(&self, _uid: i32, _package: &str)
        -> Result<i32, String> {
        Err("AppRestrictionController user-allowed exemption query unfinished".to_owned())
    }
}
