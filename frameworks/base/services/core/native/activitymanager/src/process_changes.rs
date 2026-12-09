// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ProcessList process-change items, callback list and AMS UiHandler consumers.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ProcessListInner;
use binder::{SpIBinder, Strong};
use native_activity_manager_compat_aidl::aidl::android::app::IProcessObserver::IProcessObserver;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct ProcessChangeItem {
    changes: i32,
    pid: i32,
    uid: i32,
    foreground_activities: bool,
    foreground_service_types: i32,
}

struct ChangeFields {
    active: Vec<Option<Arc<Mutex<ProcessChangeItem>>>>,
    pending: Vec<Arc<Mutex<ProcessChangeItem>>>,
    available: Vec<Arc<Mutex<ProcessChangeItem>>>,
}

pub(super) struct ProcessChanges {
    // All fields remain ProcessList members. The additional short storage guard is
    // never held across a queue operation or original IProcessObserver callback.
    change_monitor: Monitor,
    fields: Mutex<ChangeFields>,
    observers: Arc<RemoteCallbackList>,
    ui_handler: Mutex<Option<TypedHandler<ChangeEvent>>>,
}

enum ChangeEvent {
    Dispatch(Arc<ProcessListInner>),
    Died { owner: Arc<ProcessListInner>, pid: i32, uid: i32 },
}

struct ChangeDispatcher;
impl TypedEventDispatcher<ChangeEvent> for ChangeDispatcher {
    fn dispatch(&self, event: ChangeEvent) {
        if let Err(error) = self.try_dispatch(event) { std::panic::panic_any(error); }
    }
    fn try_dispatch(&self, event: ChangeEvent) -> Result<(), CallbackFailure> {
        match event {
            ChangeEvent::Dispatch(owner) => owner.process_changes.dispatch_changes(),
            ChangeEvent::Died { owner, pid, uid } => owner.process_changes.dispatch_died(pid, uid),
        }
    }
}

impl ProcessChanges {
    pub(super) fn new() -> Self {
        Self { change_monitor: Monitor::new(), fields: Mutex::new(ChangeFields {
            active: vec![None; 5], pending: Vec::new(), available: Vec::new(),
        }), observers: RemoteCallbackList::new(), ui_handler: Mutex::new(None) }
    }

    pub(super) fn attach_handler(&self, handler: &Handler) -> Result<(), String> {
        let mut slot = super::lock_unpoisoned(&self.ui_handler);
        if slot.is_some() { return Err("ProcessList AMS UiHandler already attached".into()); }
        *slot = Some(handler.typed(Arc::new(ChangeDispatcher)));
        Ok(())
    }

    pub(super) fn register(&self, observer: Strong<dyn IProcessObserver>) -> binder::Result<bool> {
        self.observers.register_with_cookie(observer.as_binder(), Some(Arc::new(observer)))
    }
    pub(super) fn unregister(&self, observer: &SpIBinder) -> binder::Result<bool> {
        self.observers.unregister(observer)
    }

    fn post(&self, event: ChangeEvent, what: i32) -> Result<(), CallbackFailure> {
        let handler = super::lock_unpoisoned(&self.ui_handler).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        match handler.send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn enqueue(&self, owner: &Arc<ProcessListInner>, pid: i32, uid: i32)
        -> Result<Arc<Mutex<ProcessChangeItem>>, CallbackFailure> {
        let _changes = self.change_monitor.enter();
        let existing = {
            let fields = super::lock_unpoisoned(&self.fields);
            fields.pending.iter().rev().find(|item|
                super::lock_unpoisoned(item).pid == pid).cloned()
        };
        if let Some(existing) = existing { return Ok(existing); }
        let item = super::lock_unpoisoned(&self.fields).available.pop()
            .unwrap_or_else(|| Arc::new(Mutex::new(ProcessChangeItem::default())));
        {
            let mut value = super::lock_unpoisoned(&item);
            value.changes = 0;
            value.pid = pid;
            value.uid = uid;
        }
        if super::lock_unpoisoned(&self.fields).pending.is_empty() {
            self.post(ChangeEvent::Dispatch(Arc::clone(owner)), 31)?;
        }
        super::lock_unpoisoned(&self.fields).pending.push(Arc::clone(&item));
        Ok(item)
    }

    pub(super) fn enqueue_foreground_activities(&self, owner: &Arc<ProcessListInner>,
        pid: i32, uid: i32, foreground: bool) -> Result<(), CallbackFailure> {
        let item = self.enqueue(owner, pid, uid)?;
        let mut item = super::lock_unpoisoned(&item);
        item.changes |= 1; // ActivityManagerService.ProcessChangeItem.CHANGE_ACTIVITIES
        item.foreground_activities = foreground;
        Ok(())
    }

    pub(super) fn enqueue_foreground_services(&self, owner: &Arc<ProcessListInner>,
        pid: i32, uid: i32, types: i32) -> Result<(), CallbackFailure> {
        let item = self.enqueue(owner, pid, uid)?;
        let mut item = super::lock_unpoisoned(&item);
        item.changes |= 2; // ProcessChangeItem.CHANGE_FOREGROUND_SERVICES
        item.foreground_service_types = types;
        Ok(())
    }

    fn dispatch_changes(&self) -> Result<(), CallbackFailure> {
        let count = {
            let _changes = self.change_monitor.enter();
            let mut fields = super::lock_unpoisoned(&self.fields);
            let count = fields.pending.len();
            if fields.active.len() < count { fields.active.resize(count, None); }
            for index in 0..count {
                let item = Arc::clone(&fields.pending[index]);
                fields.active[index] = Some(item);
            }
            // ArrayList.toArray(a) writes exactly one trailing null, not a clear of
            // the remaining old references in ProcessList.mActiveProcessChanges.
            if count < fields.active.len() { fields.active[count] = None; }
            fields.pending.clear();
            count
        };
        let callbacks = self.observers.begin_broadcast_explicit().map_err(callback_list_failure)?;
        for index in (0..callbacks.callbacks().len()).rev() {
            let observer = callbacks.cookie(index)
                .and_then(|cookie| cookie.downcast_ref::<Strong<dyn IProcessObserver>>())
                .expect("ProcessList callback item lost its original IProcessObserver");
            for item_index in 0..count {
                let item = super::lock_unpoisoned(&self.fields).active[item_index].clone()
                    .expect("ProcessList active change item is null");
                let activity = {
                    let item = super::lock_unpoisoned(&item);
                    (item.changes & 1 != 0).then_some((item.pid, item.uid, item.foreground_activities))
                };
                if let Some((pid, uid, foreground)) = activity {
                    match observer.onForegroundActivitiesChanged(pid, uid, foreground) {
                        Ok(()) => {},
                        Err(status) if status.is_remote_transport_failure() => break,
                        Err(status) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)),
                    }
                }
                // Original re-reads after the first callback; no item/field borrow
                // crosses a same-process observer that can re-enter AMS.
                let foreground_service = {
                    let item = super::lock_unpoisoned(&item);
                    (item.changes & 2 != 0).then_some((item.pid, item.uid, item.foreground_service_types))
                };
                if let Some((pid, uid, types)) = foreground_service {
                    match observer.onForegroundServicesChanged(pid, uid, types) {
                        Ok(()) => {},
                        Err(status) if status.is_remote_transport_failure() => break,
                        Err(status) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)),
                    }
                }
            }
        }
        callbacks.finish().map_err(callback_list_failure)?;
        let _changes = self.change_monitor.enter();
        let mut fields = super::lock_unpoisoned(&self.fields);
        for index in 0..count {
            let item = fields.active[index].clone().expect("ProcessList active change item is null");
            fields.available.push(item);
        }
        Ok(())
    }

    pub(super) fn schedule_died(&self, owner: &Arc<ProcessListInner>, pid: i32, uid: i32)
        -> Result<(), CallbackFailure> {
        let _changes = self.change_monitor.enter();
        let count = super::lock_unpoisoned(&self.fields).pending.len();
        for index in (0..count).rev() {
            let matches = {
                let fields = super::lock_unpoisoned(&self.fields);
                pid > 0 && super::lock_unpoisoned(&fields.pending[index]).pid == pid
            };
            if matches {
                let mut fields = super::lock_unpoisoned(&self.fields);
                let item = fields.pending.remove(index);
                fields.available.push(item);
            }
        }
        self.post(ChangeEvent::Died { owner: Arc::clone(owner), pid, uid }, 32)
    }

    fn dispatch_died(&self, pid: i32, uid: i32) -> Result<(), CallbackFailure> {
        let callbacks = self.observers.begin_broadcast_explicit().map_err(callback_list_failure)?;
        for index in (0..callbacks.callbacks().len()).rev() {
            let observer = callbacks.cookie(index)
                .and_then(|cookie| cookie.downcast_ref::<Strong<dyn IProcessObserver>>())
                .expect("ProcessList callback item lost its original IProcessObserver");
            match observer.onProcessDied(pid, uid) {
                Ok(()) => {},
                Err(status) if status.is_remote_transport_failure() => {},
                Err(status) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)),
            }
        }
        callbacks.finish().map_err(callback_list_failure)
    }
}

fn callback_list_failure(message: String) -> CallbackFailure {
    if message == "beginBroadcast() called while already in a broadcast" {
        native_framework::native_throwable_sdk::illegal_state_message(Some(
            &message.to_utf16_vec()))
    } else { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)) }
}
