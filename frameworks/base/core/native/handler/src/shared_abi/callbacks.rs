// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Internal C callback ownership, using the original queue and its discard/dispatch paths.
use super::*;

type Describe = unsafe extern "C" fn(*mut c_void, *mut usize) -> *const u8;
pub(super) type Release = unsafe extern "C" fn(*mut c_void);
type Dispatch = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type TypedDispatch = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;

struct ForeignFailure { context: *mut c_void, describe: Describe, release: Release }
// failure_create requires immutable Send+Sync context and thread-safe, non-unwinding callbacks.
unsafe impl Send for ForeignFailure {}
unsafe impl Sync for ForeignFailure {}
impl fmt::Display for ForeignFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut len = 0;
        let bytes = unsafe { (self.describe)(self.context, &mut len) };
        if len == 0 { return Ok(()); }
        // The unsafe C contract guarantees an immutable live UTF-8 span for this invocation.
        let description = unsafe {
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len))
        };
        formatter.write_str(description)
    }
}
impl fmt::Debug for ForeignFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, f) }
}
impl std::error::Error for ForeignFailure {}
impl Drop for ForeignFailure {
    fn drop(&mut self) { unsafe { (self.release)(self.context) }; }
}
pub(super) fn failure_handle(error: CallbackFailure) -> *mut c_void {
    Box::into_raw(Box::new(error)).cast()
}
pub(super) unsafe fn take_failure(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(*Box::from_raw(error.cast::<CallbackFailure>())) }
}

/// # Safety
/// context is an immutable Send+Sync owner capability. describe supplies borrowed UTF-8 read
/// only from data owned by context; release destroys it. The loader keeps callback code
/// resident; neither may unwind. Ownership of context transfers on this call.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_failure_create(
    context: *mut c_void, describe: Describe, release: Release,
) -> *mut c_void {
    failure_handle(CallbackFailure::new(ForeignFailure { context, describe, release }))
}
/// # Safety
/// error points to one owned Thread UncaughtFailure; its ownership transfers on this call.
/// Same original producer/code lifetime and concurrent-readout contract as from_uncaught.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_failure_from_uncaught(
    error: *const native_thread_client::UncaughtFailure,
) -> *mut c_void {
    failure_handle(CallbackFailure::from_uncaught(std::ptr::read(error)))
}
/// # Safety
/// error borrows a live non-null Runtime failure; output is writable. Every call
/// writes one independent owned error lease, even when the return value is false.
/// The bool reports only existing structured producer diagnostics. Opaque errors
/// retain their actual payload/Display, without invented stack or class facts.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_failure_uncaught(error: *const c_void,
    output: *mut native_thread_client::UncaughtFailure) -> bool {
    let error = &*error.cast::<CallbackFailure>();
    let structured = error.has_original_uncaught();
    output.write(error.clone().into_uncaught());
    structured
}
/// # Safety
/// error is borrowed and live. The result owns an independent reference to the original failure.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_failure_future_completion(error: *const c_void)
    -> native_future_task_abi::Completion {
    (*error.cast::<CallbackFailure>()).clone().into_future_completion()
}
/// # Safety
/// error is borrowed and live. The result owns an independent reference to the original failure.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_failure_clone(error: *const c_void) -> *mut c_void {
    failure_handle((*error.cast::<CallbackFailure>()).clone())
}
/// # Safety
/// error owns one Runtime failure handle, released once; null is accepted.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_failure_release(error: *mut c_void) {
    if !error.is_null() { drop(Box::from_raw(error.cast::<CallbackFailure>())); }
}
/// # Safety
/// Both arguments are live borrowed failure handles; wrapper-pointer equality is not identity.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_same_failure(a: *const c_void, b: *const c_void) -> bool {
    *a.cast::<CallbackFailure>() == *b.cast::<CallbackFailure>()
}
/// # Safety
/// error is live; buffer holds capacity writable bytes (null only for zero capacity). Returns
/// full UTF-8 length and copies at most capacity bytes, without a terminating NUL.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_failure_describe(
    error: *const c_void, buffer: *mut u8, capacity: usize,
) -> usize {
    let description = (*error.cast::<CallbackFailure>()).to_string();
    let copied = description.len().min(capacity);
    if copied != 0 { std::ptr::copy_nonoverlapping(description.as_ptr(), buffer, copied); }
    description.len()
}

/// C-only scheduling metadata. Payload representation belongs exclusively to its owner.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SchedulingOptions {
    /// Handler-local message code.
    pub what: i32,
    /// Bit 0 async; bits 1/2/3 indicate object/equality/callback token presence.
    pub flags: u32,
    /// Object identity when bit 1 is set.
    pub object_token: u64,
    /// Equality key when bit 2 is set.
    pub equality_key: u64,
    /// Callback identity when bit 3 is set.
    pub callback_token: u64,
}
impl SchedulingOptions {
    fn message_options(self) -> MessageOptions {
        MessageOptions {
            what: self.what, asynchronous: self.flags & 1 != 0,
            object_token: (self.flags & 2 != 0).then_some(ObjectToken(self.object_token)),
            object_equality_key: (self.flags & 4 != 0).then_some(self.equality_key),
            callback_token: (self.flags & 8 != 0).then_some(CallbackToken(self.callback_token)),
        }
    }
}
#[derive(Clone, Copy)]
enum PayloadDispatch { Message(Dispatch), Typed(TypedDispatch) }
struct ForeignPayload {
    context: *mut c_void,
    dispatch: PayloadDispatch,
    release: Release,
    local: Option<Arc<listeners::Capability>>,
    source: Option<native_application_abi::Reference>,
}
// Only Send event/Message context crosses threads. A local bound dispatcher is opaque transport
// and uses Capability's main-only access/retirement, never an off-thread foreign Rc operation.
unsafe impl Send for ForeignPayload {}
impl Drop for ForeignPayload {
    fn drop(&mut self) { unsafe { (self.release)(self.context) }; }
}
impl ForeignPayload {
    fn dispatch(&self) -> Result<(), CallbackFailure> {
        unsafe { take_failure(match self.dispatch {
            PayloadDispatch::Message(dispatch) => dispatch(self.context),
            PayloadDispatch::Typed(dispatch) => dispatch(self.context,
                self.local.as_ref().map_or(std::ptr::null_mut(), |local| local.context())),
        }) }
    }
}
// The SDK Pending includes Message.callback's dispatcher as well as the event.
// Borrow it during dispatch; retain the queued callback until the original
// recycle/failure/discard point, after Looper observers and dispatch cleanup.
// Cloned records share one lease; only the first terminal path takes it.
struct ForeignTarget(Mutex<Option<Arc<SharedMessagePayload>>>);
impl ErasedMessageTarget for ForeignTarget {
    fn dispatch(&self, _: u64) -> Result<(), CallbackFailure> {
        let payload = lock_unpoisoned(&self.0).as_ref().cloned();
        match payload { Some(payload) => payload.0.dispatch(), None => Ok(()) }
    }
    fn discard(&self, _: u64) {
        let discarded = lock_unpoisoned(&self.0).take();
        drop(discarded);
    }
    fn recycle(&self, _: u64) -> Option<Box<dyn Send>> {
        let payload = lock_unpoisoned(&self.0).take()?;
        // The queue drops this retirement only after its private state lock is
        // released. Foreign release may reenter a Handler or retire its image.
        Some(Box::new(payload))
    }
}

// Both queue targets retain their callback across the entire Looper dispatch. A
// Message additionally delegates its original field recycling to its owner;
// successful recycle retires those fields before releasing the queued reference.
struct ForeignMessageTarget {
    payload: Mutex<Option<Arc<SharedMessagePayload>>>,
    lifecycle: message_abi::Lifecycle,
}
// These references are private to queue targets. Only the owning Looper calls
// dispatch (including the typed Pending's mutable event take), never concurrently.
// Message lifecycle operations obey their separate Send+Sync owner contract.
// Cancellation/rejection only retire an Arc: an active callback's extra Arc
// protects its context through return, and final release needs Send, not Sync.
struct SharedMessagePayload(ForeignPayload);
unsafe impl Sync for SharedMessagePayload {}
impl ForeignMessageTarget {
    fn payload(&self) -> Arc<SharedMessagePayload> {
        lock_unpoisoned(&self.payload).as_ref().expect("live queued Message").clone()
    }
}
struct MessageRetirement {
    // Release old Message fields first; then the queue's Message/dispatcher reference.
    _fields: message_abi::RetiredReferences,
    _payload: Arc<SharedMessagePayload>,
}
impl ErasedMessageTarget for ForeignMessageTarget {
    fn dispatch(&self, _: u64) -> Result<(), CallbackFailure> { self.payload().0.dispatch() }
    fn discard(&self, _: u64) {
        let old = lock_unpoisoned(&self.payload).take();
        drop(old);
    }
    fn check_in_use(&self) -> Result<(), CallbackFailure> {
        unsafe { take_failure((self.lifecycle.check_in_use)(self.payload().0.context)) }
    }
    fn mark_enqueued(&self, when: u64) {
        unsafe { (self.lifecycle.mark_enqueued)(self.payload().0.context, when); }
    }
    fn recycle(&self, _: u64) -> Option<Box<dyn Send>> {
        let payload = lock_unpoisoned(&self.payload).take()?;
        let fields = unsafe { (self.lifecycle.recycle)(payload.0.context) };
        Some(Box::new(MessageRetirement { _fields: fields, _payload: payload }))
    }
}

/// Handler.sendMessage for the original Message owner, not a second scheduling engine.
/// # Safety
/// All references are live and lifecycle obeys message_abi. context transfers on valid input
/// and is Send+Sync. handler is a public Handler, not Messenger's cache-free private send target;
/// prepare adopts a same-identity public reference so Message.getTarget preserves its API.
/// release runs exactly once. Private Messenger target promotion is paired by its Binder owner.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_enqueue_message(
    handler: *const c_void, options: *const SchedulingOptions, context: *mut c_void,
    lifecycle: *const message_abi::Lifecycle, dispatch: Dispatch, release: Release,
    error: *mut *mut c_void,
) -> i32 {
    let handler = &*handler.cast::<Handler>();
    assert!(handler.messenger.is_public(), "Message target requires the original public Handler");
    error.write(std::ptr::null_mut());
    let lifecycle = lifecycle.read();
    let payload = Arc::new(SharedMessagePayload(ForeignPayload { context,
        dispatch: PayloadDispatch::Message(dispatch), release, local: None, source: None }));
    let when = handler.queue.clock.uptime_millis();
    let work_source_uid = calling_work_source_uid();
    (lifecycle.prepare)(context, handler_handle(handler.clone()), work_source_uid, handler.asynchronous);
    let mut options = options.read().message_options();
    options.asynchronous |= handler.asynchronous;
    let message = MessageRecord {
        handler_id: handler.handler_id, payload_id: NEXT_PAYLOAD_ID.fetch_add(1, Ordering::Relaxed),
        when_millis: when, work_source_uid, options,
        target: Arc::new(ForeignMessageTarget { payload: Mutex::new(Some(payload)), lifecycle }),
        handler_source: handler.source.clone(),
    };
    match handler.queue.enqueue(when, message) {
        Ok(()) => 0,
        Err(HandlerError::QueueClosed) => -1,
        Err(HandlerError::CallbackFailed(failure)) => { error.write(failure_handle(failure)); -7 }
        Err(HandlerError::NullTokenOnSharedHandler) => unreachable!("enqueue has no token rejection"),
    }
}

/// # Safety
/// handler/options are live, error writable. schedule: 0 absolute uptime, 1 delay, 2 front,
/// 3 execute-or-send. Invalid inputs return -22 WITHOUT taking context. Otherwise context is
/// taken even on rejection/error; dispatch borrows it and release runs exactly once. Context
/// must be Send, its code loaded through release, callbacks non-unwinding. Typed dispatch receives
/// the retained Handler's local binding only on its owner (null for an ordinary shared binding).
/// A returned owned
/// failure handle must independently retain data/code needed after payload release.
/// Optional source borrows the original component/image Reference until this call returns.
/// Its lifetime operations are resident; this owner retains the same root until the
/// external payload release returns; exceptional dispatch transfers a separate same-source root.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_enqueue(
    handler: *const c_void, options: *const SchedulingOptions, schedule: u32, when: u64,
    context: *mut c_void, dispatch: Option<TypedDispatch>, release: Option<Release>,
    error: *mut *mut c_void,
    source: *const native_application_abi::Reference,
) -> i32 {
    if error.is_null() { return -22; }
    error.write(std::ptr::null_mut());
    let (Some(dispatch), Some(release)) = (dispatch, release) else { return -22; };
    if handler.is_null() || options.is_null() || schedule > 3 { return -22; }
    let options = options.read();
    if options.flags & !15 != 0 { return -22; }
    let handler = &*handler.cast::<Handler>();
    let payload = ForeignPayload { context, dispatch: PayloadDispatch::Typed(dispatch), release,
        local: handler.local_dispatch.clone(), source: source.as_ref().cloned() };
    if schedule == 3 && handler.is_current_thread() {
        return match payload.dispatch() {
            Ok(()) => 0,
            Err(failure) => {
                error.write(failure_handle(failure));
                -7
            }
        };
    }
    let when = match schedule {
        0 => when,
        1 => delayed_uptime(handler.queue.clock.uptime_millis(), when as i64),
        2 => 0,
        _ => handler.queue.clock.uptime_millis(),
    };
    let mut options = options.message_options();
    options.asynchronous |= handler.asynchronous;
    let message = MessageRecord {
        handler_id: handler.handler_id,
        payload_id: NEXT_PAYLOAD_ID.fetch_add(1, Ordering::Relaxed),
        when_millis: when, work_source_uid: calling_work_source_uid(),
        target: Arc::new(ForeignTarget(Mutex::new(Some(Arc::new(SharedMessagePayload(payload)))))), options,
        handler_source: handler.source.clone(),
    };
    match handler.queue.enqueue(when, message) {
        Ok(()) => 0,
        Err(HandlerError::QueueClosed) => -1,
        Err(_) => unreachable!("enqueue only rejects a closed queue"),
    }
}
unsafe fn dispatch_status(result: Result<PollResult, LooperError>, error: *mut *mut c_void) -> i32 {
    match result {
        Ok(PollResult::Dispatched) => 0, Ok(PollResult::Woken) => 1, Ok(PollResult::Quit) => 2,
        Err(LooperError::CallbackFailed(failure)) => { error.write(failure_handle(failure)); -7 }
        Err(failure) => status(failure),
    }
}
/// # Safety
/// looper is live on its creating thread; error writable. Returns 0 dispatched, 1 woken, 2 quit
/// or negative Looper status. -7 transfers an owned failure handle; other results set error null.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_poll_once(
    looper: *const c_void, maximum_wait_ms: i32, error: *mut *mut c_void,
) -> i32 {
    if error.is_null() { return -22; }
    error.write(std::ptr::null_mut());
    dispatch_status((*looper.cast::<Looper>()).poll_once(maximum_wait_ms), error)
}
/// # Safety
/// looper is live on its creating thread; error writable. Runs the original loop including
/// threshold override and in-loop state. Returns 2 on quit; negative statuses as poll_once.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_run(looper: *const c_void, error: *mut *mut c_void) -> i32 {
    if error.is_null() { return -22; }
    error.write(std::ptr::null_mut());
    dispatch_status((*looper.cast::<Looper>()).run().map(|()| PollResult::Quit), error)
}
/// # Safety
/// queue is live. Original main rejection, safe/immediate selection and wake semantics apply.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_quit(queue: *const c_void, safely: bool) -> i32 {
    match (*queue.cast::<MessageQueue>()).quit(safely) { Ok(()) => 0, Err(error) => status(error) }
}
