// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Handler.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/os/Looper.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/os/MessageQueue.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/jni/android_os_MessageQueue.cpp
//   Copyright (C) 2010 The Android Open Source Project
// frameworks/base/core/jni/android_os_MessageQueue.h
//   Copyright (C) 2010 The Android Open Source Project

//! Native form of Android 14's shared `Handler` / `Looper` / `MessageQueue` runtime.
//!
//! The queue mechanics are process infrastructure, while message payloads remain typed and owned
//! by their real subsystem.  One queue is attached to one owner thread and the existing
//! `system/core/libutils` Looper supplies epoll, wake and file-descriptor readiness.

// The shared owner is built separately while its stateless C-ABI client is being completed.
// Do not enable it in the product alongside a second copy of the queue implementation.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_handler_runtime_owner;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_process_priority;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_time_utils;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
mod shared_abi;
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub use shared_abi::main_handler_class_reference;
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub use shared_abi::{borrowed_failure_exception_readout, log_terminal_failure_native_stack};
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub use shared_abi::{handler_with_source, handler_with_source_lease, handler_from_owned_native_handle,
    pend_callback_failure, new_current_message_handler,
    new_current_rust_message_handler, new_rust_message_handler_on_owned_queue,
    enqueue_rust_message_delayed, enqueue_rust_message_at_front, enqueue_rust_message_at_time,
    handle_shared_message, MessageTargetBinding};
#[allow(missing_docs)]
pub mod messenger_abi;
pub mod message_abi;
mod message_dispatch;
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
mod looper_dump;
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub use looper_dump::dump_looper_on_owned_queue;
pub use message_dispatch::{RustMessageDispatcher, RustMessageLifecycle, RustMessageDump};
mod messenger_cache;
use messenger_cache::HandlerMessengerCache;
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
use messenger_cache::OwnedMessenger;

use native_binder_process::{
    calling_work_source_uid, clear_calling_identity, flush_pending_commands,
    BinderCallingWorkSource,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{c_void, CString};
use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, ThreadId};

include!("types.rs");
include!("owner_failure.rs");

// One shared issuer: allocated identities are odd; canonical retained Binder
// identities occupy the disjoint nonzero even domain. Tokens are never persisted.
fn allocate_object_token() -> u64 { NEXT_OBJECT_TOKEN.fetch_add(2, Ordering::Relaxed) }
fn allocate_callback_token() -> u64 { NEXT_CALLBACK_TOKEN.fetch_add(1, Ordering::Relaxed) }

static NEXT_HANDLER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_PAYLOAD_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_OBJECT_TOKEN: AtomicU64 = AtomicU64::new(1);
static NEXT_CALLBACK_TOKEN: AtomicU64 = AtomicU64::new(1);
static NEXT_IDLE_HANDLER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_FD_RECORD_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static MAIN_LOOPER: Mutex<Option<Arc<QueueInner>>> = Mutex::new(None);
// Handler.MAIN_THREAD_HANDLER, not Looper's queue or an IMM-private cache.
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
static MAIN_THREAD_HANDLER: Mutex<Option<Handler>> = Mutex::new(None);
static LOOPER_OBSERVER: Mutex<Option<Arc<dyn LooperObserver>>> = Mutex::new(None);

thread_local! {
    static THREAD_LOOPER_PREPARED: Cell<bool> = const { Cell::new(false) };
    static THREAD_LOOPER: RefCell<Option<ThreadLooperRegistration>> = const { RefCell::new(None) };
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Replaces the process-wide Looper observer, or disables observation with `None`.
pub fn set_looper_observer(observer: Option<Arc<dyn LooperObserver>>) {
    let previous = {
        let mut slot = lock_unpoisoned(&LOOPER_OBSERVER);
        std::mem::replace(&mut *slot, observer)
    };
    // Releasing an observer may release owner resources. Never run that destruction while the
    // process-wide slot is locked: it is not part of setObserver's shared-state transition and
    // may itself reenter Looper configuration.
    drop(previous);
}

trait ErasedMessageTarget: Send + Sync {
    fn dispatch(&self, payload_id: u64) -> Result<(), CallbackFailure>;
    fn discard(&self, payload_id: u64);
    fn check_in_use(&self) -> Result<(), CallbackFailure> { Ok(()) }
    // Only an actual same-platform Message lifecycle supplies fields/identity. Typed and
    // foreign legacy carriers remain explicitly unpaired, never fabricated Message fields.
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    fn dump_message(&self) -> Option<Arc<dyn message_dispatch::RustMessageLifecycle>> { None }
    fn mark_enqueued(&self, _when: u64) {}
    fn recycle(&self, _payload_id: u64) -> Option<Box<dyn Send>> { None }
}

struct TypedTarget<E> {
    pending: Mutex<BTreeMap<u64, E>>,
    dispatcher: Arc<dyn TypedEventDispatcher<E>>,
}

impl<E> ErasedMessageTarget for TypedTarget<E>
where
    E: Send + 'static,
{
    fn dispatch(&self, payload_id: u64) -> Result<(), CallbackFailure> {
        let event = lock_unpoisoned(&self.pending).remove(&payload_id);
        if let Some(event) = event {
            self.dispatcher.try_dispatch(event)?;
        }
        Ok(())
    }

    fn discard(&self, payload_id: u64) {
        let discarded = {
            let mut pending = lock_unpoisoned(&self.pending);
            pending.remove(&payload_id)
        };
        // Native typed payloads have deterministic Drop implementations. They may release an
        // owner capability whose destructor reenters this Handler, unlike a Java Message.obj
        // reference which merely becomes GC-reachable later. Never run that destruction while
        // the typed target's pending map is locked.
        drop(discarded);
    }
}

#[derive(Clone)]
struct MessageRecord {
    handler_id: u64,
    payload_id: u64,
    when_millis: u64,
    work_source_uid: i32,
    target: Arc<dyn ErasedMessageTarget>,
    options: MessageOptions,
    // Original Message.target's enclosing-class root. Drop after the target/payload so its
    // release callbacks, observers and final dispatch cleanup still have resident code.
    handler_source: Option<Arc<native_application_abi::SourceLease>>,
}

impl Drop for MessageRecord {
    fn drop(&mut self) {
        // AOSP recycles the Message after a successful dispatch and lets an unwound Java
        // Message become unreachable if an observer fails before dispatch. Typed payloads live
        // in a separate owner map here, so every terminal MessageRecord path must explicitly
        // release that map entry. After normal dispatch this is an intentional no-op because the
        // target has already removed the payload.
        self.target.discard(self.payload_id);
    }
}

#[derive(Clone)]
enum EntryKind {
    Message(MessageRecord),
    Barrier(SyncBarrierToken),
}

#[derive(Clone)]
struct QueueEntry {
    // Android Message.when is signed; public u64 boundaries only carry its bits.
    when_millis: i64,
    kind: EntryKind,
}

impl QueueEntry {
    fn is_asynchronous_message(&self) -> bool {
        matches!(
            &self.kind,
            EntryKind::Message(message) if message.options.asynchronous
        )
    }
}

struct FileDescriptorRecord {
    events: i32,
    listener: Arc<dyn FileDescriptorEventListener>,
    sequence: u64,
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
struct RetiredLocalCapability {
    context: *mut c_void,
    release: LocalCapabilityRelease,
    // Travels with the retirement, not with its already-dropped transporting
    // Capability. The APP/code root survives the actual owner release RETURN.
    source: Option<native_application_abi::SourceLease>,
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
#[derive(Clone, Copy)]
enum LocalCapabilityRelease {
    Foreign(unsafe extern "C" fn(*mut c_void)),
    Rust(unsafe fn(*mut c_void)),
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl LocalCapabilityRelease {
    unsafe fn release(self, context: *mut c_void) {
        match self {
            Self::Foreign(release) => release(context),
            Self::Rust(release) => release(context),
        }
    }
}

#[derive(Default)]
struct QueueState {
    entries: Vec<QueueEntry>,
    idle_handlers: BTreeMap<u64, Arc<dyn IdleHandler>>,
    // References removed on another thread, not a second listener or business-state registry.
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    retired_local: Vec<RetiredLocalCapability>,
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    owner_values: BTreeMap<u64, owner_values::OwnerValueEntry>,
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    next_owner_value: u64,
    fd_records: BTreeMap<i32, FileDescriptorRecord>,
    quitting: bool,
    blocked: bool,
    disposed: bool,
    next_barrier_token: i32,
    // Test observations are not an Android queue-owned production error history.
    #[cfg(test)]
    diagnostics: Vec<LooperDiagnostic>,
    pending_fd_panic: Option<Box<dyn std::any::Any + Send + 'static>>,
    pending_fd_failure: Option<CallbackFailure>,
}

#[repr(transparent)]
struct QueueInner {
    storage: std::mem::ManuallyDrop<QueueInnerData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
struct QueueInnerData {
    // Original MessageQueue.this monitor. The Rust field lock is only a temporary
    // borrow and must not span reentrant Message formatting / error callbacks.
    monitor: native_monitor_client::Monitor,
    state: Mutex<QueueState>,
    native: NativeLooper,
    clock: Arc<dyn UptimeClock>,
    quit_allowed: bool,
    owner_thread: ThreadId,
    // Physical owner only for Native reclamation during pthread TLS destruction. Rust's
    // ThreadInfo TLS may already be gone then; Android getThread/isCurrent keep using their
    // original identities, not this TID (which can be reused after the physical owner exits).
    owner_tid: i32,
    // Original Looper.mThread. getThread retains this SAME mutable CoreOj
    // Thread, separately from Native dispatch TLS or a construction name.
    #[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
    original_thread: native_thread_client::Thread,
    // Original Looper logical object's lazy hash, NOT MessageQueue's separate Object hash.
    // Both are physically lowered into this canonical holder, but never share a hash slot.
    #[cfg(all(any(feature = "shared_owner", native_framework_libcore), target_os = "android"))]
    looper_identity_hash: std::sync::atomic::AtomicI32,
    // Native thread names on the current product path are fixed at construction. Keep the
    // complete name supplied by that thread owner, not another DSO's std TLS or Linux's 15 bytes.
    thread_name: CString,
    in_loop: AtomicBool,
    native_callback_active: AtomicBool,
    expected_identity: Mutex<Option<i64>>,
    trace_tag: AtomicU64,
    slow_dispatch_threshold_millis: AtomicU64,
    slow_delivery_threshold_millis: AtomicU64,
    slow_delivery_detected: AtomicBool,
}

impl std::ops::Deref for QueueInner {
    type Target = QueueInnerData;
    #[inline(always)]
    fn deref(&self) -> &QueueInnerData { &self.storage }
}
impl std::ops::DerefMut for QueueInner {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut QueueInnerData { &mut self.storage }
}
impl Drop for QueueInner {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}

/// Strong per-thread ownership corresponding to Java Looper's `sThreadLocal` reference.
///
/// Handler and MessageQueue handles may outlive the owner thread. Thread death is not quit:
/// only the original explicit quit path may reject subsequent sends. Dropping a local `Looper`
/// handle while the thread is still alive must not tear down the prepared Looper: AOSP's thread
/// local remains the lifetime owner until thread termination.
struct ThreadLooperRegistration {
    inner: Arc<QueueInner>,
}

impl Drop for ThreadLooperRegistration {
    fn drop(&mut self) {
        self.inner.detach_on_thread_exit();
        #[cfg(any(feature = "shared_owner", native_framework_libcore))]
        self.inner.release_owner_values_on_exit();
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
mod owner_values;
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub(crate) use owner_values::OwnerLocalValue;

unsafe impl Send for QueueInner {}
unsafe impl Sync for QueueInner {}

impl Drop for QueueInnerData {
    fn drop(&mut self) {
        // Final reference retirement is not an Android queue operation. CoreOj may already
        // have detached, and final release may be on another thread: never enter its monitor
        // or query currentThread here. No other strong queue reference can use this state.
        let state = self.state.get_mut().unwrap_or_else(|error| error.into_inner());
        // Like AOSP's WeakLooperCallback, native registrations weakly hold the native peer;
        // its callback additionally holds only a Weak<QueueInner> for language-safe access.
        // Never remove a shared Looper registration by a stale numeric fd here: a different
        // native owner may already have replaced it. Its weak context survives with the
        // callback and safely returns zero if polled after this Queue's final retirement.
        self.native.destroy();
        let entries = std::mem::take(&mut state.entries);
        let fd_records = std::mem::take(&mut state.fd_records);
        let idle_handlers = std::mem::take(&mut state.idle_handlers);
        // GC-like final retirement must not invoke Message.recycle/return unreachable
        // messages to the public pool. MessageRecord::drop only discards its queued root.
        // All foreign payload/listener releases occur with no queue field guard held.
        drop(entries);
        drop(fd_records);
        drop(idle_handlers);
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl QueueInner {
    fn accepts_local_capability(&self) -> bool {
        self.owner_thread == thread::current().id()
            && lock_unpoisoned(&MAIN_LOOPER).as_ref()
                .map_or(false, |main| std::ptr::eq(Arc::as_ptr(main), self))
    }

    fn retire_local(&self, context: *mut c_void, release: LocalCapabilityRelease,
        source: Option<native_application_abi::SourceLease>) {
        if self.owner_tid == current_thread_tid() {
            unsafe { release.release(context); }
            drop(source);
            return;
        }
        // Retirement is language ownership metadata, not an Android MessageQueue operation.
        // In particular its last release can be reached from pthread TLS cleanup, after the
        // original CoreOj Thread has detached. Do not acquire a monitor/recreate that peer.
        let mut state = lock_unpoisoned(&self.state);
        let wake = state.retired_local.is_empty();
        state.retired_local.push(RetiredLocalCapability { context, release, source });
        // Only reference reclamation wakes the native poller; no Android Message or callback
        // is synthesized and the original message/idle ordering remains unchanged.
        if wake && !state.disposed { self.native_wake(); }
    }

    fn release_retired_local(&self) {
        assert_eq!(self.owner_tid, current_thread_tid());
        loop {
            let retired = { std::mem::take(&mut lock_unpoisoned(&self.state).retired_local) };
            if retired.is_empty() { break; }
            for value in retired {
                unsafe { value.release.release(value.context); }
                drop(value.source);
            }
        }
    }
}

/// Opaque lease to a same-platform Rc on its actual prepared Looper's owner.
/// It does not move or dereference that Rc on a transporting thread.
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub struct LooperLocalLease<T: ?Sized + 'static> {
    capability: Arc<shared_abi::listeners::Capability>,
    // A counted outward origin, retired only after the SAME local target's
    // owner-thread release has returned. Inward members have no such fence.
    retirement: Option<Arc<shared_abi::listeners::Capability>>,
    value_type: PhantomData<fn(&T)>,
}

/// Weak physical association with a local on its original prepared Looper.
/// It carries no complete source and grants no access to the owner-local T.
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub struct LooperLocalBinding<T: ?Sized + 'static> {
    capability: std::sync::Weak<shared_abi::listeners::Capability>,
    value_type: PhantomData<fn(&T)>,
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> Clone for LooperLocalBinding<T> {
    fn clone(&self) -> Self {
        Self { capability: self.capability.clone(), value_type: PhantomData }
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> LooperLocalBinding<T> {
    /// Pin the same capability without borrowing its Rc or looking up a queue.
    pub fn payload_pin(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.capability.upgrade().map(|capability| capability as Arc<dyn std::any::Any + Send + Sync>)
    }

    /// Promote this physical local; all actual access stays on its original owner.
    pub fn rooted(&self) -> Option<LooperLocalLease<T>> {
        self.capability.upgrade().map(|capability| LooperLocalLease {
            capability, retirement: None, value_type: PhantomData,
        })
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> Clone for LooperLocalLease<T> {
    fn clone(&self) -> Self {
        Self { capability: self.capability.clone(), retirement: self.retirement.clone(), value_type: PhantomData }
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> LooperLocalLease<T> {
    /// Non-owning metadata for this exact local and its original Looper capability.
    pub fn inward_binding(&self) -> LooperLocalBinding<T> {
        LooperLocalBinding { capability: Arc::downgrade(&self.capability), value_type: PhantomData }
    }

    /// Retains the same local object on the caller's current prepared Looper,
    /// including an original process-life UiThread. No Handler, thread or queue is made.
    /// # Safety
    /// This is the object's original owner with an already-prepared Looper.
    /// Every access to T stays on that owner; other threads may only clone/drop
    /// this opaque lease. The original owner thread must outlive all outward
    /// leases and their retirement, and T's code must remain resident through
    /// final owner-thread reclamation. A quit does not revoke live references.
    pub unsafe fn from_current_rc(value: Rc<T>) -> Self {
        unsafe fn release_value<T: ?Sized>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Rc<T>>()));
        }
        let queue = Looper::current_queue()
            .expect("local constructor requires its actual prepared Looper");
        let context = Box::into_raw(Box::new(value)).cast();
        Self { capability: Arc::new(shared_abi::listeners::Capability::local_rust_current(
            context, release_value::<T>, &queue.inner)), retirement: None, value_type: PhantomData }
    }

    /// One outward origin of this SAME current-Looper object. The independent
    /// enclosing source is not installed in the inward object/capability.
    /// # Safety
    /// Source roots this exact enclosing allocation/code, using resident,
    /// thread-safe operations. The original owner survives all lease retirement.
    pub unsafe fn with_release_source(&self, source: native_application_abi::Reference) -> Self {
        Self { capability: self.capability.clone(),
            retirement: Some(Arc::new(shared_abi::listeners::Capability::release_fence(
                self.capability.clone(), source))), value_type: PhantomData }
    }

    /// Pair saved Rust support with this same local object's existing release fence.
    /// The source retires only after the original owner's target release returns.
    /// # Safety
    /// Source holds this exact enclosing allocation, captures and release code
    /// using resident Send+Sync operations. The original prepared Looper owner
    /// outlives all lease retirement; access to T still stays on that owner.
    /// This outward fence must not be stored back in its own resident target.
    pub unsafe fn with_release_rust_source(&self,
        source: Arc<dyn std::any::Any + Send + Sync>) -> Self {
        Self { capability: self.capability.clone(),
            retirement: Some(Arc::new(shared_abi::listeners::Capability::release_fence_source(
                self.capability.clone(), native_application_abi::SourceLease::Rust(source)))),
            value_type: PhantomData }
    }

    /// Borrows the same actual object synchronously, without a queue hop.
    /// # Safety
    /// Caller is its original still-live owner. No borrowed T escapes this
    /// lease or thread. Retaining the lease alone grants no cross-thread access.
    pub unsafe fn borrow_on_owner(&self) -> &T {
        (*self.capability.context().cast::<Rc<T>>()).as_ref()
    }
}

/// A same-platform reference transported through an existing Context/Inflater cache.
/// The referenced Rc remains local to the original published main queue; this lease only
/// transports its opaque ownership and shares the queue's existing retirement path.
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub struct MainQueueLocalLease<T: ?Sized + 'static> {
    capability: Arc<shared_abi::listeners::Capability>,
    // The direct target above retires first. This independent resident fence
    // then retires its target clone on the owner, under its actual source.
    retirement: Option<Arc<shared_abi::listeners::Capability>>,
    // Do not derive Send/Sync from T: no reference to T is exposed by the transport itself.
    value_type: PhantomData<fn(&T)>,
}

/// A resident reverse edge to an already rooted main-local capability.
/// It never owns or interprets a foreign Rc. An active call first obtains the same strong
/// lease; escape/queue owners continue to store MainQueueLocalLease, not this binding.
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
pub struct MainQueueLocalBinding<T: ?Sized + 'static> {
    capability: std::sync::Weak<shared_abi::listeners::Capability>,
    value_type: PhantomData<fn(&T)>,
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> Clone for MainQueueLocalBinding<T> {
    fn clone(&self) -> Self {
        Self { capability: self.capability.clone(), value_type: PhantomData }
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> MainQueueLocalBinding<T> {
    /// Physical pin of the SAME original MAIN capability, without outward
    /// source, Rc borrowing, allocation, callback or owner-thread lookup.
    /// Constructor-issued bindings only; this grants no access to T.
    pub fn payload_pin(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.capability.upgrade().map(|capability| capability as Arc<dyn std::any::Any + Send + Sync>)
    }

    /// Retains this binding's same allocation for one active or outward use.
    /// A retired capability is not replaced by a new T, Handler or current-owner lookup.
    pub fn rooted(&self) -> Option<MainQueueLocalLease<T>> {
        self.capability.upgrade().map(|capability| MainQueueLocalLease {
            capability, retirement: None, value_type: PhantomData,
        })
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> Clone for MainQueueLocalLease<T> {
    fn clone(&self) -> Self {
        Self { capability: Arc::clone(&self.capability), retirement: self.retirement.clone(), value_type: PhantomData }
    }
}

#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl<T: ?Sized + 'static> MainQueueLocalLease<T> {
    /// Keeps the same capability's non-owning resident reverse edge. This must not replace
    /// a queued or escaped strong reference; the actual owner retains its original root.
    pub fn inward_binding(&self) -> MainQueueLocalBinding<T> {
        MainQueueLocalBinding { capability: Arc::downgrade(&self.capability),
            value_type: PhantomData }
    }

    /// Retains a value created on the current published main queue. This is not a restriction
    /// on ordinary Inflater entry points, nor a request to post its callback to another thread.
    ///
    /// # Safety
    /// The current thread is that queue's owner. Every actual access to T must remain on it;
    /// off-thread owners may only clone or drop this opaque reference.
    pub unsafe fn from_main_rc(value: Rc<T>) -> Self {
        unsafe fn release_value<T: ?Sized>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Rc<T>>()));
        }
        let queue = lock_unpoisoned(&MAIN_LOOPER).as_ref()
            .expect("actual main constructor runs after main Looper publication").clone();
        assert!(queue.accepts_local_capability());
        let context = Box::into_raw(Box::new(value)).cast();
        Self {
            capability: Arc::new(shared_abi::listeners::Capability::local_rust(
                context, release_value::<T>, &queue)),
            retirement: None,
            value_type: PhantomData,
        }
    }

    /// Same local lease for an API Runnable whose full enclosing source must
    /// survive its actual owner-thread release RETURN, not just transport Drop.
    /// # Safety
    /// The same from_main_rc owner contract applies. Source is the independently
    /// rooted original enclosing object/image and uses resident thread-safe ops.
    pub unsafe fn from_main_rc_with_source(value: Rc<T>, source: native_application_abi::Reference) -> Self {
        let mut lease = Self::from_main_rc(value);
        let capability = Arc::get_mut(&mut lease.capability)
            .expect("fresh local lease has no aliases before source publication");
        // Move into the resident Capability which accompanies deferred owner
        // reclamation; never leave this root in an already-retired outer box.
        capability.attach_source(source);
        lease
    }

    /// Counted outward origin of an existing inward/main-local object. No APP
    /// Rc operation runs during admission (which may be a MODEL root walk).
    /// The independent source is NOT put in the resident object, closing a loop.
    /// # Safety
    /// Source roots this exact original enclosing target/image. Its operations
    /// are resident/thread-safe; original Main owner still outlives its leases.
    pub unsafe fn with_release_source(&self, source: native_application_abi::Reference) -> Self {
        Self { capability: self.capability.clone(),
            retirement: Some(Arc::new(shared_abi::listeners::Capability::release_fence(
                self.capability.clone(), source))), value_type: PhantomData }
    }

    /// Counted outward origin backed by an existing in-platform Rust source.
    /// It uses the SAME owner release fence and never becomes a C Reference.
    /// # Safety
    /// Source roots this exact target/image with resident Send+Sync ownership.
    /// All original MAIN access, owner-liveness and release contracts apply.
    pub unsafe fn with_release_rust_source(&self,
        source: Arc<dyn std::any::Any + Send + Sync>) -> Self {
        Self { capability: self.capability.clone(),
            retirement: Some(Arc::new(shared_abi::listeners::Capability::release_fence_source(
                self.capability.clone(), native_application_abi::SourceLease::Rust(source)))),
            value_type: PhantomData }
    }

    /// Borrows the same value synchronously on its original call thread; no queue hop or
    /// Android callback/lifecycle operation is introduced by this ownership projection.
    ///
    /// # Safety
    /// Caller is on the same published main queue owner that constructed the lease. No borrow
    /// may escape this lease or cross a thread; the returned T may contain ordinary Rc/RefCell.
    pub unsafe fn borrow_on_owner(&self) -> &T {
        (*self.capability.local_rust_context().cast::<Rc<T>>()).as_ref()
    }

    /// Borrows the local value after checking the original main queue's thread.
    pub fn try_borrow_on_owner(&self) -> Result<&T, LooperError> {
        if !self.capability.is_current_local_owner() {
            return Err(LooperError::WrongThread);
        }
        Ok(unsafe { self.borrow_on_owner() })
    }

    /// Retains the same thread-local allocation at an original local object handoff.
    /// No queue, callback, owner lookup or new allocation of T is introduced.
    /// # Safety
    /// Caller and every use/drop of the returned Rc must stay on the same published
    /// main owner that constructed this capability. The Rc must never cross a thread.
    pub unsafe fn clone_on_owner(&self) -> Rc<T> {
        (*self.capability.local_rust_context().cast::<Rc<T>>()).clone()
    }
}

struct QueueStateGuard<'a> {
    // Drop the field borrow before releasing the original monitor.
    fields: MutexGuard<'a, QueueState>,
    _monitor: native_monitor_client::Guard<'a>,
}
impl std::ops::Deref for QueueStateGuard<'_> {
    type Target = QueueState;
    fn deref(&self) -> &QueueState { &self.fields }
}
impl std::ops::DerefMut for QueueStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut QueueState { &mut self.fields }
}

struct NativeLooper {
    raw: AtomicPtr<NativeHandlerLooperOpaque>,
}

unsafe impl Send for NativeLooper {}
unsafe impl Sync for NativeLooper {}

impl NativeLooper {
    fn empty() -> Self {
        Self {
            raw: AtomicPtr::new(std::ptr::null_mut()),
        }
    }

    fn initialize(&self, queue: &Arc<QueueInner>) -> Result<(), LooperError> {
        // The C++ callback, not the Queue/native-peer handle, owns this weak context through
        // its last in-flight callback. Registrations weakly reference that native callback,
        // so disposal ends new callback delivery even if the logical Queue is still live.
        // create adopts the context even when NativeHandlerLooper allocation returns null.
        let context = Box::into_raw(Box::new(Arc::downgrade(queue))).cast();
        let raw = unsafe {
            native_handler_looper_create_current_thread(
                Some(dispatch_fd_from_native), context, Some(release_fd_context))
        };
        let raw = NonNull::new(raw).ok_or(LooperError::NativeInitializationFailed)?;
        self.raw.store(raw.as_ptr(), Ordering::Release);
        Ok(())
    }

    fn poll_once(&self, timeout_millis: i32) -> i32 {
        unsafe { native_handler_looper_poll_once(self.raw.load(Ordering::Acquire), timeout_millis) }
    }

    fn wake(&self) {
        unsafe { native_handler_looper_wake(self.raw.load(Ordering::Acquire)) }
    }

    fn is_polling(&self) -> bool {
        unsafe { native_handler_looper_is_polling(self.raw.load(Ordering::Acquire)) }
    }

    fn set_fd_events(&self, fd: i32, events: i32) {
        unsafe { native_handler_looper_set_fd_events(self.raw.load(Ordering::Acquire), fd, events) }
    }

    fn detach_current_thread(&self) {
        unsafe { native_handler_looper_detach_current_thread(self.raw.load(Ordering::Acquire)) }
    }

    // Called under the queue state lock (and the original monitor for Android operations),
    // or on final Drop when no references can make native calls. A retained live Queue keeps
    // its own peer even after its original thread dies without an explicit quit.
    fn destroy(&self) {
        let raw = self.raw.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !raw.is_null() { unsafe { native_handler_looper_destroy(raw) }; }
    }
}

impl Drop for NativeLooper {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[repr(C)]
struct NativeHandlerLooperOpaque {
    _private: [u8; 0],
}

extern "C" {
    fn native_handler_looper_create_current_thread(
        callback: Option<unsafe extern "C" fn(*mut c_void, i32, i32) -> i32>,
        context: *mut c_void,
        release_context: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> *mut NativeHandlerLooperOpaque;
    fn native_handler_looper_detach_current_thread(looper: *mut NativeHandlerLooperOpaque);
    fn native_handler_looper_acquire_platform(looper: *mut NativeHandlerLooperOpaque) -> *mut c_void;
    fn native_handler_looper_release_platform(looper: *mut c_void);
    fn native_handler_log_callback_failure(operation: *const std::ffi::c_char,
        description: *const u8, length: usize, in_callback: bool);
    fn native_handler_looper_destroy(looper: *mut NativeHandlerLooperOpaque);
    fn native_handler_looper_poll_once(
        looper: *mut NativeHandlerLooperOpaque,
        timeout_millis: i32,
    ) -> i32;
    fn native_handler_looper_wake(looper: *mut NativeHandlerLooperOpaque);
    fn native_handler_looper_is_polling(looper: *mut NativeHandlerLooperOpaque) -> bool;
    fn native_handler_looper_set_fd_events(
        looper: *mut NativeHandlerLooperOpaque,
        fd: i32,
        events: i32,
    );
    fn native_handler_trace_is_enabled(trace_tag: u64) -> bool;
    fn native_handler_trace_begin(trace_tag: u64, name: *const std::ffi::c_char);
    fn native_handler_trace_end(trace_tag: u64);
    fn native_handler_log_slow_message(
        delivery: bool,
        duration_millis: u64,
        handler_id: u64,
        what: i32,
        thread_name: *const std::ffi::c_char,
    );
    fn native_handler_log_delivery_drained();
    fn native_handler_slow_threshold_override(thread_name: *const std::ffi::c_char) -> i32;
    fn native_handler_uptime_millis() -> u64;
    fn native_handler_elapsed_realtime_millis() -> u64;
    fn native_handler_current_tid() -> i32;
    fn native_handler_move_thread_to_system_cpuset(tid: i32) -> i32;
    fn native_handler_move_thread_to_top_app_sched_group(tid: i32) -> i32;
}

#[cfg(test)]
use crate::native_process_priority::set_current_thread_priority;

/// Returns the calling thread's Linux TID.
pub fn current_thread_tid() -> i32 {
    unsafe { native_handler_current_tid() }
}

/// Places one thread in Android's system cpuset, matching AMS construction.
pub fn move_thread_to_system_cpuset(tid: i32) -> io::Result<()> {
    let result = unsafe { native_handler_move_thread_to_system_cpuset(tid) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result.abs()))
    }
}

/// Places one thread in Android's top-app scheduling group, matching `UiThread.run`.
pub fn move_thread_to_top_app_sched_group(tid: i32) -> io::Result<()> {
    let result = unsafe { native_handler_move_thread_to_top_app_sched_group(tid) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result.abs()))
    }
}

/// Returns Android uptime in milliseconds for owner state that shares Handler deadlines.
pub fn uptime_millis() -> u64 {
    unsafe { native_handler_uptime_millis() }
}

/// Returns Android elapsed realtime in milliseconds, including deep sleep.
pub fn elapsed_realtime_millis() -> u64 {
    unsafe { native_handler_elapsed_realtime_millis() }
}

// Handler.sendMessageDelayed clamps only a negative delay, then Java long addition wraps.
fn delayed_uptime(now: u64, delay_millis: i64) -> u64 {
    (now as i64).wrapping_add(delay_millis.max(0)) as u64
}

impl QueueInner {
    fn lock_state(&self) -> QueueStateGuard<'_> {
        let monitor = self.monitor.enter();
        QueueStateGuard { fields: lock_unpoisoned(&self.state), _monitor: monitor }
    }

    fn acquire_platform_looper(&self) -> *mut c_void {
        let _state = self.lock_state();
        unsafe { native_handler_looper_acquire_platform(self.native.raw.load(Ordering::Acquire)) }
    }

    fn raise_native_callback_failure(&self, error: CallbackFailure, operation: &std::ffi::CStr) {
        let in_callback = self.owner_thread == thread::current().id()
            && self.native_callback_active.load(Ordering::Acquire);
        let description = error.to_string();
        if in_callback {
            // Last exception wins; release the previous cause outside the original queue lock.
            let previous = self.lock_state().pending_fd_failure.replace(error);
            drop(previous);
        }
        unsafe { native_handler_log_callback_failure(operation.as_ptr(), description.as_ptr(),
            description.len(), in_callback) };
    }

    fn native_wake(&self) {
        self.native.wake();
    }

    fn native_poll_once(&self, timeout_millis: i32) -> Result<i32, LooperError> {
        if self.native.raw.load(Ordering::Acquire).is_null() {
            Err(LooperError::NativeInitializationFailed)
        } else {
            // NativeMessageQueue.mPollEnv is valid only inside this nativePollOnce call.
            self.native_callback_active.store(true, Ordering::Release);
            let result = self.native.poll_once(timeout_millis);
            self.native_callback_active.store(false, Ordering::Release);
            Ok(result)
        }
    }

    fn native_is_polling(&self) -> bool {
        self.native.is_polling()
    }

    fn native_set_fd_events(&self, fd: i32, events: i32) {
        self.native.set_fd_events(fd, events);
    }

    fn resume_pending_fd_panic(&self) -> Result<(), LooperError> {
        let panic = self.lock_state().pending_fd_panic.take();
        if let Some(panic) = panic {
            resume_unwind(panic);
        }
        let failure = self.lock_state().pending_fd_failure.take();
        match failure {
            Some(error) => Err(LooperError::CallbackFailed(error)),
            None => Ok(()),
        }
    }

    fn ensure_owner_thread(&self) -> Result<(), LooperError> {
        if thread::current().id() == self.owner_thread {
            Ok(())
        } else {
            Err(LooperError::WrongThread)
        }
    }

    fn dispatch_fd(&self, fd: i32, events: i32) -> i32 {
        let (old_events, listener, sequence) = {
            let state = self.lock_state();
            let Some(record) = state.fd_records.get(&fd) else {
                return 0;
            };
            let filtered = events & record.events;
            if filtered == 0 {
                return record.events;
            }
            (record.events, Arc::clone(&record.listener), record.sequence)
        };

        let filtered = events & old_events;
        let callback = catch_unwind(AssertUnwindSafe(|| {
            listener.on_file_descriptor_events(fd, filtered)
        }));
        let mut new_events = match callback {
            Ok(Ok(events)) => events,
            Ok(Err(error)) => {
                let previous = self.lock_state().pending_fd_failure.replace(error);
                drop(previous);
                0
            }
            Err(panic) => {
                let mut state = self.lock_state();
                #[cfg(test)]
                state
                    .diagnostics
                    .push(LooperDiagnostic::FileDescriptorCallbackPanicked(fd));
                // Unwinding across the C++ Looper callback ABI is invalid. Android's JNI
                // MessageQueue retains the pending exception during the callback and throws it
                // immediately after nativePollOnce returns; retain and resume the Rust panic at
                // that same owner-thread boundary.
                state.pending_fd_panic = Some(panic);
                0
            }
        };
        if new_events != 0 {
            new_events |= FD_EVENT_ERROR;
        }

        if new_events != old_events {
            let mut state = self.lock_state();
            let unchanged = state
                .fd_records
                .get(&fd)
                .map_or(false, |record| record.sequence == sequence);
            if unchanged {
                if new_events == 0 {
                    state.fd_records.remove(&fd);
                } else if let Some(record) = state.fd_records.get_mut(&fd) {
                    record.events = new_events;
                }
                // Keep the Java monitor's ordering between FileDescriptorRecord and addFd/removeFd.
                // Publishing this after unlocking lets a concurrent replacement install its newer
                // state first and then be overwritten in libutils by this stale callback result.
                self.native_set_fd_events(fd, new_events);
            }
        }
        new_events
    }

    fn enqueue(&self, when_millis: u64, message: MessageRecord) -> Result<(), HandlerError> {
        {
            let _monitor = self.monitor.enter();
            // Original isInUse failure formats Message under its recursive monitor.
            // Formatting can call obj.toString(), which may reenter this queue.
            message.target.check_in_use().map_err(|failure| HandlerError::CallbackFailed(
                failure))?;
            let mut state = self.lock_state();
            if state.quitting {
                // MessageQueue.enqueueMessage reports WARN (not WTF) under the queue monitor,
                // then recycles the rejected message and returns false. Keep this in the one
                // shared queue owner so callers which ignore Handler.post's false still log it.
                crate::native_log_wtf::warning(
                    crate::native_log_wtf::MAIN,
                    "MessageQueue",
                    &format!(
                        "Handler {} sending message to a Handler on a dead thread\n{}",
                        message.handler_id,
                        std::backtrace::Backtrace::force_capture(),
                    ),
                );
                let retired = message.target.recycle(message.payload_id);
                drop(state);
                drop(retired);
                return Err(HandlerError::QueueClosed);
            }
            message.target.mark_enqueued(when_millis);
            let when_millis = when_millis as i64;
            let entry = QueueEntry {
                when_millis,
                kind: EntryKind::Message(message),
            };
            let need_wake;
            if state.entries.is_empty()
                || when_millis == 0
                || when_millis < state.entries[0].when_millis
            {
                need_wake = state.blocked;
                state.entries.insert(0, entry);
            } else {
                need_wake = state.blocked
                    && matches!(state.entries[0].kind, EntryKind::Barrier(_))
                    && entry.is_asynchronous_message()
                    && !state.entries[1..]
                        .iter()
                        .take_while(|queued| queued.when_millis <= when_millis)
                        .any(QueueEntry::is_asynchronous_message);
                let position = state
                    .entries
                    .iter()
                    .position(|queued| when_millis < queued.when_millis)
                    .unwrap_or(state.entries.len());
                state.entries.insert(position, entry);
            }
            // AOSP wakes under the MessageQueue monitor, which also protects nativeDestroy.
            // Do not let an accepted producer use the native peer after disposal frees it.
            if need_wake { self.native_wake(); }
        }
        Ok(())
    }

    fn take_dispatchable(&self, now_millis: u64) -> Option<MessageRecord> {
        let now_millis = now_millis as i64;
        let mut state = self.lock_state();
        let index = match state.entries.first().map(|entry| &entry.kind) {
            Some(EntryKind::Barrier(_)) => state
                .entries
                .iter()
                .position(QueueEntry::is_asynchronous_message),
            Some(EntryKind::Message(_)) => Some(0),
            None => None,
        }?;
        if now_millis < state.entries[index].when_millis {
            return None;
        }
        state.blocked = false;
        match state.entries.remove(index).kind {
            EntryKind::Message(message) => Some(message),
            EntryKind::Barrier(_) => unreachable!("barriers are never dispatchable"),
        }
    }

    fn discard_entries(entries: Vec<QueueEntry>) {
        for entry in entries {
            if let EntryKind::Message(message) = entry.kind {
                drop(message.target.recycle(message.payload_id));
                message.target.discard(message.payload_id);
            }
        }
    }

    fn dispose(&self) {
        let mut state = self.lock_state();
        self.dispose_locked(&mut state);
    }

    fn detach_on_thread_exit(&self) {
        // CoreOj's CreateCallback terminates/detaches its SAME original Thread before pthread
        // TLS runs; external attachments keep their own original exit boundary. Android's
        // OS-key Rust TLS does not guarantee std's ThreadInfo survives this registration.
        // Neither identity lookup nor entering the Android monitor is valid at this
        // language-only boundary.
        assert_eq!(self.owner_tid, current_thread_tid());
        let _state = lock_unpoisoned(&self.state);
        // Keep this native pointer access serialized with producers/disposal. This clears
        // only libutils' physical TLS reference, not the still-reachable Android queue.
        self.native.detach_current_thread();
    }

    fn dispose_locked(&self, state: &mut QueueState) {
        if state.disposed { return; }
        state.disposed = true;
        state.blocked = false;
        // AOSP dispose drops the native peer, not Java message/listener/idle fields.
        // Native registrations retain only a weak callback, independently of the peer.
        // Do not remove FDs here: another owner may have replaced the same numeric fd.
        self.native.destroy();
    }

    fn ensure_loop_identity(&self) -> i64 {
        let mut expected = lock_unpoisoned(&self.expected_identity);
        if let Some(identity) = *expected {
            identity
        } else {
            clear_calling_identity();
            let identity = clear_calling_identity();
            *expected = Some(identity);
            identity
        }
    }

    fn check_dispatch_identity(&self, expected: i64, message: MessageDispatchInfo) {
        let observed = clear_calling_identity();
        if observed != expected {
            // Report after restoring identity, before recycling the message, and outside the
            // queue monitor. Original Log/RuntimeInit may synchronously call back into AMS.
            crate::native_log_wtf::wtf(
                crate::native_log_wtf::MAIN,
                "Looper",
                &format!(
                    "Thread identity changed from 0x{:x} to 0x{:x} while dispatching to Handler {} callback={} what={}",
                    expected as u64, observed as u64, message.handler_id,
                    message.is_callback, message.what,
                ),
                None,
            );
            #[cfg(test)]
            self.lock_state()
                .diagnostics
                .push(LooperDiagnostic::BinderIdentityChanged { expected, observed });
        }
    }

    fn dispatch_message(
        &self,
        message: MessageRecord,
        expected_identity: i64,
        threshold_override_millis: i32,
    ) -> Result<(), CallbackFailure> {
        // API 34 Looper snapshots the process-wide observer once for a dispatch. A concurrent or
        // reentrant setObserver therefore affects the next dispatch, while the observer that saw
        // this dispatch start remains alive through its completion callback.
        let observer = lock_unpoisoned(&LOOPER_OBSERVER).clone();
        self.dispatch_message_with_observer(
            message,
            expected_identity,
            threshold_override_millis,
            observer,
        )
    }

    fn dispatch_message_with_observer(
        &self,
        message: MessageRecord,
        expected_identity: i64,
        threshold_override_millis: i32,
        observer: Option<Arc<dyn LooperObserver>>,
    ) -> Result<(), CallbackFailure> {
        let message_info = MessageDispatchInfo {
            handler_id: message.handler_id,
            what: message.options.what,
            when_millis: message.when_millis,
            is_callback: message.options.callback_token.is_some(),
        };

        let override_threshold = u64::try_from(threshold_override_millis).ok();
        let slow_dispatch_threshold = override_threshold
            .unwrap_or_else(|| self.slow_dispatch_threshold_millis.load(Ordering::Relaxed));
        let slow_delivery_threshold = override_threshold
            .unwrap_or_else(|| self.slow_delivery_threshold_millis.load(Ordering::Relaxed));
        let log_slow_dispatch = override_threshold.is_some() || slow_dispatch_threshold > 0;
        let log_slow_delivery = (override_threshold.is_some() || slow_delivery_threshold > 0)
            && (message.when_millis as i64) > 0;
        let need_start_time = log_slow_dispatch || log_slow_delivery;
        let trace = DispatchTrace::begin(
            self.trace_tag.load(Ordering::Relaxed),
            message.handler_id,
            message.options.what,
            message.options.callback_token.is_some(),
        );
        let dispatch_start = if need_start_time {
            self.clock.uptime_millis()
        } else {
            0
        };
        let observer_token = observer
            .as_ref()
            .map(|observer| observer.message_dispatch_starting(message_info))
            .transpose()?;
        let work_source = BinderCallingWorkSource::set(message.work_source_uid);
        // Only explicit owner failures represent Android callback errors. A Rust panic is not
        // a Java Exception and must not be reclassified for the Android observer contract.
        let dispatch_result = (|| {
            message.target.dispatch(message.payload_id)?;
            if let (Some(observer), Some(token)) = (&observer, observer_token) {
                observer.message_dispatched(token, message_info)?;
            }
            Ok(())
        })();
        let dispatch_end = if log_slow_dispatch && dispatch_result.is_ok() {
            self.clock.uptime_millis()
        } else {
            0
        };
        if let Err(error) = dispatch_result {
            if let (Some(observer), Some(token)) = (&observer, observer_token) {
                observer.dispatching_failed(token, message_info, &error)?;
            }
            // The guards restore work source and end the trace before the failure reaches loop.
            return Err(error);
        }
        drop(work_source);
        drop(trace);

        if log_slow_delivery {
            let delivery_millis = dispatch_start.saturating_sub(message.when_millis);
            if self.slow_delivery_detected.load(Ordering::Relaxed) {
                if delivery_millis <= 10 {
                    unsafe { native_handler_log_delivery_drained() };
                    self.slow_delivery_detected.store(false, Ordering::Relaxed);
                }
            } else if delivery_millis >= slow_delivery_threshold {
                let thread_name = &self.thread_name;
                unsafe {
                    native_handler_log_slow_message(
                        true,
                        delivery_millis,
                        message.handler_id,
                        message.options.what,
                        thread_name.as_ptr(),
                    )
                };
                self.slow_delivery_detected.store(true, Ordering::Relaxed);
            }
        }
        if log_slow_dispatch {
            let dispatch_millis = dispatch_end.saturating_sub(dispatch_start);
            if dispatch_millis >= slow_dispatch_threshold {
                let thread_name = &self.thread_name;
                unsafe {
                    native_handler_log_slow_message(
                        false,
                        dispatch_millis,
                        message.handler_id,
                        message.options.what,
                        thread_name.as_ptr(),
                    )
                };
            }
        }
        self.check_dispatch_identity(expected_identity, message_info);
        // AOSP Looper.recycleUnchecked is after observers, work-source restoration, trace,
        // logging and the identity check. Exception exits above release without recycling.
        drop(message.target.recycle(message.payload_id));
        Ok(())
    }
}

struct DispatchTrace {
    tag: u64,
}

impl DispatchTrace {
    fn begin(tag: u64, handler_id: u64, what: i32, is_callback: bool) -> Option<Self> {
        if tag == 0 || !unsafe { native_handler_trace_is_enabled(tag) } {
            return None;
        }
        let kind = if is_callback { "callback" } else { "message" };
        let name = CString::new(format!("Handler:{handler_id}:{kind}:{what}"))
            .expect("generated Handler trace name contains no NUL");
        unsafe { native_handler_trace_begin(tag, name.as_ptr()) };
        Some(Self { tag })
    }
}

impl Drop for DispatchTrace {
    fn drop(&mut self) {
        unsafe { native_handler_trace_end(self.tag) }
    }
}

fn current_thread_name() -> CString {
    let thread = thread::current();
    let original_name = native_thread_client::Thread::current().identity()
        .map(|(_, units)| units).unwrap_or_else(|| thread.name().unwrap_or("unknown")
            .encode_utf16().collect());
    // Original native slow-log/property arguments use JNI's shared modified-UTF8 codec.
    // A legal Core Thread name containing NUL or an isolated surrogate must not make
    // HandlerThread.run fail before publishing its Looper, or acquire an invented name.
    extern "C" {
        fn native_platform_string_encoded_length(units: *const u16, length: usize) -> usize;
        fn native_platform_string_encode(units: *const u16, length: usize, output: *mut std::ffi::c_char) -> usize;
    }
    let length = unsafe { native_platform_string_encoded_length(original_name.as_ptr(), original_name.len()) };
    let mut bytes = vec![0; length.checked_add(1).expect("encoded Thread name capacity")];
    unsafe { native_platform_string_encode(original_name.as_ptr(), original_name.len(), bytes.as_mut_ptr().cast()); }
    CString::from_vec_with_nul(bytes).expect("shared modified-UTF8 is NUL terminated")
}

unsafe extern "C" fn dispatch_fd_from_native(context: *mut c_void, fd: i32, events: i32) -> i32 {
    if context.is_null() {
        return 0;
    }
    let weak = unsafe { &*context.cast::<std::sync::Weak<QueueInner>>() };
    let Some(queue) = weak.upgrade() else { return 0; };
    queue.dispatch_fd(fd, events)
}

// ABI-INTEROP: NativeMessageQueue::WeakLooperCallback::~WeakLooperCallback
unsafe extern "C" fn release_fd_context(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<std::sync::Weak<QueueInner>>()));
}

/// Shared scheduling handle corresponding to one Android `Handler` instance.
#[derive(Clone)]
pub struct Handler {
    queue: Arc<QueueInner>,
    handler_id: u64,
    asynchronous: bool,
    shared: bool,
    // Cache-free internal send references must be promoted with their existing Binder before
    // they can become the publicly observable Message.target.
    #[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
    messenger: HandlerMessengerCache,
    // Original subclass handleMessage binding. Per-event typed payloads do not replace it.
    #[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
    message_dispatch: Option<Arc<message_dispatch::OwnedDispatch>>,
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    local_dispatch: Option<Arc<shared_abi::listeners::Capability>>,
    // A member Handler uses only its inward subclass dispatch binding. An escaping
    // Handler view retains the original enclosing object, without changing H identity.
    // Keep this last so subclass/cached callback owners retire before their source.
    #[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
    source: Option<Arc<native_application_abi::SourceLease>>,
}

impl Handler {
    /// Original Handler(Looper), including its first looper.mQueue field dereference.
    pub fn new_on_queue(queue: Option<&MessageQueue>) -> Result<Self, CallbackFailure> {
        let queue = queue.ok_or_else(handler_sdk::null_looper_failure)?;
        Ok(queue.create_handler(false, false))
    }
    fn source_lease(&self) -> Option<native_application_abi::SourceLease> {
        self.source.as_ref().map(|source| source.as_ref().clone())
    }

    /// Original Handler.getMain's lazy class field, distinct from new Handler(mainLooper).
    /// None is the original null-Looper constructor failure, before field assignment.
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    pub fn get_main() -> Option<Self> {
        let current = lock_unpoisoned(&MAIN_THREAD_HANDLER).clone();
        if current.is_none() {
            // Java does not synchronize construction or the final reread. Storage borrows
            // are short; a racing constructor may replace the original class slot.
            let handler = Looper::main_handler()?;
            let previous = lock_unpoisoned(&MAIN_THREAD_HANDLER).replace(handler);
            drop(previous);
        }
        lock_unpoisoned(&MAIN_THREAD_HANDLER).clone()
    }

    /// HandlerExecutor constructs this exception only after post returns false. The message
    /// uses this original Handler identity, not a client wrapper's address or a new token.
    fn executor_rejected(&self, class_name: &str) -> CallbackFailure {
        let mut message = match self.object_text(class_name) {
            Ok(text) => text,
            Err(original) => return original,
        };
        if message.try_reserve(17).is_err() {
            return CallbackFailure::from_throwable_result(native_throwable_reference_sdk::out_of_memory());
        }
        message.extend(" is shutting down".encode_utf16());
        #[cfg(target_os = "android")]
        return CallbackFailure::from_throwable_result(unsafe {
            native_throwable_reference_sdk::constructor_result(
                native_core_oj::native_throwable_sdk_owner::rejected_execution_exception(&message))
        });
        // Original Host provider remains separate from the Android CoreOj Rust artifact.
        #[cfg(not(target_os = "android"))]
        {
            use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
            use native_thread_client::{Failure, UncaughtFailure};
            extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
            let trace = unsafe { native_stack_trace_capture() };
            let description = native_throwable_text_abi::Description::utf16(
                "java.util.concurrent.RejectedExecutionException", Some(&message));
            let describe = if description.code() == 0 {
                Some(leaf::native_throwable_leaf_describe_utf8 as native_throwable_text_abi::Describe)
            } else { None };
            let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
            unsafe { CallbackFailure::from_uncaught(UncaughtFailure {
                error: Failure { payload: root, destroy: Some(leaf::native_throwable_leaf_release), describe },
                thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
                readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
                    describe, print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                    unknown_host: false, dead_system: false, thread_death: false,
                    runtime_exception: true, java_error: false,
                } },
            }) }
        }
    }

    /// Original Handler.toString body. Constructor-issued class metadata and this same
    /// object's shared Object slot are distinct from the queue's scheduling token.
    fn object_text(&self, class_override: &str) -> Result<Vec<u16>, CallbackFailure> {
        let class = if !class_override.is_empty() { class_override }
        else if let Some(dispatch) = &self.message_dispatch {
            let (name, length) = dispatch.class_name();
            unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length)) }
        } else { "android.os.Handler" };
        // A class capability is the declaring owner's immutable, nonempty original fact.
        // There is no fallback class lookup, type guessing or replacement diagnostic text.
        assert!(!class.is_empty(), "original Handler constructor class fact");
        let mut text = String::new();
        text.try_reserve_exact(class.len().saturating_add(40)).map_err(|_|
            CallbackFailure::from_throwable_result(native_throwable_reference_sdk::out_of_memory()))?;
        #[cfg(target_os = "android")]
        let hash = native_core_oj::native_java_lang_object::identity_hash_code(
            self.messenger.identity_hash_slot());
        #[cfg(not(target_os = "android"))]
        let hash = {
            extern "C" { fn native_object_sdk_hash_code(slot: *mut i32) -> i32; }
            unsafe { native_object_sdk_hash_code(self.messenger.identity_hash_slot().as_ptr()) }
        };
        use std::fmt::Write;
        write!(text, "Handler ({class}) {{{:x}}}", hash as u32).expect("reserved String formatter");
        let mut units = Vec::new();
        units.try_reserve_exact(text.len()).map_err(|_|
            CallbackFailure::from_throwable_result(native_throwable_reference_sdk::out_of_memory()))?;
        units.extend(text.encode_utf16());
        Ok(units)
    }

    /// Creates a distinct synchronous Handler on this Looper.
    pub fn new(looper: &Looper) -> Self {
        Self::with_options(looper, false, false)
    }

    /// Creates a distinct Handler with Android's asynchronous/shared flags.
    pub fn with_options(looper: &Looper, asynchronous: bool, shared: bool) -> Self {
        Self {
            queue: Arc::clone(&looper.inner),
            handler_id: NEXT_HANDLER_ID.fetch_add(1, Ordering::Relaxed),
            asynchronous,
            shared,
            messenger: HandlerMessengerCache::new(),
            message_dispatch: None,
            #[cfg(any(feature = "shared_owner", native_framework_libcore))]
            local_dispatch: None,
            source: None,
        }
    }

    /// Creates a distinct Handler identity on this Handler's existing one-per-thread queue.
    ///
    /// This is the Native construction equivalent of `new Handler(existing.getLooper(), ...)`.
    pub fn create_handler(&self, asynchronous: bool, shared: bool) -> Self {
        Self {
            queue: Arc::clone(&self.queue),
            handler_id: NEXT_HANDLER_ID.fetch_add(1, Ordering::Relaxed),
            asynchronous,
            shared,
            messenger: HandlerMessengerCache::new(),
            message_dispatch: None,
            #[cfg(any(feature = "shared_owner", native_framework_libcore))]
            local_dispatch: None,
            source: None,
        }
    }

    /// Creates an owner-specific typed view of this Handler.
    pub fn typed<E>(&self, dispatcher: Arc<dyn TypedEventDispatcher<E>>) -> TypedHandler<E>
    where
        E: Send + 'static,
    {
        TypedHandler {
            handler: self.clone(),
            target: Arc::new(TypedTarget {
                pending: Mutex::new(BTreeMap::new()),
                dispatcher,
            }),
        }
    }

    /// The existing queue reached by Handler.getLooper().getQueue(), with no new identity.
    pub fn queue(&self) -> MessageQueue {
        MessageQueue { inner: self.queue.clone() }
    }

    /// Whether this Handler is attached to the calling thread.
    pub fn is_current_thread(&self) -> bool {
        self.queue.owner_thread == thread::current().id()
    }

    /// Whether both Handler identities dispatch on the same one-per-thread Looper queue.
    ///
    /// This is the Native equivalent of comparing `Handler.getLooper().getThread()` and is used
    /// by process-shared clients whose AOSP cache key contains the Looper thread rather than the
    /// individual Handler object.
    pub fn is_same_looper(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.queue, &other.queue)
    }

    /// Object identity, unlike sharing a Looper. Cloning a Handler retains this identity.
    pub fn is_same_handler(&self, other: &Self) -> bool {
        self.handler_id == other.handler_id && self.is_same_looper(other)
    }

    /// Whether any message or callback is currently scheduled for this Handler.
    pub fn has_messages_or_callbacks(&self) -> bool {
        self.queue.lock_state().entries.iter().any(|entry| {
            matches!(&entry.kind, EntryKind::Message(message) if message.handler_id == self.handler_id)
        })
    }

    /// Whether this Handler has a message with `what` and optional identity token.
    pub fn has_messages(&self, what: i32, token: Option<ObjectToken>) -> bool {
        self.queue.lock_state().entries.iter().any(|entry| {
            matches!(
                &entry.kind,
                EntryKind::Message(message)
                    if message.handler_id == self.handler_id
                        && message.options.what == what
                        && token.map_or(true, |token| message.options.object_token == Some(token))
            )
        })
    }

    /// Whether this Handler has an equal-token message with `what`.
    pub fn has_equal_messages(&self, what: i32, equality_key: Option<u64>) -> bool {
        self.queue.lock_state()
            .entries
            .iter()
            .any(|entry| {
                matches!(
                    &entry.kind,
                    EntryKind::Message(message)
                        if message.handler_id == self.handler_id
                            && message.options.what == what
                            && equality_key.map_or(true, |key| {
                                message.options.object_equality_key == Some(key)
                            })
                )
            })
    }

    /// Whether this Handler has a callback with the requested identities.
    pub fn has_callback(&self, callback: CallbackToken, object: Option<ObjectToken>) -> bool {
        self.queue.lock_state()
            .entries
            .iter()
            .any(|entry| {
                matches!(
                    &entry.kind,
                    EntryKind::Message(message)
                        if message.handler_id == self.handler_id
                            && message.options.callback_token == Some(callback)
                            && object.map_or(true, |token| {
                                message.options.object_token == Some(token)
                            })
                )
            })
    }

    /// Removes all messages with one `what`, matching Handler.removeMessages(int).
    pub fn remove_messages(&self, what: i32) -> usize {
        self.remove_matching(|message| message.options.what == what)
    }

    /// Removes messages by `what` and reference identity.
    pub fn remove_messages_with_token(
        &self,
        what: i32,
        token: Option<ObjectToken>,
    ) -> Result<usize, HandlerError> {
        self.reject_null_if_shared(token)?;
        Ok(self.remove_matching(|message| {
            message.options.what == what
                && token.map_or(true, |token| message.options.object_token == Some(token))
        }))
    }

    /// Removes messages by `what` and equality key.
    pub fn remove_equal_messages(
        &self,
        what: i32,
        equality_key: Option<u64>,
    ) -> Result<usize, HandlerError> {
        self.reject_null_if_shared(equality_key)?;
        Ok(self.remove_matching(|message| {
            message.options.what == what
                && equality_key.map_or(true, |key| message.options.object_equality_key == Some(key))
        }))
    }

    /// Removes callbacks with a matching callback and optional object identity.
    pub fn remove_callbacks(&self, callback: CallbackToken, object: Option<ObjectToken>) -> usize {
        self.remove_matching(|message| {
            message.options.callback_token == Some(callback)
                && object.map_or(true, |token| message.options.object_token == Some(token))
        })
    }

    /// Removes every callback/message with an optional object identity.
    pub fn remove_callbacks_and_messages(
        &self,
        object: Option<ObjectToken>,
    ) -> Result<usize, HandlerError> {
        self.reject_null_if_shared(object)?;
        Ok(self.remove_matching(|message| {
            object.map_or(true, |token| message.options.object_token == Some(token))
        }))
    }

    /// Removes every callback/message with an optional equality key.
    pub fn remove_callbacks_and_equal_messages(
        &self,
        equality_key: Option<u64>,
    ) -> Result<usize, HandlerError> {
        self.reject_null_if_shared(equality_key)?;
        Ok(self.remove_matching(|message| {
            equality_key.map_or(true, |key| message.options.object_equality_key == Some(key))
        }))
    }

    fn reject_null_if_shared<T>(&self, value: Option<T>) -> Result<(), HandlerError> {
        if self.shared && value.is_none() {
            Err(HandlerError::NullTokenOnSharedHandler)
        } else {
            Ok(())
        }
    }

    fn remove_matching<F>(&self, mut matches_message: F) -> usize
    where
        F: FnMut(&MessageRecord) -> bool,
    {
        let removed = {
            let mut state = self.queue.lock_state();
            let mut removed = Vec::new();
            let mut retained = Vec::with_capacity(state.entries.len());
            for entry in std::mem::take(&mut state.entries) {
                let remove = matches!(
                    &entry.kind,
                    EntryKind::Message(message)
                        if message.handler_id == self.handler_id && matches_message(message)
                );
                if remove {
                    removed.push(entry);
                } else {
                    retained.push(entry);
                }
            }
            state.entries = retained;
            removed
        };
        let count = removed.len();
        QueueInner::discard_entries(removed);
        count
    }
}

/// Owner-specific typed payload adapter bound to one Handler identity.
pub struct TypedHandler<E> {
    handler: Handler,
    target: Arc<TypedTarget<E>>,
}

impl<E> Clone for TypedHandler<E> {
    fn clone(&self) -> Self {
        Self {
            handler: self.handler.clone(),
            target: Arc::clone(&self.target),
        }
    }
}

impl<E> TypedHandler<E>
where
    E: Send + 'static,
{
    /// Returns the underlying Handler identity for query/cancellation operations.
    pub fn handler(&self) -> &Handler {
        &self.handler
    }

    /// Enqueues an event at the current uptime.
    pub fn send(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> {
        self.send_at_time(event, self.handler.queue.clock.uptime_millis(), options)
    }

    /// Enqueues after the original signed-long delay, carried without changing its bits.
    pub fn send_delayed(
        &self,
        event: E,
        delay_millis: u64,
        options: MessageOptions,
    ) -> Result<(), HandlerError> {
        let when = delayed_uptime(self.handler.queue.clock.uptime_millis(), delay_millis as i64);
        self.send_at_time(event, when, options)
    }

    /// Enqueues at the original signed-long uptime deadline carried by these bits.
    pub fn send_at_time(
        &self,
        event: E,
        uptime_millis: u64,
        mut options: MessageOptions,
    ) -> Result<(), HandlerError> {
        if self.handler.asynchronous {
            options.asynchronous = true;
        }
        let payload_id = NEXT_PAYLOAD_ID.fetch_add(1, Ordering::Relaxed);
        lock_unpoisoned(&self.target.pending).insert(payload_id, event);
        let target: Arc<dyn ErasedMessageTarget> = self.target.clone();
        let message = MessageRecord {
            handler_id: self.handler.handler_id,
            payload_id,
            when_millis: uptime_millis,
            work_source_uid: calling_work_source_uid(),
            target: Arc::clone(&target),
            options,
            handler_source: self.handler.source.clone(),
        };
        if let Err(error) = self.handler.queue.enqueue(uptime_millis, message) {
            target.discard(payload_id);
            return Err(error);
        }
        Ok(())
    }

    /// Enqueues an event at the front of the queue; repeated front posts are LIFO.
    pub fn send_at_front(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> {
        self.send_at_time(event, 0, options)
    }

    /// Executes immediately on the Handler thread, otherwise enqueues normally.
    pub fn execute_or_send(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> {
        if self.handler.is_current_thread() {
            self.target.dispatcher.try_dispatch(event).map_err(|failure|
                HandlerError::CallbackFailed(failure))
        } else {
            self.send(event, options)
        }
    }
}

// Preserve the original tests' internal owner types; production HandlerThread is the sole
// internal Framework class compiled from thread_internal.rs over canonical SDK queue views.
#[cfg(test)]
include!("executor.rs");
#[cfg(test)]
include!("thread.rs");
mod handler_sdk;
#[allow(missing_docs)]
pub mod runnable_abi;

/// Android MessageQueue facade associated with one Looper.
#[derive(Clone)]
pub struct MessageQueue {
    inner: Arc<QueueInner>,
}

/// A back-reference to the original FD registration owner, without retaining
/// the queue through one of its own selected listeners.
/// - queue / back-reference Weak / explicit removal on the same QueueInner /
///   binding release; selected callbacks retain the existing poll/queue lease.
#[derive(Clone)]
pub struct FileDescriptorQueueBinding { queue: std::sync::Weak<QueueInner> }
impl FileDescriptorQueueBinding {
    /// Removes this fd through the original owner. None means that the actual
    /// queue has retired; callers must distinguish it from an absent listener.
    /// No selected callback, sequence or native-Looper behavior is changed.
    pub fn remove_listener(&self,fd:i32)->Option<bool>{
        let inner=self.queue.upgrade()?;
        Some(MessageQueue{inner}.remove_file_descriptor_listener(fd))
    }
}

/// Consumes the existing public SDK's owned Arc<MessageQueue> reference and
/// projects that facade's SAME QueueInner. This never constructs another queue.
/// # Safety
/// owned is non-null and comes from client MessageQueue::clone() followed by
/// into_owned_native_handle in this same runtime/version. Transfer exactly one
/// unconsumed owner reference; no borrowed pointer or other handle is accepted.
pub unsafe fn queue_from_public_handle(owned:*const std::ffi::c_void)->MessageQueue{
    let public=Arc::from_raw(owned.cast::<MessageQueue>());
    MessageQueue{inner:Arc::clone(&public.inner)}
}

impl MessageQueue {
    /// A weak owner binding for an FD listener's original unregister boundary.
    /// The listener keeps its actual FD/callback; it must not strongly retain
    /// this QueueInner through its own registration.
    pub fn file_descriptor_binding(&self)->FileDescriptorQueueBinding{
        FileDescriptorQueueBinding{queue:Arc::downgrade(&self.inner)}
    }
    /// Returns whether this is the MessageQueue attached to the calling thread.
    pub fn is_current_thread(&self) -> bool {
        self.inner.owner_thread == thread::current().id()
    }

    /// Returns whether two handles refer to the same one-per-thread MessageQueue identity.
    pub fn is_same_queue(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// Sets the ATrace tag used around each message dispatch on this Looper.
    pub fn set_trace_tag(&self, trace_tag: u64) {
        self.inner.trace_tag.store(trace_tag, Ordering::Relaxed);
    }

    /// Sets Android's slow-dispatch and slow-delivery warning thresholds for this Looper.
    pub fn set_slow_log_thresholds(
        &self,
        slow_dispatch_threshold_millis: u64,
        slow_delivery_threshold_millis: u64,
    ) {
        self.inner
            .slow_dispatch_threshold_millis
            .store(slow_dispatch_threshold_millis, Ordering::Relaxed);
        self.inner
            .slow_delivery_threshold_millis
            .store(slow_delivery_threshold_millis, Ordering::Relaxed);
    }

    /// Creates a distinct Handler attached to this queue's Looper.
    pub fn create_handler(&self, asynchronous: bool, shared: bool) -> Handler {
        Handler {
            queue: Arc::clone(&self.inner),
            handler_id: NEXT_HANDLER_ID.fetch_add(1, Ordering::Relaxed),
            asynchronous,
            shared,
            messenger: HandlerMessengerCache::new(),
            message_dispatch: None,
            #[cfg(any(feature = "shared_owner", native_framework_libcore))]
            local_dispatch: None,
            source: None,
        }
    }

    /// Returns true when the queue is empty or its head is scheduled in the future.
    pub fn is_idle(&self) -> bool {
        let state = self.inner.lock_state();
        let now = self.inner.clock.uptime_millis();
        state
            .entries
            .first()
            .map_or(true, |entry| (now as i64) < entry.when_millis)
    }

    /// Returns whether libutils Looper is currently polling and the queue is not quitting.
    pub fn is_polling(&self) -> bool {
        let state = self.inner.lock_state();
        !state.quitting && self.inner.native_is_polling()
    }

    /// Registers one idle handler and returns its exact registration token.
    pub fn add_idle_handler(&self, handler: Arc<dyn IdleHandler>) -> IdleHandlerToken {
        let token = IdleHandlerToken(NEXT_IDLE_HANDLER_ID.fetch_add(1, Ordering::Relaxed));
        self.inner.lock_state()
            .idle_handlers
            .insert(token.0, handler);
        token
    }

    /// Removes one idle-handler registration.
    pub fn remove_idle_handler(&self, token: IdleHandlerToken) -> bool {
        let removed = {
            let mut state = self.inner.lock_state();
            state.idle_handlers.remove(&token.0)
        };
        let existed = removed.is_some();
        drop(removed);
        existed
    }

    /// Adds or replaces a file-descriptor listener.
    pub fn add_file_descriptor_listener(
        &self,
        fd: i32,
        events: i32,
        listener: Arc<dyn FileDescriptorEventListener>,
    ) -> io::Result<()> {
        if fd < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "file descriptor must be non-negative",
            ));
        }
        if events == 0 {
            self.remove_file_descriptor_listener(fd);
            return Ok(());
        }
        let watched = events | FD_EVENT_ERROR;
        let replaced = {
            let mut state = self.inner.lock_state();
            if state.disposed {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "message queue has been disposed",
                ));
            }
            if state
                .fd_records
                .get(&fd)
                .map_or(false, |record| record.events == events)
            {
                return Ok(());
            }
            // AOSP compares both record identity and its per-record sequence after invoking the
            // listener. A process-unique sequence provides the same ABA protection when a
            // callback removes and re-adds the same numeric fd before returning.
            let sequence = NEXT_FD_RECORD_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let replaced = state.fd_records.insert(
                fd,
                FileDescriptorRecord {
                    events: watched,
                    listener,
                    sequence,
                },
            );
            // MessageQueue updates its Java record and native Looper registration under the
            // same monitor. Preserve that serialization so an older cross-thread producer cannot
            // overwrite a newer event mask after dropping the Rust state lock.
            self.inner.native_set_fd_events(fd, watched);
            replaced
        };
        // The old listener may reenter MessageQueue from Drop. Publish the replacement to both
        // Rust state and libutils first, then release the old owner outside the queue lock.
        drop(replaced);
        Ok(())
    }

    /// Removes a file-descriptor listener if present.
    pub fn remove_file_descriptor_listener(&self, fd: i32) -> bool {
        let removed = {
            let mut state = self.inner.lock_state();
            let removed = state.fd_records.remove(&fd);
            if removed.is_some() {
                // Serialize the native removal with state publication for the same reason as add.
                self.inner.native_set_fd_events(fd, 0);
            }
            removed
        };
        let existed = removed.is_some();
        drop(removed);
        existed
    }

    /// Posts a synchronization barrier at the current uptime.
    pub fn post_sync_barrier(&self) -> Result<SyncBarrierToken, SyncBarrierError> {
        self.post_sync_barrier_at(self.inner.clock.uptime_millis())
    }

    /// Posts a synchronization barrier at an absolute uptime deadline.
    pub fn post_sync_barrier_at(
        &self,
        when_millis: u64,
    ) -> Result<SyncBarrierToken, SyncBarrierError> {
        let mut state = self.inner.lock_state();
        if state.quitting {
            return Err(SyncBarrierError::QueueClosed);
        }
        let token = SyncBarrierToken(state.next_barrier_token);
        state.next_barrier_token = state.next_barrier_token.wrapping_add(1);
        let when_millis = when_millis as i64;
        let entry = QueueEntry {
            when_millis,
            kind: EntryKind::Barrier(token),
        };
        let position = if when_millis == 0 {
            0
        } else {
            state
                .entries
                .iter()
                .position(|queued| when_millis < queued.when_millis)
                .unwrap_or(state.entries.len())
        };
        // Android deliberately does not wake when installing a barrier.
        state.entries.insert(position, entry);
        Ok(token)
    }

    /// Removes an existing synchronization barrier and performs Android's exact wake check.
    pub fn remove_sync_barrier(&self, token: SyncBarrierToken) -> Result<(), SyncBarrierError> {
        {
            let mut state = self.inner.lock_state();
            let Some(index) = state.entries.iter().position(|entry| {
                matches!(entry.kind, EntryKind::Barrier(candidate) if candidate == token)
            }) else {
                return Err(SyncBarrierError::NotFound);
            };
            state.entries.remove(index);
            let should_wake = index == 0
                && state
                    .entries
                    .first()
                    .map_or(true, |entry| matches!(entry.kind, EntryKind::Message(_)))
                && !state.quitting;
            if should_wake { self.inner.native_wake(); }
        }
        Ok(())
    }

    /// Quits immediately or after retaining only messages already due at this instant.
    pub fn quit(&self, safely: bool) -> Result<(), LooperError> {
        if !self.inner.quit_allowed {
            return Err(LooperError::MainLooperCannotQuit);
        }
        let removed = {
            let mut state = self.inner.lock_state();
            if state.quitting {
                return Ok(());
            }
            state.quitting = true;
            let removed = if safely {
                let now = self.inner.clock.uptime_millis();
                let split = state
                    .entries
                    .iter()
                    .position(|entry| entry.when_millis > now as i64)
                    .unwrap_or(state.entries.len());
                state.entries.split_off(split)
            } else {
                std::mem::take(&mut state.entries)
            };
            self.inner.native_wake();
            removed
        };
        QueueInner::discard_entries(removed);
        Ok(())
    }

    /// Drains Looper diagnostics accumulated since the previous call.
    #[cfg(test)]
    pub fn drain_diagnostics(&self) -> Vec<LooperDiagnostic> {
        std::mem::take(&mut self.inner.lock_state().diagnostics)
    }

    /// Returns the current number of queued messages and barriers.
    pub fn pending_entry_count(&self) -> usize {
        self.inner.lock_state().entries.len()
    }
}

/// One prepared per-thread Looper and its single shared MessageQueue.
pub struct Looper {
    inner: Arc<QueueInner>,
    is_main: bool,
    // Android's Looper belongs to the thread that prepared it. Handler/MessageQueue handles are
    // cross-thread producers, but the polling owner itself must never migrate to another thread.
    _thread_affinity: PhantomData<Rc<()>>,
}

impl Looper {
    /// Prepares a normal, quittable Looper on the current thread.
    pub fn prepare_current_thread() -> Result<Self, LooperError> {
        Self::prepare_with_clock(true, false, Arc::new(SystemUptimeClock))
    }

    /// Prepares the process main, unquittable Looper on the current thread.
    pub fn prepare_main_thread() -> Result<Self, LooperError> {
        Self::prepare_with_clock(false, true, Arc::new(SystemUptimeClock))
    }

    /// Prepares a Looper with an injected uptime clock for deterministic owner tests.
    #[doc(hidden)]
    pub fn prepare_with_clock(
        quit_allowed: bool,
        is_main: bool,
        clock: Arc<dyn UptimeClock>,
    ) -> Result<Self, LooperError> {
        Self::prepare_with_clock_and_name(quit_allowed, is_main, clock, current_thread_name())
    }

    fn prepare_with_clock_and_name(
        quit_allowed: bool,
        is_main: bool,
        clock: Arc<dyn UptimeClock>,
        thread_name: CString,
    ) -> Result<Self, LooperError> {
        let already_prepared = THREAD_LOOPER_PREPARED.with(|prepared| {
            let previous = prepared.get();
            if !previous {
                prepared.set(true);
            }
            previous
        });
        if already_prepared {
            return Err(LooperError::AlreadyPrepared);
        }
        let inner = Arc::new(QueueInner { storage: std::mem::ManuallyDrop::new(QueueInnerData {
            monitor: native_monitor_client::Monitor::new(),
            state: Mutex::new(QueueState::default()),
            native: NativeLooper::empty(),
            clock,
            quit_allowed,
            owner_thread: thread::current().id(),
            owner_tid: current_thread_tid(),
            original_thread: native_thread_client::Thread::current(),
            #[cfg(all(any(feature = "shared_owner", native_framework_libcore), target_os = "android"))]
            looper_identity_hash: std::sync::atomic::AtomicI32::new(0),
            thread_name,
            in_loop: AtomicBool::new(false),
            native_callback_active: AtomicBool::new(false),
            expected_identity: Mutex::new(None),
            trace_tag: AtomicU64::new(0),
            slow_dispatch_threshold_millis: AtomicU64::new(0),
            slow_delivery_threshold_millis: AtomicU64::new(0),
            slow_delivery_detected: AtomicBool::new(false),
        }), });
        if let Err(error) = inner.native.initialize(&inner) {
            THREAD_LOOPER_PREPARED.with(|prepared| prepared.set(false));
            return Err(error);
        }
        THREAD_LOOPER.with(|current| {
            *current.borrow_mut() = Some(ThreadLooperRegistration {
                inner: Arc::clone(&inner),
            });
        });
        if is_main {
            // API 34 publishes sMainLooper under the Looper.class monitor *after* prepare(false)
            // has installed the calling thread's ordinary thread-local Looper.  Keep the test
            // and publication in one critical section: checking before native initialization
            // lets two concurrent process-entry threads both succeed and silently replace the
            // process main identity.  On the losing path the per-thread registration deliberately
            // remains prepared, matching Java's ordering when prepareMainLooper throws because a
            // main Looper was already published.
            let mut main = lock_unpoisoned(&MAIN_LOOPER);
            if main.is_some() {
                return Err(LooperError::MainLooperAlreadyPrepared);
            }
            *main = Some(Arc::clone(&inner));
        }
        Ok(Self {
            inner,
            is_main,
            _thread_affinity: PhantomData,
        })
    }

    /// Returns the calling thread's already-prepared MessageQueue, matching `Looper.myLooper`.
    pub fn current_queue() -> Option<MessageQueue> {
        THREAD_LOOPER
            .try_with(|current| {
                current.borrow().as_ref().map(|registration| MessageQueue {
                    inner: Arc::clone(&registration.inner),
                })
            })
            .ok()
            .flatten()
    }

    /// Tests the original main Looper field without allocating a Handler identity.
    pub fn has_main_looper() -> bool { lock_unpoisoned(&MAIN_LOOPER).is_some() }

    /// Retains the original main Looper's queue without constructing an extra Handler.
    pub fn main_queue() -> Option<MessageQueue> {
        lock_unpoisoned(&MAIN_LOOPER).as_ref().map(|inner| MessageQueue { inner: Arc::clone(inner) })
    }

    /// Original Looper.getMainLooper().getThread() identity, without allocating a Handler.
    pub fn is_current_main_thread() -> bool {
        lock_unpoisoned(&MAIN_LOOPER).as_ref()
            .map_or(false, |queue| queue.owner_thread == thread::current().id())
    }

    /// Returns a new Handler on the already-prepared process main Looper.
    pub fn main_handler() -> Option<Handler> {
        lock_unpoisoned(&MAIN_LOOPER).as_ref().map(|inner| Handler {
            queue: Arc::clone(inner),
            handler_id: NEXT_HANDLER_ID.fetch_add(1, Ordering::Relaxed),
            asynchronous: false,
            shared: false,
            messenger: HandlerMessengerCache::new(),
            message_dispatch: None,
            #[cfg(any(feature = "shared_owner", native_framework_libcore))]
            local_dispatch: None,
            source: None,
        })
    }

    /// Returns the one MessageQueue owned by this Looper.
    pub fn queue(&self) -> MessageQueue {
        MessageQueue {
            inner: Arc::clone(&self.inner),
        }
    }

    /// Returns whether the caller is the Looper's owner thread.
    pub fn is_current_thread(&self) -> bool {
        self.inner.owner_thread == thread::current().id()
    }

    /// Returns whether this Looper was designated as the process main Looper.
    pub fn is_main(&self) -> bool {
        self.is_main
    }

    /// Sets the ATrace tag used around each message dispatch.
    pub fn set_trace_tag(&self, trace_tag: u64) {
        self.inner.trace_tag.store(trace_tag, Ordering::Relaxed);
    }

    /// Sets slow-dispatch and slow-delivery thresholds in milliseconds.
    pub fn set_slow_log_thresholds(
        &self,
        slow_dispatch_threshold_millis: u64,
        slow_delivery_threshold_millis: u64,
    ) {
        self.queue().set_slow_log_thresholds(
            slow_dispatch_threshold_millis,
            slow_delivery_threshold_millis,
        );
    }

    /// Dispatches one message, or returns after the supplied maximum wait.
    pub fn poll_once(&self, maximum_wait_millis: i32) -> Result<PollResult, LooperError> {
        self.inner.ensure_owner_thread()?;
        self.next_and_dispatch(Some(maximum_wait_millis), -1)
    }

    /// Runs until the queue is quit.
    pub fn run(&self) -> Result<(), LooperError> {
        self.inner.ensure_owner_thread()?;
        if self.inner.in_loop.swap(true, Ordering::AcqRel) {
            crate::native_log_wtf::warning(
                crate::native_log_wtf::SYSTEM, "Looper",
                "Loop again would have the queued messages be executed before this one completed.",
            );
            #[cfg(test)]
            self.inner.lock_state()
                .diagnostics
                .push(LooperDiagnostic::RecursiveLoop);
        }
        self.inner
            .slow_delivery_detected
            .store(false, Ordering::Relaxed);
        let thread_name = &self.inner.thread_name;
        let threshold_override_millis =
            unsafe { native_handler_slow_threshold_override(thread_name.as_ptr()) };
        loop {
            match self.next_and_dispatch(None, threshold_override_millis) {
                Ok(PollResult::Quit) => return Ok(()),
                Ok(PollResult::Dispatched | PollResult::Woken) => {}
                Err(error) => return Err(error),
            }
        }
        // API-34 Looper.loop does not reset mInLoop on either return or failure.
    }

    fn next_and_dispatch(
        &self,
        maximum_wait_millis: Option<i32>,
        threshold_override_millis: i32,
    ) -> Result<PollResult, LooperError> {
        #[cfg(any(feature = "shared_owner", native_framework_libcore))]
        self.inner.release_retired_local();
        if self.inner.lock_state().disposed { return Ok(PollResult::Quit); }
        let expected_identity = self.inner.ensure_loop_identity();
        let start = self.inner.clock.uptime_millis();
        let maximum_deadline = maximum_wait_millis
            .and_then(|wait| (wait >= 0).then(|| start.saturating_add(wait as u64)));
        let mut idle_handlers_ran = false;
        let mut next_poll_timeout = 0;

        loop {
            // Reentrant callbacks may have completed disposal during this next() invocation.
            if self.inner.lock_state().disposed { return Ok(PollResult::Quit); }
            if next_poll_timeout != 0 {
                flush_pending_commands();
            }
            let bounded_timeout = bound_poll_timeout(
                next_poll_timeout,
                maximum_deadline,
                self.inner.clock.uptime_millis(),
            );
            let _poll_result = self.inner.native_poll_once(bounded_timeout)?;
            #[cfg(any(feature = "shared_owner", native_framework_libcore))]
            self.inner.release_retired_local();
            // JNI MessageQueue rethrows a listener exception before Java's next() examines the
            // native poll result or dequeues another Message. Keep that ordering while avoiding
            // an unwind through libutils' C++ callback frame.
            self.inner.resume_pending_fd_panic()?;
            // android_os_MessageQueue's nativePollOnce intentionally discards libutils'
            // POLL_* result. In particular, POLL_ERROR does not convert a live Java queue into
            // a quitting queue; MessageQueue.next continues through its ordinary state machine.

            let now = self.inner.clock.uptime_millis();
            if let Some(message) = self.inner.take_dispatchable(now) {
                self.inner
                    .dispatch_message(message, expected_identity, threshold_override_millis)
                    .map_err(LooperError::CallbackFailed)?;
                return Ok(PollResult::Dispatched);
            }

            let (quitting, idle_snapshot, dispatchable_deadline) = {
                let mut state = self.inner.lock_state();
                let quitting = state.quitting;
                let head_is_future = state
                    .entries
                    .first()
                    .map_or(true, |entry| (now as i64) < entry.when_millis);
                let idle_snapshot = if !idle_handlers_ran && head_is_future {
                    Some(
                        state
                            .idle_handlers
                            .iter()
                            .map(|(id, handler)| (*id, Arc::clone(handler)))
                            .collect::<Vec<_>>(),
                    )
                } else {
                    None
                };
                let dispatchable_deadline = match state.entries.first().map(|entry| &entry.kind) {
                    Some(EntryKind::Barrier(_)) => state
                        .entries
                        .iter()
                        .find(|entry| entry.is_asynchronous_message())
                        .map(|entry| entry.when_millis),
                    Some(EntryKind::Message(_)) => {
                        state.entries.first().map(|entry| entry.when_millis)
                    }
                    None => None,
                };
                if idle_snapshot.as_ref().map_or(true, Vec::is_empty) {
                    state.blocked = true;
                }
                (quitting, idle_snapshot, dispatchable_deadline)
            };

            if quitting {
                self.inner.dispose();
                return Ok(PollResult::Quit);
            }

            if let Some(handlers) = idle_snapshot {
                if !handlers.is_empty() {
                    for (id, handler) in handlers {
                        let keep = match catch_unwind(AssertUnwindSafe(|| handler.queue_idle())) {
                            Ok(Ok(keep)) => keep,
                            Ok(Err(error)) => {
                                #[cfg(test)]
                                let detail = error.to_string();
                                // Log.wtf receives the same owned original Throwable capability.
                                // Unknown failures retain their payload without guessing readout.
                                unsafe { crate::native_log_wtf::wtf_exception(
                                    crate::native_log_wtf::MAIN, "MessageQueue",
                                    "IdleHandler threw exception", error.into_log_cause(),
                                ) }.map_err(|failure| {
                                    #[cfg(target_os = "android")]
                                    {
                                        let failure = failure.into_callback_failure();
                                        // Recover the same canonical CF, including its source
                                        // and first opaque capture; do not rebuild at this catch.
                                        unsafe { CallbackFailure::from_owned_runtime_handle(
                                            failure.into_owned_handle()) }
                                    }
                                    #[cfg(not(target_os = "android"))]
                                    { CallbackFailure::new(failure) }
                                }).map_err(LooperError::CallbackFailed)?;
                                #[cfg(test)]
                                self.inner.lock_state().diagnostics.push(
                                    LooperDiagnostic::IdleHandlerFailed(IdleHandlerToken(id), detail),
                                );
                                false
                            }
                            Err(panic) => {
                                // Host unwind carries a real Rust panic payload, never a
                                // fabricated Java Throwable. Device panic=abort is unchanged.
                                let detail = panic.downcast_ref::<String>().map(String::as_str)
                                    .or_else(|| panic.downcast_ref::<&str>().copied())
                                    .unwrap_or("Rust panic with non-text payload");
                                crate::native_log_wtf::wtf(
                                    crate::native_log_wtf::MAIN, "MessageQueue",
                                    "IdleHandler threw exception", Some(detail),
                                );
                                #[cfg(test)]
                                self.inner.lock_state().diagnostics.push(
                                    LooperDiagnostic::IdleHandlerPanicked(IdleHandlerToken(id)),
                                );
                                false
                            }
                        };
                        if !keep {
                            let removed = { self.inner.lock_state().idle_handlers.remove(&id) };
                            drop(removed);
                        }
                    }
                    next_poll_timeout = 0;
                    // Android runs each idle-handler snapshot only once per call to next().
                    idle_handlers_ran = true;
                    continue;
                }
                idle_handlers_ran = true;
            }

            if let Some(deadline) = maximum_deadline {
                if now >= deadline {
                    self.inner.lock_state().blocked = false;
                    return Ok(PollResult::Woken);
                }
            }
            next_poll_timeout = dispatchable_deadline.map_or(-1, |deadline| {
                if (now as i64) < deadline {
                    // Same Java long subtraction and Integer.MAX_VALUE poll cap.
                    deadline.wrapping_sub(now as i64).min(i64::from(i32::MAX)) as i32
                } else {
                    0
                }
            });

            if maximum_wait_millis == Some(0) {
                self.inner.lock_state().blocked = false;
                return Ok(PollResult::Woken);
            }
        }
    }
}

fn bound_poll_timeout(timeout: i32, maximum_deadline: Option<u64>, now: u64) -> i32 {
    let Some(deadline) = maximum_deadline else {
        return timeout;
    };
    let remaining = i32::try_from(deadline.saturating_sub(now)).unwrap_or(i32::MAX);
    if timeout < 0 {
        remaining
    } else {
        timeout.min(remaining)
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
    use std::io::{Read, Write};
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::UnixStream;

    struct ExplicitFailure(CallbackFailure);

    impl TypedEventDispatcher<()> for ExplicitFailure {
        fn dispatch(&self, _: ()) { unreachable!("runtime must use fallible dispatch") }
        fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
            assert_eq!(calling_work_source_uid(), 10_321);
            Err(self.0.clone())
        }
    }
    impl IdleHandler for ExplicitFailure {
        fn queue_idle(&self) -> Result<bool, CallbackFailure> { Err(self.0.clone()) }
    }
    impl FileDescriptorEventListener for ExplicitFailure {
        fn on_file_descriptor_events(&self, _: i32, _: i32) -> Result<i32, CallbackFailure> {
            Err(self.0.clone())
        }
    }
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct FakeClock {
        now: AtomicU64,
    }

    impl FakeClock {
        fn at(now: u64) -> Self {
            Self {
                now: AtomicU64::new(now),
            }
        }

        fn set(&self, now: u64) {
            self.now.store(now, Ordering::Release);
        }
    }

    impl UptimeClock for FakeClock {
        fn uptime_millis(&self) -> u64 {
            self.now.load(Ordering::Acquire)
        }
    }

    fn on_fresh_thread<R, F>(operation: F) -> R
    where
        R: Send + 'static,
        F: FnOnce() -> R + Send + 'static,
    {
        thread::spawn(operation).join().expect("Looper test thread")
    }

    fn recording_handler<E>(
        looper: &Looper,
        asynchronous: bool,
        output: Arc<Mutex<Vec<E>>>,
    ) -> TypedHandler<E>
    where
        E: Send + 'static,
    {
        Handler::with_options(looper, asynchronous, false).typed(Arc::new(move |event: E| {
            lock_unpoisoned(&output).push(event);
        }))
    }

    #[test]
    fn front_is_lifo_and_equal_deadlines_are_stable_across_handlers() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(100));
            let looper = Looper::prepare_with_clock(true, false, clock).unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let first = recording_handler(&looper, false, Arc::clone(&output));
            let second = recording_handler(&looper, false, Arc::clone(&output));

            first
                .send_at_time("first", 100, MessageOptions::default())
                .unwrap();
            second
                .send_at_time("second", 100, MessageOptions::default())
                .unwrap();
            first
                .send_at_front("front-one", MessageOptions::default())
                .unwrap();
            second
                .send_at_front("front-two", MessageOptions::default())
                .unwrap();

            for _ in 0..4 {
                assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            }
            assert_eq!(
                *lock_unpoisoned(&output),
                vec!["front-two", "front-one", "first", "second"]
            );
        });
    }

    #[test]
    fn signed_absolute_deadlines_preserve_front_and_equal_time_order() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(100));
            let looper = Looper::prepare_with_clock(true, false, clock).unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&output));
            for (event, when) in [
                ("future", i64::MAX), ("due", 100), ("negative", -1),
                ("minimum-first", i64::MIN), ("minimum-second", i64::MIN),
            ] {
                handler.send_at_time(event, when as u64, MessageOptions::default()).unwrap();
            }
            handler.send_at_front("front", MessageOptions::default()).unwrap();
            assert!(!looper.queue().is_idle());
            for _ in 0..5 {
                assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            }
            assert_eq!(*lock_unpoisoned(&output),
                vec!["front", "minimum-first", "minimum-second", "negative", "due"]);
            assert!(looper.queue().is_idle());
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Woken);
        });
    }

    #[test]
    fn delayed_long_addition_wraps_and_only_negative_delay_is_zeroed() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(100));
            let looper = Looper::prepare_with_clock(true, false, clock.clone()).unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&output));
            handler.send_delayed("wrapped", i64::MAX as u64, MessageOptions::default()).unwrap();
            handler.send_delayed("negative-delay", (-1_i64) as u64, MessageOptions::default()).unwrap();
            handler.send_delayed("future", 1, MessageOptions::default()).unwrap();
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Woken);
            clock.set(101);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(*lock_unpoisoned(&output), vec!["wrapped", "negative-delay", "future"]);
        });
    }

    #[test]
    fn synchronization_barrier_dispatches_and_wakes_for_earliest_async_message() {
        let (setup_tx, setup_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let owner = thread::spawn(move || {
            let looper = Looper::prepare_current_thread().unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let synchronous = recording_handler(&looper, false, Arc::clone(&output));
            let asynchronous = recording_handler(&looper, true, Arc::clone(&output));
            let queue = looper.queue();
            let barrier = queue.post_sync_barrier().unwrap();
            synchronous.send("sync", MessageOptions::default()).unwrap();
            setup_tx.send((asynchronous, queue, barrier)).unwrap();

            let started = Instant::now();
            assert_eq!(looper.poll_once(2_000).unwrap(), PollResult::Dispatched);
            result_tx
                .send((lock_unpoisoned(&output).clone(), started.elapsed()))
                .unwrap();
            assert_eq!(looper.poll_once(2_000).unwrap(), PollResult::Dispatched);
            result_tx
                .send((lock_unpoisoned(&output).clone(), started.elapsed()))
                .unwrap();
        });

        let (asynchronous, queue, barrier) = setup_rx.recv().unwrap();
        thread::sleep(Duration::from_millis(30));
        asynchronous
            .send("async", MessageOptions::default())
            .unwrap();
        let (first, elapsed) = result_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(first, vec!["async"]);
        assert!(elapsed < Duration::from_secs(1));
        queue.remove_sync_barrier(barrier).unwrap();
        let (second, _) = result_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(second, vec!["async", "sync"]);
        owner.join().unwrap();
    }

    #[test]
    fn cancellation_matches_handler_callback_identity_and_shared_null_rules() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(0));
            let looper = Looper::prepare_with_clock(true, false, clock).unwrap();
            let handler = Handler::new(&looper);
            let typed = handler.typed(Arc::new(|_: i32| {}));
            let object = ObjectToken::new();
            let callback = CallbackToken::new();
            typed
                .send_at_time(
                    1,
                    100,
                    MessageOptions {
                        what: 7,
                        object_token: Some(object),
                        object_equality_key: Some(44),
                        callback_token: Some(callback),
                        asynchronous: false,
                    },
                )
                .unwrap();
            typed
                .send_at_time(
                    2,
                    100,
                    MessageOptions {
                        what: 7,
                        ..MessageOptions::default()
                    },
                )
                .unwrap();
            assert!(handler.has_messages(7, Some(object)));
            assert!(handler.has_equal_messages(7, Some(44)));
            assert!(handler.has_callback(callback, Some(object)));
            assert_eq!(handler.remove_callbacks(callback, Some(object)), 1);
            assert_eq!(handler.remove_messages(7), 1);

            let shared = Handler::with_options(&looper, false, true);
            assert_eq!(
                shared.remove_callbacks_and_messages(None),
                Err(HandlerError::NullTokenOnSharedHandler)
            );
            assert_eq!(shared.remove_messages(7), 0);
        });
    }

    #[test]
    fn quit_safely_keeps_due_messages_rejects_posts_and_drops_future_payloads() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(50));
            let looper = Looper::prepare_with_clock(true, false, clock).unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&output));
            handler
                .send_at_time("due", 50, MessageOptions::default())
                .unwrap();
            handler
                .send_at_time("future", 51, MessageOptions::default())
                .unwrap();
            handler.send_at_time("negative", (-1_i64) as u64, MessageOptions::default()).unwrap();
            looper.queue().quit(true).unwrap();
            assert_eq!(
                handler.send("rejected", MessageOptions::default()),
                Err(HandlerError::QueueClosed)
            );
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Quit);
            assert_eq!(*lock_unpoisoned(&output), vec!["negative", "due"]);
        });
    }

    #[test]
    fn idle_handler_reentrant_post_runs_before_polling_again() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(0));
            let looper = Looper::prepare_with_clock(true, false, clock).unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&output));
            let posted = handler.clone();
            looper.queue().add_idle_handler(Arc::new(move || {
                posted.send("from-idle", MessageOptions::default()).unwrap();
                false
            }));
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(*lock_unpoisoned(&output), vec!["from-idle"]);
        });
    }

    fn assert_callback_failure_future_lifetime(looper: &Looper, error: CallbackFailure) {
    // The same CallbackFailure owner must survive FutureTask's retained outcome and
    // independent get-cause leases. Exercise opaque and original typed producers in
    // this existing failure/lifetime regression, without synthesizing a new Throwable.
    let typed = Handler::new(looper).executor_rejected("android.os.Handler");
    let boxed = CallbackFailure::from_boxed(Box::new(io::Error::new(
        io::ErrorKind::Other, "boxed opaque failure")));
    // Ordinary opaque error construction/transport keeps the error alone.
    // Full Native diagnostics belong to the actual uncaught boundary.
    for failure in [error, boxed, typed] {
        let description = failure.to_string();
        let original = failure.uncaught();
        let original_context = original.as_ref().map(|value| value.readout.context);
        if let Some(original) = original { unsafe {
            original.error.destroy.unwrap()(original.error.payload);
        } }
        let retained = Arc::downgrade(&failure.0);
        // Guard/source packaging retains the same original failure.
        let guarded = failure.clone();
        assert_eq!(guarded, failure);
        drop(guarded);
        let completion = failure.into_future_completion();
        assert!(!completion.is_normal());
        let duplicate = completion.clone();
        let cause = completion.clone_failure();
        drop(completion);
        drop(duplicate);
        assert!(retained.upgrade().is_some());
        if let Some(context) = original_context {
            assert_eq!(cause.readout.context, context);
            assert!(cause.readout.operations.runtime_exception);
            assert!(unsafe { cause.readout.root() }.is_some());
        } else {
            assert!(cause.readout.context.is_null());
            assert!(cause.error.describe.is_some());
            assert!(matches!(unsafe {
                cause.print_stack.unwrap()(cause.error.payload, std::ptr::null())
            }, native_throwable_print_abi::CallResult::FormatCode(
                native_throwable_print_abi::FormatCode::UnsupportedReadout)));
        }
        let cause = unsafe { CallbackFailure::from_uncaught(cause) };
        if original_context.is_none() {
            assert_eq!(cause.to_string(), description);
        }
        drop(cause);
        assert!(retained.upgrade().is_none());
    }
    }

    #[test]
    fn callback_failure_future_lifetime_preserves_original_error() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(0));
            let looper = Looper::prepare_with_clock(true, false, clock).unwrap();
            let error = CallbackFailure::new(io::Error::new(io::ErrorKind::Other, "explicit idle failure"));
            assert_callback_failure_future_lifetime(&looper, error);
        });
    }

    #[test]
    fn idle_handler_failure_is_logged_removed_and_does_not_stop_the_queue() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(0));
            let looper = Looper::prepare_with_clock(true, false, clock).unwrap();
            #[cfg(panic = "unwind")]
            {
                let token = looper
                    .queue()
                    .add_idle_handler(Arc::new(|| panic!("idle failure")));

                assert_eq!(looper.poll_once(0).unwrap(), PollResult::Woken);
                assert!(!looper.queue().remove_idle_handler(token));
                assert_eq!(
                    looper.queue().drain_diagnostics(),
                    vec![LooperDiagnostic::IdleHandlerPanicked(token)]
                );
            }
            // Log.wtf's Throwable overload needs the original print/readout capability;
            // an opaque Native IO error deliberately cannot masquerade as a Throwable.
            let error = Handler::new(&looper).executor_rejected("android.os.Handler");
            let token = looper.queue().add_idle_handler(Arc::new(ExplicitFailure(error.clone())));
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Woken);
            assert!(!looper.queue().remove_idle_handler(token));
            assert_eq!(looper.queue().drain_diagnostics(),
                vec![LooperDiagnostic::IdleHandlerFailed(token, error.to_string())]);

            assert_callback_failure_future_lifetime(&looper, error);
        });
    }

    #[test]
    fn fd_listener_runs_inside_native_poll_and_can_post_typed_work() {
        on_fresh_thread(|| {
            let looper = Looper::prepare_current_thread().unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&output));
            let (reader, mut writer) = UnixStream::pair().unwrap();
            let fd = reader.as_raw_fd();
            let reader = Arc::new(Mutex::new(reader));
            let callback_reader = Arc::clone(&reader);
            let callback_handler = handler;
            looper
                .queue()
                .add_file_descriptor_listener(
                    fd,
                    FD_EVENT_INPUT,
                    Arc::new(move |ready_fd, events| {
                        assert_eq!(ready_fd, fd);
                        assert_ne!(events & FD_EVENT_INPUT, 0);
                        let mut byte = [0_u8; 1];
                        lock_unpoisoned(&callback_reader)
                            .read_exact(&mut byte)
                            .unwrap();
                        callback_handler
                            .send(byte[0], MessageOptions::default())
                            .unwrap();
                        0
                    }),
                )
                .unwrap();
            writer.write_all(&[9]).unwrap();
            assert_eq!(looper.poll_once(1_000).unwrap(), PollResult::Dispatched);
            assert_eq!(*lock_unpoisoned(&output), vec![9]);
            assert!(!looper.queue().remove_file_descriptor_listener(fd));
        });
    }

    #[test]
    fn fd_listener_failure_resumes_after_native_poll_before_message_dispatch() {
        on_fresh_thread(|| {
            let looper = Looper::prepare_current_thread().unwrap();
            let (reader, mut writer) = UnixStream::pair().unwrap();
            let fd = reader.as_raw_fd();
            writer.write_all(&[1]).unwrap();
            #[cfg(panic = "unwind")]
            {
                looper
                    .queue()
                    .add_file_descriptor_listener(
                        fd,
                        FD_EVENT_INPUT,
                        Arc::new(move |_ready_fd, _events| panic!("fd failure")),
                    )
                    .unwrap();

                let result = catch_unwind(AssertUnwindSafe(|| looper.poll_once(1_000)));
                assert!(result.is_err());
                assert_eq!(
                    looper.queue().drain_diagnostics(),
                    vec![LooperDiagnostic::FileDescriptorCallbackPanicked(fd)]
                );
                assert!(!looper.queue().remove_file_descriptor_listener(fd));
            }
            let error = CallbackFailure::new(io::Error::new(io::ErrorKind::Other, "explicit FD failure"));
            looper.queue().add_file_descriptor_listener(fd, FD_EVENT_INPUT,
                Arc::new(ExplicitFailure(error.clone()))).unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&output));
            handler.send(1, MessageOptions::default()).unwrap();
            assert_eq!(looper.poll_once(1_000), Err(LooperError::CallbackFailed(error)));
            assert!(lock_unpoisoned(&output).is_empty());
            assert!(!looper.queue().remove_file_descriptor_listener(fd));
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);

            // Native peers (DisplayEventReceiver) report through MessageQueue, without being
            // re-enqueued as a Handler message. Reuse this P0 ordering/identity regression.
            let queue = looper.queue();
            let first = queue.inner.acquire_platform_looper();
            let second = queue.inner.acquire_platform_looper();
            assert!(!first.is_null());
            assert_eq!(first, second);
            unsafe { native_handler_looper_release_platform(first); native_handler_looper_release_platform(second); }
            let native_error = CallbackFailure::new(io::Error::new(io::ErrorKind::Other, "native display callback"));
            let expected = native_error.clone();
            let callback_queue = queue.clone();
            queue.add_file_descriptor_listener(fd, FD_EVENT_INPUT, Arc::new(move |_, _| {
                let operation = std::ffi::CStr::from_bytes_with_nul(b"dispatchHotplug\0").unwrap();
                callback_queue.inner.raise_native_callback_failure(
                    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, "replaced cause")), operation);
                callback_queue.inner.raise_native_callback_failure(native_error.clone(), operation);
                0
            })).unwrap();
            handler.send(2, MessageOptions::default()).unwrap();
            assert_eq!(looper.poll_once(1_000), Err(LooperError::CallbackFailed(expected)));
            assert_eq!(*lock_unpoisoned(&output), vec![1]);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(*lock_unpoisoned(&output), vec![1, 2]);
            queue.quit(false).unwrap();
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Quit);
            assert!(queue.inner.acquire_platform_looper().is_null());
        });
    }

    #[test]
    fn fd_listener_replacement_inside_callback_survives_the_stale_return_value() {
        on_fresh_thread(|| {
            let looper = Looper::prepare_current_thread().unwrap();
            let queue = looper.queue();
            let output = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&output));
            let (reader, mut writer) = UnixStream::pair().unwrap();
            let fd = reader.as_raw_fd();
            let reader = Arc::new(Mutex::new(reader));

            let replacement_reader = Arc::clone(&reader);
            let replacement_handler = handler.clone();
            let replacement: Arc<dyn FileDescriptorEventListener> =
                Arc::new(move |_ready_fd, events| {
                    assert_ne!(events & FD_EVENT_INPUT, 0);
                    let mut byte = [0_u8; 1];
                    lock_unpoisoned(&replacement_reader)
                        .read_exact(&mut byte)
                        .unwrap();
                    replacement_handler
                        .send(byte[0], MessageOptions::default())
                        .unwrap();
                    0
                });

            let initial_reader = Arc::clone(&reader);
            let initial_handler = handler;
            let replacement_queue = queue.clone();
            queue
                .add_file_descriptor_listener(
                    fd,
                    FD_EVENT_INPUT,
                    Arc::new(move |_ready_fd, events| {
                        assert_ne!(events & FD_EVENT_INPUT, 0);
                        let mut byte = [0_u8; 1];
                        lock_unpoisoned(&initial_reader)
                            .read_exact(&mut byte)
                            .unwrap();
                        assert!(replacement_queue.remove_file_descriptor_listener(fd));
                        replacement_queue
                            .add_file_descriptor_listener(
                                fd,
                                FD_EVENT_INPUT,
                                Arc::clone(&replacement),
                            )
                            .unwrap();
                        initial_handler
                            .send(byte[0], MessageOptions::default())
                            .unwrap();
                        // This zero belongs only to the old libutils registration sequence.
                        0
                    }),
                )
                .unwrap();

            writer.write_all(&[1]).unwrap();
            assert_eq!(looper.poll_once(1_000).unwrap(), PollResult::Dispatched);
            writer.write_all(&[2]).unwrap();
            assert_eq!(looper.poll_once(1_000).unwrap(), PollResult::Dispatched);
            assert_eq!(*lock_unpoisoned(&output), vec![1, 2]);
            assert!(!queue.remove_file_descriptor_listener(fd));
        });
    }

    #[test]
    fn per_thread_prepare_and_main_quit_contract_are_enforced() {
        on_fresh_thread(|| {
            let looper = Looper::prepare_current_thread().unwrap();
            let current = Looper::current_queue().unwrap();
            assert!(current.is_current_thread());
            assert!(current.is_same_queue(&looper.queue()));
            let handler = Handler::new(&looper);
            assert!(handler.queue().is_same_queue(&current));
            assert!(handler.create_handler(false, false).queue().is_same_queue(&current));
            assert_eq!(
                Looper::prepare_current_thread().err(),
                Some(LooperError::AlreadyPrepared)
            );
            looper.queue().quit(false).unwrap();
        });

        on_fresh_thread(|| {
            let main = Looper::prepare_main_thread().unwrap();
            assert!(Looper::main_handler().is_some());
            assert!(Looper::is_current_main_thread());
            assert_eq!(
                main.queue().quit(false),
                Err(LooperError::MainLooperCannotQuit)
            );
        });
        assert!(!Looper::is_current_main_thread());
    }

    #[test]
    fn handler_thread_obeys_zygote_creation_section() {
        // ART Runtime flags are process-global. Use an isolated invocation so this test never
        // changes another concurrently running test's creation permission.
        const CHILD: &str = "NATIVE_HANDLER_ZYGOTE_CREATION_CHECK";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::handler_thread_obeys_zygote_creation_section"])
                .env(CHILD, "1")
                .status().unwrap();
            assert!(status.success());
            return;
        }
        extern "C" {
            fn native_art_runtime_set_zygote(value: bool);
            fn native_art_runtime_set_zygote_no_thread_section(value: bool);
        }

        unsafe {
            native_art_runtime_set_zygote(true);
            native_art_runtime_set_zygote_no_thread_section(true);
        }
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let child_invoked = invoked.clone();
        let error = match HandlerThread::start_with_hooks(
            "forbidden-zygote-thread", THREAD_PRIORITY_DEFAULT,
            move || { child_invoked.store(true, Ordering::SeqCst); }, || {},
        ) {
            Ok(_) => panic!("Zygote's nativeCreate guard was bypassed"),
            Err(error) => error,
        };
        let assert_zygote_failure = |error: &io::Error| {
            let failure = error.get_ref().unwrap().downcast_ref::<CallbackFailure>()
                .expect("HandlerThread retains the original Thread.start Throwable");
            let readout = failure.borrowed_exception_readout();
            let retained = failure.clone();
            assert_eq!(retained.borrowed_exception_readout().context, readout.context);
            assert!(!readout.context.is_null());
            assert!(readout.operations.java_error);
            assert!(!readout.operations.runtime_exception);
            // SAFETY: the same original failure is borrowed from the still-live io::Error;
            // its immutable root/description stay owned through these exact assertions.
            let root = unsafe { readout.root() }.expect("same original start Throwable fields");
            let description = unsafe { &*root.description };
            assert_eq!(description.class_name(), Some("java.lang.InternalError"));
            let expected = "Cannot create threads in zygote".to_utf16_vec();
            assert_eq!(description.nullable_message().unwrap(), Some(expected.as_slice()));
        };
        assert_zygote_failure(&error);
        assert!(!invoked.load(Ordering::SeqCst));
        // Original constructor is allowed here; only start reaches nativeCreate's guard.
        // Keep the same object after rejection, as the two original singleton callers do.
        let retained = HandlerThread::construct("retained-zygote-thread", THREAD_PRIORITY_DEFAULT).unwrap();
        assert_eq!(retained.thread_id(), -1);
        assert!(retained.looper_queue().is_none());
        let error = retained.start_constructed().unwrap_err();
        assert_zygote_failure(&error);
        assert!(retained.looper_queue().is_none());
        unsafe { native_art_runtime_set_zygote_no_thread_section(false); }
        retained.start_constructed().unwrap();
        retained.queue().quit(false).unwrap();
        assert_eq!(retained.join().unwrap(), Ok(()));
        let worker = HandlerThread::start("after-zygote-section", THREAD_PRIORITY_DEFAULT).unwrap();
        worker.queue().quit(false).unwrap();
        assert_eq!(worker.join().unwrap(), Ok(()));
        // Original guard is IsZygote && IsZygoteNoThreadSection, not either flag alone.
        unsafe {
            native_art_runtime_set_zygote(false);
            native_art_runtime_set_zygote_no_thread_section(true);
        }
        let worker = HandlerThread::start("non-zygote-thread", THREAD_PRIORITY_DEFAULT).unwrap();
        worker.queue().quit(false).unwrap();
        assert_eq!(worker.join().unwrap(), Ok(()));
    }

    #[test]
    fn handler_future_timed_get_preserves_completion_and_shared_interrupt() {
        #[cfg(target_os = "android")]
        use native_framework::{CompletableFuture, GetError};
        #[cfg(not(target_os = "android"))]
        use native_core_oj::native_completable_future::{CompletableFuture, GetError};
        on_fresh_thread(|| {

            let future = CompletableFuture::<Option<i32>>::new();
            assert_eq!(future.get_timeout_nanos(0).unwrap_err(), GetError::Timeout);
            let current = native_thread_client::Thread::current();
            assert!(current.interrupt().payload.is_null());
            assert_eq!(future.get_timeout_nanos(0).unwrap_err(), GetError::Interrupted);
            assert!(!native_thread_client::interrupted());
            assert!(current.interrupt().payload.is_null());
            assert_eq!(future.get().unwrap_err(), GetError::Interrupted);
            assert!(!native_thread_client::interrupted());
            assert!(future.complete(None));
            assert!(!future.complete(Some(7)));
            assert!(current.interrupt().payload.is_null());
            let ready = future.get_timeout_nanos(-1).unwrap();
            assert_eq!(*ready, None);
            assert!(native_thread_client::interrupted());
            assert!(Arc::ptr_eq(&ready, &future.get_timeout_nanos(0).unwrap()));
            assert!(current.interrupt().payload.is_null());
            assert!(Arc::ptr_eq(&ready, &future.get().unwrap()));
            assert!(native_thread_client::interrupted());

            let worker = HandlerThread::start("future-completion", THREAD_PRIORITY_DEFAULT).unwrap();
            let delayed = CompletableFuture::new();
            let producer = delayed.clone();
            let (release, released) = std::sync::mpsc::channel();
            HandlerExecutor::new(&worker.create_handler(false, false)).execute(move || {
                released.recv().unwrap();
                assert!(producer.complete(42));
            }).unwrap();
            assert_eq!(delayed.get_timeout_millis(10).unwrap_err(), GetError::Timeout);
            release.send(()).unwrap();
            assert_eq!(*delayed.get().unwrap(), 42);
            assert_eq!(current.park_blocker(), 0);
            worker.quit(false).unwrap();
            worker.join().unwrap().unwrap();

            let pending = CompletableFuture::<i32>::new();
            let waiting = pending.clone();
            let (send_thread, receive_thread) = std::sync::mpsc::channel();
            let waiter = std::thread::spawn(move || {
                send_thread.send(native_thread_client::Thread::current()).unwrap();
                let result = waiting.get();
                assert!(!native_thread_client::interrupted());
                assert_eq!(native_thread_client::Thread::current().park_blocker(), 0);
                result.unwrap_err()
            });
            let target = receive_thread.recv().unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
            while target.park_blocker() == 0 {
                assert!(std::time::Instant::now() < deadline, "future never reached shared park");
                std::thread::yield_now();
            }
            assert!(target.interrupt().payload.is_null());
            assert_eq!(waiter.join().unwrap(), GetError::Interrupted);
            assert!(pending.complete(9)); // interruption did not cancel the producer.
            assert_eq!(*pending.get_timeout_nanos(0).unwrap(), 9);
        });
    }

    #[test]
    fn handler_thread_get_looper_consumes_wait_interrupts_then_restores() {
        on_fresh_thread(|| {

            let (release, blocked) = std::sync::mpsc::channel();
            let worker = HandlerThread::start_with_hooks(
                "interrupt-publication", THREAD_PRIORITY_DEFAULT,
                move || { blocked.recv_timeout(std::time::Duration::from_secs(5)).unwrap(); },
                || {},
            ).unwrap();
            let caller = native_thread_client::Thread::current();
            assert!(caller.interrupt().payload.is_null());
            let observer = std::thread::spawn(move || {
                // Publication remains blocked until both a pending and an in-wait interrupt
                // were consumed by the original shared monitor, not a private flag/Condvar.
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                for attempt in 0..2 {
                    if attempt == 1 { assert!(caller.interrupt().payload.is_null()); }
                    while caller.is_interrupted() {
                        assert!(std::time::Instant::now() < deadline, "wait did not consume interrupt");
                        std::thread::yield_now();
                    }
                }
                release.send(()).unwrap();
            });
            let queue = worker.looper_queue().expect("published after interruptible wait");
            assert!(native_thread_client::interrupted());
            assert!(!native_thread_client::interrupted());
            observer.join().unwrap();
            queue.quit(false).unwrap();
            assert_eq!(worker.join().unwrap(), Ok(()));
        });
    }

    #[test]
    fn handler_thread_publishes_before_prepared_and_keeps_failure_on_owner_thread() {

        let (release, blocked) = std::sync::mpsc::channel();
        let worker = HandlerThread::start_with_hooks(
            "publication-owner", THREAD_PRIORITY_DEFAULT, || {}, move || {
                blocked.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
            },
        ).unwrap();
        // getLooper must not wait for onLooperPrepared: the hook needs this caller to release it.
        let queue = worker.looper_queue().expect("queue published before prepared hook returns");
        assert!(worker.thread_id() > 0);
        queue.quit(false).unwrap();
        release.send(()).unwrap();
        assert_eq!(worker.join().unwrap(), Ok(()));

        let worker = HandlerThread::start_with_fallible_hooks(
            "failing-owner",
            THREAD_PRIORITY_DEFAULT,
            || {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "owner setup",
                ))
            },
            || {},
        )
        .expect("spawn succeeds independently of owner initialization");
        // AOSP death notifies Thread.lock for join, NOT HandlerThread.this. Test the
        // already-dead getLooper entry rather than requiring a fabricated publication wake.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while worker.join.as_ref().unwrap().is_alive() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(worker.looper_queue().is_none());
        assert_eq!(worker.thread_id(), -1);
        worker.quit(false).unwrap();
        let error = worker.join().unwrap().expect_err("owner initialization must fail");
        assert!(error.to_string().contains("owner setup"));
    }

    #[test]
    fn barrier_is_not_idle_once_due_and_missing_barrier_is_rejected() {
        on_fresh_thread(|| {
            let clock = Arc::new(FakeClock::at(10));
            let looper = Looper::prepare_with_clock(true, false, clock.clone()).unwrap();
            let queue = looper.queue();
            let past = queue.post_sync_barrier_at((-1_i64) as u64).unwrap();
            assert!(!queue.is_idle());
            let output = Arc::new(Mutex::new(Vec::new()));
            let synchronous = recording_handler(&looper, false, Arc::clone(&output));
            let asynchronous = recording_handler(&looper, true, Arc::clone(&output));
            synchronous.send("sync", MessageOptions::default()).unwrap();
            asynchronous.send_at_time("async", (-1_i64) as u64, MessageOptions::default()).unwrap();
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(*lock_unpoisoned(&output), vec!["async"]);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Woken);
            queue.remove_sync_barrier(past).unwrap();
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(*lock_unpoisoned(&output), vec!["async", "sync"]);
            let token = queue.post_sync_barrier_at(20).unwrap();
            assert!(queue.is_idle());
            clock.set(20);
            assert!(!queue.is_idle());
            queue.remove_sync_barrier(token).unwrap();
            assert_eq!(
                queue.remove_sync_barrier(token),
                Err(SyncBarrierError::NotFound)
            );
        });
    }

    #[test]
    fn observer_and_looper_dispatch_configuration_follow_the_shared_queue() {
        const FIRST_WHAT: i32 = 0x5348_01;
        const SECOND_WHAT: i32 = 0x5348_02;
        const UNOBSERVED_WHAT: i32 = 0x5348_03;

        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        enum Observation {
            Starting(&'static str, MessageDispatchInfo),
            Dispatched(&'static str, u64, MessageDispatchInfo),
        }

        struct Observer {
            name: &'static str,
            token: u64,
            observations: Arc<Mutex<Vec<Observation>>>,
            drops: Arc<AtomicUsize>,
        }

        impl Drop for Observer {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::AcqRel);
            }
        }

        impl LooperObserver for Observer {
            fn message_dispatch_starting(&self, message: MessageDispatchInfo) -> Result<u64, CallbackFailure> {
                if matches!(message.what, FIRST_WHAT | SECOND_WHAT | UNOBSERVED_WHAT) {
                    lock_unpoisoned(&self.observations)
                        .push(Observation::Starting(self.name, message));
                }
                Ok(self.token)
            }

            fn message_dispatched(&self, token: u64, message: MessageDispatchInfo) -> Result<(), CallbackFailure> {
                if matches!(message.what, FIRST_WHAT | SECOND_WHAT | UNOBSERVED_WHAT) {
                    lock_unpoisoned(&self.observations)
                        .push(Observation::Dispatched(self.name, token, message));
                }
                Ok(())
            }

            fn dispatching_failed(&self, _: u64, _: MessageDispatchInfo, _: &CallbackFailure) -> Result<(), CallbackFailure> { Ok(()) }
        }

        struct ClearObserverOnDrop;

        impl Drop for ClearObserverOnDrop {
            fn drop(&mut self) {
                set_looper_observer(None);
            }
        }

        let observations = Arc::new(Mutex::new(Vec::new()));
        let first_drops = Arc::new(AtomicUsize::new(0));
        let second_drops = Arc::new(AtomicUsize::new(0));
        set_looper_observer(Some(Arc::new(Observer {
            name: "first",
            token: 77,
            observations: Arc::clone(&observations),
            drops: Arc::clone(&first_drops),
        })));
        let _clear_observer = ClearObserverOnDrop;
        let first_entered = Arc::new(std::sync::Barrier::new(2));
        let release_first = Arc::new(std::sync::Barrier::new(2));
        let second_entered = Arc::new(std::sync::Barrier::new(2));
        let release_second = Arc::new(std::sync::Barrier::new(2));
        let owner_first_entered = Arc::clone(&first_entered);
        let owner_release_first = Arc::clone(&release_first);
        let owner_second_entered = Arc::clone(&second_entered);
        let owner_release_second = Arc::clone(&release_second);
        let owner = thread::spawn(move || {
            let looper = Looper::prepare_current_thread().unwrap();
            looper.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
            looper.set_slow_log_thresholds(100, 200);
            assert_eq!(
                looper.inner.trace_tag.load(Ordering::Relaxed),
                TRACE_TAG_SYSTEM_SERVER
            );
            assert_eq!(
                looper
                    .inner
                    .slow_dispatch_threshold_millis
                    .load(Ordering::Relaxed),
                100
            );
            assert_eq!(
                looper
                    .inner
                    .slow_delivery_threshold_millis
                    .load(Ordering::Relaxed),
                200
            );
            let handler = Handler::new(&looper).typed(Arc::new(move |event: u8| match event {
                1 => {
                    owner_first_entered.wait();
                    owner_release_first.wait();
                }
                2 => {
                    owner_second_entered.wait();
                    owner_release_second.wait();
                }
                3 => {}
                _ => unreachable!("unexpected observer test event"),
            }));
            for (event, what) in [(1, FIRST_WHAT), (2, SECOND_WHAT), (3, UNOBSERVED_WHAT)] {
                handler
                    .send(
                        event,
                        MessageOptions {
                            what,
                            ..MessageOptions::default()
                        },
                    )
                    .unwrap();
            }
            for _ in 0..3 {
                assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            }
        });

        // Replacement while the first target is running must not split a dispatch across two
        // observers. The replacement becomes visible when the Looper starts its next message.
        first_entered.wait();
        set_looper_observer(Some(Arc::new(Observer {
            name: "second",
            token: 88,
            observations: Arc::clone(&observations),
            drops: Arc::clone(&second_drops),
        })));
        release_first.wait();

        // Clearing the slot has the same next-dispatch boundary. The observer whose start ran is
        // retained by the in-flight snapshot through its completion callback.
        second_entered.wait();
        assert_eq!(first_drops.load(Ordering::Acquire), 1);
        set_looper_observer(None);
        assert_eq!(second_drops.load(Ordering::Acquire), 0);
        release_second.wait();
        owner.join().expect("Looper observer owner thread");
        assert_eq!(second_drops.load(Ordering::Acquire), 1);

        let observations = lock_unpoisoned(&observations);
        assert_eq!(observations.len(), 4);
        let first_info = match observations[0] {
            Observation::Starting("first", info) => info,
            _ => panic!("first observer completion preceded start"),
        };
        assert_eq!(first_info.what, FIRST_WHAT);
        assert_eq!(
            observations[1],
            Observation::Dispatched("first", 77, first_info)
        );
        let second_info = match observations[2] {
            Observation::Starting("second", info) => info,
            _ => panic!("replacement observer completion preceded start"),
        };
        assert_eq!(second_info.what, SECOND_WHAT);
        assert_eq!(
            observations[3],
            Observation::Dispatched("second", 88, second_info)
        );
    }

    #[test]
    fn observer_start_failure_releases_the_dequeued_typed_payload() {
        const FAILING_WHAT: i32 = 0x4c45;

        struct FailingObserver;

        impl LooperObserver for FailingObserver {
            fn message_dispatch_starting(&self, message: MessageDispatchInfo) -> Result<u64, CallbackFailure> {
                if message.what == FAILING_WHAT {
                    return Err(CallbackFailure::from_boxed(Box::new(io::Error::new(
                        io::ErrorKind::Other, "observer start failure",
                    ))));
                }
                Ok(0)
            }

            fn message_dispatched(&self, _: u64, _: MessageDispatchInfo) -> Result<(), CallbackFailure> { Ok(()) }

            fn dispatching_failed(&self, _: u64, _: MessageDispatchInfo, _: &CallbackFailure) -> Result<(), CallbackFailure> { Ok(()) }
        }

        struct DropTracked(Arc<AtomicUsize>, std::sync::Weak<()>);

        impl Drop for DropTracked {
            fn drop(&mut self) {
                assert!(self.1.upgrade().is_some(), "same queued source must cover payload release RETURN");
                self.0.fetch_add(1, Ordering::AcqRel);
            }
        }

        let dropped = Arc::new(AtomicUsize::new(0));
        let dropped_for_thread = Arc::clone(&dropped);
        let result = thread::spawn(move || {
            let looper = Looper::prepare_current_thread().unwrap();
            let source = Arc::new(());
            let source_weak = Arc::downgrade(&source);
            let mut base = Handler::new(&looper);
            base.source = Some(Arc::new(native_application_abi::SourceLease::Rust(source)));
            let handler = base.typed(Arc::new(|_: DropTracked| {
                panic!("the target must not run after observer start failure")
            }));
            drop(base);
            handler
                .send(
                    DropTracked(dropped_for_thread, source_weak.clone()),
                    MessageOptions {
                        what: FAILING_WHAT,
                        ..MessageOptions::default()
                    },
                )
                .unwrap();
            drop(handler); // The queued Message is now the only source publisher.
            let expected_identity = looper.inner.ensure_loop_identity();
            let message = looper
                .inner
                .take_dispatchable(looper.inner.clock.uptime_millis())
                .expect("observer failure message was queued");
            let failure = looper.inner.dispatch_message_with_observer(
                message,
                expected_identity,
                -1,
                Some(Arc::new(FailingObserver)),
            );
            assert!(source_weak.upgrade().is_none(), "source retires after dequeued payload/record");
            failure
        })
        .join();

        let failure = result.unwrap().unwrap_err();
        assert!(std::error::Error::source(&failure).unwrap().is::<io::Error>());
        assert_eq!(dropped.load(Ordering::Acquire), 1);
    }

    #[test]
    fn handler_captures_and_restores_binder_work_source_uid() {
        on_fresh_thread(|| {
            let looper = Looper::prepare_current_thread().unwrap();
            let observed = Arc::new(Mutex::new(Vec::new()));
            let handler = recording_handler(&looper, false, Arc::clone(&observed));

            {
                let _producer_work_source = BinderCallingWorkSource::set(10_321);
                handler.send((), MessageOptions::default()).unwrap();
                assert_eq!(calling_work_source_uid(), 10_321);
            }
            assert_eq!(
                calling_work_source_uid(),
                native_binder_process::UNSET_WORK_SOURCE_UID
            );

            let checker = Handler::new(&looper).typed(Arc::new(|(): ()| {
                assert_eq!(calling_work_source_uid(), 10_321);
            }));
            {
                let _producer_work_source = BinderCallingWorkSource::set(10_321);
                checker.send((), MessageOptions::default()).unwrap();
            }
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            assert_eq!(looper.poll_once(0).unwrap(), PollResult::Dispatched);
            let error = CallbackFailure::new(io::Error::new(io::ErrorKind::Other, "explicit message failure"));
            let failing = Handler::new(&looper).typed(Arc::new(ExplicitFailure(error.clone())));
            {
                let _producer_work_source = BinderCallingWorkSource::set(10_321);
                failing.send((), MessageOptions::default()).unwrap();
                assert_eq!(failing.execute_or_send((), MessageOptions::default()),
                    Err(HandlerError::CallbackFailed(error.clone())));
            }
            assert_eq!(looper.poll_once(0), Err(LooperError::CallbackFailed(error)));
            assert_eq!(
                calling_work_source_uid(),
                native_binder_process::UNSET_WORK_SOURCE_UID
            );
        });
    }
}
