// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/SurfaceSyncGroup.java
// Copyright (C) 2022 The Android Open Source Project

//! Original SurfaceSyncGroup's local-binder path used by ViewRootImpl. Local
//! class facets call this same allocation directly; no Rust-to-Rust C callback
//! or remote WMS controller is introduced. Resident inner bindings are weak;
//! escaping timer messages separately root the same whole owners.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, ThreadState, unstable_api::AsNative};
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, Handler, ObjectToken};
use crate::native_handler_runtime_owner::{HandlerError, MessageOptions, TypedEventDispatcher};
use crate::native_handler_thread_internal::HandlerThread;
use native_monitor_client::Monitor;
use crate::native_surface_control_client::Transaction;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard, Weak, atomic::{AtomicI32, Ordering}};

const TRACE_VIEW: u64 = 1 << 3;
static COUNTER: AtomicI32 = AtomicI32::new(0);
static CLASS: OnceCell<Class> = OnceCell::new();

struct Class {
    timeout_millis: i32,
    handler_thread_lock: Monitor,
    handler_thread: Mutex<Option<Arc<HandlerThread>>>,
}
fn class() -> Result<&'static Class, CallbackFailure> {
    CLASS.get_or_try_init(|| {
        let multiplier = native_build_time::hw_timeout_multiplier().map_err(CallbackFailure::new)?;
        Ok(Class { timeout_millis: 1000i32.wrapping_mul(multiplier),
            handler_thread_lock: Monitor::new(), handler_thread: Mutex::new(None) })
    })
}
fn lock<T>(storage: &Mutex<T>) -> MutexGuard<'_, T> {
    storage.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn append(mut prefix: Vec<u16>, suffix: &[u16]) -> Vec<u16> {
    prefix.extend_from_slice(suffix); prefix
}
fn log(priority: i32, message: &[u16]) {
    let _written = native_log_println::println(priority, &units("SurfaceSyncGroup"), message);
}
fn enqueue_result(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original ignored post boolean
        Err(HandlerError::CallbackFailed(error)) => Err(unsafe {
            CallbackFailure::from_owned_handle(error.into_owned_runtime_handle()) }),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

/// Same Transaction object, including its wrapper maps and mature libgui owner.
pub type TransactionReference = Arc<Mutex<Transaction>>;

/// Original nullable Consumer<Transaction>. A resident enclosing-object
/// binding is weak; source_roots supplies its original outward lifetime.
pub trait TransactionReadyConsumer: Send + Sync {
    /// Delivers the original nullable transaction to this same consumer.
    ///
    /// # Safety
    /// The caller retains the concrete consumer and its whole enclosing/code sources
    /// until invocation and failure release return, obeying its original thread contract.
    /// No added field-storage guard may cross the possibly reentrant call.
    unsafe fn accept(&self, transaction: Option<TransactionReference>) -> Result<(), CallbackFailure>;
    /// Acquires actual outward owner/code leases; stateless resident consumers need none.
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure>;
}
/// Original mAddedToSyncListener Runnable, not a generic callback bus.
pub trait AddedToSyncListener: Send + Sync {
    /// Runs the original added-to-parent notification on its actual calling thread.
    ///
    /// # Safety
    /// Same listener and whole enclosing/code sources survive callback and error release.
    /// The caller follows the original thread contract and holds no added storage guard.
    unsafe fn run(&self) -> Result<(), CallbackFailure>;
    /// Roots the same concrete consumer for an outward callback or queued notification.
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure>;
}

/// Original Runnable and Executor pair used by addSyncCompleteCallback.
/// Concrete bindings belong to their original enclosing consumer; SSG holds
/// no replacement executor, queue, or completion authority.
pub trait SyncCompleteRunnable: Send + Sync {
    /// Executes this same original completion Runnable, not a new completion authority.
    ///
    /// # Safety
    /// Preserve this binding and all original owner/code roots through callback and
    /// failure release, on its original execution thread without a storage guard.
    unsafe fn run(&self) -> Result<(), CallbackFailure>;
    /// Returns original whole sources retained for actual outward execution.
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure>;
}
/// The original executor paired with its same completion Runnable.
pub trait SyncCompleteExecutor: Send + Sync {
    /// Sends or executes the original Runnable according to this concrete executor.
    ///
    /// # Safety
    /// Executor, Runnable and their original owner/code roots remain live through
    /// execution, rejection/error, and every queued cancellation/recycle path.
    /// Follow both bindings' thread contracts; no added storage guard spans this call.
    unsafe fn execute(&self, runnable: &Arc<dyn SyncCompleteRunnable>) -> Result<(), CallbackFailure>;
    /// Acquires the same executor's outward whole-owner/code leases.
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure>;
}
#[derive(Clone)]
struct SyncCompletePair {
    hash: i32,
    executor: Arc<dyn SyncCompleteExecutor>,
    runnable: Arc<dyn SyncCompleteRunnable>,
}

/// One original local SurfaceSyncGroup, with its own monitor, transaction and pending set.
pub struct SurfaceSyncGroup {
    monitor: Monitor,
    name: Vec<u16>,
    track_name: Vec<u16>,
    transaction: TransactionReference,
    token: SpIBinder,
    object_token: ObjectToken,
    state: Mutex<State>,
}
struct State {
    sync_complete_callbacks: Vec<SyncCompletePair>,
    pending: Vec<Arc<TransactionReadyCallback>>,
    sync_ready: bool,
    finished: bool,
    consumer: Arc<dyn TransactionReadyConsumer>,
    parent: Option<Arc<SurfaceSyncGroup>>,
    added_listener: Option<Arc<dyn AddedToSyncListener>>,
    handler: Option<Handler>,
    timeout_added: bool,
    timeout_disabled: bool,
}

struct ApplyTransaction;
impl TransactionReadyConsumer for ApplyTransaction {
    unsafe fn accept(&self, transaction: Option<TransactionReference>) -> Result<(), CallbackFailure> {
        if let Some(transaction) = transaction { lock(&transaction).apply(); }
        Ok(())
    }
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure> { Ok(Vec::new()) }
}
struct InitialConsumer {
    group: Weak<SurfaceSyncGroup>,
    supplied: Arc<dyn TransactionReadyConsumer>,
}
impl TransactionReadyConsumer for InitialConsumer {
    unsafe fn accept(&self, transaction: Option<TransactionReference>) -> Result<(), CallbackFailure> {
        let group = self.group.upgrade().expect("active callback retains same SSG");
        group.instant(|| {
            let name = match &transaction {
                Some(transaction) => format!("Final TransactionCallback with android.view.SurfaceControl$Transaction@{:x}",
                    Arc::as_ptr(transaction) as usize as u32),
                None => "Final TransactionCallback with null".to_owned(),
            };
            units(&name)
        });
        native_trace_client::async_trace_for_track_end_utf16(TRACE_VIEW,
            Some(&group.track_name), group.hash_code());
        self.supplied.accept(transaction)?;
        let _original_lock = group.monitor.enter();
        // Actual local Binder branch leaves the WMS completed-listener null.
        group.invoke_sync_complete_callbacks()
    }
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure> { self.supplied.source_roots() }
}

impl SurfaceSyncGroup {
    /// Constructs the original group with its genuine apply-transaction consumer.
    pub fn new(name: &[u16]) -> Result<Arc<Self>, CallbackFailure> {
        Self::with_consumer(name, Arc::new(ApplyTransaction))
    }
    /// Constructs this same group with the original supplied transaction consumer.
    /// Resident bindings stay inward; escaping execution obtains their real source roots.
    pub fn with_consumer(name: &[u16], supplied: Arc<dyn TransactionReadyConsumer>)
        -> Result<Arc<Self>, CallbackFailure> {
        class()?;
        // Original field initializer order: mLock, mPendingSyncs, real
        // sTransactionFactory.get(), then the local Stub and mToken.
        let monitor = Monitor::new();
        let pending = Vec::new();
        let transaction = Arc::new(Mutex::new(Transaction::new()));
        let token = native_framework_binder_client::new_binder_token().map_err(CallbackFailure::new)?;
        if COUNTER.load(Ordering::SeqCst) >= 100 { COUNTER.store(0, Ordering::SeqCst); }
        let count = COUNTER.fetch_add(1, Ordering::SeqCst);
        let actual_name = append(name.to_vec(), &units(&format!("#{count}")));
        let track_name = append(units("SurfaceSyncGroup "), name);
        let group = Arc::new_cyclic(|same| Self { monitor, name: actual_name, track_name,
            transaction, token, object_token: ObjectToken::new(),
            state: Mutex::new(State { sync_complete_callbacks: Vec::new(), pending, sync_ready: false, finished: false,
                consumer: Arc::new(InitialConsumer { group: same.clone(), supplied }),
                parent: None, added_listener: None, handler: None,
                timeout_added: false, timeout_disabled: false }) });
        group.trace_begin(|| group.name.as_slice());
        Ok(group)
    }
    /// Same immutable name, including the original class-counter suffix.
    pub fn name(&self) -> &[u16] { &self.name }
    /// Original ArraySet<Pair<Executor,Runnable>> for actual identity-only
    /// native lambda bindings. This preserves cached Pair hash order, live
    /// forEach reads and finished-before-add immediate execution.
    /// # Safety
    /// Concrete bindings and their code stay live on the original caller;
    /// callbacks may reenter the same original SSG monitor.
    pub unsafe fn add_sync_complete_callback(&self, executor: Arc<dyn SyncCompleteExecutor>,
        runnable: Arc<dyn SyncCompleteRunnable>) -> Result<(), CallbackFailure> {
        let _original_lock = self.monitor.enter();
        if lock(&self.state).finished { return executor.execute(&runnable); }
        let hash = (Arc::as_ptr(&executor).cast::<()>() as usize as u32
            ^ Arc::as_ptr(&runnable).cast::<()>() as usize as u32) as i32;
        let mut state = lock(&self.state);
        if state.sync_complete_callbacks.iter().any(|pair|
            std::ptr::eq(Arc::as_ptr(&pair.executor).cast::<()>(), Arc::as_ptr(&executor).cast::<()>())
                && std::ptr::eq(Arc::as_ptr(&pair.runnable).cast::<()>(), Arc::as_ptr(&runnable).cast::<()>())) { return Ok(()); }
        let index = state.sync_complete_callbacks.iter().position(|pair| pair.hash > hash)
            .unwrap_or(state.sync_complete_callbacks.len());
        state.sync_complete_callbacks.insert(index, SyncCompletePair { hash, executor, runnable });
        Ok(())
    }
    unsafe fn invoke_sync_complete_callbacks(&self) -> Result<(), CallbackFailure> {
        // Called with original mLock held. ArraySet.forEach reads its live size
        // each iteration; no short Rust storage guard spans executor/callback.
        let mut index = 0;
        while index < lock(&self.state).sync_complete_callbacks.len() {
            let pair = lock(&self.state).sync_complete_callbacks[index].clone();
            pair.executor.execute(&pair.runnable)?;
            index += 1;
        }
        Ok(())
    }
    fn hash_code(&self) -> i32 { self as *const Self as usize as u32 as i32 }
    fn trace_begin<T: AsRef<[u16]>>(&self, name: impl FnOnce() -> T) {
        if native_trace_client::is_tag_enabled(TRACE_VIEW) {
            native_trace_client::async_trace_for_track_begin_utf16(TRACE_VIEW,
                Some(&self.track_name), Some(name().as_ref()), self.hash_code());
        }
    }
    fn trace_end(&self) {
        if native_trace_client::is_tag_enabled(TRACE_VIEW) {
            native_trace_client::async_trace_for_track_end_utf16(TRACE_VIEW,
                Some(&self.track_name), self.hash_code());
        }
    }
    fn instant(&self, name: impl FnOnce() -> Vec<u16>) {
        if native_trace_client::is_tag_enabled(TRACE_VIEW) {
            native_trace_client::instant_for_track_utf16(TRACE_VIEW, Some(&self.track_name), Some(&name()));
        }
    }

    /// Replaces the original added-to-parent listener under this group's monitor.
    pub fn set_added_to_sync_listener(&self, listener: Option<Arc<dyn AddedToSyncListener>>) {
        let _original_lock = self.monitor.enter();
        let old = std::mem::replace(&mut lock(&self.state).added_listener, listener);
        drop(old);
    }

    /// The actual local ISurfaceSyncGroupImpl facet. The caller has already
    /// selected a same-process SSG, so no remote driver call or identity clear
    /// occurs. This is add(group, false, null) for the first Root producer.
    ///
    /// # Safety
    /// Both concrete groups and their original enclosing/code sources remain live
    /// through synchronous parent/child callbacks, failure and outward scheduling.
    /// Their consumer thread contracts apply; no added storage guard crosses the call.
    pub unsafe fn add_local(self: &Arc<Self>, child: &Arc<Self>, parent_merge: bool)
        -> Result<bool, CallbackFailure> {
        self.trace_begin(|| units(&format!("addToSync token={}", self.token.as_native() as usize as u32 as i32)));
        {
            let _original_lock = self.monitor.enter();
            if lock(&self.state).sync_ready {
                log(5, &append(units("Trying to add to sync when already marked as ready "), &self.name));
                self.trace_end();
                return Ok(false);
            }
        }
        // The original optional Runnable is null for this Root producer.
        self.trace_begin(|| append(units("addLocalSync="), &child.name));
        let callback = match self.create_transaction_ready_callback(parent_merge)? {
            Some(callback) => callback,
            None => { self.trace_end(); return Ok(false); }
        };
        child.set_transaction_callback_from_parent(self.clone(), callback)?;
        self.trace_end(); // addLocalSync
        self.trace_end(); // add (local branch)
        Ok(true)
    }

    unsafe fn create_transaction_ready_callback(self: &Arc<Self>, parent_merge: bool)
        -> Result<Option<Arc<TransactionReadyCallback>>, CallbackFailure> {
        let callback = Arc::new(TransactionReadyCallback { group: Arc::downgrade(self), parent_merge });
        {
            let _original_lock = self.monitor.enter();
            let count = {
                let mut state = lock(&self.state);
                if state.sync_ready {
                    drop(state);
                    let message = append(append(units("Sync "), &self.name),
                        &units(" was already marked as ready. No more SurfaceSyncGroups can be added."));
                    log(6, &message);
                    return Ok(None);
                }
                state.pending.push(callback.clone());
                state.pending.len()
            };
            self.instant(|| units(&format!("createTransactionReadyCallback mPendingSyncs={count} transactionReady={}",
                callback.hash_code())));
        }
        self.add_timeout()?;
        Ok(Some(callback))
    }

    unsafe fn set_transaction_callback_from_parent(self: &Arc<Self>, parent: Arc<Self>,
        callback: Arc<TransactionReadyCallback>) -> Result<(), CallbackFailure> {
        self.trace_begin(|| append(append(units("setTransactionCallbackFromParent "), &self.name),
            &units(&format!(" callback={}", callback.hash_code()))));
        self.add_timeout()?;
        let (finished, listener) = {
            let _original_lock = self.monitor.enter();
            let finished = lock(&self.state).finished;
            if finished { (true, None) } else {
                let previous_parent = lock(&self.state).parent.clone();
                if let Some(previous) = previous_parent {
                    if !Arc::ptr_eq(&previous, &parent) {
                        // Same local class facet; original addToSync's Boolean
                        // is ignored. Only RemoteException is swallowed by
                        // Java, and this local call has no remote transport.
                        let _added = parent.add_local(&previous, true)?;
                    }
                }
                let last = lock(&self.state).consumer.clone();
                let consumer: Arc<dyn TransactionReadyConsumer> = Arc::new(ParentConsumer {
                    group: Arc::downgrade(self), last, parent: parent.clone(), callback: callback.clone() });
                let mut state = lock(&self.state);
                state.parent = Some(parent.clone());
                state.consumer = consumer;
                (false, state.added_listener.clone())
            }
        };
        if finished { callback.on_transaction_ready(&parent, None)?; }
        else if let Some(listener) = listener { listener.run()?; }
        self.trace_end();
        Ok(())
    }

    /// Original merge into this group, or immediate apply after completion.
    ///
    /// # Safety
    /// The same group, transaction and original consumer/code sources remain rooted
    /// through merge/apply and any synchronous native callback or error release.
    /// Respect original transaction serialization and consumer thread contracts.
    pub unsafe fn add_transaction(&self, transaction: &TransactionReference) -> Result<(), CallbackFailure> {
        let _original_lock = self.monitor.enter();
        if lock(&self.state).finished {
            let message = append(append(units("Adding transaction to a completed SurfaceSyncGroup("), &self.name),
                &units("). Applying immediately"));
            log(5, &message);
            lock(transaction).apply();
        } else {
            lock(&self.transaction).merge(&mut lock(transaction));
        }
        Ok(())
    }

    /// Commits original local readiness and runs completion only when no children remain.
    ///
    /// # Safety
    /// Hold the same group's whole consumer/code roots through completion, reentry,
    /// errors and cancellation release, obeying their actual execution-thread contracts.
    /// No added field-storage guard may span a consumer or executor call.
    pub unsafe fn mark_sync_ready(&self) -> Result<(), CallbackFailure> {
        self.instant(|| units("markSyncReady"));
        let _original_lock = self.monitor.enter();
        // The actual local add branch leaves mHasWMSync false.
        lock(&self.state).sync_ready = true;
        self.check_if_sync_is_complete()
    }
    unsafe fn check_if_sync_is_complete(&self) -> Result<(), CallbackFailure> {
        if lock(&self.state).finished { lock(&self.transaction).apply(); return Ok(()); }
        let (ready, count) = {
            let state = lock(&self.state); (state.sync_ready, state.pending.len())
        };
        self.instant(|| units(&format!("checkIfSyncIsComplete mSyncReady={ready} mPendingSyncs={count}")));
        if !ready || count != 0 { return Ok(()); }
        let consumer = lock(&self.state).consumer.clone();
        consumer.accept(Some(self.transaction.clone()))?;
        // Original commits only after the consumer returns normally.
        let handler = {
            let mut state = lock(&self.state);
            state.finished = true;
            if state.timeout_added { state.handler.clone() } else { None }
        };
        if let Some(handler) = handler {
            handler.remove_callbacks_and_messages(Some(self.object_token)).map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
    /// Original per-group timeout enablement, same token cancellation and Timer Handler.
    ///
    /// # Safety
    /// Whole original consumer/code sources survive any newly escaping timeout and
    /// callback through queue rejection, cancellation/recycle, dispatch and error release.
    /// Each concrete callback retains its original execution-thread requirements.
    pub unsafe fn toggle_timeout(self: &Arc<Self>, enable: bool) -> Result<(), CallbackFailure> {
        let _original_lock = self.monitor.enter();
        let (added, handler) = {
            let mut state = lock(&self.state);
            state.timeout_disabled = !enable;
            (state.timeout_added, state.handler.clone())
        };
        if added && !enable {
            handler.expect("timeout has actual Handler").remove_callbacks_and_messages(Some(self.object_token))
                .map_err(CallbackFailure::new)?;
            lock(&self.state).timeout_added = false;
        } else if !added && enable { self.add_timeout()?; }
        Ok(())
    }

    unsafe fn add_timeout(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let class = class()?;
        let looper = {
            let _class_lock = class.handler_thread_lock.enter();
            let mut thread = lock(&class.handler_thread).clone();
            if thread.is_none() {
                let created = Arc::new(HandlerThread::construct("SurfaceSyncGroupTimer", 0)
                    .map_err(native_handler_runtime::callback_failure_from_io)?);
                *lock(&class.handler_thread) = Some(created.clone());
                thread = Some(created.clone());
                // Field remains assigned on start failure, matching Java.
                created.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
            }
            thread.expect("original assigned HandlerThread").looper_queue()
        };
        let handler = {
            let _original_lock = self.monitor.enter();
            let (added, disabled) = {
                let state = lock(&self.state); (state.timeout_added, state.timeout_disabled)
            };
            if added || disabled || looper.is_none() { return Ok(()); }
            if lock(&self.state).handler.is_none() {
                let handler = Handler::new_on_queue(looper.as_ref())?;
                lock(&self.state).handler = Some(handler);
            }
            let mut state = lock(&self.state);
            state.timeout_added = true;
            state.handler.clone().expect("actual per-group Handler")
        };
        let source = self.timer_source()?;
        let handler = crate::native_handler_runtime_owner::handler_from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(
                handler.into_owned_native_handle(), source.clone()));
        enqueue_result(handler.typed(Arc::new(Timeout)).send_delayed(self.clone(),
            i64::from(class.timeout_millis).max(0) as u64,
            MessageOptions { object_token: Some(crate::native_handler_runtime_owner::ObjectToken::from_raw(self.object_token.as_raw())),
                callback_token: Some(crate::native_handler_runtime_owner::CallbackToken::new()),
                ..MessageOptions::default() }))
    }

    /// Acquires the same concrete sources only for an actual outward callback
    /// or timer lease. Resident callback fields do not root their enclosing Root.
    pub fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure> {
        let (consumer, listener, callbacks) = {
            let state = lock(&self.state);
            (state.consumer.clone(), state.added_listener.clone(), state.sync_complete_callbacks.clone())
        };
        let mut roots = consumer.source_roots()?;
        if let Some(listener) = &listener { roots.extend(listener.source_roots()?); }
        for pair in &callbacks {
            roots.extend(pair.executor.source_roots()?);
            roots.extend(pair.runnable.source_roots()?);
        }
        Ok(roots)
    }
    fn timer_source(self: &Arc<Self>) -> Result<SourceLease, CallbackFailure> {
        struct TimerSource {
            // Destroy the SSG/callback fields while their supplying whole
            // owners/images are still rooted by the following references.
            _group: Arc<SurfaceSyncGroup>,
            _roots: Vec<SourceLease>,
        }
        let roots = self.source_roots()?;
        let source = Arc::new(TimerSource { _group: self.clone(), _roots: roots });
        Ok(SourceLease::Rust(source))
    }
}

struct TransactionReadyCallback {
    // Parent's pending table contains this same allocation. Its resident inward
    // reference is weak; ParentConsumer/outward timer roots retain that parent.
    group: Weak<SurfaceSyncGroup>,
    parent_merge: bool,
}
impl TransactionReadyCallback {
    fn hash_code(&self) -> i32 { self as *const Self as usize as u32 as i32 }
    unsafe fn on_transaction_ready(&self, parent: &Arc<SurfaceSyncGroup>,
        transaction: Option<TransactionReference>) -> Result<(), CallbackFailure> {
        let group = self.group.upgrade().expect("outward callback retains original parent SSG");
        assert!(Arc::ptr_eq(&group, parent));
        let _original_lock = group.monitor.enter();
        if let Some(transaction) = transaction {
            lock(&transaction).sanitize(ThreadState::get_calling_pid(), ThreadState::get_calling_uid() as i32);
            if self.parent_merge { lock(&transaction).merge(&mut lock(&group.transaction)); }
            lock(&group.transaction).merge(&mut lock(&transaction));
        }
        let removed = {
            let mut state = lock(&group.state);
            state.pending.iter().position(|callback| std::ptr::eq(callback.as_ref(), self))
                .map(|index| state.pending.remove(index))
        };
        drop(removed);
        group.instant(|| units(&format!("onTransactionReady callback={}", self.hash_code())));
        group.check_if_sync_is_complete()
    }
}
struct ParentConsumer {
    group: Weak<SurfaceSyncGroup>,
    last: Arc<dyn TransactionReadyConsumer>,
    parent: Arc<SurfaceSyncGroup>,
    callback: Arc<TransactionReadyCallback>,
}
impl TransactionReadyConsumer for ParentConsumer {
    unsafe fn accept(&self, transaction: Option<TransactionReference>) -> Result<(), CallbackFailure> {
        let group = self.group.upgrade().expect("active same child SSG");
        group.trace_begin(|| units(&format!("Invoke transactionReadyCallback={}", self.callback.hash_code())));
        self.last.accept(None)?;
        // Direct local callback: no RemoteException catch path, transport,
        // identity change, or nullable transaction reconstruction.
        self.callback.on_transaction_ready(&self.parent, transaction)?;
        group.trace_end();
        Ok(())
    }
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure> {
        let mut roots = self.last.source_roots()?;
        roots.extend(self.parent.source_roots()?);
        Ok(roots)
    }
}
struct Timeout;
impl TypedEventDispatcher<Arc<SurfaceSyncGroup>> for Timeout {
    fn dispatch(&self, _: Arc<SurfaceSyncGroup>) { unreachable!("fallible SSG timeout dispatch"); }
    fn try_dispatch(&self, group: Arc<SurfaceSyncGroup>) -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        (|| {
        let timeout = class()?.timeout_millis;
        let name = append(append(units(&format!("Failed to receive transaction ready in {timeout}ms. Marking SurfaceSyncGroup(")),
            &group.name), &units(") as ready"));
        log(6, &name);
        let retired = {
            let _original_lock = group.monitor.enter();
            std::mem::take(&mut lock(&group.state).pending)
        };
        drop(retired);
        unsafe { group.mark_sync_ready() }
        })().map_err(|failure: CallbackFailure| unsafe {
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(failure.into_owned_handle()) })
    }
}
