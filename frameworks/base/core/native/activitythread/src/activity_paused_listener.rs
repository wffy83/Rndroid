// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ActivityThread.mOnPauseListeners, separate from mActivities and its lock.
use crate::native_activity::ActivityCallbackReference;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};

// This is the original internal OnActivityPausedListener interface, not an APP Rust ABI.
// Implementations that hold thread-affine values use the existing main-local lease.
pub(super) trait OnActivityPausedListener: Send + Sync {
    unsafe fn on_paused(&self, activity: &ActivityCallbackReference)
        -> Result<(), CallbackFailure>;
}

type Listener = Option<Arc<dyn OnActivityPausedListener>>;
struct Entry { activity: Option<ActivityCallbackReference>, listeners: Vec<Listener> }

pub(super) struct OnPauseListeners {
    monitor: Monitor,
    entries: Mutex<Vec<Entry>>,
}
impl OnPauseListeners {
    pub(super) fn new() -> Self {
        Self { monitor: Monitor::new(), entries: Mutex::new(Vec::new()) }
    }
    #[allow(dead_code)] // Original NfcAdapter listener registration is not a FallbackHome consumer.
    pub(super) fn register(&self, activity: Option<ActivityCallbackReference>, listener: Listener) {
        let _monitor = self.monitor.enter();
        let unused_key = {
            let mut entries = self.entries.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(entry) = entries.iter_mut().find(|entry| same_activity(&entry.activity, &activity)) {
                entry.listeners.push(listener);
                activity
            } else {
                entries.push(Entry { activity, listeners: vec![listener] });
                None
            }
        };
        // No extra Rust field guard spans retirement of a component/callback lease.
        drop(unused_key);
    }
    #[allow(dead_code)] // Original NfcAdapter listener removal; retain the same map and identities.
    pub(super) fn unregister(&self, activity: Option<&ActivityCallbackReference>, listener: &Listener) {
        let _monitor = self.monitor.enter();
        let retired = {
            let mut entries = self.entries.lock().unwrap_or_else(|error| error.into_inner());
            let entry = entries.iter_mut().find(|entry| match (&entry.activity, activity) {
                (Some(left), Some(right)) => left.same_instance(right),
                (None, None) => true,
                _ => false,
            });
            entry.and_then(|entry| entry.listeners.iter().position(|value| same_listener(value, listener))
                .map(|index| entry.listeners.remove(index)))
        };
        // ArrayList.remove removes the first occurrence, but leaves the empty map entry.
        drop(retired);
    }
    pub(super) fn remove(&self, activity: &ActivityCallbackReference) -> Option<Vec<Listener>> {
        let _monitor = self.monitor.enter();
        let entry = {
            let mut entries = self.entries.lock().unwrap_or_else(|error| error.into_inner());
            entries.iter().position(|entry| entry.activity.as_ref()
                .map_or(false, |key| key.same_instance(activity))).map(|index| entries.remove(index))
        };
        entry.map(|entry| entry.listeners)
    }
}
#[allow(dead_code)] // Equality used by the original, currently unpaired registration entry.
fn same_activity(left: &Option<ActivityCallbackReference>, right: &Option<ActivityCallbackReference>) -> bool {
    match (left, right) { (Some(left), Some(right)) => left.same_instance(right),
        (None, None) => true, _ => false }
}
#[allow(dead_code)] // Equality used by the original, currently unpaired unregistration entry.
fn same_listener(left: &Listener, right: &Listener) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => std::ptr::eq(Arc::as_ptr(left) as *const (), Arc::as_ptr(right) as *const ()),
        (None, None) => true,
        _ => false,
    }
}
