// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS.mStrictModeCallbacks. This is PID-indexed AMS state, not ProcessRecord state.
use binder::Strong;
use native_framework::native_binder_death::BinderDeathRecipient;
use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::INativeUnsafeIntentStrictModeCallback::INativeUnsafeIntentStrictModeCallback;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct StrictModeCallbacks {
    callbacks: Mutex<BTreeMap<i32, Strong<dyn INativeUnsafeIntentStrictModeCallback>>>,
}

impl StrictModeCallbacks {
    pub(super) fn register(self: &Arc<Self>, pid: i32,
        callback: &Strong<dyn INativeUnsafeIntentStrictModeCallback>) -> binder::Result<()> {
        // AOSP puts before linkToDeath, with no permission check or process-attachment gate.
        let old = super::lock_unpoisoned(&self.callbacks).insert(pid, callback.clone());
        drop(old);
        let owner = Arc::downgrade(self);
        let recipient = BinderDeathRecipient::new(move |_| {
            if let Some(owner) = owner.upgrade() { owner.unregister(pid); }
            Ok(())
        });
        // The original shared BinderProxy list retains this recipient. Dropping this local
        // handle does not unlink it, and an old death still removes the PID unconditionally.
        if let Err(error) = recipient.link(&callback.as_binder()) {
            if error.is_remote_failure() {
                self.unregister(pid);
            } else {
                return Err(super::illegal_state(error.to_string()));
            }
        }
        Ok(())
    }

    pub(super) fn get(&self, pid: i32) -> Option<Strong<dyn INativeUnsafeIntentStrictModeCallback>> {
        super::lock_unpoisoned(&self.callbacks).get(&pid).cloned()
    }

    pub(super) fn unregister(&self, pid: i32) {
        // Release Binder references outside the map borrow; Binder owns recipient lifetime.
        let old = super::lock_unpoisoned(&self.callbacks).remove(&pid);
        drop(old);
    }
}
