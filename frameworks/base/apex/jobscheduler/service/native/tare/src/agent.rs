// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/tare/Agent.java
// Copyright (C) 2021 The Android Open Source Project

//! Agent's constructor. IRS owns the parent graph and supplies itself to operations;
//! queued callbacks must retain that graph, not a stand-alone Agent or weak parent.
use crate::native_tare_service::{InternalResourceService, Result, analyst::Analyst, scribe::Scribe,
    handler_thread::{TareHandlerThread, NullLooper}};
use crate::native_alarm_queue::AlarmQueue;
use native_handler_runtime::Handler;
use crate::native_appstandby_networkpolicy::NativeAppStandbyNetworkPolicyOwner;
use native_monitor_client::Monitor;
use std::{io, collections::BTreeMap, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};
use super::{ActionBill, AffordabilityChangeListener};
use native_handler_runtime::CallbackFailure;
debug_flag!(debug_enabled, b"TARE-Agent\0", crate::native_tare_service::service::debug_enabled());

pub(crate) struct Agent {
    pub lock: Arc<Monitor>,
    pub scribe: Arc<Scribe>,
    pub analyst: Arc<Analyst>,
    pub handler: Handler,
    pub app_standby: Option<Arc<NativeAppStandbyNetworkPolicyOwner>>,
    pub balance_threshold_alarms: Arc<AlarmQueue<(i32, String)>>,
    affordability_notes: Mutex<BTreeMap<(i32, String), Vec<Arc<AffordabilityNote>>>>,
}
struct AffordabilityNote {
    bill: ActionBill,
    listener: AffordabilityChangeListener,
    affordable: AtomicBool,
    hash: i32,
}
impl Agent {
    pub fn new(irs: &InternalResourceService, scribe: Arc<Scribe>, analyst: Arc<Analyst>) -> Result<Self> {
        let _ = debug_enabled();
        let lock = irs.lock.clone();
        let looper = TareHandlerThread::get()?.looper().ok_or_else(||
            io::Error::new(io::ErrorKind::Other, NullLooper("new AgentHandler(getLooper())")))?;
        let handler = looper.create_handler(false, false);
        let app_standby = NativeAppStandbyNetworkPolicyOwner::get();
        let context = irs.context.clone();
        let looper = TareHandlerThread::get()?.looper().ok_or_else(||
            io::Error::new(io::ErrorKind::Other, NullLooper("BalanceThresholdAlarmQueue Handler")))?;
        let balance_threshold_alarms = AlarmQueue::new(context, looper,
            "*tare.affordability_check*".into(), "Affordability check".into(), true, 15_000)?;
        Ok(Self { lock, scribe, analyst, handler, app_standby,
            balance_threshold_alarms: Arc::new(balance_threshold_alarms),
            affordability_notes: Mutex::new(BTreeMap::new()) })
    }

    /// Original enabled Agent entry, under the same IRS monitor as the instantaneous entry.
    pub fn note_ongoing_event(&self, irs: &InternalResourceService, user: i32,
        package: &str, _event: i32, _tag: Option<&str>, _elapsed: i64)
        -> std::result::Result<(), CallbackFailure> {
        if irs.is_system(user, package)? { return Ok(()); }
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "TARE enabled ongoing-event pricing/refcounts/balance checks are not implemented")))
    }

    #[allow(clippy::too_many_arguments)] // Original stopOngoingActionLocked clock arguments.
    pub fn stop_ongoing_action(&self, irs: &InternalResourceService, user: i32,
        package: &str, _event: i32, _tag: Option<&str>, _elapsed: i64, _now: i64)
        -> std::result::Result<(), CallbackFailure> {
        if irs.is_system(user, package)? { return Ok(()); }
        // The original retrieves Scribe's ledger even before checking for a missing event.
        // An unimplemented ledger must not look like an absent, successfully stopped event.
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "TARE enabled ongoing-event ledger/settlement/callback/removal is not implemented")))
    }

    /// Called under the original IRS/Agent monitor, never its short field mutex.
    pub fn note_instantaneous_event(&self, irs: &InternalResourceService, user: i32,
        package: &str, _event: i32, _tag: Option<&str>) -> std::result::Result<(), CallbackFailure> {
        if irs.is_system(user, package)? { return Ok(()); }
        // Enabled phase500/accounting is already unfinished. This entry must not silently
        // accept a charge or reward if mode changes before that owner closure is implemented.
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "TARE enabled instantaneous ledger/pricing/accounting is not implemented")))
    }

    /// Called under the original IRS/Agent monitor, never its short field mutex.
    pub fn affordability_listener(&self, irs: &InternalResourceService, user: i32,
        package: &str, listener: AffordabilityChangeListener, bill: ActionBill,
        register: bool) -> std::result::Result<(), CallbackFailure> {
        let key = (user, package.to_owned());
        {
            let mut notes = self.affordability_notes.lock().expect("Agent notes");
            if register { notes.entry(key.clone()).or_default(); }
            else if !notes.contains_key(&key) { return Ok(()); }
        }
        // Both register (including duplicates) and unregister construct/validate a note.
        irs.validate_affordability_bill(&bill)?;
        let hash = 31_i32.wrapping_add(listener.hash_code()).wrapping_mul(31)
            .wrapping_add(bill.hash_code());
        let note = Arc::new(AffordabilityNote { bill, listener, hash,
            affordable: AtomicBool::new(false) });
        // Compare the retained entries outside the notes lock.
        let entries = self.affordability_notes.lock().expect("Agent notes")
            .get(&key).expect("entry retained").clone();
        let index = entries.iter().position(|old| old.hash == hash
            && old.bill == note.bill && old.listener.same_object(&note.listener));
        if register {
            if index.is_some() { return Ok(()); }
            let insertion = entries.iter().position(|old| old.hash > hash).unwrap_or(entries.len());
            self.affordability_notes.lock().expect("Agent notes").get_mut(&key)
                .expect("entry retained").insert(insertion, note.clone());
            if irs.enabled_mode() == 0 {
                note.affordable.store(true, Ordering::Relaxed);
                return Ok(()); // Retain the registration; OFF sends no initial callback.
            }
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "TARE enabled affordability pricing/notification is not implemented")));
        }
        if let Some(index) = index {
            let removed = self.affordability_notes.lock().expect("Agent notes")
                .get_mut(&key).expect("entry retained").remove(index);
            drop(removed); // No foreign final release under the Rust field lock.
            // Ongoing accounting is not implemented and cannot currently admit an event.
            // The original constructor's null ongoing-event map entry takes this branch.
            // Do not reuse this prefix when wiring noteOngoingEventStarted.
            self.balance_threshold_alarms.remove_alarm_for_key(&key);
        }
        Ok(())
    }
}
