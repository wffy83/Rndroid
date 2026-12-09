// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/SyncTransactionQueue.java
// Copyright (C) 2020 The Android Open Source Project

//! Original serial SyncTransactionQueue, paired with its actual initial split WCT producer.
use crate::{handler_executor::{HandlerExecutor, Runnable}, transaction_pool::TransactionPool};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_surface_control_sdk::Transaction;
use native_transition_player_sdk::{TransactionCallback, TransactionCallbackDeclaration, WindowOrganizer};
use std::{ffi::c_void, sync::{Arc, Mutex, Weak, atomic::{AtomicI32, Ordering}}};
const TAG: &str = "SyncTransactionQueue";
/// Original TransactionRunnable, not another transaction owner.
pub trait TransactionRunnable: Send + Sync {
    /// Same acquired/replied transaction, preserving the original owned failure.
    fn run_with_transaction(&self, transaction: &Transaction) -> Result<(), CallbackFailure>;
    /// A nonstatic inner runnable can keep its resident edge inward while its
    /// actual in-flight callback retains this separate same-enclosing-object lease.
    fn escaping_root(&self) -> Result<Option<SharedReference>, CallbackFailure> { Ok(None) }
}
impl<F> TransactionRunnable for F where F: Fn(&Transaction) -> Result<(), CallbackFailure> + Send + Sync {
    fn run_with_transaction(&self, transaction: &Transaction) -> Result<(), CallbackFailure> { self(transaction) }
}
struct Pending { runnable: Arc<dyn TransactionRunnable> }
struct Fields {
    queue: Vec<Arc<SyncCallback>>,
    in_flight: Option<Arc<SyncCallback>>,
    runnables: Vec<Pending>,
}
// This is the same callback's escaping facet, retained ONLY by the native
// callback carrier/accepted Handler messages. The resident callback caches it
// weakly, so Queue -> callback -> source never forms an Application/root ring.
struct CallbackRoots {
    _queue: Arc<SyncTransactionQueue>,
    _callback: Arc<SyncCallback>,
    runnable_roots: Mutex<Vec<Option<SharedReference>>>,
}
impl CallbackRoots {
    fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(), retain_roots, release_roots) }
    }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_roots(data: *const c_void) { Arc::increment_strong_count(data.cast::<CallbackRoots>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_roots(data: *const c_void) { drop(Arc::from_raw(data.cast::<CallbackRoots>())); }
struct CallbackBody { callback: Weak<SyncCallback> }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_body(data: *const c_void) { Arc::increment_strong_count(data.cast::<CallbackBody>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_body(data: *const c_void) { drop(Arc::from_raw(data.cast::<CallbackBody>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn callback_root(data: *const c_void, output: *mut Reference) -> *mut c_void {
    finished((|| {
        let callback = (*data.cast::<CallbackBody>()).callback.upgrade().ok_or_else(retired)?;
        output.write(callback.roots()?.as_reference()); Ok(())
    })())
}
// API: M:android.window.WindowContainerTransactionCallback#onTransactionReady(int,android.view.SurfaceControl.Transaction)
unsafe extern "C" fn callback_ready(data: *const c_void, id: i32, transaction: *const Reference) -> *mut c_void {
    finished((|| {
        let callback = (*data.cast::<CallbackBody>()).callback.upgrade().ok_or_else(retired)?;
        callback.on_ready(id, transaction.as_ref().map(|transaction| Transaction::from_reference(transaction)))
    })())
}
struct SyncCallback {
    self_reference: Weak<SyncCallback>,
    queue: Weak<SyncTransactionQueue>,
    id: AtomicI32,
    wct: WindowContainerTransaction,
    interface: Mutex<Option<TransactionCallback>>,
    roots: Mutex<Weak<CallbackRoots>>,
}
impl SyncCallback {
    fn new(queue: &Arc<SyncTransactionQueue>, wct: WindowContainerTransaction)
        -> Result<Arc<Self>, CallbackFailure> {
        let callback = Arc::new_cyclic(|self_reference: &Weak<Self>| Self {
            self_reference: self_reference.clone(), queue: Arc::downgrade(queue),
            id: AtomicI32::new(-1), wct, interface: Mutex::new(None), roots: Mutex::new(Weak::new()),
        });
        let body = Arc::new(CallbackBody { callback: Arc::downgrade(&callback) });
        let declaration = TransactionCallbackDeclaration {
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(body).cast(), retain_body, release_body)) },
            root: callback_root, ready: callback_ready,
        };
        let interface = TransactionCallback::new(&declaration, &queue.source)?;
        *callback.interface.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(interface);
        Ok(callback)
    }
    fn roots(&self) -> Result<Arc<CallbackRoots>, CallbackFailure> {
        let mut roots = self.roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(roots) = roots.upgrade() { return Ok(roots); }
        let queue = self.queue.upgrade().ok_or_else(retired)?;
        let callback = self.self_reference.upgrade().ok_or_else(retired)?;
        let result = Arc::new(CallbackRoots { _queue: queue, _callback: callback,
            runnable_roots: Mutex::new(Vec::new()) });
        *roots = Arc::downgrade(&result);
        Ok(result)
    }
    fn send(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let queue = self.queue.upgrade().ok_or_else(retired)?;
        // Caller already holds the original mQueue reentrant monitor.
        let in_flight = queue.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_flight.clone();
        if let Some(in_flight) = in_flight {
            if Arc::ptr_eq(&in_flight, self) { return Ok(()); }
            let mut message: Vec<u16> = format!("Sync Transactions must be serialized. In Flight: {} - ",
                in_flight.id.load(Ordering::SeqCst)).encode_utf16().collect();
            message.extend(in_flight.wct.object_to_string()?);
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        queue.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_flight = Some(self.clone());
        let interface = self.interface.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id = WindowOrganizer::new().apply_sync_transaction(Some(&self.wct), Some(&interface))?;
        self.id.store(id, Ordering::SeqCst);
        queue.executor.execute_delayed(queue.on_reply_timeout.clone(), 5300)
    }
    fn on_ready(self: &Arc<Self>, id: i32, transaction: Option<Transaction>) -> Result<(), CallbackFailure> {
        let queue = self.queue.upgrade().ok_or_else(retired)?;
        let callback = Arc::downgrade(self);
        let root = callback.clone();
        queue.executor.execute(Runnable::new_inward(move || {
            let callback = callback.upgrade().ok_or_else(retired)?;
            let queue = callback.queue.upgrade().ok_or_else(retired)?;
            queue.receive(&callback, id, transaction.as_ref())
        }, move || {
            let callback = root.upgrade().ok_or_else(retired)?;
            Ok(unsafe { SharedReference::from_owned(callback.roots()?.as_reference()) })
        }))
    }
}

/// Same original transaction pool, Shell executor and reentrant mQueue monitor.
pub struct SyncTransactionQueue {
    pool: Arc<TransactionPool>,
    executor: Arc<HandlerExecutor>,
    on_reply_timeout: Arc<Runnable>,
    monitor: Monitor,
    fields: Mutex<Fields>,
    source: SourceBinding,
}
impl SyncTransactionQueue {
    /// Original queue/runnable/timeout allocations; no WindowOrganizer or transaction is evaluated yet.
    pub fn new(pool: Arc<TransactionPool>, executor: Arc<HandlerExecutor>, source: SourceBinding) -> Arc<Self> {
        Arc::new_cyclic(|self_reference: &Weak<Self>| {
            let timeout = self_reference.clone();
            let root = self_reference.clone();
            Self { pool, executor,
                on_reply_timeout: Runnable::new_inward(move || {
                    timeout.upgrade().ok_or_else(retired)?.reply_timeout()
                }, move || {
                    let queue = root.upgrade().ok_or_else(retired)?;
                    let callback = queue.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .in_flight.clone().ok_or_else(retired)?;
                    Ok(unsafe { SharedReference::from_owned(callback.roots()?.as_reference()) })
                }),
                monitor: Monitor::new(),
                fields: Mutex::new(Fields { queue: Vec::new(), in_flight: None, runnables: Vec::new() }), source }
        })
    }
    /// Original nonempty transaction constructor before synchronized append/send.
    /// Admission and returned sync ID do not claim WMS submission completion.
    pub fn queue(self: &Arc<Self>, wct: &WindowContainerTransaction) -> Result<(), CallbackFailure> {
        if wct.is_empty()? { return Ok(()); }
        let callback = SyncCallback::new(self, wct.clone())?;
        let _monitor = self.monitor.enter();
        let first = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.queue.push(callback.clone()); fields.queue.len() == 1
        };
        if first { callback.send()?; }
        Ok(())
    }
    /// Original check/append under mQueue, then acquire/run/apply/release outside.
    /// The resident list owns only inward runnable bodies, never strong Application/source rings.
    pub fn run_in_sync(&self, runnable: Arc<dyn TransactionRunnable>) -> Result<(), CallbackFailure> {
        let _source = self.source.rooted().ok_or_else(retired)?;
        {
            let _monitor = self.monitor.enter();
            let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .in_flight.clone();
            if let Some(callback) = callback {
                let root = runnable.escaping_root()?;
                let roots = callback.roots()?;
                roots.runnable_roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(root);
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .runnables.push(Pending { runnable });
                return Ok(());
            }
        }
        let transaction = self.pool.acquire()?;
        runnable.run_with_transaction(&transaction)?;
        transaction.apply()?;
        self.pool.release(transaction)
    }
    fn reply_timeout(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_flight.clone();
        if let Some(callback) = callback {
            let contained = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .queue.iter().any(|candidate| Arc::ptr_eq(candidate, &callback));
            if contained {
                let mut message: Vec<u16> = "Sync Transaction timed-out: ".encode_utf16().collect();
                message.extend(callback.wct.object_to_string()?);
                log(5, &message)?;
                callback.on_ready(callback.id.load(Ordering::SeqCst), Some(Transaction::new()?))?;
            }
        }
        Ok(())
    }
    fn receive(&self, callback: &Arc<SyncCallback>, id: i32, transaction: Option<&Transaction>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let expected = callback.id.load(Ordering::SeqCst);
        if expected != id {
            return log(6, &format!("Got an unexpected onTransactionReady. Expected {expected} but got {id}")
                .encode_utf16().collect::<Vec<_>>());
        }
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_flight.take();
        drop(retired);
        self.executor.remove_callbacks(&self.on_reply_timeout);
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.queue.iter().position(|candidate| Arc::ptr_eq(candidate, callback))
                .map(|index| fields.queue.remove(index))
        };
        drop(retired);
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).runnables.len();
        // Current WMS producer is nonnull. Preserve actual null until the first
        // transaction consumer instead of synthesizing an empty transaction.
        for index in 0..count {
            let runnable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .runnables.get(index).map(|pending| pending.runnable.clone())
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            runnable.run_with_transaction(transaction.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        }
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .runnables.drain(..count).collect::<Vec<_>>();
        drop(retired);
        let roots = callback.roots()?;
        let retired = roots.runnable_roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..count).collect::<Vec<_>>();
        drop(retired);
        let transaction = transaction.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transaction.apply()?;
        transaction.close()?;
        let next = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).queue.first().cloned();
        if let Some(next) = next { next.send()?; }
        Ok(())
    }
}
fn log(priority: i32, text: &[u16]) -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = TAG.encode_utf16().collect();
    match priority {
        5 => native_log_output::warning_nullable(native_log_output::SYSTEM, Some(&tag), Some(text)).map(|_| ()),
        _ => native_log_output::error_nullable(native_log_output::SYSTEM, Some(&tag), Some(text)).map(|_| ()),
    }
}
fn finished(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "SyncTransactionQueue actual enclosing owner retired"))
}
