// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/RemoteCallbackList.java
//   Copyright (C) 2008 The Android Open Source Project

//! API-34 RemoteCallbackList's Binder membership and snapshot lifetime.
//!
//! Lists remain separate instances belonging to their service owners. This shared component
//! owns no executor, service registry, callback policy, or Java collection representation.

#[cfg(not(native_framework_libcore))]
extern crate self as native_remote_callback_list;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

use binder::SpIBinder;
use native_binder_death::BinderDeathRecipient;
use native_monitor_client::Monitor;
use std::any::Any;
use std::sync::{Arc, Mutex};

/// The original subclass onCallbackDied(callback,cookie) dispatch. Its arguments
/// belong to the death registration, not a later replacement under the same key.
pub type CallbackDied = Arc<dyn Fn(&SpIBinder, Option<&(dyn Any + Send + Sync)>)
    -> Result<(), native_handler_runtime::CallbackFailure> + Send + Sync>;
#[cfg(target_os = "android")]
mod sdk;

struct Registration {
    hash: i32,
    binder: SpIBinder,
    death: Option<BinderDeathRecipient>,
    cookie: Option<Arc<dyn Any + Send + Sync>>,
}

impl Registration {
    fn unlink(&self) -> binder::Result<()> {
        if let Some(death) = &self.death {
            death.unlink(&self.binder).map_err(|error| error.unlink_exception_status())?;
        }
        Ok(())
    }
}

struct State {
    callbacks: Vec<Arc<Registration>>,
    killed: bool,
    broadcast_count: Option<usize>,
    active: Option<Arc<Broadcast>>,
}

struct Broadcast {
    callbacks: Vec<SpIBinder>,
    cookies: Vec<Option<Arc<dyn Any + Send + Sync>>>,
}

/// Shared implementation for owners with the default onCallbackDied behavior.
/// Callback order preserves ArrayMap's signed Binder hash order and collision insertion order.
pub struct RemoteCallbackList {
    monitor: Monitor,
    state: Mutex<State>,
    callback_died: Option<CallbackDied>,
}

/// Failure at the original beginBroadcast/finishBroadcast state check.
/// Services which transport Android exceptions use these facts, not diagnostic text.
#[derive(Clone, Copy, Debug)]
pub enum BroadcastFailure {
    /// Original IllegalStateException when a nonempty broadcast is already active.
    AlreadyBroadcasting,
    /// Original IllegalStateException when no broadcast has begun.
    NotBroadcasting,
    /// Native lock failure, not an inferred Android exception.
    LockPoisoned,
}

impl std::fmt::Display for BroadcastFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::AlreadyBroadcasting => "beginBroadcast() called while already in a broadcast",
            Self::NotBroadcasting => "finishBroadcast() called outside of a broadcast",
            Self::LockPoisoned => "RemoteCallbackList lock poisoned",
        })
    }
}
impl std::error::Error for BroadcastFailure {}

impl RemoteCallbackList {
    /// Constructs one owner-local callback list.
    pub fn new() -> Arc<Self> {
        Self::new_inner(None)
    }

    /// Constructs the same original list with its subclass death override.
    /// The override runs after removal and outside the mCallbacks monitor.
    pub fn new_with_callback_died(callback_died: CallbackDied) -> Arc<Self> {
        Self::new_inner(Some(callback_died))
    }

    fn new_inner(callback_died: Option<CallbackDied>) -> Arc<Self> {
        Arc::new(Self {
            monitor: Monitor::new(),
            state: Mutex::new(State {
                callbacks: Vec::new(),
                killed: false,
                broadcast_count: None,
                active: None,
            }),
            callback_died,
        })
    }

    /// Removes an earlier registration before linking the replacement. A dead replacement
    /// therefore leaves no old registration behind. Local Binder linkToDeath is a no-op.
    pub fn register(self: &Arc<Self>, callback: SpIBinder) -> binder::Result<bool> {
        self.register_with_cookie(callback, None)
    }

    /// The cookie belongs to this registration, not to a second owner-maintained map. A
    /// broadcast retains its original cookie even if the same Binder is registered again.
    pub fn register_with_cookie(self: &Arc<Self>, callback: SpIBinder,
        cookie: Option<Arc<dyn Any + Send + Sync>>) -> binder::Result<bool> {
        let _monitor = self.monitor.enter();
        if self.state.lock().expect("RemoteCallbackList lock poisoned").killed {
            return Ok(false);
        }
        if let Err(error) = self.unregister(&callback) {
            return if native_binder_death::is_remote_aidl_exception_status(&error) {
                Ok(false)
            } else { Err(error) };
        }
        let death = if callback.is_remote() {
            let list = Arc::downgrade(self);
            let identity = callback.clone();
            let death_cookie = cookie.clone();
            let recipient = BinderDeathRecipient::new_fallible(move |_| {
                if let Some(list) = list.upgrade() {
                    // API-34 Callback.binderDied removes by Binder identity. The callback itself
                    // and any active broadcast snapshot retain their normal strong lifetimes.
                    let removed = {
                        let _monitor = list.monitor.enter();
                        list.remove(&identity)
                    };
                    drop(removed);
                    // The Java Callback retains its own callback/cookie even if a
                    // newer registration now occupied this Binder key. Dispatch
                    // the override after leaving mCallbacks, including remove(None).
                    if let Some(callback_died) = &list.callback_died {
                        callback_died(&identity, death_cookie.as_deref())?;
                    }
                }
                Ok(())
            });
            // Original non-static Callback retains its enclosing RemoteCallbackList
            // through this particular Java death registration. Failed link/local
            // Binder do not transfer a root; unlink/obituary releases the same list.
            if let Err(error) = recipient.link_rooted(&callback, self) {
                return if error.is_remote_failure() { Ok(false) }
                    else { Err(error.original_link_exception_status()) };
            }
            Some(recipient)
        } else {
            None
        };
        let hash = native_binder_death::object_identity_hash_code(&callback);
        let entry = Arc::new(Registration { hash, binder: callback, death, cookie });
        let replaced = {
            let mut state = self.state.lock().expect("RemoteCallbackList lock poisoned");
            // A reentrant link may have installed this same key. ArrayMap.put replaces its
            // value without moving the key; otherwise new hash collisions go at the tail.
            if let Some(index) = state.callbacks.iter().position(|old| old.binder == entry.binder) {
                Some(std::mem::replace(&mut state.callbacks[index], entry))
            } else {
                let index = state.callbacks.partition_point(|old| old.hash <= hash);
                state.callbacks.insert(index, entry);
                None
            }
        };
        drop(replaced);
        Ok(true)
    }

    fn remove(&self, callback: &SpIBinder) -> Option<Arc<Registration>> {
        let mut state = self.state.lock().expect("RemoteCallbackList lock poisoned");
        state.callbacks.iter().position(|entry| &entry.binder == callback)
            .map(|index| state.callbacks.remove(index))
    }

    /// Removes the one registration for this Binder, irrespective of registration count.
    pub fn unregister(&self, callback: &SpIBinder) -> binder::Result<bool> {
        let _monitor = self.monitor.enter();
        if let Some(registration) = self.remove(callback) {
            registration.unlink()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Original getRegisteredCallbackCount: current membership, not an active broadcast's
    /// retained snapshot. UID-state validation reads this after dispatch; no broadcast is begun.
    pub fn registered_callback_count(&self) -> usize {
        let _monitor = self.monitor.enter();
        let state = self.state.lock().expect("RemoteCallbackList lock poisoned");
        if state.killed { 0 } else { state.callbacks.len() }
    }

    /// Permanently rejects new registrations and unlinks the current callbacks. An already
    /// acquired broadcast snapshot remains alive until its consumer finishes it.
    pub fn kill(&self) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        let count = self.state.lock().expect("RemoteCallbackList lock poisoned").callbacks.len();
        for index in (0..count).rev() {
            let registration = self.state.lock().expect("RemoteCallbackList lock poisoned")
                .callbacks[index].clone();
            registration.unlink()?;
        }
        let removed = {
            let mut state = self.state.lock().expect("RemoteCallbackList lock poisoned");
            let removed = std::mem::take(&mut state.callbacks);
            state.killed = true;
            removed
        };
        drop(removed);
        Ok(())
    }

    /// Acquires the current Binder snapshot without retaining the membership lock during calls.
    /// API-34 rejects nested nonempty broadcasts but permits beginning over an empty broadcast.
    pub fn begin_broadcast(self: &Arc<Self>) -> Result<CallbackSnapshot, String> {
        self.begin(true).map_err(|failure| failure.to_string())
    }

    /// Same finally-owned broadcast, retaining the original state-check facts for typed callers.
    pub fn begin_broadcast_typed(self: &Arc<Self>) -> Result<CallbackSnapshot, BroadcastFailure> {
        self.begin(true)
    }

    /// Original explicit beginBroadcast/finishBroadcast without a surrounding finally.
    /// Dropping this snapshot on an unchecked callback failure leaves the original active
    /// broadcast and its references intact, until finishBroadcast or list destruction.
    pub fn begin_broadcast_explicit(self: &Arc<Self>) -> Result<CallbackSnapshot, String> {
        self.begin_broadcast_explicit_typed().map_err(|failure| failure.to_string())
    }

    /// Same explicit broadcast and same retained snapshot, with original state-check facts.
    /// An unchecked callback escape still leaves this list's active broadcast intact.
    pub fn begin_broadcast_explicit_typed(self: &Arc<Self>)
        -> Result<CallbackSnapshot, BroadcastFailure> {
        self.begin(false)
    }

    fn begin(self: &Arc<Self>, finish_on_drop: bool)
        -> Result<CallbackSnapshot, BroadcastFailure> {
        let _monitor = self.monitor.enter();
        let mut state = self
            .state
            .lock()
            .map_err(|_| BroadcastFailure::LockPoisoned)?;
        if state.broadcast_count.map_or(false, |count| count > 0) {
            return Err(BroadcastFailure::AlreadyBroadcasting);
        }
        let callbacks = state.callbacks.iter().map(|entry| entry.binder.clone()).collect::<Vec<_>>();
        let cookies = state.callbacks.iter().map(|entry| entry.cookie.clone()).collect();
        state.broadcast_count = Some(callbacks.len());
        let active = Arc::new(Broadcast { callbacks, cookies });
        let previous = state.active.replace(active.clone());
        drop(state);
        drop(previous);
        Ok(CallbackSnapshot {
            list: self.clone(),
            active,
            finished: false,
            finish_on_drop,
        })
    }

    /// Original explicit finishBroadcast, also used by Java finally blocks enclosing begin.
    pub fn finish_broadcast(&self) -> Result<(), String> {
        self.finish_typed().map_err(|failure| failure.to_string())
    }

    fn finish_typed(&self) -> Result<(), BroadcastFailure> {
        let _monitor = self.monitor.enter();
        let mut state = self
            .state
            .lock()
            .map_err(|_| BroadcastFailure::LockPoisoned)?;
        state
            .broadcast_count
            .take()
            .ok_or(BroadcastFailure::NotBroadcasting)?;
        let active = state.active.take();
        drop(state);
        drop(active);
        Ok(())
    }
}

impl Drop for RemoteCallbackList {
    fn drop(&mut self) {
        // Native lifetime cleanup is not an explicit Java kill(): keep releasing the
        // remaining links if one unlink fails. Explicit kill above propagates immediately
        // and preserves mCallbacks/mKilled exactly at its original failure boundary.
        let state = self.state.get_mut().unwrap_or_else(|poison| poison.into_inner());
        for registration in state.callbacks.iter().rev() {
            if let Err(error) = registration.unlink() {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "RemoteCallbackList",
                    &format!("Callback list destruction could not unlink recipient: {error}"));
            }
        }
    }
}

/// Strong callback references for one active broadcast, including callbacks removed after begin.
pub struct CallbackSnapshot {
    list: Arc<RemoteCallbackList>,
    active: Arc<Broadcast>,
    finished: bool,
    finish_on_drop: bool,
}

impl CallbackSnapshot {
    /// Iterates the fixed membership selected at beginBroadcast.
    pub fn callbacks(&self) -> &[SpIBinder] {
        &self.active.callbacks
    }

    /// Original getBroadcastCookie for this snapshot, unaffected by later registration changes.
    pub fn cookie(&self, index: usize) -> Option<&(dyn Any + Send + Sync)> {
        self.active.cookies[index].as_deref()
    }

    /// Completes this broadcast and releases its retained Binder references.
    pub fn finish(mut self) -> Result<(), String> {
        self.finished = true;
        self.list.finish_broadcast()
    }

    /// Completes this same explicit broadcast without converting its failure facts to text.
    pub fn finish_typed(mut self) -> Result<(), BroadcastFailure> {
        self.finished = true;
        self.list.finish_typed()
    }
}

impl Drop for CallbackSnapshot {
    fn drop(&mut self) {
        if !self.finished && self.finish_on_drop {
            let _ = self.list.finish_broadcast();
        }
    }
}
