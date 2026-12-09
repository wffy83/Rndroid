// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! In-progress C ownership boundary for the original Handler queue implementation.
//!
//! Handles contain no client-side Rust layout. All reference-count operations and destruction
//! happen in the owner which allocated them. Lifecycle/identity/barrier operations are wired here;
//! callback, dispatch, and typed-client transfer still need completing before product selection.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

mod callbacks;
mod matching;
pub(super) mod listeners;

/// # Safety
/// queue is live. Result owns a libutils Looper reference, released via release_platform_looper.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_acquire_platform_looper(queue: *const c_void) -> *mut c_void {
    let queue = &*queue.cast::<MessageQueue>();
    // Peer destruction uses this monitor. Queue references alone do not prevent peer disposal.
    queue.inner.acquire_platform_looper()
}

/// # Safety
/// value is null or one reference from acquire_platform_looper, released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_release_platform_looper(value: *mut c_void) {
    native_handler_looper_release_platform(value);
}

/// # Safety
/// queue is live, failure is an owned Runtime failure, operation is NUL-terminated.
/// Must run on this queue's native polling thread. Outside callbacks the original aborts.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_raise_native_callback_failure(
    queue: *const c_void, failure: *mut c_void, operation: *const std::ffi::c_char,
) {
    let queue = &*queue.cast::<MessageQueue>();
    let Err(error) = callbacks::take_failure(failure) else { return; };
    queue.inner.raise_native_callback_failure(error, std::ffi::CStr::from_ptr(operation));
}

/// Stateless access to the original platform operation; no second bridge instance in clients.
#[no_mangle]
pub extern "C" fn native_handler_runtime_uptime_millis() -> u64 { uptime_millis() }

/// Stateless access to the original platform operation; no second bridge instance in clients.
#[no_mangle]
pub extern "C" fn native_handler_runtime_elapsed_realtime_millis() -> u64 { elapsed_realtime_millis() }

/// Stateless access to the original platform operation; no second bridge instance in clients.
#[no_mangle]
pub extern "C" fn native_handler_runtime_current_tid() -> i32 { current_thread_tid() }

/// Stateless access to the original platform operation; no second bridge instance in clients.
#[no_mangle]
pub extern "C" fn native_handler_runtime_move_thread_to_system_cpuset(tid: i32) -> i32 { match move_thread_to_system_cpuset(tid) { Ok(()) => 0, Err(error) => -error.raw_os_error().expect("platform errno") } }

/// Stateless access to the original platform operation; no second bridge instance in clients.
#[no_mangle]
pub extern "C" fn native_handler_runtime_move_thread_to_top_app_sched_group(tid: i32) -> i32 { match move_thread_to_top_app_sched_group(tid) { Ok(()) => 0, Err(error) => -error.raw_os_error().expect("platform errno") } }

fn status(error: LooperError) -> i32 {
    match error {
        LooperError::NativeInitializationFailed => -1,
        LooperError::WrongThread => -2,
        LooperError::AlreadyPrepared => -3,
        LooperError::MainLooperAlreadyPrepared => -4,
        LooperError::MainLooperCannotQuit => -5,
        LooperError::ThreadInitializationFailed(_) => -6,
        // Prepare never invokes callbacks. Driving callbacks will also transfer the owned error.
        LooperError::CallbackFailed(_) => -7,
    }
}

fn queue_handle(queue: MessageQueue) -> *const c_void {
    Arc::into_raw(Arc::new(queue)).cast()
}

fn handler_handle(handler: Handler) -> *const c_void {
    Arc::into_raw(Arc::new(handler)).cast()
}

/// The same Message.target identity without its queue's inward strong backreference.
///
/// The original Message owner separately keeps a full public Handler root for every
/// externally reachable Message. Queue/pool-only Message references retain this binding;
/// active dispatch or another outward root must keep the actual queue alive when promoted.
/// This does not weaken or inspect arbitrary dispatcher, source, or Messenger object graphs.
#[derive(Clone)]
pub struct MessageTargetBinding {
    queue: std::sync::Weak<QueueInner>,
    handler_id: u64,
    asynchronous: bool,
    shared: bool,
    messenger: HandlerMessengerCache,
    message_dispatch: Option<Arc<message_dispatch::OwnedDispatch>>,
    local_dispatch: Option<Arc<listeners::Capability>>,
    // Retire the dispatch binding before its supplying image/source.
    source: Option<Arc<native_application_abi::SourceLease>>,
}

impl MessageTargetBinding {
    /// Consumes one original public SDK Handler handle without creating another Handler ID.
    /// # Safety
    /// The handle is a live owned Arc<Handler> allocated by this resident shared owner.
    /// The Message's external-root bookkeeping must preserve that SAME queue whenever
    /// the Message can be observed outside its queue; no callback runs under a field guard.
    pub unsafe fn from_public_handle(owned: *const c_void) -> Self {
        let handler = Arc::from_raw(owned.cast::<Handler>());
        Self {
            queue: Arc::downgrade(&handler.queue),
            handler_id: handler.handler_id,
            asynchronous: handler.asynchronous,
            shared: handler.shared,
            messenger: handler.messenger.clone(),
            message_dispatch: handler.message_dispatch.clone(),
            local_dispatch: handler.local_dispatch.clone(),
            source: handler.source.clone(),
        }
    }

    /// Returns one owned public SDK reference to the SAME target, not a fresh Handler.
    /// None means its queue no longer has any live root. A reachable Message target must
    /// not turn that ownership-contract failure into an original nullable target value.
    pub fn rooted_handle(&self) -> Option<*const c_void> {
        let queue = self.queue.upgrade()?;
        Some(handler_handle(Handler {
            queue,
            handler_id: self.handler_id,
            asynchronous: self.asynchronous,
            shared: self.shared,
            messenger: self.messenger.clone(),
            message_dispatch: self.message_dispatch.clone(),
            local_dispatch: self.local_dispatch.clone(),
            source: self.source.clone(),
        }))
    }
}

/// Direct same-owner view of the same Handler for platform Rust callers.
/// No Handler ID, queue, subclass dispatch, source or messenger cache is created.
/// # Safety
/// `owned_handler` transfers exactly one non-null SDK-compatible Arc<Handler>
/// handle from this live resident Runtime owner; it is not a borrowed or foreign
/// object. Its enclosing class/source lease must satisfy the original caller's
/// callback and queued-message lifetime contract.
pub unsafe fn handler_from_owned_native_handle(owned_handler: *const c_void) -> Handler {
    let original = Arc::from_raw(owned_handler.cast::<Handler>());
    original.as_ref().clone()
}

/// Gives an escaping view of the same Handler its original enclosing-class root.
/// No queue, Handler ID, subclass dispatch or messenger-cache identity is allocated.
/// # Safety
/// `owned_handler` transfers exactly one SDK-compatible Arc<Handler> handle from
/// this resident Runtime owner. `source` retains that Handler subclass's real
/// enclosing object and its loaded image; its retain/release operations are
/// thread-safe and do not unwind. It is not a different Root/Context or queue.
pub unsafe fn handler_with_source(owned_handler: *const c_void,
    source: native_application_abi::Reference) -> *const c_void {
    handler_with_source_lease(owned_handler, native_application_abi::SourceLease::from_reference(source))
}

/// Escaping same-Handler view with its actual original platform or foreign source.
/// # Safety
/// Transfers one resident SDK-compatible Arc<Handler> handle. The source is the
/// enclosing object/image originally retained by this Handler's outgoing work;
/// the resident inward Handler must not acquire a root back into its enclosing owner.
/// Rust sources use their original Arc directly; Foreign sources keep the existing
/// Reference lease contract. Handler ID, queue and dispatch identity are unchanged.
pub unsafe fn handler_with_source_lease(owned_handler: *const c_void,
    source: native_application_abi::SourceLease) -> *const c_void {
    let original = Arc::from_raw(owned_handler.cast::<Handler>());
    let mut escaping = original.as_ref().clone();
    escaping.source = Some(Arc::new(source));
    handler_handle(escaping)
}

/// Original native callback's pending exception on its current attached Thread.
/// # Safety
/// `owned_failure` transfers exactly one non-null canonical Runtime failure handle.
/// The current original Thread is attached and the original callback permits native
/// work after the throw site, before its existing pending-exception return boundary.
/// The same producer/image leases remain loaded until the pending slot retires.
pub unsafe fn pend_callback_failure(owned_failure: *mut c_void) {
    let failure = CallbackFailure::from_owned_runtime_handle(owned_failure);
    let original = failure.uncaught().unwrap_or_else(|| native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure {
            payload: Box::into_raw(Box::new(failure.clone())).cast(),
            destroy: Some(release_uncaught_lease), describe: None,
        },
        thread_death: false, print_stack: None,
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
    });
    native_thread_client::pend_original_exception(original);
}

/// Same-platform original subclass `new Handler()` on the current Looper.
/// This creates its one Handler identity directly, not a temporary base Handler
/// followed by another derived identity. APP SDK construction stays unchanged.
/// # Safety
/// dispatch belongs to this original class's live resident owner. Its operations
/// satisfy HandlerDispatchReference and run on the original current Looper;
/// success transfers exactly one SDK-compatible handle. Failure transfers one
/// existing Runtime failure handle, not a copied error or new Runtime state.
pub unsafe fn new_current_message_handler(dispatch: &message_abi::HandlerDispatchReference)
    -> Result<*const c_void, *mut c_void> {
    let Some(queue) = Looper::current_queue() else {
        return Err(callbacks::failure_handle(no_current_looper_failure()));
    };
    let dispatch = *dispatch;
    (dispatch.retain)(dispatch.context);
    let mut handler = queue.create_handler(false, false);
    handler.message_dispatch = Some(Arc::new(message_dispatch::OwnedDispatch::Foreign(dispatch)));
    Ok(handler_handle(handler))
}

/// Original `Handler(boolean)` or subclass `Handler()` on this thread's current Looper.
/// This creates one Handler ID, preserves the original asynchronous bit, and uses the same
/// SDK-compatible handle and queue as the existing Handler constructors.
/// # Safety
/// The dispatcher belongs to the same resident platform build and satisfies its original
/// Handler subclass/thread/borrowed-Message contract. Success transfers one owned Handler
/// handle; failure transfers one existing Runtime failure. None binds base handleMessage.
pub unsafe fn new_current_rust_message_handler(asynchronous: bool,
    dispatch: Option<Arc<dyn message_dispatch::RustMessageDispatcher>>)
    -> Result<*const c_void, *mut c_void> {
    let Some(queue) = Looper::current_queue() else {
        return Err(callbacks::failure_handle(no_current_looper_failure()));
    };
    let mut handler = queue.create_handler(asynchronous, false);
    handler.message_dispatch = dispatch.map(|dispatch|
        Arc::new(message_dispatch::OwnedDispatch::rust(dispatch)));
    Ok(handler_handle(handler))
}

/// Original `Handler(Looper)` subclass on a caller-selected existing queue.
/// This consumes one SDK queue lease and constructs exactly one Handler identity.
/// # Safety
/// `owned_queue` transfers the same resident owner's live Arc<MessageQueue> handle.
/// The dispatcher satisfies the original Rust subclass contract; no callback is
/// invoked while borrowing the queue, and no new Looper/TLS owner is constructed.
pub unsafe fn new_rust_message_handler_on_owned_queue(owned_queue: *const c_void,
    asynchronous: bool, dispatch: Arc<dyn message_dispatch::RustMessageDispatcher>)
    -> *const c_void {
    let queue = Arc::from_raw(owned_queue.cast::<MessageQueue>());
    let mut handler = queue.create_handler(asynchronous, false);
    handler.message_dispatch = Some(Arc::new(message_dispatch::OwnedDispatch::rust(dispatch)));
    handler_handle(handler)
}

struct RustMessageTarget {
    payload: Mutex<Option<Arc<dyn message_dispatch::RustMessageLifecycle>>>,
    source: Option<native_application_abi::SourceLease>,
}
impl RustMessageTarget {
    fn payload(&self) -> Arc<dyn message_dispatch::RustMessageLifecycle> {
        lock_unpoisoned(&self.payload).as_ref().expect("live queued Message").clone()
    }
}
struct RustMessageRetirement {
    // Original reference fields retire before the queue's Message reference.
    _fields: Box<dyn Send>,
    _payload: Arc<dyn message_dispatch::RustMessageLifecycle>,
}
impl ErasedMessageTarget for RustMessageTarget {
    fn dump_message(&self) -> Option<Arc<dyn message_dispatch::RustMessageLifecycle>> {
        lock_unpoisoned(&self.payload).clone()
    }
    fn dispatch(&self, _: u64) -> Result<(), CallbackFailure> {
        self.payload().dispatch()
    }
    fn discard(&self, _: u64) {
        let old = lock_unpoisoned(&self.payload).take();
        drop(old);
    }
    fn check_in_use(&self) -> Result<(), CallbackFailure> { self.payload().check_in_use() }
    fn mark_enqueued(&self, when: u64) { self.payload().mark_enqueued(when); }
    fn recycle(&self, _: u64) -> Option<Box<dyn Send>> {
        let payload = lock_unpoisoned(&self.payload).take()?;
        let fields = payload.recycle();
        Some(Box::new(RustMessageRetirement { _fields: fields, _payload: payload }))
    }
}

/// Original Handler.sendMessageDelayed, through its same queue and actual Message owner.
/// # Safety
/// `owned_handler` transfers exactly one canonical public SDK Handler handle. The Message
/// lifecycle belongs to this same resident platform and obeys its enqueue/recycle contract.
/// An enclosing-object source already belongs to this escaping Handler, if the original
/// subclass needs it; the inward resident Handler must not be rooted into its enclosing owner.
pub unsafe fn enqueue_rust_message_delayed(owned_handler: *const c_void,
    payload: Arc<dyn message_dispatch::RustMessageLifecycle>, options: MessageOptions,
    delay_millis: i64) -> Result<bool, CallbackFailure> {
    let handler = Arc::from_raw(owned_handler.cast::<Handler>());
    assert!(handler.messenger.is_public(), "Message target requires the original public Handler");
    let when = delayed_uptime(handler.queue.clock.uptime_millis(), delay_millis);
    enqueue_rust_message_at_time(&handler, payload, options, when)
}

/// Original Handler.sendMessageAtFrontOfQueue for the same Message lifecycle.
/// Zero is the original queue-front sentinel; no uptime read or new queue is needed.
/// # Safety
/// Transfers one canonical public SDK Handler handle. The Message and any escaping
/// enclosing source obey the same owner/enqueue/recycle contract as the delayed entry.
pub unsafe fn enqueue_rust_message_at_front(owned_handler: *const c_void,
    payload: Arc<dyn message_dispatch::RustMessageLifecycle>, options: MessageOptions)
    -> Result<bool, CallbackFailure> {
    let handler = Arc::from_raw(owned_handler.cast::<Handler>());
    assert!(handler.messenger.is_public(), "Message target requires the original public Handler");
    enqueue_rust_message_at_time(&handler, payload, options, 0)
}

/// Same original Handler.sendMessageAtTime on its existing queue clock domain.
/// The absolute uptime bit pattern is not recomputed from a delay or wall time.
/// Payload owns the actual public Message lifecycle and its original source;
/// this only makes the existing enqueue body available to that same owner.
pub fn enqueue_rust_message_at_time(handler: &Handler,
    payload: Arc<dyn message_dispatch::RustMessageLifecycle>, mut options: MessageOptions,
    when: u64) -> Result<bool, CallbackFailure> {
    let work_source_uid = calling_work_source_uid();
    // Both callers adopted one canonical public SDK Handler and transfer the
    // same owned Message lifecycle. prepare adopts this cloned target handle;
    // no Message field borrow or callback crosses this ownership transfer.
    unsafe {
        payload.prepare(handler_handle(handler.clone()), work_source_uid, handler.asynchronous);
    }
    options.asynchronous |= handler.asynchronous;
    let message = MessageRecord {
        handler_id: handler.handler_id, payload_id: NEXT_PAYLOAD_ID.fetch_add(1, Ordering::Relaxed),
        when_millis: when, work_source_uid, options,
        target: Arc::new(RustMessageTarget { payload: Mutex::new(Some(payload)),
            source: handler.source_lease() }),
        handler_source: handler.source.clone(),
    };
    match handler.queue.enqueue(when, message) {
        Ok(()) => Ok(true),
        Err(HandlerError::QueueClosed) => Ok(false),
        Err(HandlerError::CallbackFailed(failure)) => Err(failure),
        Err(HandlerError::NullTokenOnSharedHandler) => unreachable!("enqueue has no token rejection"),
    }
}

/// Same-platform original Message dispatch to its actual bound Handler.
/// # Safety
/// The Handler transfers one public SDK handle; Message is borrowed live during this call,
/// without a Runnable callback. Caller preserves original dispatchMessage precedence.
pub unsafe fn handle_shared_message(owned_handler: *const c_void, message: *const c_void)
    -> Result<(), CallbackFailure> {
    let handler = Arc::from_raw(owned_handler.cast::<Handler>());
    match handler.message_dispatch.as_deref() {
        Some(message_dispatch::OwnedDispatch::Callback { callback,source: _ }) => {
            let mut handled=false;
            callbacks::take_failure((callback.handle_message)(callback.context,message,&mut handled))?;
            // A false Callback result falls through to this base Handler's
            // original empty handleMessage, never to a fabricated success callback.
            let _=handled;
            Ok(())
        },
        Some(message_dispatch::OwnedDispatch::Foreign(dispatch)) =>
            callbacks::take_failure((dispatch.dispatch)(dispatch.context, message)),
        Some(message_dispatch::OwnedDispatch::ForeignWithSource { dispatch, _source }) =>
            callbacks::take_failure((dispatch.dispatch)(dispatch.context, message)),
        Some(message_dispatch::OwnedDispatch::Rust { dispatcher, .. }) =>
            dispatcher.handle_message(message),
        None => Ok(()),
    }
}

/// Handler.getIMessenger; no Binder/Bundle dependency is introduced into the queue owner.
/// # Safety
/// handler is a full live Handler, output is writable, factory follows MessengerFactory's
/// private construction contract and both callback owners remain loaded while referenced.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_get_imessenger(
    handler: *const c_void, factory: messenger_abi::MessengerFactory, context: *mut c_void,
    output: *mut messenger_abi::MessengerReference,
) -> *mut c_void {
    let handler = &*handler.cast::<Handler>();
    output.write(messenger_abi::MessengerReference::EMPTY);
    // The existing cache's private Binder backreference deliberately does not own
    // the public cache. A subclass source cannot simply be copied into that
    // backreference: resident Root.H -> cache -> Messenger -> source Root would
    // then be a permanent ring. Root's selected path never requests a Messenger;
    // retain this explicit unpaired boundary until its external Binder source
    // capability is paired, rather than dropping the source or creating the ring.
    if handler.source.is_some() {
        return callbacks::failure_handle(CallbackFailure::new(io::Error::new(
            io::ErrorKind::Unsupported,
            "Subclass Handler Messenger enclosing-root capability is not paired")));
    }
    // This is the same queue lock as enqueue/remove/quit, not a client-local Messenger lock.
    // MessengerImpl construction makes no call into scheduling; no Rust field borrow is held
    // across message dispatch or listener callbacks.
    let _queue = handler.queue.monitor.enter();
    let cache = handler.messenger.public();
    if let Some(cached) = lock_unpoisoned(cache).as_ref() {
        output.write(cached.acquire());
        return std::ptr::null_mut();
    }
    let target = handler_handle(Handler {
        queue: handler.queue.clone(), handler_id: handler.handler_id,
        asynchronous: handler.asynchronous, shared: handler.shared,
        messenger: handler.messenger.private(),
        message_dispatch: handler.message_dispatch.clone(),
        local_dispatch: handler.local_dispatch.clone(),
        source: handler.source.clone(),
    });
    let mut created = messenger_abi::MessengerReference::EMPTY;
    let failure = factory(context, target, &mut created);
    if !failure.is_null() {
        // A failure leaves mMessenger unassigned, so the next getIMessenger retries.
        drop(OwnedMessenger(created));
        return failure;
    }
    assert!(!created.data.is_null() && created.retain.is_some() && created.release.is_some(),
        "paired Messenger factory returned no owned Binder reference");
    let created = OwnedMessenger(created);
    let result = created.acquire();
    *lock_unpoisoned(cache) = Some(created);
    output.write(result);
    std::ptr::null_mut()
}

/// Restores the publicly observable Handler from MessengerImpl's private backreference.
/// # Safety
/// handler is live, existing is borrowed from its original MessengerImpl owner and refers to
/// the same Binder cached by getIMessenger. Retain only acquires that reference, no callbacks.
/// The returned owned public Handler is released with handler_release.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_promote_messenger_target(
    handler: *const c_void, existing: *const messenger_abi::MessengerReference,
) -> *const c_void {
    let handler = &*handler.cast::<Handler>();
    let _queue = handler.queue.monitor.enter();
    handler_handle(Handler { queue: handler.queue.clone(), handler_id: handler.handler_id,
        asynchronous: handler.asynchronous, shared: handler.shared,
        messenger: handler.messenger.promote(existing.read()),
        message_dispatch: handler.message_dispatch.clone(),
        local_dispatch: handler.local_dispatch.clone(),
        source: handler.source.clone() })
}

/// Original CallbackHandler(existingHandler.getLooper()), with one immutable subclass binding.
/// # Safety
/// source is live; dispatch is a valid borrowed class-owner reference and immutable metadata.
/// Retain/release are thread-safe; dispatch never unwinds and returns an owned Runtime failure.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_create_message_handler(
    source: *const c_void, dispatch: *const message_abi::HandlerDispatchReference,
) -> *const c_void {
    let source = &*source.cast::<Handler>();
    let dispatch = dispatch.read();
    (dispatch.retain)(dispatch.context);
    let mut handler = source.create_handler(false, false);
    handler.message_dispatch = Some(Arc::new(message_dispatch::OwnedDispatch::Foreign(dispatch)));
    handler_handle(handler)
}

/// Original handleMessage call on the bound subclass, after Message callback precedence.
/// # Safety
/// handler is borrowed live; message is a borrowed shared Message with no Runnable callback.
/// Caller preserves original dispatch/thread/exception behavior. Null return means success.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_handle_message(
    handler: *const c_void, message: *const c_void,
) -> *mut c_void {
    let handler = &*handler.cast::<Handler>();
    match &handler.message_dispatch {
        Some(dispatch) => match dispatch.as_ref() {
            // handleMessage itself does NOT call mCallback; only dispatchMessage
            // does, after the Message's Runnable callback has had precedence.
            message_dispatch::OwnedDispatch::Callback { .. } => std::ptr::null_mut(),
            message_dispatch::OwnedDispatch::Foreign(dispatch) =>
                (dispatch.dispatch)(dispatch.context, message),
            message_dispatch::OwnedDispatch::ForeignWithSource { dispatch, _source } =>
                match callbacks::take_failure((dispatch.dispatch)(dispatch.context, message)) {
                    Ok(()) => std::ptr::null_mut(),
                    Err(failure) => callbacks::failure_handle(failure),
                },
            message_dispatch::OwnedDispatch::Rust { dispatcher, .. } =>
                match dispatcher.handle_message(message) {
                    Ok(()) => std::ptr::null_mut(),
                    Err(error) => callbacks::failure_handle(error),
                },
        },
        // Android's base Handler.handleMessage is empty. Subclasses must bind at construction,
        // not select an unrelated per-event dispatcher when Messenger sends a Message.
        None => std::ptr::null_mut(),
    }
}

/// Original Handler class metadata for Message.toString, not the wrapper's Rust type name.
/// # Safety
/// handler is live and length writable. Result is borrowed for the Handler reference's lifetime.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_message_class_name(
    handler: *const c_void, length: *mut usize,
) -> *const u8 {
    let handler = &*handler.cast::<Handler>();
    match &handler.message_dispatch {
        Some(dispatch) => { let (name, len) = dispatch.class_name(); length.write(len); name },
        None => { length.write(b"android.os.Handler".len()); b"android.os.Handler".as_ptr() },
    }
}

/// Handler.toString reads this original Handler allocation and actual subclass.
/// # Safety
/// Handler and synchronous borrowed UTF-16 receiver live through return.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_object_to_string(handler: *const c_void,
    context: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    let handler = &*handler.cast::<Handler>();
    match handler.object_text("") {
        Ok(units) => { emit(context, units.as_ptr(), units.len()); std::ptr::null_mut() },
        Err(original) => original.into_owned_runtime_handle(),
    }
}

// Keep this owner independent of its own stateless Handler SDK. The original
// CoreOj constructor/completion reference carries the same Throwable and cause
// into this resident owner's existing canonical CallbackFailure representation.
fn handler_text_allocation_failure() -> *mut c_void {
    let (readout, cause) = match native_throwable_reference_sdk::out_of_memory() {
        Ok(throwable) => (throwable.readout(), throwable.into_cause()),
        Err(failure) => {
            let readout = failure.readout();
            if readout.context.is_null() {
                return callbacks::failure_handle(CallbackFailure::new(failure));
            }
            (readout, failure.into_cause())
        },
    };
    callbacks::failure_handle(unsafe {
        CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload: cause.context,
                destroy: cause.release, describe: cause.describe },
            thread_death: readout.operations.thread_death,
            print_stack: None, readout,
        })
    })
}

/// # Safety
/// output is writable/aligned; name is the caller's UTF-8 thread name (null only if length=0).
/// No embedded NUL is accepted. The returned Looper is used/released on this calling thread only.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_prepare(
    main: bool, name: *const u8, length: usize, output: *mut *mut c_void,
) -> i32 {
    // Same Thread.currentThread/name read formerly performed by the stateless client before
    // these boundary checks. Thread ownership/TLS and the original UTF-16 conversion stay here.
    let original_name = current_thread_name();
    if output.is_null() { return -22; }
    output.write(std::ptr::null_mut());
    if name.is_null() && length != 0 { return -22; }
    let bytes = if length == 0 { &[][..] } else { std::slice::from_raw_parts(name, length) };
    if std::str::from_utf8(bytes).is_err() { return -22; }
    let result = Looper::prepare_with_clock_and_name(!main, main, Arc::new(SystemUptimeClock), original_name);
    match result {
        Ok(looper) => { output.write(Box::into_raw(Box::new(looper)).cast()); 0 }
        Err(error) => status(error),
    }
}

/// # Safety
/// looper is the one live handle from prepare, released once on its creating thread.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_looper_release(looper: *mut c_void) {
    if !looper.is_null() { drop(Box::from_raw(looper.cast::<Looper>())); }
    // This does not erase TLS or dispose a still-running thread's queue: ThreadLooperRegistration
    // remains its original lifetime owner until thread exit.
}

/// # Safety
/// looper is live on the calling thread; the result owns one queue reference.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_looper_queue(looper: *const c_void) -> *const c_void {
    queue_handle((*looper.cast::<Looper>()).queue())
}

/// Returns a retained queue or null when this thread has no Looper (including TLS teardown).
#[no_mangle]
pub extern "C" fn native_handler_runtime_current_queue() -> *const c_void {
    Looper::current_queue().map(queue_handle).unwrap_or(std::ptr::null())
}

#[derive(Debug)]
struct IncompleteCurrentThread;
impl std::fmt::Display for IncompleteCurrentThread {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("current Thread has no constructed name/priority for Handler() exception")
    }
}
impl std::error::Error for IncompleteCurrentThread {}

pub(super) fn no_current_looper_failure() -> CallbackFailure {
    use native_thread_client::{Failure, UncaughtFailure};
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

    // Java evaluates Thread.currentThread().toString while constructing the message, then
    // RuntimeException captures its stack. Preserve isolated UTF-16 surrogates in that message.
    let Some(thread) = native_thread_client::Thread::current().java_to_string_utf16() else {
        // An unattached Native caller has no Java Thread.toString value. It must not receive a
        // fabricated main/system group or a different no-Looper message.
        return CallbackFailure::new(IncompleteCurrentThread);
    };
    let mut message = "Can't create handler inside thread ".to_utf16_vec();
    message.extend_from_slice(&thread);
    message.extend(" that has not called Looper.prepare()".encode_utf16());
    let description = native_throwable_text_abi::Description::utf16(
        "java.lang.RuntimeException", Some(&message));
    let trace = unsafe { native_stack_trace_capture() };
    let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    unsafe { CallbackFailure::from_uncaught(UncaughtFailure {
        error: Failure { payload: root, destroy: Some(leaf::native_throwable_leaf_release),
            describe: None },
        thread_death: false,
        print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            unknown_host: false, dead_system: false, thread_death: false,
            runtime_exception: true, java_error: false,
        } },
    }) }
}

/// Original implicit `new Handler()`: current Looper, distinct synchronous non-shared identity.
/// On no Looper the return value transfers one original RuntimeException failure lease.
/// # Safety
/// `output` is one writable handle slot; a successful handle and a failure never coexist.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_new_current(
    output: *mut *const c_void,
) -> *mut c_void {
    match Looper::current_queue() {
        Some(queue) => {
            *output = handler_handle(queue.create_handler(false, false));
            std::ptr::null_mut()
        }
        None => {
            *output = std::ptr::null();
            callbacks::failure_handle(no_current_looper_failure())
        }
    }
}

/// Tests the original main Looper field without allocating any Handler.
#[no_mangle]
pub extern "C" fn native_handler_runtime_has_main_looper() -> bool { Looper::has_main_looper() }

/// Returns one retained original main queue, or null before main Looper preparation.
#[no_mangle]
pub extern "C" fn native_handler_runtime_main_queue() -> *const c_void {
    Looper::main_queue().map(queue_handle).unwrap_or(std::ptr::null())
}

/// Tests thread identity in this shared Runtime's original main Looper field.
#[no_mangle]
pub extern "C" fn native_handler_runtime_is_current_main_thread() -> bool {
    Looper::is_current_main_thread()
}

/// Returns a distinct synchronous Handler on the original main Looper, or null before prepare.
#[no_mangle]
pub extern "C" fn native_handler_runtime_main_handler() -> *const c_void {
    Looper::main_handler().map(handler_handle).unwrap_or(std::ptr::null())
}

/// Same-platform Rust entry for Handler.getMain's original lazy class field.
/// The returned value owns one ordinary shared-owner Handler handle. This is
/// not a new C interface and does not create a second Runtime/queue singleton.
/// None leaves the original null-Looper constructor error to the SDK producer.
pub fn main_handler_class_reference() -> Option<*const c_void> {
    Handler::get_main().map(handler_handle)
}

/// Reads the same retained failure for a same-platform Rust caller, without a new C ABI.
/// # Safety
/// error borrows a live shared-owner CallbackFailure handle throughout readout use.
pub unsafe fn borrowed_failure_exception_readout(error: *const c_void)
    -> native_throwable_print_abi::BorrowedException {
    (*error.cast::<CallbackFailure>()).borrowed_exception_readout()
}

/// Extra Native diagnostics only after an opaque failure reaches an uncaught boundary.
/// This is the current terminal stack, never a reconstructed producer/Throwable stack.
/// The caller retains its original failure and source through this function's return.
pub fn log_terminal_failure_native_stack(boundary: &str, log_line: fn(&str) -> i32) {
    let printed: Result<(), i32> = (|| {
        let line = |text: &str| {
            let result = log_line(text);
            if result < 0 { Err(result) } else { Ok(()) }
        };
        let Some(trace) = native_thread_client::StackTrace::capture() else {
            return line("Uncaught Native diagnostic: terminal capture unavailable; no retry");
        };
        let info = trace.info();
        line(&format!("Uncaught Native diagnostic at {boundary} (terminal boundary, not original error/Throwable site): frames={} unwind_error={} error_address=0x{:x}",
            info.count, info.error, info.error_address))?;
        for index in 0..info.count {
            match trace.format_frame(index) {
                Some(frame) => match std::str::from_utf8(&frame) {
                    Ok(frame) => line(frame)?,
                    Err(_) => line(&format!("Terminal Native frame[{index}] has unavailable UTF-8 formatting"))?,
                },
                None => line(&format!("Terminal Native frame[{index}] formatting unavailable"))?,
            }
        }
        Ok(())
    })();
    if let Err(code) = printed {
        // Do not create another error carrier or replace the original uncaught policy.
        let _ = log_line(&format!(
            "Terminal Native diagnostic incomplete: liblog returned {code}"));
    }
}

/// # Safety
/// queue is a live owner queue handle. Retain precedes transfer/release of the previous reference.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_retain(queue: *const c_void) {
    Arc::increment_strong_count(queue.cast::<MessageQueue>());
}

/// # Safety
/// queue is one owned reference from this owner, released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_release(queue: *const c_void) {
    if !queue.is_null() { drop(Arc::from_raw(queue.cast::<MessageQueue>())); }
}

/// # Safety
/// handler is a live owner Handler reference, retained before the prior reference is released.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_handler_retain(handler: *const c_void) {
    Arc::increment_strong_count(handler.cast::<Handler>());
}

/// # Safety
/// handler is one owned reference from this owner, released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_handler_release(handler: *const c_void) {
    if !handler.is_null() { drop(Arc::from_raw(handler.cast::<Handler>())); }
}

/// HandlerExecutor's post=false constructor. Transfers one shared Runtime failure reference.
/// # Safety
/// handler is retained for the call; class_name borrows its construction owner's actual UTF-8
/// class name. The result must be released through the Runtime failure operations exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_executor_rejected(handler: *const c_void,
    class_name: *const u8, class_name_length: usize) -> *mut c_void {
    let name = std::str::from_utf8(std::slice::from_raw_parts(class_name, class_name_length))
        .expect("Handler class name is UTF-8");
    Box::into_raw(Box::new((*handler.cast::<Handler>()).executor_rejected(name))).cast()
}

/// # Safety
/// queue is live. The result is a new Handler identity, not a clone of another Handler.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_handler(
    queue: *const c_void, asynchronous: bool, shared: bool,
) -> *const c_void {
    handler_handle((*queue.cast::<MessageQueue>()).create_handler(asynchronous, shared))
}

/// # Safety
/// handler is live. Null local creates the original distinct Handler. Non-null local borrows
/// a valid constructor-issued local Rc or actual resident Arc binding. The local
/// branch requires its published MAIN Queue; resident never borrows a local Rc.
/// Success clones source before accepting context into a same-identity typed view.
/// Rejection returns null without taking that reference.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_derive_handler(
    handler: *const c_void, asynchronous: bool, shared: bool,
    local: *const LocalDispatcherBinding,
) -> *const c_void {
    let handler = &*handler.cast::<Handler>();
    if local.is_null() { return handler_handle(handler.create_handler(asynchronous, shared)); }
    let local = &*local;
    let Some(release) = local.release else { return std::ptr::null(); };
    if local.context.is_null() || (!local.resident&&!handler.queue.accepts_local_capability()) {
        return std::ptr::null();
    }
    let source=local.source.as_ref().cloned();
    let mut bound = handler.clone();
    let mut capability=if local.resident{listeners::Capability::shared(local.context,release)}
        else{listeners::Capability::local(local.context,release,&handler.queue)};
    if let Some(source)=source{capability.attach_source(source);}
    bound.local_dispatch = Some(Arc::new(capability));
    handler_handle(bound)
}

/// # Safety
/// Handler is live; the result transfers a retained reference to its existing queue.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_handler_queue(handler: *const c_void) -> *const c_void {
    queue_handle((*handler.cast::<Handler>()).queue())
}

/// # Safety
/// Both arguments are live queue handles; wrapper-pointer equality is not queue identity.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_same_queue(a: *const c_void, b: *const c_void) -> bool {
    (*a.cast::<MessageQueue>()).is_same_queue(&*b.cast::<MessageQueue>())
}

/// # Safety
/// Both arguments are live Handler handles, which may have different Handler identities.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_same_looper(a: *const c_void, b: *const c_void) -> bool {
    (*a.cast::<Handler>()).is_same_looper(&*b.cast::<Handler>())
}

/// # Safety
/// Both arguments are live Handler handles from this shared owner.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_same_handler(a: *const c_void, b: *const c_void) -> bool {
    (*a.cast::<Handler>()).is_same_handler(&*b.cast::<Handler>())
}

/// # Safety
/// queue is live; the owner performs the thread comparison, not the client's std/TLS instance.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_on_current_thread(queue: *const c_void) -> bool {
    (*queue.cast::<MessageQueue>()).is_current_thread()
}

/// # Safety
/// handler is live; the owner performs the thread comparison.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_handler_on_current_thread(handler: *const c_void) -> bool {
    (*handler.cast::<Handler>()).is_current_thread()
}

/// # Safety
/// queue is live. This reads the same queue clock and head as MessageQueue.isIdle.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_idle(queue: *const c_void) -> bool {
    (*queue.cast::<MessageQueue>()).is_idle()
}

/// # Safety
/// queue is live. libutils remains the native polling authority.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_polling(queue: *const c_void) -> bool {
    (*queue.cast::<MessageQueue>()).is_polling()
}

/// # Safety
/// queue and the synchronous callback/context are live. The callback borrows the owner's
/// existing complete construction name; no kernel-name truncation or client-side name cache.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_thread_name(queue: *const c_void,
    callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void) {
    let name = (&*queue.cast::<MessageQueue>()).inner.thread_name.to_bytes();
    callback(context, name.as_ptr(), name.len());
}

/// Original Looper.mThread getter; no second Thread/name/TID snapshot.
/// # Safety
/// queue remains live until the SDK retains the returned BORROWED Thread once.
// API: M:android.os.Looper#getThread()
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_looper_get_thread(queue: *const c_void) -> *const c_void {
    (&*queue.cast::<MessageQueue>()).inner.original_thread.as_ptr()
}

/// Original Looper.toString, not the native queue's cached diagnostic name/TID.
/// # Safety
/// queue is retained. emit borrows UTF-16 synchronously and returns false only
/// when its output allocation failed, so the original OOM can escape this API.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_looper_to_string(queue: *const c_void,
    context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void {
    match original_looper_text(&*queue.cast::<MessageQueue>()) {
        Ok(text) => if emit(context, text.as_ptr(), text.len()) { std::ptr::null_mut() }
            else { handler_text_allocation_failure() },
        Err(error) => callbacks::failure_handle(error),
    }
}

// Same original text body for the internal Looper.dump caller, without a C/SDK round trip.
pub(super) fn original_looper_text(queue: &MessageQueue) -> Result<Vec<u16>, CallbackFailure> {
    let read = queue.inner.original_thread.with_identity_name(|name| {
        let mut text = Vec::new();
        let capacity = name.len().checked_add(72).ok_or(())?;
        text.try_reserve_exact(capacity).map_err(|_| ())?;
        text.extend("Looper (".encode_utf16());
        text.extend_from_slice(name);
        Ok::<_, ()>(text)
    });
    let (identity, text) = match read {
        Some(read) => read,
        None => return Err(CallbackFailure::new(io::Error::new(
            io::ErrorKind::Unsupported, "NativeBoundary: Looper original Thread metadata unavailable"))),
    };
    let mut text = match text {
        Ok(text) => text,
        Err(()) => return Err(text_allocation_failure()),
    };
    // Looper and its final MessageQueue are lowered into this ONE canonical
    // owner allocation. Recreated Looper/SDK wrappers are not object identity.
    // This is the same complete allocation held by TLS, sMainLooper and every
    // queue/Handler alias, never a MessageQueue wrapper or native Looper peer.
    let identity_hash = looper_identity_hash(queue)?;
    let mut suffix = String::new();
    if suffix.try_reserve_exact(64).is_err() { return Err(text_allocation_failure()); }
    use std::fmt::Write;
    write!(suffix, ", tid {}) {{{identity_hash:x}}}", identity.id)
        .expect("reserved original Looper text");
    text.extend(suffix.encode_utf16());
    Ok(text)
}

#[cfg(target_os = "android")]
fn looper_identity_hash(queue: &MessageQueue) -> Result<i32, CallbackFailure> {
    Ok(native_core_oj::native_java_lang_object::identity_hash_code(
        &queue.inner.looper_identity_hash))
}
#[cfg(not(target_os = "android"))]
fn looper_identity_hash(_: &MessageQueue) -> Result<i32, CallbackFailure> {
    // CoreOjHost -> BufferedHost -> HandlerClient -> OwnerHost already forms the
    // reverse provider edge. No static generator/old address hash/new bridge substitute.
    Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
        "NativeBoundary: Host Looper Object hash canonical CoreOj metadata path is not paired")))
}

pub(super) fn text_allocation_failure() -> CallbackFailure {
    unsafe { CallbackFailure::from_owned_runtime_handle(handler_text_allocation_failure()) }
}

/// # Safety
/// queue is live. No unrelated diagnostic state is read or overwritten.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_trace_configure(queue: *const c_void, trace_tag: u64) {
    (*queue.cast::<MessageQueue>()).set_trace_tag(trace_tag);
}

/// # Safety
/// queue is live. These two stores retain the original setSlowLogThresholdMs ordering.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_queue_slow_configure(
    queue: *const c_void, slow_dispatch_ms: u64, slow_delivery_ms: u64,
) {
    (*queue.cast::<MessageQueue>()).set_slow_log_thresholds(slow_dispatch_ms, slow_delivery_ms);
}

/// # Safety
/// queue is live and token is writable. Current-time posting reads the owner's clock once.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_barrier_post(
    queue: *const c_void, at_current_time: bool, when_ms: u64, token: *mut i32,
) -> i32 {
    if token.is_null() { return -22; }
    let queue = &*queue.cast::<MessageQueue>();
    let result = if at_current_time { queue.post_sync_barrier() } else { queue.post_sync_barrier_at(when_ms) };
    match result {
        Ok(value) => { token.write(value.0); 0 }
        Err(SyncBarrierError::QueueClosed) => -1,
        Err(SyncBarrierError::NotFound) => -2,
    }
}

/// # Safety
/// queue is live; a nonexistent/already removed token is a normal reported error.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_barrier_remove(queue: *const c_void, token: i32) -> i32 {
    match (*queue.cast::<MessageQueue>()).remove_sync_barrier(SyncBarrierToken(token)) {
        Ok(()) => 0,
        Err(SyncBarrierError::QueueClosed) => -1,
        Err(SyncBarrierError::NotFound) => -2,
    }
}

/// Allocates object identity in the same owner as queue matching, never in a per-image allocator.
#[no_mangle]
pub extern "C" fn native_handler_runtime_object_token() -> u64 { ObjectToken::new().0 }

/// Allocates posted-callback identity in the shared owner.
#[no_mangle]
pub extern "C" fn native_handler_runtime_callback_token() -> u64 { CallbackToken::new().0 }
