// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Fixed process-local routes used by API-34 UserManagerService owner effects.
//!
//! These are not a service registry. Each slot corresponds to one concrete LocalServices or
//! Context service lookup made by User's AOSP authority, is attached once by that real owner, and
//! is consulted only at the original call site.

#![allow(missing_docs)]

use super::service::UserSettingsEffects;
use native_framework::native_binder_process::BinderCallingIdentity;
use crate::native_user_client::{
    UserActivityManagerEffects, UserBroadcastEffects, UserRestrictionEffects, UserRestrictionSet,
    UserVoiceInteractionEffects, UserVoiceInteractionResult,
};
use std::sync::{Arc, Mutex, MutexGuard};

const USER_SYSTEM: i32 = 0;

const DISALLOW_UNINSTALL_APPS: &str = "no_uninstall_apps";
const DISALLOW_SHARE_LOCATION: &str = "no_share_location";
const DISALLOW_INSTALL_UNKNOWN_SOURCES: &str = "no_install_unknown_sources";
const DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY: &str = "no_install_unknown_sources_globally";
const DISALLOW_DEBUGGING_FEATURES: &str = "no_debugging_features";
const ENSURE_VERIFY_APPS: &str = "ensure_verify_apps";
const DISALLOW_APPS_CONTROL: &str = "no_control_apps";
const DISALLOW_SAFE_BOOT: &str = "no_safe_boot";
const DISALLOW_RUN_IN_BACKGROUND: &str = "no_run_in_background";
const DISALLOW_DATA_ROAMING: &str = "no_data_roaming";
const DISALLOW_AIRPLANE_MODE: &str = "no_airplane_mode";
const DISALLOW_AMBIENT_DISPLAY: &str = "no_ambient_display";

// Relevant entries in API-34 UserRestrictionsUtils.USER_RESTRICTIONS iteration order. Keeping
// both Package keys and both unknown-source keys preserves repeated writes/callback order when
// more than one restriction changes in a single effective-set replacement.
const RESTRICTION_EFFECT_ORDER: &[&str] = &[
    DISALLOW_UNINSTALL_APPS,
    DISALLOW_SHARE_LOCATION,
    DISALLOW_INSTALL_UNKNOWN_SOURCES,
    DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY,
    DISALLOW_DEBUGGING_FEATURES,
    ENSURE_VERIFY_APPS,
    DISALLOW_APPS_CONTROL,
    DISALLOW_SAFE_BOOT,
    DISALLOW_RUN_IN_BACKGROUND,
    DISALLOW_DATA_ROAMING,
    DISALLOW_AIRPLANE_MODE,
    DISALLOW_AMBIENT_DISPLAY,
];

const SETTING_DATA_ROAMING: &str = "data_roaming";
const SETTING_LOCATION_MODE: &str = "location_mode";
const SETTING_ADB_ENABLED: &str = "adb_enabled";
const SETTING_ADB_WIFI_ENABLED: &str = "adb_wifi_enabled";
const SETTING_PACKAGE_VERIFIER_INCLUDE_ADB: &str = "verifier_verify_adb_installs";
const SETTING_INSTALL_NON_MARKET_APPS: &str = "install_non_market_apps";
const SETTING_SAFE_BOOT_DISALLOWED: &str = "safe_boot_disallowed";
const SETTING_AIRPLANE_MODE_ON: &str = "airplane_mode_on";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub trait UserSubscriptionEffects: Send + Sync + 'static {
    /// Mirrors `SubscriptionManager.getActiveSubscriptionInfoList`; an empty vector covers both
    /// Java's null list and a present empty list because neither produces a per-subscription write.
    fn active_subscription_ids(&self) -> Result<Vec<i32>, String>;
}

pub trait UserAmbientDisplayEffects: Send + Sync + 'static {
    fn disable_doze_settings(&self, user_id: i32) -> Result<(), String>;
}

pub trait UserRestrictionPackageEffects: Send + Sync + 'static {
    fn remove_all_non_system_package_suspensions(&self, user_id: i32) -> Result<(), String>;
    fn remove_all_distracting_package_restrictions(&self, user_id: i32) -> Result<(), String>;
    fn flush_package_restrictions(&self, user_id: i32) -> Result<(), String>;
}

struct RestrictionLateOwners {
    settings: Mutex<Option<Arc<dyn UserSettingsEffects>>>,
    subscriptions: Mutex<Option<Arc<dyn UserSubscriptionEffects>>>,
    ambient_display: Mutex<Option<Arc<dyn UserAmbientDisplayEffects>>>,
    package: Mutex<Option<Arc<dyn UserRestrictionPackageEffects>>>,
}

/// Mechanical `UserRestrictionsUtils.applyUserRestrictions` adapter. It runs on User's Handler
/// caller and never creates a queue or thread. Only the owner needed by a changed key is resolved;
/// an unrelated later domain cannot block an effect-free restriction transition.
pub struct NativeUserRestrictionEffects {
    activity_manager: Arc<dyn UserActivityManagerEffects>,
    broadcasts: Arc<dyn UserBroadcastEffects>,
    late: RestrictionLateOwners,
}

impl NativeUserRestrictionEffects {
    pub fn new(
        activity_manager: Arc<dyn UserActivityManagerEffects>,
        broadcasts: Arc<dyn UserBroadcastEffects>,
    ) -> Arc<Self> {
        Arc::new(Self {
            activity_manager,
            broadcasts,
            late: RestrictionLateOwners {
                settings: Mutex::new(None),
                subscriptions: Mutex::new(None),
                ambient_display: Mutex::new(None),
                package: Mutex::new(None),
            },
        })
    }

    pub fn attach_settings_owner(&self, owner: Arc<dyn UserSettingsEffects>) -> Result<(), String> {
        attach_once(&self.late.settings, owner, "Settings")
    }

    pub fn attach_subscription_owner(
        &self,
        owner: Arc<dyn UserSubscriptionEffects>,
    ) -> Result<(), String> {
        attach_once(&self.late.subscriptions, owner, "SubscriptionManager")
    }

    pub fn attach_ambient_display_owner(
        &self,
        owner: Arc<dyn UserAmbientDisplayEffects>,
    ) -> Result<(), String> {
        attach_once(
            &self.late.ambient_display,
            owner,
            "AmbientDisplayConfiguration",
        )
    }

    pub fn attach_package_owner(
        &self,
        owner: Arc<dyn UserRestrictionPackageEffects>,
    ) -> Result<(), String> {
        attach_once(&self.late.package, owner, "PackageManagerInternal")
    }

    fn settings(&self) -> Result<Arc<dyn UserSettingsEffects>, String> {
        required(&self.late.settings, "Settings")
    }

    fn subscriptions(&self) -> Result<Arc<dyn UserSubscriptionEffects>, String> {
        required(&self.late.subscriptions, "SubscriptionManager")
    }

    fn ambient_display(&self) -> Result<Arc<dyn UserAmbientDisplayEffects>, String> {
        required(&self.late.ambient_display, "AmbientDisplayConfiguration")
    }

    fn package(&self) -> Result<Arc<dyn UserRestrictionPackageEffects>, String> {
        required(&self.late.package, "PackageManagerInternal")
    }

    fn apply_changed(
        &self,
        user_id: i32,
        key: &str,
        enabled: bool,
        current: &UserRestrictionSet,
    ) -> Result<(), String> {
        // API 34 clears/restores Binder identity independently for every changed key.
        let _identity = BinderCallingIdentity::clear();
        match key {
            DISALLOW_DATA_ROAMING if enabled => {
                let settings = self.settings()?;
                for subscription_id in self.subscriptions()?.active_subscription_ids()? {
                    settings.put_global_string_for_user(
                        user_id,
                        &format!("{SETTING_DATA_ROAMING}{subscription_id}"),
                        "0",
                    )?;
                }
                settings.put_global_string_for_user(user_id, SETTING_DATA_ROAMING, "0")
            }
            DISALLOW_SHARE_LOCATION if enabled => {
                self.settings()?
                    .put_secure_int_for_user(user_id, SETTING_LOCATION_MODE, 0)
            }
            DISALLOW_DEBUGGING_FEATURES if enabled && user_id == USER_SYSTEM => {
                let settings = self.settings()?;
                settings.put_global_string_for_user(user_id, SETTING_ADB_ENABLED, "0")?;
                settings.put_global_string_for_user(user_id, SETTING_ADB_WIFI_ENABLED, "0")
            }
            ENSURE_VERIFY_APPS if enabled => self.settings()?.put_global_string_for_user(
                user_id,
                SETTING_PACKAGE_VERIFIER_INCLUDE_ADB,
                "1",
            ),
            DISALLOW_INSTALL_UNKNOWN_SOURCES | DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY => {
                let disallowed = current.contains(DISALLOW_INSTALL_UNKNOWN_SOURCES)
                    || current.contains(DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY);
                self.settings()?.put_secure_int_for_user(
                    user_id,
                    SETTING_INSTALL_NON_MARKET_APPS,
                    if disallowed { 0 } else { 1 },
                )
            }
            DISALLOW_RUN_IN_BACKGROUND if enabled => {
                let current_user_id = self.activity_manager.current_user_id()?;
                if current_user_id != user_id && user_id != USER_SYSTEM {
                    let _ = self
                        .activity_manager
                        .stop_user_without_callback(user_id, false)?;
                }
                Ok(())
            }
            DISALLOW_SAFE_BOOT => self
                .settings()?
                .put_global_int(SETTING_SAFE_BOOT_DISALLOWED, if enabled { 1 } else { 0 }),
            DISALLOW_AIRPLANE_MODE if enabled => {
                let settings = self.settings()?;
                if settings.get_global_int(SETTING_AIRPLANE_MODE_ON, 0)? == 1 {
                    settings.put_global_int(SETTING_AIRPLANE_MODE_ON, 0)?;
                    self.broadcasts.broadcast_airplane_mode_changed(false)?;
                }
                Ok(())
            }
            DISALLOW_AMBIENT_DISPLAY if enabled => {
                self.ambient_display()?.disable_doze_settings(user_id)
            }
            DISALLOW_APPS_CONTROL | DISALLOW_UNINSTALL_APPS => {
                let package = self.package()?;
                package.remove_all_non_system_package_suspensions(user_id)?;
                package.remove_all_distracting_package_restrictions(user_id)?;
                package.flush_package_restrictions(user_id)
            }
            _ => Ok(()),
        }
    }
}

impl UserRestrictionEffects for NativeUserRestrictionEffects {
    fn apply_system_user_restrictions(
        &self,
        user_id: i32,
        current: &UserRestrictionSet,
        previous: &UserRestrictionSet,
    ) -> Result<(), String> {
        for key in RESTRICTION_EFFECT_ORDER {
            let enabled = current.contains(*key);
            if enabled != previous.contains(*key) {
                self.apply_changed(user_id, key, enabled, current)?;
            }
        }
        Ok(())
    }
}

pub trait UserVoiceInteractionOwner: Send + Sync + 'static {
    fn on_pre_created_user_conversion(&self, user_id: i32) -> Result<(), String>;
}

/// Live, owner-specific equivalent of the one
/// `LocalServices.getService(VoiceInteractionManagerInternal.class)` lookup in User. Absence at
/// invocation time is an ordinary API-34 result and is deliberately not cached at construction.
pub struct NativeUserVoiceInteractionBridge {
    owner: Mutex<Option<Arc<dyn UserVoiceInteractionOwner>>>,
}

impl NativeUserVoiceInteractionBridge {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            owner: Mutex::new(None),
        })
    }

    pub fn attach_owner(&self, owner: Arc<dyn UserVoiceInteractionOwner>) -> Result<(), String> {
        attach_once(&self.owner, owner, "VoiceInteractionManagerInternal")
    }
}

impl UserVoiceInteractionEffects for NativeUserVoiceInteractionBridge {
    fn on_pre_created_user_conversion(
        &self,
        user_id: i32,
    ) -> Result<UserVoiceInteractionResult, String> {
        let owner = lock_unpoisoned(&self.owner).clone();
        let Some(owner) = owner else {
            return Ok(UserVoiceInteractionResult::NotRegistered);
        };
        owner.on_pre_created_user_conversion(user_id)?;
        Ok(UserVoiceInteractionResult::Notified)
    }
}

fn attach_once<T: ?Sized>(
    slot: &Mutex<Option<Arc<T>>>,
    owner: Arc<T>,
    name: &str,
) -> Result<(), String> {
    let mut slot = lock_unpoisoned(slot);
    if slot.is_some() {
        return Err(format!("{name} owner is already attached to User"));
    }
    *slot = Some(owner);
    Ok(())
}

fn required<T: ?Sized>(slot: &Mutex<Option<Arc<T>>>, name: &str) -> Result<Arc<T>, String> {
    lock_unpoisoned(slot)
        .clone()
        .ok_or_else(|| format!("{name} owner is not attached to User restrictions"))
}
