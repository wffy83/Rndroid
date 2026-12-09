// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Observer/idle/FD capabilities retained by their original Runtime registrations.
use super::*;
use super::callbacks::{take_failure, Release};

type Start = unsafe extern "C" fn(*mut c_void, *const MessageDispatchInfo, *mut u64) -> *mut c_void;
type Finish = unsafe extern "C" fn(*mut c_void, u64, *const MessageDispatchInfo) -> *mut c_void;
type Failed = unsafe extern "C" fn(*mut c_void, u64, *const MessageDispatchInfo, *const c_void) -> *mut c_void;
type Idle = unsafe extern "C" fn(*mut c_void, *mut bool) -> *mut c_void;
type Fd = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> *mut c_void;

pub(crate) struct Capability {
    context: *mut c_void,
    release: LocalCapabilityRelease,
    local: Option<std::sync::Weak<QueueInner>>,
    source: Option<native_application_abi::SourceLease>,
}
// Shared context is Send+Sync. Local context is only opaque transport: dereference and final
// release are confined to the original Queue's owner, never the transporting thread.
// Legacy local C/main-Rust entries require the published main Queue. The pure-Rust
// current-owner entry additionally requires its owner to outlive every lease and
// retirement; an opaque reference cannot keep an exited thread executing.
unsafe impl Send for Capability {}
unsafe impl Sync for Capability {}
impl Capability {
    pub(crate) fn shared(context: *mut c_void, release: Release) -> Self {
        Self { context, release: LocalCapabilityRelease::Foreign(release), local: None, source: None }
    }
    pub(crate) unsafe fn attach_source(&mut self, source: native_application_abi::Reference) {
        assert!(self.source.is_none(), "fresh local capability receives its original source once");
        self.source = Some(unsafe { native_application_abi::SourceLease::from_reference(source) });
    }
    pub(crate) fn source_lease(&self)->Option<native_application_abi::SourceLease>{self.source.clone()}
    /// One outward local lease's release fence. Only resident Arc operations
    /// occur at admission; its same APP Rc is not cloned on a foreign thread.
    pub(crate) unsafe fn release_fence(original: Arc<Self>, source: native_application_abi::Reference) -> Self {
        Self::release_fence_source(original, unsafe { native_application_abi::SourceLease::from_reference(source) })
    }
    pub(crate) fn release_fence_source(original: Arc<Self>, source: native_application_abi::SourceLease) -> Self {
        unsafe fn release_original(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Arc<Capability>>()));
        }
        Self { local: original.local.clone(),
            context: Box::into_raw(Box::new(original)).cast(),
            release: LocalCapabilityRelease::Rust(release_original), source: Some(source) }
    }
    pub(crate) fn local(context: *mut c_void, release: Release, queue: &Arc<QueueInner>) -> Self {
        assert!(queue.accepts_local_capability());
        Self { context, release: LocalCapabilityRelease::Foreign(release),
            local: Some(Arc::downgrade(queue)), source: None }
    }
    pub(crate) fn local_rust(context: *mut c_void, release: unsafe fn(*mut c_void),
        queue: &Arc<QueueInner>) -> Self {
        assert!(queue.accepts_local_capability());
        Self { context, release: LocalCapabilityRelease::Rust(release),
            local: Some(Arc::downgrade(queue)), source: None }
    }
    pub(crate) fn local_rust_current(context: *mut c_void, release: unsafe fn(*mut c_void),
        queue: &Arc<QueueInner>) -> Self {
        assert_eq!(queue.owner_thread, thread::current().id());
        Self { context, release: LocalCapabilityRelease::Rust(release),
            local: Some(Arc::downgrade(queue)), source: None }
    }
    // This pointer is a pure Rust owner's same-queue lease, not a C callback capability.
    // The borrowing caller supplies the owner-thread safety precondition; transport alone
    // must not add a new wrong-thread Android error or send an otherwise synchronous call.
    pub(crate) unsafe fn local_rust_context(&self) -> *mut c_void {
        self.context
    }
    pub(crate) fn is_current_local_owner(&self) -> bool {
        self.local.as_ref().and_then(std::sync::Weak::upgrade)
            .is_some_and(|queue| queue.owner_thread == thread::current().id())
    }
    pub(crate) fn context(&self) -> *mut c_void {
        if let Some(queue) = &self.local {
            let queue = queue.upgrade().expect("local Queue owner outlives its leases");
            assert_eq!(queue.owner_thread, thread::current().id());
        }
        self.context
    }
}
impl Drop for Capability {
    fn drop(&mut self) {
        match &self.local {
            Some(queue) => queue.upgrade().expect("local Queue owner outlives its leases")
                .retire_local(self.context, self.release, self.source.take()),
            None => {
                unsafe { self.release.release(self.context) };
                drop(self.source.take());
            },
        }
    }
}

struct ForeignObserver { owner: Capability, start: Start, finish: Finish, failed: Failed }
impl LooperObserver for ForeignObserver {
    fn message_dispatch_starting(&self, message: MessageDispatchInfo) -> Result<u64, CallbackFailure> {
        let mut token = 0;
        unsafe { take_failure((self.start)(self.owner.context, &message, &mut token))?; }
        Ok(token)
    }
    fn message_dispatched(&self, token: u64, message: MessageDispatchInfo) -> Result<(), CallbackFailure> {
        unsafe { take_failure((self.finish)(self.owner.context, token, &message)) }
    }
    fn dispatching_failed(&self, token: u64, message: MessageDispatchInfo, error: &CallbackFailure) -> Result<(), CallbackFailure> {
        unsafe { take_failure((self.failed)(self.owner.context, token, &message,
            (error as *const CallbackFailure).cast())) }
    }
}

/// # Safety
/// Callbacks borrow context, metadata and failure; return null or an owned Runtime failure handle.
/// Retaining a borrowed failure requires failure_clone, not returning/releasing the borrowed
/// pointer. Context must be Send+Sync and keep callback/release code loaded through release's
/// return. No callback may unwind. Invalid callbacks return -22 without taking context.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_set_observer(
    context: *mut c_void, start: Option<Start>, finish: Option<Finish>, failed: Option<Failed>,
    release: Option<Release>,
) -> i32 {
    let (Some(start), Some(finish), Some(failed), Some(release)) = (start, finish, failed, release)
        else { return -22; };
    set_looper_observer(Some(Arc::new(ForeignObserver {
        owner: Capability::shared(context, release), start, finish, failed,
    })));
    0
}

/// Clears the original process observer slot. An in-flight dispatch retains its snapshot.
#[no_mangle]
pub extern "C" fn native_handler_runtime_clear_observer() { set_looper_observer(None); }

struct ForeignIdle { owner: Capability, callback: Idle }
impl IdleHandler for ForeignIdle {
    fn queue_idle(&self) -> Result<bool, CallbackFailure> {
        let mut keep = false;
        unsafe { take_failure((self.callback)(self.owner.context(), &mut keep)) }?;
        Ok(keep)
    }
}

/// # Safety
/// queue is live, token writable. Shared context is Send+Sync; local context is bound only on
/// the current published main Queue and is accessed/released on that owner. Code stays loaded
/// through release;
/// callback borrows context and writes keep on success, returning null or an owned failure.
/// source, when nonnull, borrows the real independently rooted Application/code
/// Reference; it is cloned before acceptance and remains outside the APP payload
/// through callback and final release RETURN (including deferred local release).
/// No callback unwinds. -22/-2 do not take context; success does, writing the registration token.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_add_idle(
    queue: *const c_void, context: *mut c_void, callback: Option<Idle>, release: Option<Release>,
    local: bool, token: *mut u64, source: *const native_application_abi::Reference,
) -> i32 {
    let (Some(callback), Some(release)) = (callback, release) else { return -22; };
    if token.is_null() { return -22; }
    let queue = &*queue.cast::<MessageQueue>();
    if local && !queue.inner.accepts_local_capability() { return -2; }
    let mut owner = if local { Capability::local(context, release, &queue.inner) }
        else { Capability::shared(context, release) };
    owner.source = source.as_ref().cloned().map(|source|
        unsafe { native_application_abi::SourceLease::from_reference(source) });
    let registration = queue.add_idle_handler(Arc::new(ForeignIdle { owner, callback }));
    token.write(registration.0);
    0
}

/// # Safety
/// queue is live. Token matching and release follow the original registration, not pointer values.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_idle(queue: *const c_void, token: u64) -> bool {
    (*queue.cast::<MessageQueue>()).remove_idle_handler(IdleHandlerToken(token))
}

struct ForeignFd { owner: Capability, callback: Fd }
impl FileDescriptorEventListener for ForeignFd {
    fn on_file_descriptor_events(&self, fd: i32, events: i32) -> Result<i32, CallbackFailure> {
        let mut next = 0;
        unsafe { take_failure((self.callback)(self.owner.context, fd, events, &mut next))?; }
        Ok(next)
    }
}

/// # Safety
/// queue is live. context/code requirements match add_idle; callback writes next events on success
/// and returns null or an owned failure. -22 invalid callbacks/fd does not take context; all other
/// results do, including -32 disposed queue and a successful no-op/events=0 removal. FD ownership
/// stays with the caller; Runtime does not close it. Callback failure propagates after native poll.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_add_fd(
    queue: *const c_void, fd: i32, events: i32, context: *mut c_void,
    callback: Option<Fd>, release: Option<Release>,
) -> i32 {
    let (Some(callback), Some(release)) = (callback, release) else { return -22; };
    if fd < 0 { return -22; }
    match (*queue.cast::<MessageQueue>()).add_file_descriptor_listener(fd, events, Arc::new(ForeignFd {
        owner: Capability::shared(context, release), callback,
    })) {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => -32,
        Err(_) => unreachable!("validated fd registration only rejects a disposed queue"),
    }
}

/// # Safety
/// queue is live. Does not take ownership of or close the file descriptor.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_fd(queue: *const c_void, fd: i32) -> bool {
    (*queue.cast::<MessageQueue>()).remove_file_descriptor_listener(fd)
}
