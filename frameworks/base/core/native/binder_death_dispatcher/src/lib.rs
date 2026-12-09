// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/BinderDeathDispatcher.java
//   Copyright (C) 2019 The Android Open Source Project

//! API-34 BinderDeathDispatcher: one native death recipient per watched Binder.
//!
//! The original recursive monitor covers link/unlink and target membership. Short Rust field
//! locks only protect storage: no Binder call, callback, or last-reference release holds them.
//! Callback failures escape to the existing BinderProxy.sendDeathNotice reporting boundary.

#[cfg(not(native_framework_libcore))]
extern crate self as native_binder_death_dispatcher;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

/// Original android.os.TokenWatcher, sharing this Framework Binder-observation leaf crate.
pub mod token_watcher;

use binder::SpIBinder;
use native_binder_death::BinderDeathRecipient;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One original DeathRecipient object; cloning this Arc does not create another registration.
pub struct Recipient {
    callback: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
}

impl Recipient {
    /// Retains the actual owner callback, including its original strong captures.
    pub fn new(callback: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { callback })
    }

    fn hash_code(&self) -> i32 {
        // Replace only Object's VM header/hash-generation mechanism. The allocation is the
        // Recipient identity, not the callback Arc, a temporary Arc wrapper, or a Binder key.
        // Live references keep it allocated; collisions retain ArraySet insertion order.
        let mut value = self as *const Self as usize as u64;
        value ^= value >> 33;
        value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
        value ^= value >> 33;
        value = value.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        value ^= value >> 33;
        let hash = (value & 0x7fff_ffff) as i32;
        if hash == 0 {
            1
        } else {
            hash
        }
    }
}

/// Original linkToDeath return: ArraySet size, or -1 for a caught RemoteException.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkResult {
    /// The recipient is registered, including duplicate registrations of the same object.
    Linked {
        /// Current number of distinct recipient objects for this target, including this one.
        count: usize,
    },
    /// Original checked RemoteException; this recipient will not be notified by this attempt.
    AlreadyDead,
}

struct RecipientsInfo {
    target: SpIBinder,
    hash: i32,
    // Null means this Info has died, not an empty live ArraySet. The callback moves the
    // whole set out before removing its target and releasing the original monitor.
    recipients: Mutex<Option<Vec<Arc<Recipient>>>>,
}

struct Target {
    info: Arc<RecipientsInfo>,
    // The mature C++ Binder callback independently holds State and Info while linked.
    // This opaque handle is only a local reference; releasing it never unlinks the Binder.
    native: Option<Arc<BinderDeathRecipient>>,
}

struct State {
    monitor: Monitor,
    targets: Mutex<Vec<Target>>,
}

impl State {
    fn find(&self, target: &SpIBinder) -> Option<Arc<RecipientsInfo>> {
        let targets = lock(&self.targets);
        targets
            .iter()
            .find(|entry| &entry.info.target == target)
            .map(|entry| entry.info.clone())
    }

    fn remove(&self, target: &SpIBinder) -> Option<Target> {
        let mut targets = lock(&self.targets);
        targets
            .iter()
            .position(|entry| &entry.info.target == target)
            .map(|index| targets.remove(index))
    }

    fn put(&self, target: Target) -> Option<Target> {
        let mut targets = lock(&self.targets);
        if let Some(index) = targets
            .iter()
            .position(|entry| entry.info.target == target.info.target)
        {
            // ArrayMap.put replaces a reentrantly inserted value without moving its key.
            Some(std::mem::replace(&mut targets[index], target))
        } else {
            let index = targets.partition_point(|entry| entry.info.hash <= target.info.hash);
            targets.insert(index, target);
            None
        }
    }

    fn died(&self, info: &RecipientsInfo) -> Result<(), CallbackFailure> {
        let (recipients, removed) = {
            let _monitor = self.monitor.enter();
            let recipients = { lock(&info.recipients).take() };
            // Original mTargets.remove(mTarget) is by Binder key, even if a different Info
            // was reentrantly inserted for that key. Repeated death still removes the key.
            let removed = self.remove(&info.target);
            (recipients, removed)
        };
        drop(removed);
        let Some(recipients) = recipients else { return Ok(()); };
        for recipient in &recipients {
            // No Throwable catch here. Stop at the first error, preserving the original
            // failure lease for BinderDeathRecipient::new_fallible's shared reporting.
            (recipient.callback)()?;
        }
        Ok(())
    }
}

fn dead_info_failure() -> CallbackFailure {
    // A synchronous, reentrant death during the first link can leave mRecipients null
    // before linkToDeath's subsequent add/remove. Do not invent a successful empty set.
    native_binder_death::failure::status_to_callback_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        Some("BinderDeathDispatcher RecipientsInfo.mRecipients is null"),
    ))
}

/// Shared Runtime implementation, with one independent original mLock/mTargets per instance.
pub struct DeathDispatcher {
    state: Arc<State>,
}

impl DeathDispatcher {
    /// Constructs a dispatcher without registering a Binder or starting a thread.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Arc::new(State {
                monitor: Monitor::new(),
                targets: Mutex::new(Vec::new()),
            }),
        })
    }

    /// Links only the first recipient for this Binder, then adds by Recipient object identity.
    pub fn link(
        &self,
        target: &SpIBinder,
        recipient: &Arc<Recipient>,
    ) -> Result<LinkResult, CallbackFailure> {
        let _monitor = self.state.monitor.enter();
        let info = match self.state.find(target) {
            Some(info) => info,
            None => {
                let info = Arc::new(RecipientsInfo {
                    target: target.clone(),
                    hash: native_binder_death::object_identity_hash_code(target),
                    recipients: Mutex::new(Some(Vec::new())),
                });
                let callback_state = self.state.clone();
                let callback_info = info.clone();
                let native = Arc::new(BinderDeathRecipient::new_fallible(move |_who| {
                    callback_state.died(&callback_info)
                }));
                if let Err(error) = native.link(target) {
                    // Only the original linkToDeath RemoteException catch returns -1.
                    // RuntimeException/Error/unknown failures retain their original producer.
                    return if error.is_remote_failure() {
                        Ok(LinkResult::AlreadyDead)
                    } else {
                        Err(native_binder_death::failure::status_to_callback_failure(
                            error.original_link_exception_status(),
                        ))
                    };
                }
                // Preserve link -> put -> add. A synchronous/reentrant callback is not a
                // reason to preinsert the target or silently restore a dead recipient set.
                let replaced = self.state.put(Target {
                    info: info.clone(),
                    native: Some(native),
                });
                drop(replaced);
                info
            }
        };
        let count = {
            let mut recipients = lock(&info.recipients);
            let Some(recipients) = recipients.as_mut() else {
                drop(recipients);
                return Err(dead_info_failure());
            };
            if !recipients.iter().any(|old| Arc::ptr_eq(old, recipient)) {
                let hash = recipient.hash_code();
                let index = recipients.partition_point(|old| old.hash_code() <= hash);
                recipients.insert(index, recipient.clone());
            }
            recipients.len()
        };
        Ok(LinkResult::Linked { count })
    }

    /// Removes one recipient. Only the last removal unlinks, before removing the target.
    pub fn unlink(
        &self,
        target: &SpIBinder,
        recipient: &Arc<Recipient>,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.state.monitor.enter();
        let Some(info) = self.state.find(target) else { return Ok(()); };
        let (removed_recipient, empty) = {
            let mut recipients = lock(&info.recipients);
            let Some(recipients) = recipients.as_mut() else {
                drop(recipients);
                return Err(dead_info_failure());
            };
            let removed = recipients
                .iter()
                .position(|old| Arc::ptr_eq(old, recipient))
                .map(|index| recipients.remove(index));
            let empty = recipients.is_empty();
            (removed, empty)
        };
        // Keep the removed recipient local through the original remaining-size/unlink/map
        // sequence. Its final callback-capture release must not run under a Rust field lock.
        if removed_recipient.is_some() && empty {
            let native = {
                let targets = lock(&self.state.targets);
                targets
                    .iter()
                    .find(|entry| Arc::ptr_eq(&entry.info, &info))
                    .and_then(|entry| entry.native.clone())
                    .expect("live Dispatcher target retains its native recipient handle")
            };
            native.unlink(&info.target).map_err(|error| {
                native_binder_death::failure::status_to_callback_failure(
                    error.unlink_exception_status(),
                )
            })?;
            // Ignore the original boolean result. If unlink throws, leave the target/handle
            // and already-empty recipient set in place; there is no rollback or fake success.
            let removed_target = self.state.remove(&info.target);
            drop(removed_target);
        }
        drop(removed_recipient);
        Ok(())
    }
}

impl Drop for DeathDispatcher {
    fn drop(&mut self) {
        let handles = {
            let _monitor = self.state.monitor.enter();
            let mut targets = lock(&self.state.targets);
            targets
                .iter_mut()
                .filter_map(|entry| entry.native.take())
                .collect::<Vec<_>>()
        };
        // Break only the Rust opaque-handle -> callback -> State cycle. No Drop unlink or
        // clear of target/recipient membership: remote C++ registration keeps the actual strong
        // State/Info alive until death, whereas local Binder has no C++ registration and the
        // now-unrooted State/Info release naturally. Callback destruction is outside field locks.
        drop(handles);
    }
}
