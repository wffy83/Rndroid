// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/LowPowerStandbyController.java
// Copyright (C) 2021 The Android Open Source Project

//! LowPowerStandbyController's independent decision state and original main-Looper Handler.
//! Policy saves use the original posted main-Handler Runnable. SettingsObserver construction,
//! late registration and notification messages remain staged, not a complete Controller lifecycle.
use crate::native_power::{LowPowerStandbyPolicy, PowerError, StandbyPortDescription};
use crate::native_power::low_power_standby::LowPowerStandbyState;
use binder::SpIBinder;
use native_framework::native_binder_death::{BinderDeathRecipient, DeathCallbackResult};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, Looper,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
use std::{collections::BTreeSet, sync::{Arc, Mutex}};
use crate::native_power::persistence::PolicyFile;

pub(in crate::native_power) struct LowPowerStandbyController {
    context: NativeApplicationContext,
    monitor: Monitor,
    state: Mutex<LowPowerStandbyState>,
    ports: Mutex<Vec<StandbyPortsLock>>,
    // Distinct synchronous Handler, not PMS's async Handler and not another thread.
    saves: TypedHandler<SavePolicy>,
    policy_file: Arc<PolicyFile>,
}

// Original posted Runnable, dispatched on the Controller's synchronous main Handler.
struct SavePolicy(Arc<PolicyFile>, Option<LowPowerStandbyPolicy>);
struct PolicySaveCallback;
impl TypedEventDispatcher<SavePolicy> for PolicySaveCallback {
    fn dispatch(&self, event: SavePolicy) {
        self.try_dispatch(event).expect("LowPowerStandby policy callback failed");
    }
    fn try_dispatch(&self, event: SavePolicy) -> Result<(), CallbackFailure> {
        event.0.save(event.1.as_ref()).map_err(CallbackFailure::from_boxed)
    }
}

// Original insertion-ordered mStandbyPortLocks, with real Binder identity and one recipient
// per successful remote link. Both this storage and decision state use Controller.mLock.
struct StandbyPortsLock {
    token: SpIBinder,
    uid: u32,
    ports: Vec<StandbyPortDescription>,
    death: BinderDeathRecipient,
}

impl LowPowerStandbyController {
    pub(in crate::native_power) fn new(context: NativeApplicationContext) -> Result<Self, PowerError> {
        let policy_file = Arc::new(PolicyFile::new()?);
        let handler = Looper::main_handler()
            .ok_or_else(|| PowerError::NullPointer("LowPowerStandby main Looper is null".into()))?;
        // Original Java field defaults, not product configuration or a sampled Power state.
        let mut state = LowPowerStandbyState::new(false, false, 0);
        state.interactive = false;
        Ok(Self { context, monitor: Monitor::new(), state: Mutex::new(state),
            ports: Mutex::new(Vec::new()), saves: handler.typed(Arc::new(PolicySaveCallback)), policy_file })
    }

    // Internal storage access only. No references escape and no external call occurs in these
    // closures; mLock is distinct from PMS's monitor throughout all decision operations.
    fn state<T>(&self, use_state: impl FnOnce(&mut LowPowerStandbyState) -> T) -> T {
        let _lock = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        use_state(&mut state)
    }

    /// Original unsupported-device systemReady branch. Supported devices need their original
    /// service lookups before timeout/default settings, not Native injected proxies.
    pub(in crate::native_power) fn system_ready(&self) -> Result<(), PowerError> {
        use crate::native_power::constructor_resources::r::*;
        let _lock = self.monitor.enter();
        let supported = self.context.context_boolean_classified(CONFIG_LOWPOWERSTANDBYSUPPORTED)
            .map_err(|error| PowerError::Environment(error.message))?;
        self.state(|state| state.supported = supported);
        if !supported { return Ok(()); }
        Err(PowerError::NotReady("LowPowerStandby supported systemReady AlarmManager/PowerManager and observer lifecycle"))
    }

    pub(in crate::native_power) fn supported(&self) -> bool { self.state(|s| s.supported) }
    pub(in crate::native_power) fn enabled(&self) -> bool { self.state(|s| s.supported && s.enabled) }
    pub(in crate::native_power) fn enabled_by_default(&self) -> bool { self.state(|s| s.enabled_by_default) }
    pub(in crate::native_power) fn policy(&self) -> Option<LowPowerStandbyPolicy> { self.state(|s| s.effective_policy()) }
    #[allow(dead_code)] // Supported systemReady must restore the original lookup/observer order first.
    pub(in crate::native_power) fn install_loaded_policy(&self, policy: Option<LowPowerStandbyPolicy>) {
        self.state(|s| s.policy = policy);
    }
    #[allow(dead_code)] // Not an unsupported-device startup dependency.
    pub(in crate::native_power) fn load_policy(&self) -> Result<Option<LowPowerStandbyPolicy>, PowerError> {
        self.policy_file.load()
    }
    pub(in crate::native_power) fn update_settings(&self, enabled: bool, maintenance: bool, now: i64) -> Option<bool> {
        self.state(|s| {
            s.enabled = s.supported && enabled;
            s.active_during_maintenance = maintenance;
            s.recompute_active(now)
        })
    }
    pub(in crate::native_power) fn timeout_expired(&self, now: i64) -> Option<bool> {
        self.state(|s| s.recompute_active(now))
    }
    pub(in crate::native_power) fn force_active(&self, active: bool, now: i64) -> Option<bool> {
        self.state(|s| { s.force_active = active; s.recompute_active(now) })
    }
    pub(in crate::native_power) fn replace_policy(&self, policy: Option<LowPowerStandbyPolicy>) -> Result<bool, PowerError> {
        let _lock = self.monitor.enter();
        let changed = self.state(|s| {
            if !s.supported || !s.custom_policy_enabled || s.policy == policy { return false; }
            s.policy = policy.clone(); true
        });
        if !changed { return Ok(false); }
        // post()'s false return is ignored in AOSP; allocation/other thrown failures escape.
        match self.saves.send(SavePolicy(self.policy_file.clone(), policy), MessageOptions {
            what: 0, callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(true),
            Err(error) => Err(PowerError::Persistence(CallbackFailure::new(error))),
        }
    }
    #[allow(dead_code)] // Actual UserManager.getUserHandles and notification consumer still pending.
    pub(in crate::native_power) fn allowlist(&self, users: &[u32], apps: &BTreeSet<u32>) -> Vec<u32> {
        self.state(|s| s.allowlist(users, apps))
    }
    pub(in crate::native_power) fn exempt_app_ids(&self) -> Result<BTreeSet<u32>, PowerError> {
        let _lock = self.monitor.enter();
        let manager = self.context.package_manager().map_err(PowerError::Context)?;
        let Some(policy) = self.policy() else { return Ok(BTreeSet::new()); };
        if policy.exempt_packages.is_empty() { return Ok(BTreeSet::new()); }
        let _manager = manager.ok_or_else(|| PowerError::NullPointer("PackageManager is null".into()))?;
        // No package query exists in the old injected implementation. Keep this optional path
        // unfinished at its real Context/PackageManager consumer, never fake an empty lookup.
        Err(PowerError::NotReady("LowPowerStandby PackageManager.getPackageUid and NameNotFound handling"))
    }
    pub(in crate::native_power) fn enqueue_allowlist_changed(&self) -> Result<(), PowerError> {
        let _lock = self.monitor.enter();
        let _users = self.context.user_manager().map_err(PowerError::Context)?
            .ok_or_else(|| PowerError::NullPointer("UserManager is null".into()))?;
        Err(PowerError::NotReady("LowPowerStandby getUserHandles(true)/allowlist Handler notification and NetworkPolicy"))
    }
    pub(in crate::native_power) fn allowed_reason_changed(&self, uid: u32, reason: u32, added: bool) -> bool {
        self.state(|s| if added { s.add_allowed_reason(uid, reason) } else { s.remove_allowed_reason(uid, reason) })
    }
    pub(in crate::native_power) fn acquire_ports(&self, token: SpIBinder, uid: u32,
        ports: Vec<StandbyPortDescription>,
        on_death: impl Fn() -> DeathCallbackResult + Send + Sync + 'static)
        -> Result<bool, PowerError> {
        crate::native_power::validate_standby_ports(&ports)?;
        let death = BinderDeathRecipient::new(move |_| on_death());
        let _lock = self.monitor.enter();
        if self.ports.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .any(|entry| entry.token == token) { return Ok(false); }
        // Same shared BinderProxy recipient list and exception classifier as other owners.
        // No Rust storage guard survives Binder calls; the bridge preserves local Binder no-op.
        if let Err(error) = death.link(&token) {
            if error.is_remote_failure() {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "LowPowerStandbyController",
                    "StandbyPorts token already died");
                return Ok(false);
            }
            return Err(PowerError::DeathLink(error));
        }
        self.ports.lock().unwrap_or_else(|e| e.into_inner())
            .push(StandbyPortsLock { token, uid, ports, death });
        Ok(true)
    }
    pub(in crate::native_power) fn release_ports(&self, token: &SpIBinder) -> Result<Option<u32>, PowerError> {
        let _lock = self.monitor.enter();
        let entry = {
            let mut entries = self.ports.lock().unwrap_or_else(|e| e.into_inner());
            match entries.iter().position(|entry| &entry.token == token) {
                Some(index) => entries.remove(index),
                None => return Ok(None),
            }
        };
        // The original death callback follows this same unlink path; DEAD_OBJECT is accepted.
        entry.death.unlink(&entry.token).map_err(PowerError::DeathUnlink)?;
        Ok(Some(entry.uid))
    }
    pub(in crate::native_power) fn ports_enabled(&self) -> bool {
        self.state(|s| s.supported && s.enabled && s.standby_ports_enabled)
    }
    pub(in crate::native_power) fn active_ports(&self, apps: &BTreeSet<u32>) -> Vec<StandbyPortDescription> {
        let _lock = self.monitor.enter();
        if !self.ports_enabled() { return Vec::new(); }
        self.ports.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .filter(|entry| apps.contains(&(entry.uid % crate::native_power::PER_USER_RANGE)))
            .flat_map(|entry| entry.ports.iter().cloned()).collect()
    }
    pub(in crate::native_power) fn reason_allowed(&self, reason: u32) -> bool {
        self.state(|s| !s.enabled || s.effective_policy()
            .map(|p| p.allowed_reasons & reason != 0).unwrap_or(true))
    }
    pub(in crate::native_power) fn feature_allowed(&self, feature: &str) -> bool {
        self.state(|s| !s.supported || !s.enabled || s.effective_policy()
            .map(|p| p.allowed_features.contains(&Some(feature.to_owned()))).unwrap_or(true))
    }
}
