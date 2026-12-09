// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original NetworkPolicyLogger's reached rule/listener event owner. Other event kinds and dumpsys
//! projection remain a separate, explicit initService gate; this is not a text-log substitute.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use native_monitor_client::Monitor;
use std::collections::VecDeque;
use std::ffi::c_char;
use std::sync::{Mutex, MutexGuard};

const TAG: &str = "NetworkPolicy";
const EVENT_METERED_ALLOWLIST_CHANGED: i32 = 15;
const EVENT_METERED_DENYLIST_CHANGED: i32 = 16;
const EVENT_DEVICE_IDLE_MODE_ENABLED: i32 = 7;
const EVENT_UID_FIREWALL_RULE_CHANGED: i32 = 11;
const EVENT_APP_IDLE_STATE_CHANGED: i32 = 8;
const EVENT_PAROLE_STATE_CHANGED: i32 = 9;
const EVENT_FIREWALL_CHAIN_ENABLED: i32 = 12;
const EVENT_TEMP_POWER_SAVE_WL_CHANGED: i32 = 10;

extern "C" {
    fn __android_log_is_loggable(priority: i32, tag: *const c_char, default: i32) -> i32;
}

#[allow(dead_code)] // Retained for the original reverse-dump consumer, not read on boot.
struct LogEntry {
    event_type: i32,
    uid: i32,
    enabled: bool,
    chain: i32,
    rule: i32,
    proc_state: i32,
    proc_state_seq: i64,
    capability: i32,
    text: Option<String>,
    timestamp_millis: i64,
}

#[allow(dead_code)] // The two other original buffers are populated by later event producers.
pub(super) struct PolicyLogger {
    monitor: Monitor,
    log_debug: bool,
    log_verbose: bool,
    debug_uid: Mutex<i32>,
    capacity: usize,
    network_blocked: Mutex<VecDeque<LogEntry>>,
    uid_state_change: Mutex<VecDeque<LogEntry>>,
    events: Mutex<VecDeque<LogEntry>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl PolicyLogger {
    pub(super) fn is_debug_enabled(&self) -> bool { self.log_debug }
    pub(super) fn is_verbose_enabled(&self) -> bool { self.log_verbose }
    /// Original UID-change ring is populated under the same logger monitor before rules.
    pub(super) fn uid_state_changed(&self, uid: i32, proc_state: i32, proc_state_seq: i64,
        capability: i32) {
        let _monitor = self.monitor.enter();
        if self.log_verbose || *lock(&self.debug_uid) == uid {
            native_framework::native_log_output::verbose(
                native_framework::native_log_output::SYSTEM, TAG,
                &format!("{uid} state changed to {},seq={proc_state_seq},cap={}",
                    native_framework::native_activity_manager_framework::proc_state_to_string(proc_state),
                    native_framework::native_activity_manager_framework::capabilities_summary(capability)));
        }
        let mut events = lock(&self.uid_state_change);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry { event_type: 2, uid, proc_state, proc_state_seq, capability,
            enabled: false, chain: 0, rule: 0, text: None,
            timestamp_millis: native_system_time::current_time_millis() });
    }
    /// Java static LOGD/LOGV and MAX_LOG_SIZE are evaluated when this field initializer
    /// constructs NetworkPolicyLogger, before NPMS's constructor-body dependency lookups.
    pub(super) fn new() -> Result<Self, String> {
        let tag = b"NetworkPolicy\0";
        let log_debug = unsafe { __android_log_is_loggable(3, tag.as_ptr().cast(), 4) != 0 };
        let log_verbose = unsafe { __android_log_is_loggable(2, tag.as_ptr().cast(), 4) != 0 };
        let capacity = if native_framework::native_activity_manager_framework_client::is_low_ram_device_static()? {
            100
        } else {
            400
        };
        Ok(Self {
            monitor: Monitor::new(),
            log_debug,
            log_verbose,
            debug_uid: Mutex::new(-1),
            capacity,
            network_blocked: Mutex::new(VecDeque::with_capacity(capacity)),
            uid_state_change: Mutex::new(VecDeque::with_capacity(capacity)),
            events: Mutex::new(VecDeque::with_capacity(capacity)),
        })
    }

    #[allow(dead_code)] // Called after the paired NMS operation succeeds.
    pub(super) fn metered_allowlist_changed(&self, uid: i32, enabled: bool) {
        self.metered_list_changed(uid, enabled, EVENT_METERED_ALLOWLIST_CHANGED);
    }

    #[allow(dead_code)] // Called after the paired NMS operation succeeds.
    pub(super) fn metered_denylist_changed(&self, uid: i32, enabled: bool) {
        self.metered_list_changed(uid, enabled, EVENT_METERED_DENYLIST_CHANGED);
    }

    fn metered_list_changed(&self, uid: i32, enabled: bool, event_type: i32) {
        let _monitor = self.monitor.enter();
        let debug_uid = *lock(&self.debug_uid);
        if self.log_debug || debug_uid == uid {
            let list = if event_type == EVENT_METERED_ALLOWLIST_CHANGED {
                "allowlist"
            } else {
                "denylist"
            };
            native_framework::native_log_output::debug(
                native_framework::native_log_output::SYSTEM,
                TAG,
                &format!("metered-{list} for {uid} changed to {enabled}"),
            );
        }
        let entry = LogEntry {
            proc_state: 0, proc_state_seq: 0, capability: 0,
            event_type,
            uid,
            enabled,
            chain: 0,
            rule: 0,
            text: None,
            timestamp_millis: native_system_time::current_time_millis(),
        };
        let mut events = lock(&self.events);
        if events.len() == self.capacity {
            events.pop_front();
        }
        events.push_back(entry);
    }

    /// Original `mLogger.deviceIdleModeEnabled` under its own log monitor.
    pub(super) fn device_idle_mode_enabled(&self, enabled: bool) {
        let _monitor = self.monitor.enter();
        if self.log_debug || *lock(&self.debug_uid) != -1 {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, TAG,
                &format!("DeviceIdleMode enabled: {enabled}"));
        }
        let mut events = lock(&self.events);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry {
            proc_state: 0, proc_state_seq: 0, capability: 0,
            event_type: EVENT_DEVICE_IDLE_MODE_ENABLED,
            uid: -1,
            enabled,
            chain: 0,
            rule: 0,
            text: None,
            timestamp_millis: native_system_time::current_time_millis(),
        });
    }

    /// Original mLogger.uidFirewallRuleChanged after each successful individual NMS call.
    pub(super) fn uid_firewall_rule_changed(&self, chain: i32, uid: i32, rule: i32) {
        let _monitor = self.monitor.enter();
        if self.log_verbose || *lock(&self.debug_uid) == uid {
            native_framework::native_log_output::verbose(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Firewall rule changed: chain={chain} uid={uid} rule={rule}"));
        }
        let mut events = lock(&self.events);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry {
            proc_state: 0, proc_state_seq: 0, capability: 0,
            event_type: EVENT_UID_FIREWALL_RULE_CHANGED,
            uid,
            enabled: false,
            chain,
            rule,
            text: None,
            timestamp_millis: native_system_time::current_time_millis(),
        });
    }

    /// Original listener event, inside mUidRulesFirstLock and the logger's own monitor.
    pub(super) fn app_idle_state_changed(&self, uid: i32, idle: bool) {
        let _monitor = self.monitor.enter();
        if self.log_debug || *lock(&self.debug_uid) == uid {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                TAG, &format!("App idle state of uid {uid}: {idle}"));
        }
        let mut events = lock(&self.events);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry {
            event_type: EVENT_APP_IDLE_STATE_CHANGED, uid, enabled: idle,
            chain: 0, rule: 0, proc_state: 0, proc_state_seq: 0, capability: 0, text: None,
            timestamp_millis: native_system_time::current_time_millis(),
        });
    }

    /// The callback argument is logged; the rules method separately rereads live parole.
    pub(super) fn parole_state_changed(&self, paroled: bool) {
        let _monitor = self.monitor.enter();
        if self.log_debug || *lock(&self.debug_uid) != -1 {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Parole state: {paroled}"));
        }
        let mut events = lock(&self.events);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry {
            event_type: EVENT_PAROLE_STATE_CHANGED, uid: 0, enabled: paroled,
            chain: 0, rule: 0, proc_state: 0, proc_state_seq: 0, capability: 0, text: None,
            timestamp_millis: native_system_time::current_time_millis(),
        });
    }

    /// Original LocalService callback event precedes the membership/rule updates.
    pub(super) fn temp_power_save_allowlist_changed(&self, app_id: i32, added: bool,
        reason_code: i32, reason: Option<&str>) {
        let _monitor = self.monitor.enter();
        if self.log_verbose || *lock(&self.debug_uid) % 100_000 == app_id {
            let code = native_framework::native_power_exemption_manager::reason_code_to_string(
                reason_code);
            native_framework::native_log_output::verbose(
                native_framework::native_log_output::SYSTEM, TAG,
                &format!("temp-power-save whitelist for {app_id} changed to: {added}; reason={code} <{}>",
                    reason.unwrap_or("null")));
        }
        let mut events = lock(&self.events);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry {
            event_type: EVENT_TEMP_POWER_SAVE_WL_CHANGED, uid: app_id, enabled: added,
            chain: 0, rule: reason_code, proc_state: 0, proc_state_seq: 0, capability: 0,
            text: reason.map(str::to_owned),
            timestamp_millis: native_system_time::current_time_millis(),
        });
    }

    /// Logged only after the original NMS call returned normally.
    pub(super) fn firewall_chain_enabled(&self, chain: i32, enabled: bool) {
        let _monitor = self.monitor.enter();
        if self.log_debug || *lock(&self.debug_uid) != -1 {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Firewall chain {} state: {enabled}", chain_name(chain)));
        }
        let mut events = lock(&self.events);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry {
            event_type: EVENT_FIREWALL_CHAIN_ENABLED, uid: chain, enabled,
            chain: 0, rule: 0, proc_state: 0, proc_state_seq: 0, capability: 0, text: None,
            timestamp_millis: native_system_time::current_time_millis(),
        });
    }

    /// The original generic ring entry retains the completed arrays' exact text.
    pub(super) fn firewall_rules_changed(&self, chain: i32, uids: &[i32], rules: &[i32]) {
        let _monitor = self.monitor.enter();
        let text = format!("Firewall rules changed for {}; uids={uids:?}; rules={rules:?}",
            chain_name(chain));
        if self.log_debug || *lock(&self.debug_uid) != -1 {
            native_framework::native_log_output::debug(
                native_framework::native_log_output::SYSTEM, TAG, &text);
        }
        let mut events = lock(&self.events);
        if events.len() == self.capacity { events.pop_front(); }
        events.push_back(LogEntry {
            event_type: 0, uid: 0, enabled: false,
            chain: 0, rule: 0, proc_state: 0, proc_state_seq: 0, capability: 0, text: Some(text),
            timestamp_millis: native_system_time::current_time_millis(),
        });
    }
}

fn chain_name(chain: i32) -> String {
    match chain {
        1 => "dozable".to_owned(),
        2 => "standby".to_owned(),
        3 => "powersave".to_owned(),
        4 => "restricted".to_owned(),
        5 => "low_power_standby".to_owned(),
        value => value.to_string(),
    }
}
