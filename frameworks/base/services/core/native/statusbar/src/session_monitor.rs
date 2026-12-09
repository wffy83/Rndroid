// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/statusbar/SessionMonitor.java
// Copyright (C) 2022 The Android Open Source Project

//! Original SessionMonitor permission, membership and notification state.
//! Its original synchronized map is per service; listener references retain their
//! original interface identity and callback owner, not a second Binder registry.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_instance_id::InstanceId;
use native_framework::native_statusbar_interfaces::session_listener::SessionListener;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};

const TAG: &str = "SessionMonitor";
const MESSAGE: &str = "StatusBarManagerService.SessionMonitor";
const KEYGUARD: i32 = 1;
const PROMPT: i32 = 2;
const ALL: [i32; 2] = [KEYGUARD, PROMPT];

#[derive(Default)]
struct Listeners { entries: Vec<Option<SessionListener>>, mod_count: u32 }
impl Listeners {
    fn same(left: &Option<SessionListener>, right: &Option<SessionListener>) -> bool {
        match (left, right) { (None, None) => true,
            (Some(left), Some(right)) => left.same_object(right), _ => false }
    }
    fn insert(&mut self, listener: Option<SessionListener>) {
        if !self.entries.iter().any(|entry| Self::same(entry, &listener)) {
            self.entries.push(listener);
            self.mod_count = self.mod_count.wrapping_add(1);
        }
    }
    fn remove(&mut self, listener: &Option<SessionListener>) -> Option<Option<SessionListener>> {
        let index = self.entries.iter().position(|entry| Self::same(entry, listener))?;
        self.mod_count = self.mod_count.wrapping_add(1);
        Some(self.entries.remove(index))
    }
}

/// Same SessionMonitor owned by StatusBarManagerService.
pub struct SessionMonitor {
    context: Arc<NativeApplicationContext>,
    monitor: Monitor,
    // Original HashMap is initialized for both ALL_SESSIONS before constructor body.
    listeners: Mutex<[Listeners; 2]>,
}
impl SessionMonitor {
    /// Original construction performs no listener registration or permission query.
    pub fn new(context: Arc<NativeApplicationContext>) -> Self {
        Self { context, monitor: Monitor::new(), listeners: Mutex::new(Default::default()) }
    }
    fn listener_permissions(&self, flags: i32) -> Result<(), CallbackFailure> {
        for session in ALL {
            if flags & session != 0 {
                self.context.enforce_calling_or_self_permission(
                    "android.permission.MANAGE_BIOMETRIC", Some(MESSAGE))
                    .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            }
        }
        Ok(())
    }
    fn setter_permissions(&self, flags: i32) -> Result<(), CallbackFailure> {
        for (session, permission) in [(KEYGUARD, "android.permission.CONTROL_KEYGUARD"),
            (PROMPT, "android.permission.STATUS_BAR_SERVICE")] {
            if flags & session != 0 {
                self.context.enforce_calling_or_self_permission(permission, Some(MESSAGE))
                    .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            }
        }
        Ok(())
    }
    /// Permissions occur before synchronization; unknown flag bits add no membership.
    pub fn register(&self, flags: i32, listener: Option<SessionListener>)
        -> Result<(), CallbackFailure> {
        self.listener_permissions(flags)?;
        let _monitor = self.monitor.enter();
        let mut lists = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for (index, session) in ALL.into_iter().enumerate() {
            if flags & session != 0 { lists[index].insert(listener.clone()); }
        }
        Ok(())
    }
    /// No permission check in original unregister. Removed original references are
    /// released after the storage/monitor borrow, not under a non-reentrant Rust lock.
    pub fn unregister(&self, flags: i32, listener: Option<SessionListener>) {
        let removed = {
            let _monitor = self.monitor.enter();
            let mut lists = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut removed = Vec::new();
            for (index, session) in ALL.into_iter().enumerate() {
                if flags & session != 0 { removed.push(lists[index].remove(&listener)); }
            }
            removed
        };
        drop(removed);
    }
    /// Original permission precedes exact session-type validation, then the monitor
    /// spans every callback. No Rust storage lock spans foreign calls or log printing.
    /// HashSet's VM identity-hash traversal is not an independently cached ordering.
    pub fn notify(&self, session: i32, instance: Option<Arc<InstanceId>>, start: bool)
        -> Result<(), CallbackFailure> {
        self.setter_permissions(session)?;
        let Some(index) = ALL.iter().position(|value| *value == session) else {
            log_error(&format!("invalid onSession{} sessionType={session}",
                if start { "Started" } else { "Ended" }))?;
            return Ok(());
        };
        let _monitor = self.monitor.enter();
        let (entries, expected) = {
            let lists = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (lists[index].entries.clone(), lists[index].mod_count)
        };
        for listener in entries {
            {
                let lists = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if lists[index].mod_count != expected {
                    return Err(native_framework::native_throwable_sdk::concurrent_modification_failure());
                }
            }
            // HashSet accepts null; its dereference throws at the actual iteration point.
            let listener = listener.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            let result = if start { listener.started(session, instance.clone()) }
                else { listener.ended(session, instance.clone()) };
            match result {
                Ok(()) => {},
                Err(error) if error.remote_exception => {
                    let message = format!("unable to send session {} to listener={}",
                        if start { "start" } else { "end" }, listener.description());
                    let readout = native_framework::native_throwable_sdk::borrowed_readout(&error.original)
                        .ok_or_else(|| error.original.clone())?;
                    unsafe { native_framework::native_log_output::write_exception_utf16(
                        native_framework::native_log_output::MAIN, 6,
                        &TAG.to_utf16_vec(),
                        &message.to_utf16_vec(), readout) }
                        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                }
                Err(error) => return Err(error.original),
            }
        }
        Ok(())
    }
}
fn log_error(message: &str) -> Result<(), CallbackFailure> {
    native_framework::native_log_output::error_nullable(native_framework::native_log_output::MAIN,
        Some(&TAG.to_utf16_vec()),
        Some(&message.to_utf16_vec())).map(|_| ())
}
