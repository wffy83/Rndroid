// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkPolicyManagerService owner. DeviceIdle changes and Binder listeners use the same
//! authority, Handler and rule state; construction/readiness remain separately staged.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_network_policy_device_idle;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::FLAG_ONEWAY;
use binder::SpIBinder;
use native_framework::native_binder_death::proxy;
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;
use native_framework::native_framework_binder_client::LocalInterface;
use native_framework::native_handler_runtime::{
    CallbackFailure, HandlerError, HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler,
    THREAD_PRIORITY_DEFAULT,
};
use native_monitor_client::Monitor;
use native_framework::native_network_policy_manager_client::{NetworkPolicyListenerLocal, PolicyString16,
    LISTENER_DESCRIPTOR};
use native_framework::native_remote_callback_list::RemoteCallbackList;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const PER_USER_RANGE: i32 = 100_000;
const FIRST_APPLICATION_UID: i32 = 10_000;
const LAST_APPLICATION_UID: i32 = 19_999;

pub const FIREWALL_CHAIN_DOZABLE: i32 = 1;
pub const FIREWALL_CHAIN_STANDBY: i32 = 2;
pub const FIREWALL_CHAIN_POWERSAVE: i32 = 3;
pub const FIREWALL_CHAIN_RESTRICTED: i32 = 4;
pub const FIREWALL_RULE_DEFAULT: i32 = 0;
pub const FIREWALL_RULE_ALLOW: i32 = 1;
pub const FIREWALL_RULE_DENY: i32 = 2;

mod production;
mod settings_client;
pub use settings_client::NativeNetworkPolicySettingsClient;
mod policy_logger;
#[allow(dead_code)] // Parser is paired before the still-gated initService observer/rule tail.
mod policy_restore;
pub use production::{NetworkPolicyAdminWaitMode, NetworkPolicyProduction};

const PROCESS_STATE_BOUND_TOP: i32 = 3;
const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 5;
const PROCESS_STATE_IMPORTANT_FOREGROUND: i32 = 6;
const PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK: i32 = 1 << 3;
const PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK: i32 = 1 << 5;

const BLOCKED_REASON_BATTERY_SAVER: i32 = 1 << 0;
const BLOCKED_REASON_DOZE: i32 = 1 << 1;
const BLOCKED_REASON_APP_STANDBY: i32 = 1 << 2;
const BLOCKED_REASON_RESTRICTED_MODE: i32 = 1 << 3;
const BLOCKED_REASON_LOW_POWER_STANDBY: i32 = 1 << 5;
const BLOCKED_METERED_REASON_DATA_SAVER: i32 = 1 << 16;
const BLOCKED_METERED_REASON_USER_RESTRICTED: i32 = 1 << 17;
const BLOCKED_METERED_REASON_ADMIN_DISABLED: i32 = 1 << 18;
const BLOCKED_METERED_REASON_MASK: i32 = 0xffff_0000u32 as i32;

const ALLOWED_REASON_SYSTEM: i32 = 1 << 0;
const ALLOWED_REASON_FOREGROUND: i32 = 1 << 1;
const ALLOWED_REASON_POWER_SAVE_ALLOWLIST: i32 = 1 << 2;
const ALLOWED_REASON_POWER_SAVE_EXCEPT_IDLE_ALLOWLIST: i32 = 1 << 3;
const ALLOWED_REASON_RESTRICTED_MODE_PERMISSIONS: i32 = 1 << 4;
const ALLOWED_REASON_TOP: i32 = 1 << 5;
const ALLOWED_REASON_LOW_POWER_STANDBY_ALLOWLIST: i32 = 1 << 6;
const ALLOWED_METERED_REASON_USER_EXEMPTED: i32 = 1 << 16;
const ALLOWED_METERED_REASON_SYSTEM: i32 = 1 << 17;
const ALLOWED_METERED_REASON_FOREGROUND: i32 = 1 << 18;
const ALLOWED_METERED_REASON_MASK: i32 = 0xffff_0000u32 as i32;

const RULE_NONE: i32 = 0;
const RULE_TEMPORARY_ALLOW_METERED: i32 = 1 << 1;
const RULE_REJECT_METERED: i32 = 1 << 2;
const RULE_ALLOW_ALL: i32 = 1 << 5;
const RULE_REJECT_ALL: i32 = 1 << 6;
const RULE_REJECT_RESTRICTED_MODE: i32 = 1 << 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetworkPolicyUidState {
    pub proc_state: i32,
    pub capability: i32,
}

// Original NPMS UidState, not a snapshot of AMS's independently owned active UID map.
#[derive(Clone, Copy)]
struct RecordedUidState {
    proc_state: i32,
    proc_state_seq: i64,
    capability: i32,
}

fn allowed_background(state: Option<RecordedUidState>) -> bool {
    state.map_or(false, |state| allowed_background_state(state.proc_state, state.capability))
}
fn allowed_background_state(proc_state: i32, capability: i32) -> bool {
    proc_state != -1 && (proc_state <= 5 || (proc_state <= 6 && capability & (1 << 5) != 0))
}
fn allowed_power(state: Option<RecordedUidState>) -> bool {
    state.map_or(false, |state| allowed_power_state(state.proc_state, state.capability))
}
fn allowed_power_state(proc_state: i32, capability: i32) -> bool {
    proc_state != -1 && (proc_state <= 5 || capability & (1 << 3) != 0)
}
fn allowed_top(state: Option<RecordedUidState>) -> bool {
    state.map_or(false, |state| state.proc_state <= 3)
}

pub trait NetworkPolicyUsers: Send + Sync {
    /// API-34 `UserManager.getUsers()` order.
    fn user_ids(&self) -> Result<Vec<i32>, String>;
}

pub trait NetworkPolicyPackages: Send + Sync {
    /// API-34 `PackageManager.getPackagesForUid`; an absent UID is an empty array.
    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String>;
}

pub trait NetworkPolicyUsageStats: Send + Sync {
    /// API-34 `UsageStatsManagerInternal.isAppIdle`.
    fn is_app_idle(&self, package_name: &str, uid: i32, user_id: i32) -> Result<bool, String>;
}

pub trait NetworkPolicyActivityManager: Send + Sync {
    /// NPMS's UID-observer projection, including a newer pending callback when present.
    fn uid_state(&self, uid: i32) -> Result<Option<NetworkPolicyUidState>, String>;
    /// Synchronous `ActivityManagerInternal.onUidBlockedReasonsChanged` effect.
    fn on_uid_blocked_reasons_changed(&self, uid: i32, blocked_reasons: i32) -> Result<(), String>;
}

pub trait NetworkPolicyFirewall: Send + Sync {
    /// Existing NetworkManagement/Connectivity firewall owner effect.
    /// `false` means the original catch (IllegalStateException or RemoteException) consumed
    /// this call, so setUidFirewallRuleUL must skip its sdkSandboxUid sibling.
    fn set_uid_firewall_rule(&self, chain: i32, uid: i32, rule: i32) -> Result<bool, CallbackFailure>;
}

fn rule_failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message.into()))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NetworkPolicyPowerAllowlistSnapshot {
    pub permanent_app_ids: Vec<i32>,
    pub except_idle_app_ids: Vec<i32>,
    pub temporary_app_ids: Vec<i32>,
}

pub trait NetworkPolicyPowerAllowlist: Send + Sync {
    /// PowerWhitelistManager's complete DeviceIdle projection read during NPMS systemReady.
    fn snapshot(&self) -> Result<NetworkPolicyPowerAllowlistSnapshot, String>;
}

pub struct NativeNetworkPolicyDeviceIdleDependencies {
    pub users: Arc<dyn NetworkPolicyUsers>,
    pub packages: Arc<dyn NetworkPolicyPackages>,
    pub usage_stats: Arc<dyn NetworkPolicyUsageStats>,
    pub activity_manager: Arc<dyn NetworkPolicyActivityManager>,
    pub power_allowlist: Arc<dyn NetworkPolicyPowerAllowlist>,
}

pub struct NativeNetworkPolicyDeviceIdleConfiguration {
    pub device_idle_mode: bool,
    pub restrict_power: bool,
    pub low_power_standby_active: bool,
}

#[derive(Clone, Copy, Default)]
struct UidBlockedState {
    blocked_reasons: i32,
    allowed_reasons: i32,
    effective_blocked_reasons: i32,
}

// The synchronous effects of updateRulesForDataUsageRestrictionsULInner, in source order.
// Core applies these while it still owns mUidRulesFirstLock; the State Mutex only guards the
// field snapshot and is never held across ActivityManager, Handler or NMS callbacks.
#[allow(dead_code)] // Consumed when the paired NMS metered wire is available.
struct MeteredRuleEffects {
    blocked_change: Option<(i32, i32, i32)>, // old, new, derived UID rules
    denylist: Option<bool>,
    allowlist: Option<bool>,
}

#[derive(Default)]
struct State {
    system_ready: bool,
    #[allow(dead_code)] // Restricted-mode rules are the next original consumer after this read.
    restricted_networking_mode: bool,
    #[allow(dead_code)] // Read by the later DevicePolicy restricted-packages Handler callback.
    network_manager_ready: bool,
    loaded_restrict_background: bool,
    #[allow(dead_code)] // Low-power DATA_SAVER callback/restoration retains the prior value.
    restrict_background_before_bsm: bool,
    #[allow(dead_code)] // Updated by the original DATA_SAVER low-power listener.
    restrict_background_low_power_mode: bool,
    #[allow(dead_code)] // Observed by the original low-power callback tail.
    restrict_background_changed_in_bsm: bool,
    network_policies: Vec<(native_network_template_client::NetworkTemplate,
        native_framework::NetworkPolicy)>,
    // Empty until the original subscriptions callback publishes the per-subId snapshot.
    sub_id_to_subscriber_id: BTreeMap<i32, String>,
    revoked_restrict_background_allowlist_uids: BTreeSet<i32>,
    #[allow(dead_code)] // Persistence/receiver consumers follow the DATA_SAVER init gate.
    default_restrict_background_allowlist_uids: BTreeSet<i32>,
    permanent_app_ids: BTreeSet<i32>,
    except_idle_app_ids: BTreeSet<i32>,
    temporary_app_ids: BTreeSet<i32>,
    app_idle_temp_allowlist_uids: BTreeSet<i32>,
    low_power_standby_allowlist_uids: BTreeSet<i32>,
    internet_permission: BTreeMap<i32, bool>,
    // mUidState is this NPMS instance's observer-owned table. It is empty during
    // readPolicyAL: registerNetworkPolicyUidObserver happens only after the locked
    // initService policy/rules block. AMS's current UID state is not a substitute.
    uid_states: BTreeMap<i32, RecordedUidState>,
    low_power_standby_rules: BTreeMap<i32, i32>,
    uid_policies: BTreeMap<i32, i32>,
    restrict_background: bool,
    uid_blocked: BTreeMap<i32, UidBlockedState>,
    standby_rules: BTreeMap<i32, i32>,
    dozable_rules: BTreeMap<i32, i32>,
    powersave_rules: BTreeMap<i32, i32>,
    restricted_rules: BTreeMap<i32, i32>,
    firewall_chain_states: BTreeMap<i32, bool>,
    device_idle_mode: bool,
    restrict_power: bool,
    low_power_standby_active: bool,
    metered_restricted_packages: BTreeMap<i32, BTreeSet<String>>,
}

#[derive(Clone)]
enum Event {
    BlockedReasonsChanged {
        uid: i32,
        new_reasons: i32,
        old_reasons: i32,
    },
    UidRulesChanged {
        uid: i32,
        uid_rules: i32,
    },
    MeteredIfacesChanged(Option<Vec<Option<Vec<u16>>>>),
    ApplyMeteredRestrictedPackages {
        user_id: i32,
        package_names: BTreeSet<String>,
    },
}

struct Inner {
    dependencies: NativeNetworkPolicyDeviceIdleDependencies,
    firewall: Arc<dyn NetworkPolicyFirewall>,
    // Original separate reentrant mUidRulesFirstLock and mNetworkPoliciesSecondLock. Their
    // acquisition order is UID then network-policy, including callbacks that reenter NPMS.
    uid_rules_monitor: Monitor,
    network_policies_monitor: Monitor,
    state: Mutex<State>,
    listeners: Arc<RemoteCallbackList>,
    admin_data_available_latch: CountDownLatch,
    _handler_thread: HandlerThread,
    base_handler: native_framework::native_handler_runtime::Handler,
    handler: TypedHandler<Event>,
}

pub struct NativeNetworkPolicyDeviceIdleOwner {
    inner: Arc<Inner>,
}

struct Dispatcher {
    inner: Weak<Inner>,
}

impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, event: Event) {
        self.try_dispatch(event)
            .expect("NetworkPolicy Handler callback failed");
    }

    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        match event {
            Event::BlockedReasonsChanged {
                uid,
                new_reasons,
                old_reasons,
            } => {
                broadcast_listeners(&inner.listeners, 7, &[uid, old_reasons, new_reasons])?;
            }
            Event::UidRulesChanged { uid, uid_rules } => {
                broadcast_listeners(&inner.listeners, 1, &[uid, uid_rules])?;
            }
            Event::MeteredIfacesChanged(ifaces) => {
                broadcast_metered_ifaces(&inner.listeners, ifaces.as_deref())?;
            }
            Event::ApplyMeteredRestrictedPackages {
                user_id,
                package_names,
            } => {
                lock(&inner.state)
                    .metered_restricted_packages
                    .insert(user_id, package_names);
            }
        }
        Ok(())
    }
}

impl NativeNetworkPolicyDeviceIdleOwner {
    /// Starts NetworkPolicy's existing ordinary-priority `NetworkPolicy` HandlerThread. The
    /// separate `NetworkPolicy.uid` thread is not constructed by this slice because no UID-event
    /// work enters it; the real AMS projection supplies the already ordered state at this edge.
    pub fn start(
        dependencies: NativeNetworkPolicyDeviceIdleDependencies,
        configuration: NativeNetworkPolicyDeviceIdleConfiguration,
        firewall: Arc<dyn NetworkPolicyFirewall>,
    ) -> Result<Arc<Self>, String> {
        Self::start_with_admin_latch(dependencies, configuration, CountDownLatch::one(), firewall)
    }

    // Production constructs this field before constructor-body dependency lookups, matching
    // the Java field-initializer order. The legacy DeviceIdle composition calls `start` and
    // still owns exactly one latch; both paths use the same underlying NPMS authority.
    pub(in crate::native_network_policy_device_idle) fn start_with_admin_latch(
        dependencies: NativeNetworkPolicyDeviceIdleDependencies,
        configuration: NativeNetworkPolicyDeviceIdleConfiguration,
        admin_data_available_latch: CountDownLatch,
        firewall: Arc<dyn NetworkPolicyFirewall>,
    ) -> Result<Arc<Self>, String> {
        let thread = HandlerThread::start("NetworkPolicy", THREAD_PRIORITY_DEFAULT)
            .map_err(|error| format!("NetworkPolicy HandlerThread start failed: {error}"))?;
        let base_handler = thread.create_handler(false, false);
        let inner = Arc::new_cyclic(|weak| Inner {
            dependencies,
            firewall,
            uid_rules_monitor: Monitor::new(),
            network_policies_monitor: Monitor::new(),
            state: Mutex::new(State {
                device_idle_mode: configuration.device_idle_mode,
                restrict_power: configuration.restrict_power,
                low_power_standby_active: configuration.low_power_standby_active,
                ..State::default()
            }),
            listeners: RemoteCallbackList::new(),
            admin_data_available_latch,
            _handler_thread: thread,
            base_handler: base_handler.clone(),
            handler: base_handler.typed(Arc::new(Dispatcher {
                inner: weak.clone(),
            })),
        });
        Ok(Arc::new(Self { inner }))
    }

    /// Original `mListeners.register`; duplicate identity replaces the old death recipient.
    pub fn register_listener(&self, listener: SpIBinder) -> binder::Result<()> {
        let _ = self.inner.listeners.register(listener)?;
        Ok(())
    }

    /// Original `mListeners.unregister`, including the no-op unknown-Binder case.
    pub fn unregister_listener(&self, listener: &SpIBinder) -> binder::Result<()> {
        let _ = self.inner.listeners.unregister(listener)?;
        Ok(())
    }

    /// Legacy DeviceIdle projection used by existing consumers; this is not the complete
    /// NetworkPolicyManagerService.initService/systemReady publication barrier.
    pub fn on_system_ready(&self) -> Result<(), String> {
        let _uid_rules = self.inner.uid_rules_monitor.enter();
        let _network_policies = self.inner.network_policies_monitor.enter();
        let snapshot = self.inner.dependencies.power_allowlist.snapshot()?;
        validate_app_ids(&snapshot.permanent_app_ids)?;
        validate_app_ids(&snapshot.except_idle_app_ids)?;
        validate_app_ids(&snapshot.temporary_app_ids)?;
        let mut state = lock(&self.inner.state);
        if state.system_ready {
            return Err("NetworkPolicy became system-ready more than once".to_owned());
        }
        state.permanent_app_ids = snapshot.permanent_app_ids.into_iter().collect();
        state.except_idle_app_ids = snapshot.except_idle_app_ids.into_iter().collect();
        state.temporary_app_ids = snapshot.temporary_app_ids.into_iter().collect();
        state.system_ready = true;
        Ok(())
    }

    // The readPolicyAL overload stores policy before querying permission/foreground/admin state.
    // In particular POLICY_ALLOW_METERED_BACKGROUND invokes NMS allowlist even when Data Saver
    // is off and the effective blocked reasons never change.
    #[allow(dead_code)] // Core pairs the original same-Binder NMS call before releasing the gate.
    fn restore_uid_policy_metered_effects(
        &self,
        uid: i32,
        policy: i32,
        query_permission: impl FnOnce(i32) -> Result<Option<bool>, CallbackFailure>,
    ) -> Result<MeteredRuleEffects, CallbackFailure> {
        let _uid_rules = self.inner.uid_rules_monitor.enter();
        {
            let mut state = lock(&self.inner.state);
            if policy == 0 {
                state.uid_policies.remove(&uid);
            } else {
                state.uid_policies.insert(uid, policy);
            }
        }
        if !is_application_uid(uid) {
            return Ok(MeteredRuleEffects {
                blocked_change: None,
                denylist: None,
                allowlist: None,
            });
        }
        let cached_permission = lock(&self.inner.state)
            .internet_permission.get(&uid).copied();
        let has_internet = if cached_permission == Some(true) { true } else {
            match query_permission(uid)? {
                Some(granted) => {
                    lock(&self.inner.state).internet_permission.insert(uid, granted);
                    granted
                }
                // Original RemoteException is ignored and does not update mInternetPermissionMap.
                None => true,
            }
        };
        if !has_internet {
            return Ok(MeteredRuleEffects {
                blocked_change: None,
                denylist: None,
                allowlist: None,
            });
        }
        let foreground = lock(&self.inner.state).uid_states.get(&uid).copied()
            .map_or(false, |state| {
                state.proc_state <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                    || (state.proc_state <= PROCESS_STATE_IMPORTANT_FOREGROUND
                        && state.capability & PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK != 0)
            });
        let mut state = lock(&self.inner.state);
        let user_id = uid / PER_USER_RANGE;
        if matches!(state.metered_restricted_packages.get(&user_id),
            Some(packages) if !packages.is_empty()) {
            // This existing DevicePolicy projection stores package names, not the original
            // mMeteredRestrictedUids. A nonempty admin set needs its real UID resolution first.
            return Err(rule_failure("NetworkPolicy admin-restricted UID projection is unfinished"));
        }
        let mut blocked = 0;
        if state.restrict_background {
            blocked |= BLOCKED_METERED_REASON_DATA_SAVER;
        }
        if policy & 1 != 0 {
            blocked |= BLOCKED_METERED_REASON_USER_RESTRICTED;
        }
        let mut allowed = 0;
        if uid < FIRST_APPLICATION_UID {
            allowed |= ALLOWED_METERED_REASON_SYSTEM;
        }
        if foreground {
            allowed |= ALLOWED_METERED_REASON_FOREGROUND;
        }
        if policy & 4 != 0 {
            allowed |= ALLOWED_METERED_REASON_USER_EXEMPTED;
        }
        let previous = state.uid_blocked.get(&uid).copied().unwrap_or_default();
        let new_blocked = (previous.blocked_reasons & !BLOCKED_METERED_REASON_MASK) | blocked;
        let new_allowed = (previous.allowed_reasons & !ALLOWED_METERED_REASON_MASK) | allowed;
        let new_effective = effective_blocked_reasons(new_blocked, new_allowed);
        state.uid_blocked.insert(uid, UidBlockedState {
            blocked_reasons: new_blocked,
            allowed_reasons: new_allowed,
            effective_blocked_reasons: new_effective,
        });
        let blocked_change = if previous.effective_blocked_reasons != new_effective {
            Some((previous.effective_blocked_reasons, new_effective,
                derive_uid_rules(new_blocked, new_allowed, new_effective)))
        } else {
            None
        };
        let deny_reasons = BLOCKED_METERED_REASON_ADMIN_DISABLED
            | BLOCKED_METERED_REASON_USER_RESTRICTED;
        let denylist = if (previous.effective_blocked_reasons | new_effective) & deny_reasons != 0 {
            Some(new_effective & deny_reasons != 0)
        } else {
            None
        };
        let allow_reasons = ALLOWED_METERED_REASON_FOREGROUND
            | ALLOWED_METERED_REASON_USER_EXEMPTED;
        let allowlist = if (previous.allowed_reasons | new_allowed) & allow_reasons != 0 {
            Some(new_allowed & allow_reasons != 0)
        } else {
            None
        };
        Ok(MeteredRuleEffects { blocked_change, denylist, allowlist })
    }

    /// API-34 `NetworkPolicyManagerInternal.setMeteredRestrictedPackagesAsync`: retain the
    /// immutable DPMS snapshot only after the existing NetworkPolicy Handler processes it.
    pub fn set_metered_restricted_packages_async(
        &self,
        package_names: BTreeSet<String>,
        user_id: i32,
    ) -> Result<(), String> {
        match self.inner
            .handler
            .send(
                Event::ApplyMeteredRestrictedPackages {
                    user_id,
                    package_names,
                },
                MessageOptions::default(),
            ) {
            // Java sendToTarget ignores sendMessage(false) after Looper shutdown.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("NetworkPolicy Handler callback failed: {error}")),
        }
    }

    /// API-34's one-shot `mAdminDataAvailableLatch.countDown()` boundary.
    pub fn on_admin_data_available(&self) {
        self.inner.admin_data_available_latch.count_down();
    }

    fn is_uid_foreground(&self, uid: i32) -> Result<bool, String> {
        Ok(self
            .inner
            .dependencies
            .activity_manager
            .uid_state(uid)?
            .map_or(false, |state| {
                state.proc_state <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                    || state.capability & PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK != 0
            }))
    }

    fn is_whitelisted_from_power_save(
        &self,
        state: &State,
        uid: i32,
        device_idle_mode: bool,
    ) -> bool {
        let app_id = app_id(uid);
        state.temporary_app_ids.contains(&app_id)
            || state.permanent_app_ids.contains(&app_id)
            || (!device_idle_mode && state.except_idle_app_ids.contains(&app_id))
    }
}

fn effective_blocked_reasons(blocked: i32, allowed: i32) -> i32 {
    let mut effective = blocked;
    if allowed & ALLOWED_REASON_SYSTEM != 0 {
        effective &= BLOCKED_METERED_REASON_MASK;
    }
    if allowed & ALLOWED_METERED_REASON_SYSTEM != 0 {
        effective &= !BLOCKED_METERED_REASON_MASK;
    }
    if allowed & ALLOWED_REASON_FOREGROUND != 0 {
        effective &=
            !(BLOCKED_REASON_BATTERY_SAVER | BLOCKED_REASON_DOZE | BLOCKED_REASON_APP_STANDBY);
    }
    if allowed & ALLOWED_METERED_REASON_FOREGROUND != 0 {
        effective &= !(BLOCKED_METERED_REASON_DATA_SAVER
            | BLOCKED_METERED_REASON_USER_RESTRICTED);
    }
    if allowed & ALLOWED_REASON_TOP != 0 {
        effective &= !BLOCKED_REASON_LOW_POWER_STANDBY;
    }
    if allowed & ALLOWED_REASON_POWER_SAVE_ALLOWLIST != 0 {
        effective &=
            !(BLOCKED_REASON_BATTERY_SAVER | BLOCKED_REASON_DOZE | BLOCKED_REASON_APP_STANDBY);
    }
    if allowed & ALLOWED_REASON_POWER_SAVE_EXCEPT_IDLE_ALLOWLIST != 0 {
        effective &= !(BLOCKED_REASON_BATTERY_SAVER | BLOCKED_REASON_APP_STANDBY);
    }
    if allowed & ALLOWED_REASON_RESTRICTED_MODE_PERMISSIONS != 0 {
        effective &= !BLOCKED_REASON_RESTRICTED_MODE;
    }
    if allowed & ALLOWED_METERED_REASON_USER_EXEMPTED != 0 {
        effective &= !BLOCKED_METERED_REASON_DATA_SAVER;
    }
    if allowed & ALLOWED_REASON_LOW_POWER_STANDBY_ALLOWLIST != 0 {
        effective &= !BLOCKED_REASON_LOW_POWER_STANDBY;
    }
    effective
}

/// Original NetworkPolicyManagerInternal static query, using this same NPMS
/// UidBlockedState calculation rather than an AMS copy of the policy masks.
pub fn update_blocked_reasons_with_proc_state(blocked: i32, state: i32) -> i32 {
    let allowed = if state > PROCESS_STATE_BOUND_FOREGROUND_SERVICE { 0 }
        else if state <= PROCESS_STATE_BOUND_TOP {
            ALLOWED_REASON_TOP | ALLOWED_REASON_FOREGROUND | ALLOWED_METERED_REASON_FOREGROUND
        } else { ALLOWED_REASON_FOREGROUND | ALLOWED_METERED_REASON_FOREGROUND };
    effective_blocked_reasons(blocked, allowed)
}

fn derive_uid_rules(blocked: i32, allowed: i32, effective: i32) -> i32 {
    let mut rule = RULE_NONE;
    if effective & BLOCKED_REASON_RESTRICTED_MODE != 0 {
        rule |= RULE_REJECT_RESTRICTED_MODE;
    }
    let power = BLOCKED_REASON_APP_STANDBY
        | BLOCKED_REASON_DOZE
        | BLOCKED_REASON_BATTERY_SAVER
        | BLOCKED_REASON_LOW_POWER_STANDBY;
    if effective & power != 0 {
        rule |= RULE_REJECT_ALL;
    } else if blocked & power != 0 {
        rule |= RULE_ALLOW_ALL;
    }
    if effective & (BLOCKED_METERED_REASON_ADMIN_DISABLED
        | BLOCKED_METERED_REASON_USER_RESTRICTED) != 0 {
        rule |= RULE_REJECT_METERED;
    } else if blocked & BLOCKED_METERED_REASON_USER_RESTRICTED != 0
        && allowed & ALLOWED_METERED_REASON_FOREGROUND != 0 {
        rule |= RULE_TEMPORARY_ALLOW_METERED;
    } else if blocked & BLOCKED_METERED_REASON_DATA_SAVER != 0 {
        if allowed & ALLOWED_METERED_REASON_USER_EXEMPTED != 0 {
            rule |= RULE_ALLOW_ALL;
        } else if allowed & ALLOWED_METERED_REASON_FOREGROUND != 0 {
            rule |= RULE_TEMPORARY_ALLOW_METERED;
        }
    }
    rule
}

fn app_id(uid: i32) -> i32 {
    uid.rem_euclid(PER_USER_RANGE)
}

fn is_application_uid(uid: i32) -> bool {
    let app_id = app_id(uid);
    (FIRST_APPLICATION_UID..=LAST_APPLICATION_UID).contains(&app_id)
}

fn validate_app_ids(app_ids: &[i32]) -> Result<(), String> {
    if app_ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err("NetworkPolicy appId arrays must be strictly sorted".to_owned());
    }
    for app_id in app_ids {
        validate_app_id(*app_id)?;
    }
    Ok(())
}

fn validate_app_id(app_id: i32) -> Result<(), String> {
    if !(0..PER_USER_RANGE).contains(&app_id) {
        Err(format!("invalid Android appId {app_id}"))
    } else {
        Ok(())
    }
}

fn broadcast_listeners(
    listeners: &Arc<RemoteCallbackList>,
    code: u32,
    values: &[i32],
) -> Result<(), CallbackFailure> {
    // Java's Handler explicitly finishes only after its loop; a local unchecked failure leaves
    // the active broadcast state intact, while RemoteException from a remote listener is ignored.
    let snapshot = listeners.begin_broadcast_explicit().map_err(|error| {
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error))
    })?;
    for listener in snapshot.callbacks() {
        if let Err(error) = deliver_listener(listener, code, values) {
            if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    error,
                ));
            }
        }
    }
    listeners.finish_broadcast().map_err(|error| {
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error))
    })
}

fn deliver_listener(listener: &SpIBinder, code: u32, values: &[i32]) -> binder::Result<()> {
    if let Some(local) = LocalInterface::query(listener, LISTENER_DESCRIPTOR) {
        unsafe extern "C" fn receive(
            output: *mut std::ffi::c_void,
            status: native_framework::native_context_abi::StatusRef,
        ) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let table = unsafe { local.table::<NetworkPolicyListenerLocal>() };
        let mut result = None;
        let output = (&mut result as *mut Option<binder::Result<()>>).cast();
        unsafe {
            match code {
                1 => (table.uid_rules_changed)(
                    local.context(),
                    values[0],
                    values[1],
                    receive,
                    output,
                ),
                7 => (table.blocked_reason_changed)(
                    local.context(),
                    values[0],
                    values[1],
                    values[2],
                    receive,
                    output,
                ),
                _ => return Err(binder::StatusCode::UNKNOWN_TRANSACTION.into()),
            }
        }
        return result.expect("NPMS local callback completion");
    }
    let descriptor = LISTENER_DESCRIPTOR.to_utf16_vec();
    proxy::transact_with_descriptor(
        listener,
        &descriptor,
        code,
        FLAG_ONEWAY,
        false,
        |mut parcel| {
            for value in values {
                parcel.write(value)?;
            }
            Ok(())
        },
    )
    .map(|_| ())
}

fn broadcast_metered_ifaces(listeners: &Arc<RemoteCallbackList>,
    ifaces: Option<&[Option<Vec<u16>>]>) -> Result<(), CallbackFailure> {
    let snapshot = listeners.begin_broadcast_explicit().map_err(|error|
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
    for listener in snapshot.callbacks() {
        if let Err(error) = deliver_metered_ifaces(listener, ifaces) {
            if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error));
            }
        }
    }
    listeners.finish_broadcast().map_err(|error|
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))
}

fn deliver_metered_ifaces(listener: &SpIBinder,
    ifaces: Option<&[Option<Vec<u16>>]>) -> binder::Result<()> {
    if let Some(local) = LocalInterface::query(listener, LISTENER_DESCRIPTOR) {
        unsafe extern "C" fn receive(output: *mut std::ffi::c_void,
            status: native_framework::native_context_abi::StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let raw = ifaces.map(|values| values.iter().map(|value| match value {
            Some(units) => PolicyString16 { data: units.as_ptr(), len: units.len() },
            None => PolicyString16 { data: std::ptr::null(), len: 0 },
        }).collect::<Vec<_>>());
        let pointer = raw.as_ref().map_or(std::ptr::null(), |values| values.as_ptr());
        let length = raw.as_ref().map_or(0, Vec::len);
        let table = unsafe { local.table::<NetworkPolicyListenerLocal>() };
        let mut result = None;
        unsafe { (table.metered_ifaces_changed)(local.context(), pointer, length,
            receive, (&mut result as *mut Option<binder::Result<()>>).cast()); }
        return result.expect("NPMS local metered-ifaces callback completion");
    }
    let descriptor = LISTENER_DESCRIPTOR.to_utf16_vec();
    proxy::transact_with_descriptor(listener, &descriptor, 2, FLAG_ONEWAY, false,
        |mut parcel| {
            let length = match ifaces {
                None => -1,
                Some(values) => i32::try_from(values.len()).map_err(|_| binder::StatusCode::BAD_VALUE)?,
            };
            parcel.write(&length)?;
            if let Some(values) = ifaces {
                for value in values {
                    proxy::write_string16(&mut parcel, value.as_deref())
                        .map_err(|error| error.transaction_error())?;
                }
            }
            Ok(())
        }).map(|_| ())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
