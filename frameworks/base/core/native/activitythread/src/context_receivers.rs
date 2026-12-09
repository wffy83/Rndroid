// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! LoadedApk.mReceivers for the registered-receiver path. Not an ActivityThread token table.

use super::{ContextResources, NativeApplicationContext, OuterContext};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use binder::SpIBinder;
use native_handler_runtime::Handler;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, Weak};

/// Identity of one BroadcastReceiver object, retained by all of its registration callers.
/// It is neither a Binder identity nor a callback/vtable address.
#[derive(Clone)]
pub struct ReceiverIdentity(Arc<ReceiverIdentityValue>);
struct ReceiverIdentityValue { hash_code: i32 }
impl Default for ReceiverIdentity {
    fn default() -> Self {
        extern "C" { fn arc4random() -> u32; }
        // Identity hash is assigned once to this receiver object, not to any Context-specific
        // dispatcher or re-registration. The receiver's existing Arc remains the identity key.
        let hash_code = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
        Self(Arc::new(ReceiverIdentityValue { hash_code }))
    }
}
impl ReceiverIdentity {
    fn same(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    pub fn identity_hash_code(&self) -> i32 { self.0.hash_code }
}

/// The original ReceiverDispatcher instance; implemented by ActivityThread's delivery code.
pub trait LoadedApkReceiverDispatcher: Send + Sync {
    fn as_binder(&self) -> SpIBinder;
    fn set_forgotten(&self, forgotten: bool);
    fn outer_reference(&self) -> Reference;
    /// Borrows this same dispatcher for its declaring Runtime's checked projection.
    /// ContextImpl does not depend on the Runtime's concrete receiver class.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Reports the original IntentReceiverLeaked with this registration location.
    /// The allocating dispatcher supplies its own same-object class/readout.
    fn report_registration_leak(&self, who: &[u16], what: &str, strict_mode: bool)
        -> Result<(), CallbackFailure>;
}

// ContextImpl clones retain this exact Resources-reference slot. An assigned outer uses
// the original Application handle or Activity allocation; the Record roots that same
// snapshot. Do not use LoadedApk, package or transient Reference-facade addresses as keys.
struct ContextIdentity {
    outer: Option<OuterContext>,
    resources: Arc<Mutex<Option<ContextResources>>>,
}
impl ContextIdentity {
    fn new(context: &NativeApplicationContext) -> Self {
        Self { outer: super::lock_unpoisoned(&context.outer_context).clone(),
            resources: context.system_resources.clone() }
    }
    fn same(&self, other: &Self) -> bool {
        match (&self.outer, &other.outer) {
            (Some(OuterContext::Application(a)), Some(OuterContext::Application(b))) =>
                a.as_owner_handle() == b.as_owner_handle(),
            (Some(OuterContext::Activity(a)), Some(OuterContext::Activity(b))) =>
                std::ptr::eq(a.as_ptr().cast::<()>(), b.as_ptr().cast::<()>()),
            (Some(OuterContext::Service(a)), Some(OuterContext::Service(b))) =>
                std::ptr::eq(a.as_ptr().cast::<()>(), b.as_ptr().cast::<()>()),
            (None, None) => Arc::ptr_eq(&self.resources, &other.resources),
            _ => false,
        }
    }
}

struct Receiver {
    identity: ReceiverIdentity,
    handler: Handler,
    dispatcher: Arc<dyn LoadedApkReceiverDispatcher>,
}
struct ContextReceivers { context: ContextIdentity, receivers: Vec<Receiver> }

#[derive(Default)]
pub(super) struct LoadedApkReceivers {
    monitor: ReentrantMutex<()>,
    state: Mutex<Vec<ContextReceivers>>,
    // Only native retirement metadata for the existing LoadedApk graph. Derived
    // Contexts have distinct caches but share this actual LoadedApk receiver owner.
    // No weak edge is consulted for listener lookup, Android dispatch or removal.
    account_managers: Mutex<Vec<Weak<crate::native_account_client::AccountManager>>>,
}
impl LoadedApkReceivers {
    pub(super) fn account_manager_created(&self, manager: &Arc<crate::native_account_client::AccountManager>) {
        let mut edges = super::lock_unpoisoned(&self.account_managers);
        // Only expired native weak bookkeeping is pruned. This does not decide
        // Android liveness, and cannot release a callback target under this loan.
        edges.retain(|edge| edge.strong_count() != 0);
        edges.push(Arc::downgrade(manager));
    }
    fn remove_context(&self, context: &NativeApplicationContext,
        mut cleanup: impl FnMut(&Arc<dyn LoadedApkReceiverDispatcher>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let identity = ContextIdentity::new(context);
        // Original remove is a prefix commit, even when a later log, penalty or
        // unregister fails. No Rust data lock spans any of those callbacks.
        let removed = {
            let mut state = super::lock_unpoisoned(&self.state);
            state.iter().position(|row| row.context.same(&identity)).map(|index| state.remove(index))
        };
        if let Some(row) = removed {
            for receiver in &row.receivers { cleanup(&receiver.dispatcher)?; }
        }
        // Debug mUnregisteredReceivers has no admitted writer in this owner.
        Ok(())
    }

    fn release_inward_graph(&self) {
        let retired = {
            let _monitor = self.monitor.lock();
            std::mem::take(&mut *super::lock_unpoisoned(&self.state))
        };
        let managers = std::mem::take(&mut *super::lock_unpoisoned(&self.account_managers));
        // Do not invert mAccountsUpdatedListeners -> mReceivers at native owner
        // exit. Whole retired dispatchers/Contexts remain rooted, but neither the
        // original receiver monitor nor an extra field lock spans callback release.
        for manager in managers {
            if let Some(manager) = manager.upgrade() { manager.release_inward_listener_graph(); }
        }
        // This is only the final native process-owner graph retirement, not an
        // Android cleanup/unregister or failure rollback. Escaped queued Args
        // retain their independent dispatcher/Context/component allocations.
        drop(retired);
    }
    pub(super) fn remove_empty_context_for_cleanup(&self,
        context: &NativeApplicationContext) -> Result<(), String> {
        let _monitor = self.monitor.lock();
        let identity = ContextIdentity::new(context);
        let mut state = super::lock_unpoisoned(&self.state);
        if let Some(index) = state.iter().position(|row| row.context.same(&identity)) {
            if !state[index].receivers.is_empty() {
                return Err("LoadedApk.removeContextRegistrations receiver unregister/StrictMode branch is unfinished".into());
            }
            state.remove(index);
        }
        Ok(())
    }
    fn get(&self, owner: &NativeApplicationContext, context: ContextIdentity,
        identity: &ReceiverIdentity, handler: &Handler,
        create: impl FnOnce(Reference) -> Result<Arc<dyn LoadedApkReceiverDispatcher>, CallbackFailure>)
        -> Result<Arc<dyn LoadedApkReceiverDispatcher>, CallbackFailure> {
        let _monitor = self.monitor.lock();
        let existing = {
            let state = super::lock_unpoisoned(&self.state);
            state.iter().find(|row| row.context.same(&context))
                .and_then(|row| row.receivers.iter().find(|entry| entry.identity.same(identity)))
                .map(|entry| (entry.handler.clone(), entry.dispatcher.clone()))
        };
        let dispatcher = if let Some((previous_handler, dispatcher)) = existing {
            if !previous_handler.is_same_handler(handler) {
                // This old Native error carrier still lacks the full IllegalStateException
                // producer/message. It is not successful validation or Native-verified behavior.
                return Err(super::context_broadcasts::context_failure(
                    "Receiver registered with differing handler".to_owned()));
            }
            dispatcher
        } else {
            // The original monitor spans construction; the extra Rust data lock must not.
            // Root the exact snapshot used as the map key; no field guard spans retaining
            // the original component. Each queued Args later retains this same Record.
            let outer = owner.reference_for_outer(context.outer.clone())?;
            let dispatcher = create(outer)?;
            let entry = Receiver { identity: identity.clone(), handler: handler.clone(),
                dispatcher: dispatcher.clone() };
            let mut state = super::lock_unpoisoned(&self.state);
            if let Some(row) = state.iter_mut().find(|row| row.context.same(&context)) {
                row.receivers.push(entry);
            } else {
                state.push(ContextReceivers { context, receivers: vec![entry] });
            }
            dispatcher
        };
        dispatcher.set_forgotten(false);
        Ok(dispatcher)
    }

    fn lookup(&self, context: ContextIdentity, identity: &ReceiverIdentity) -> Option<SpIBinder> {
        let _monitor = self.monitor.lock();
        let dispatcher = {
            let state = super::lock_unpoisoned(&self.state);
            state.iter().find(|row| row.context.same(&context))
                .and_then(|row| row.receivers.iter().find(|entry| entry.identity.same(identity)))
                .map(|entry| entry.dispatcher.clone())
        };
        dispatcher.map(|dispatcher| dispatcher.as_binder())
    }

    fn forget(&self, context: ContextIdentity, identity: &ReceiverIdentity) -> Option<SpIBinder> {
        let _monitor = self.monitor.lock();
        let (removed, empty) = {
            let mut state = super::lock_unpoisoned(&self.state);
            let row = state.iter().position(|row| row.context.same(&context))?;
            let entry = state[row].receivers.iter().position(|entry| entry.identity.same(identity))?;
            let removed = state[row].receivers.remove(entry);
            let empty = if state[row].receivers.is_empty() { Some(state.remove(row)) } else { None };
            (removed, empty)
        };
        removed.dispatcher.set_forgotten(true);
        let binder = removed.dispatcher.as_binder();
        // Queued Args independently keep their dispatcher. Release map references outside
        // the extra Rust data lock, while preserving the original mReceivers monitor.
        drop(removed);
        drop(empty);
        Some(binder)
    }
}

impl NativeApplicationContext {
    pub(super) fn account_manager_created(&self, manager: &Arc<crate::native_account_client::AccountManager>) {
        self.inner.receivers.account_manager_created(manager);
    }
    pub fn remove_receiver_registrations(&self,
        cleanup: impl FnMut(&Arc<dyn LoadedApkReceiverDispatcher>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.inner.receivers.remove_context(self, cleanup)
    }

    /// Fold LoadedApk's internal object cycle at the last ActivityThread owner
    /// release. Does not unregister or modify a live externally-owned process.
    pub fn release_inward_receiver_graph(&self) {
        // Native-only process-owner retirement. Strong listener objects are not
        // weakened during Android registration; final AT exit cuts this inward
        // cache/listener/Provider/Context graph before releasing LoadedApk records.
        self.services.release_account_listener_graph();
        self.inner.receivers.release_inward_graph();
        self.inner.service_bindings.release_inward_graph();
    }
    pub fn receiver_dispatcher(&self, identity: &ReceiverIdentity, handler: &Handler,
        create: impl FnOnce(Reference) -> Result<Arc<dyn LoadedApkReceiverDispatcher>, CallbackFailure>)
        -> Result<Arc<dyn LoadedApkReceiverDispatcher>, CallbackFailure> {
        self.inner.receivers.get(self, ContextIdentity::new(self), identity, handler, create)
    }
    pub fn lookup_receiver_dispatcher(&self, identity: &ReceiverIdentity) -> Option<SpIBinder> {
        self.inner.receivers.lookup(ContextIdentity::new(self), identity)
    }
    pub fn forget_receiver_dispatcher(&self, identity: &ReceiverIdentity) -> Option<SpIBinder> {
        self.inner.receivers.forget(ContextIdentity::new(self), identity)
    }
    /// LoadedApk.forgetReceiverDispatcher evaluates the miss expression under its
    /// original reentrant mReceivers monitor. No additional Rust state guard spans
    /// a virtual receiver.toString callback or release.
    pub fn forget_receiver_dispatcher_or_error(&self, identity: &ReceiverIdentity,
        on_miss: impl FnOnce() -> CallbackFailure) -> Result<SpIBinder, CallbackFailure> {
        let _monitor = self.inner.receivers.monitor.lock();
        self.inner.receivers.forget(ContextIdentity::new(self), identity).ok_or_else(on_miss)
    }
}
