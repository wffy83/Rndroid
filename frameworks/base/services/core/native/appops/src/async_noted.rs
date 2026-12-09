// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AppOps async-noted callback and missed-delivery authority.
//!
//! Delivery occurs synchronously at the AppOps Binder call site after clearing calling identity.
//! The callback transport represents the one-way `IAppOpsAsyncNotedCallback.opNoted` transaction;
//! this authority does not move it onto the ActivityManager Handler or create an executor/thread.

use super::{lock_unpoisoned, ClearedCallingIdentity, OP_FLAG_SELF, OP_FLAG_TRUSTED_PROXIED};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// API-34 `AppOpsService.MAX_UNFORWARDED_OPS`.
pub const MAX_UNFORWARDED_ASYNC_NOTED_OPS: usize = 10;

/// Native value projection of API-34 `AsyncNotedAppOp`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsAsyncNotedOp {
    /// Exact API-34 op code.
    pub code: u32,
    /// Binder calling UID captured before calling identity is cleared.
    pub noting_uid: u32,
    /// Canonical target attribution tag.
    pub attribution_tag: Option<String>,
    /// Non-null message supplied by the noting client.
    pub message: String,
    /// Wall-clock milliseconds when AppOps collected the asynchronous note.
    pub time_millis: i64,
}

/// Owner-specific one-way Binder callback transport.
pub trait AppOpsAsyncNotedCallback: Send + Sync {
    /// Submits one `IAppOpsAsyncNotedCallback.opNoted` transaction.
    fn op_noted(&self, operation: &AppOpsAsyncNotedOp) -> Result<(), String>;
}

impl<F> AppOpsAsyncNotedCallback for F
where
    F: Fn(&AppOpsAsyncNotedOp) -> Result<(), String> + Send + Sync,
{
    fn op_noted(&self, operation: &AppOpsAsyncNotedOp) -> Result<(), String> {
        self(operation)
    }
}

/// Runtime access-message sampling hook owned by AppOpsService.
pub trait AppOpsRuntimeMessageCollector: Send + Sync {
    /// Reports one eligible asynchronous runtime access message while the AppOps transaction gate
    /// and async-noted state lock are held, matching API-34 `...AsyncLocked` placement.
    fn report_async_runtime_access_message(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
        message: &str,
    );
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct AsyncNotedKey {
    package_name: String,
    uid: u32,
}

struct RegisteredCallback {
    callback_id: u64,
    callback: Arc<dyn AppOpsAsyncNotedCallback>,
}

#[derive(Default)]
struct AsyncNotedState {
    // Vec preserves RemoteCallbackList/ArrayMap registration order.
    watchers: BTreeMap<AsyncNotedKey, Vec<RegisteredCallback>>,
    unforwarded: BTreeMap<AsyncNotedKey, Vec<AppOpsAsyncNotedOp>>,
}

/// AppOps async-note watcher and missed-delivery owner.
pub struct AppOpsAsyncNotedOps {
    state: Mutex<AsyncNotedState>,
    runtime_messages: Arc<dyn AppOpsRuntimeMessageCollector>,
}

impl AppOpsAsyncNotedOps {
    /// Creates the owner around AppOpsService's runtime-message sampling authority.
    pub fn new(runtime_messages: Arc<dyn AppOpsRuntimeMessageCollector>) -> Self {
        Self {
            state: Mutex::new(AsyncNotedState::default()),
            runtime_messages,
        }
    }

    /// Implements `startWatchingAsyncNoted` after the Binder facade verifies that `calling_uid`
    /// owns `package_name`. Re-registering one Binder identity moves it to the list tail, matching
    /// `RemoteCallbackList.register`'s unregister/link/put sequence.
    pub fn start_watching_after_package_verification(
        &self,
        calling_uid: u32,
        package_name: &str,
        callback_id: u64,
        callback: Arc<dyn AppOpsAsyncNotedCallback>,
    ) {
        let key = key(calling_uid, package_name);
        let mut state = lock_unpoisoned(&self.state);
        let callbacks = state.watchers.entry(key).or_default();
        callbacks.retain(|registered| registered.callback_id != callback_id);
        callbacks.push(RegisteredCallback {
            callback_id,
            callback,
        });
    }

    /// Implements `stopWatchingAsyncNoted` after the same package verification.
    pub fn stop_watching_after_package_verification(
        &self,
        calling_uid: u32,
        package_name: &str,
        callback_id: u64,
    ) -> bool {
        let key = key(calling_uid, package_name);
        let mut state = lock_unpoisoned(&self.state);
        let Some(callbacks) = state.watchers.get_mut(&key) else {
            return false;
        };
        let old_len = callbacks.len();
        callbacks.retain(|registered| registered.callback_id != callback_id);
        let removed = callbacks.len() != old_len;
        if callbacks.is_empty() {
            state.watchers.remove(&key);
        }
        removed
    }

    /// Binder-death removal for every per-package `RemoteCallbackList` containing this identity.
    pub fn callback_died(&self, callback_id: u64) -> usize {
        let mut state = lock_unpoisoned(&self.state);
        let mut removed = 0;
        state.watchers.retain(|_, callbacks| {
            let old_len = callbacks.len();
            callbacks.retain(|registered| registered.callback_id != callback_id);
            removed += old_len - callbacks.len();
            !callbacks.is_empty()
        });
        removed
    }

    /// Whether this Binder callback identity remains registered for any package/UID key.
    ///
    /// `IAppOpsAsyncNotedCallback` may be registered in several per-package
    /// `RemoteCallbackList`s.  The Binder transport must therefore keep its death recipient
    /// until the final explicit package stop, while one callback death removes every key.
    pub fn has_callback(&self, callback_id: u64) -> bool {
        lock_unpoisoned(&self.state)
            .watchers
            .values()
            .any(|callbacks| {
                callbacks
                    .iter()
                    .any(|registered| registered.callback_id == callback_id)
            })
    }

    /// Implements `extractAsyncOps` after package verification. `None` preserves Java's null
    /// result when no missed queue exists; extraction removes the complete queue atomically.
    pub fn extract_after_package_verification(
        &self,
        calling_uid: u32,
        package_name: &str,
    ) -> Option<Vec<AppOpsAsyncNotedOp>> {
        lock_unpoisoned(&self.state)
            .unforwarded
            .remove(&key(calling_uid, package_name))
    }

    /// Collects one allowed note/start at the exact Binder call-site boundary.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect(
        &self,
        target_uid: u32,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
        flags: u32,
        message: &str,
        should_collect_message: bool,
        noting_uid: u32,
        time_millis: i64,
    ) {
        let _identity = ClearedCallingIdentity::clear();
        let key = key(target_uid, package_name);
        let operation = AppOpsAsyncNotedOp {
            code,
            noting_uid,
            attribution_tag: attribution_tag.map(str::to_owned),
            message: message.to_owned(),
            time_millis,
        };
        let mut state = lock_unpoisoned(&self.state);

        if flags & (OP_FLAG_SELF | OP_FLAG_TRUSTED_PROXIED) != 0 && should_collect_message {
            self.runtime_messages.report_async_runtime_access_message(
                target_uid,
                package_name,
                code,
                attribution_tag,
                message,
            );
        }

        let mut forwarded = false;
        if let Some(callbacks) = state.watchers.get(&key) {
            for registered in callbacks {
                if registered.callback.op_noted(&operation).is_ok() {
                    forwarded = true;
                }
            }
        }
        if !forwarded {
            let unforwarded = state.unforwarded.entry(key).or_default();
            unforwarded.push(operation);
            if unforwarded.len() > MAX_UNFORWARDED_ASYNC_NOTED_OPS {
                unforwarded.remove(0);
            }
        }
    }

    /// Number of live Binder callback identities across package/UID keys.
    pub fn watcher_count(&self) -> usize {
        lock_unpoisoned(&self.state)
            .watchers
            .values()
            .map(Vec::len)
            .sum()
    }
}

fn key(uid: u32, package_name: &str) -> AsyncNotedKey {
    AsyncNotedKey {
        package_name: package_name.to_owned(),
        uid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RuntimeMessages(Mutex<Vec<(u32, String, u32, Option<String>, String)>>);

    impl AppOpsRuntimeMessageCollector for RuntimeMessages {
        fn report_async_runtime_access_message(
            &self,
            uid: u32,
            package_name: &str,
            code: u32,
            attribution_tag: Option<&str>,
            message: &str,
        ) {
            lock_unpoisoned(&self.0).push((
                uid,
                package_name.to_owned(),
                code,
                attribution_tag.map(str::to_owned),
                message.to_owned(),
            ));
        }
    }

    fn collect(owner: &AppOpsAsyncNotedOps, message: &str, flags: u32) {
        owner.collect(
            10_001,
            "target.pkg",
            26,
            Some("camera"),
            flags,
            message,
            true,
            20_002,
            1_000,
        );
    }

    #[test]
    fn successful_oneway_delivery_uses_registration_order_and_avoids_missed_queue() {
        let messages = Arc::new(RuntimeMessages::default());
        let owner = AppOpsAsyncNotedOps::new(messages.clone());
        let observed = Arc::new(Mutex::new(Vec::new()));
        for callback_id in [2, 1] {
            let sink = observed.clone();
            owner.start_watching_after_package_verification(
                10_001,
                "target.pkg",
                callback_id,
                Arc::new(move |operation: &AppOpsAsyncNotedOp| {
                    lock_unpoisoned(&sink).push((callback_id, operation.clone()));
                    Ok(())
                }),
            );
        }

        collect(&owner, "message", OP_FLAG_SELF);
        assert_eq!(
            lock_unpoisoned(&observed)
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert!(owner
            .extract_after_package_verification(10_001, "target.pkg")
            .is_none());
        assert_eq!(lock_unpoisoned(&messages.0).len(), 1);
        let operation = &lock_unpoisoned(&observed)[0].1;
        assert_eq!(operation.noting_uid, 20_002);
        assert_eq!(operation.attribution_tag.as_deref(), Some("camera"));
        assert_eq!(operation.time_millis, 1_000);
    }

    #[test]
    fn failures_queue_only_newest_ten_and_extract_removes_the_queue() {
        let owner = AppOpsAsyncNotedOps::new(Arc::new(RuntimeMessages::default()));
        owner.start_watching_after_package_verification(
            10_001,
            "target.pkg",
            3,
            Arc::new(|_: &AppOpsAsyncNotedOp| Err("dead transport".to_owned())),
        );
        for index in 0..12 {
            collect(&owner, &format!("message-{index}"), OP_FLAG_SELF);
        }
        let missed = owner
            .extract_after_package_verification(10_001, "target.pkg")
            .unwrap();
        assert_eq!(missed.len(), 10);
        assert_eq!(missed.first().unwrap().message, "message-2");
        assert_eq!(missed.last().unwrap().message, "message-11");
        assert!(owner
            .extract_after_package_verification(10_001, "target.pkg")
            .is_none());
    }

    #[test]
    fn explicit_stop_death_and_reregistration_match_remote_callback_lists() {
        let owner = AppOpsAsyncNotedOps::new(Arc::new(RuntimeMessages::default()));
        let callback: Arc<dyn AppOpsAsyncNotedCallback> = Arc::new(|_: &AppOpsAsyncNotedOp| Ok(()));
        owner.start_watching_after_package_verification(10_001, "one.pkg", 7, callback.clone());
        owner.start_watching_after_package_verification(10_002, "two.pkg", 7, callback.clone());
        owner.start_watching_after_package_verification(10_001, "one.pkg", 7, callback);
        assert_eq!(owner.watcher_count(), 2);
        assert!(owner.stop_watching_after_package_verification(10_001, "one.pkg", 7));
        assert!(!owner.stop_watching_after_package_verification(10_001, "one.pkg", 7));
        assert_eq!(owner.callback_died(7), 1);
        assert_eq!(owner.watcher_count(), 0);
    }

    #[test]
    fn runtime_message_sampling_gate_uses_only_self_or_trusted_proxied_flags() {
        let messages = Arc::new(RuntimeMessages::default());
        let owner = AppOpsAsyncNotedOps::new(messages.clone());
        collect(&owner, "self", OP_FLAG_SELF);
        collect(&owner, "trusted-proxied", OP_FLAG_TRUSTED_PROXIED);
        collect(&owner, "trusted-proxy", super::super::OP_FLAG_TRUSTED_PROXY);
        owner.collect(
            10_001,
            "target.pkg",
            26,
            None,
            OP_FLAG_SELF,
            "disabled",
            false,
            20_002,
            1_000,
        );
        assert_eq!(
            lock_unpoisoned(&messages.0)
                .iter()
                .map(|message| message.4.as_str())
                .collect::<Vec<_>>(),
            vec!["self", "trusted-proxied"]
        );
    }
}
