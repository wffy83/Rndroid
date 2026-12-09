// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread.Idler on the actual main MessageQueue; no extra post or private C callback.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use crate::native_activity_task_manager_framework::activity_client::ActivityClient;
use native_handler_runtime::{CallbackFailure, IdleHandlerToken, LocalIdleHandler};
use std::cell::Cell;
use std::rc::Rc;

// Android's existing libc mallopt interface. ActivityThread ignores its return.
extern "C" { fn mallopt(option: i32, value: i32) -> i32; }

pub(super) fn purge_pending_resources(all: bool) {
    let (option, name) = if all {
        (-104, "purgeAllPendingResources") // M_PURGE_ALL
    } else {
        (-101, "purgePendingResources") // M_PURGE
    };
    let tag = native_trace_client::TAG_ACTIVITY_MANAGER;
    native_trace_client::trace_begin(tag, Some(name));
    unsafe { let _ = mallopt(option, 0); }
    native_trace_client::trace_end(tag);
}

pub(super) struct RootedPurgeIdler {
    pub(super) owner: Rc<MainActivityThreadDispatcher>,
    pub(super) _thread: std::sync::Arc<super::ActivityThreadDispatcher>,
    pub(super) registration: Cell<Option<IdleHandlerToken>>,
}
impl LocalIdleHandler for RootedPurgeIdler {
    fn queue_idle(&self) -> Result<bool, CallbackFailure> {
        // A removed in-flight snapshot can still run. It must not retire a
        // replacement registered by another callback from the same idle pass.
        if let Some(registration) = self.registration.get() {
            self.owner.purge_from_idle(registration);
        }
        Ok(false)
    }
}

pub(super) struct Idler {
    // This is the real inner Idler's strong ActivityThread/H target. It retains all whole
    // records, including APP component/image, without asserting foreign Send/Sync.
    owner: Rc<MainActivityThreadDispatcher>,
    // The Main target's resident back edge is Weak. The actual escaped inner Idler
    // still retains the original outer ActivityThread until callback/discard completes.
    _thread: std::sync::Arc<super::ActivityThreadDispatcher>,
}

impl Idler {
    pub(super) fn new(owner: Rc<MainActivityThreadDispatcher>) -> Self {
        let thread = owner.owner();
        Self { owner, _thread: thread }
    }
}

impl LocalIdleHandler for Idler {
    fn queue_idle(&self) -> Result<bool, CallbackFailure> {
        let stop_profiling = self.owner.stop_profiling_at_activity_idle();
        let activity_client = ActivityClient::get_instance();
        loop {
            // The real FIFO removes its first entire record before checking same mFinished.
            // No RefCell borrow remains across the Binder call or its reentrant callbacks.
            let Some(record) = self.owner.take_next_new_activity() else { break; };
            let Some(activity) = record.activity_base_reference() else { continue; };
            if activity.is_finished() { continue; }
            let configuration = record.created_configuration();
            activity_client.activity_idle(Some(record.token()), configuration.as_ref(),
                stop_profiling)?;
            // This assignment follows only the real call's successful return; failure keeps
            // createdConfig and the remaining FIFO. The local whole record stays alive here.
            record.clear_created_configuration();
        }
        if stop_profiling { self.owner.stop_activity_profiling(); }
        Ok(false)
    }
}
