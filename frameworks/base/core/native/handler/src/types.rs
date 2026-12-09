// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/// File descriptor is readable.
pub const FD_EVENT_INPUT: i32 = 1 << 0;
/// File descriptor is writable.
pub const FD_EVENT_OUTPUT: i32 = 1 << 1;
/// File descriptor encountered an error, hangup or invalid state.
pub const FD_EVENT_ERROR: i32 = 1 << 2;
/// Android default Linux nice priority.
pub const THREAD_PRIORITY_DEFAULT: i32 = 0;
/// Android foreground HandlerThread nice priority.
pub const THREAD_PRIORITY_FOREGROUND: i32 = -2;
/// Android display HandlerThread nice priority.
pub const THREAD_PRIORITY_DISPLAY: i32 = -4;
/// Android top-app boost used by OomAdjuster's process-group setter thread.
pub const THREAD_PRIORITY_TOP_APP_BOOST: i32 = -10;
/// Android background HandlerThread nice priority.
pub const THREAD_PRIORITY_BACKGROUND: i32 = 10;
/// `Trace.TRACE_TAG_SYSTEM_SERVER` used by system-server Handler threads.
pub const TRACE_TAG_SYSTEM_SERVER: u64 = 1 << 19;
/// Original trace category used by both window animation threads.
pub const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;

const NO_MESSAGE_CODE: i32 = 0;

/// Android uptime clock used by message deadlines.
pub trait UptimeClock: Send + Sync {
    /// Returns milliseconds since boot excluding deep sleep.
    fn uptime_millis(&self) -> u64;
}

/// Production clock backed by Android's monotonic clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemUptimeClock;

impl UptimeClock for SystemUptimeClock {
    fn uptime_millis(&self) -> u64 {
        uptime_millis()
    }
}

/// Stable identity token corresponding to a Java message's `obj` reference identity.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ObjectToken(u64);

impl ObjectToken {
    /// Allocates a process-unique identity from the shared issuer's odd domain.
    pub fn new() -> Self {
        Self(allocate_object_token())
    }

    /// Carries this same identity through an original owner's narrow C ABI.
    pub fn as_raw(self) -> u64 { self.0 }

    /// Issue the finite Message.obj identity of a retained canonical Binder.
    /// Its aligned even domain cannot collide with the shared allocated identities.
    /// # Safety
    /// raw is exactly native_binder_death::object_identity of the same strongly
    /// retained SpIBinder, not an AIBinder envelope, hash, arbitrary allocation or
    /// guessed address. That Binder remains strongly held for the entire stored
    /// token/comparison lifetime. Only this canonical Binder owner projection may
    /// issue this domain; it is neither a wire identity nor a persistent token.
    pub unsafe fn from_retained_binder_identity(raw: u64) -> Self {
        assert_ne!(raw, 0, "canonical retained Binder identity");
        assert_eq!(raw & 1, 0, "canonical Binder alignment");
        Self(raw)
    }

    /// # Safety
    /// raw is a live original owner's already-issued token obtained by as_raw,
    /// including a token issued by the finite canonical Binder projection.
    /// Never invent it from an unissued address, hash, or independently allocated
    /// substitute for another reference to the same object. If the token denotes
    /// a Binder, retain that SAME Binder through every stored use and comparison.
    pub unsafe fn from_raw(raw: u64) -> Self {
        assert_ne!(raw, 0, "original object identity token");
        Self(raw)
    }
}

impl Default for ObjectToken {
    fn default() -> Self {
        Self::new()
    }
}

/// Stable identity token corresponding to a posted callback identity.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CallbackToken(u64);

impl CallbackToken {
    /// Allocates a process-unique callback identity.
    pub fn new() -> Self {
        Self(allocate_callback_token())
    }
    /// Carries this SAME Runnable identity through an original Android API's
    /// narrow callback transport. This does not allocate another identity.
    pub fn as_raw(self) -> u64 { self.0 }

    /// # Safety
    /// raw is nonzero and came from as_raw on this same shared issuer's live
    /// CallbackToken. It is never an address/hash or independently chosen value.
    pub unsafe fn from_raw(raw: u64) -> Self {
        assert_ne!(raw, 0, "original callback identity token");
        Self(raw)
    }
}

impl Default for CallbackToken {
    fn default() -> Self {
        Self::new()
    }
}

/// Identity returned when an idle handler is registered.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct IdleHandlerToken(u64);

/// Identity returned when a synchronization barrier is posted.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SyncBarrierToken(i32);

/// Exact scheduling metadata carried alongside an owner-specific typed payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MessageOptions {
    /// Handler-local message code used by query and cancellation operations.
    pub what: i32,
    /// Optional reference-identity token corresponding to `Message.obj`.
    pub object_token: Option<ObjectToken>,
    /// Optional equality key corresponding to `Object.equals` matching.
    pub object_equality_key: Option<u64>,
    /// Optional posted-callback identity.
    pub callback_token: Option<CallbackToken>,
    /// Whether this individual message bypasses synchronization barriers.
    pub asynchronous: bool,
}

impl Default for MessageOptions {
    fn default() -> Self {
        Self {
            what: NO_MESSAGE_CODE,
            object_token: None,
            object_equality_key: None,
            callback_token: None,
            asynchronous: false,
        }
    }
}

/// Failure returned while preparing or driving one Looper.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LooperError {
    /// The libutils Looper could not be allocated.
    NativeInitializationFailed,
    /// Dispatch or polling was attempted from another thread.
    WrongThread,
    /// The current thread already has a prepared Native Looper.
    AlreadyPrepared,
    /// A second process main Looper was requested.
    MainLooperAlreadyPrepared,
    /// The unquittable process main Looper was asked to quit.
    MainLooperCannotQuit,
    /// An owner-specific HandlerThread action failed before `Looper.prepare`.
    ThreadInitializationFailed(String),
    /// A callback failed explicitly, including on device builds which abort on Rust panic.
    CallbackFailed(CallbackFailure),
}

impl fmt::Display for LooperError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NativeInitializationFailed => {
                formatter.write_str("libutils Looper initialization failed")
            }
            Self::WrongThread => formatter.write_str("Looper used from a non-owner thread"),
            Self::AlreadyPrepared => {
                formatter.write_str("only one Looper may be created per thread")
            }
            Self::MainLooperAlreadyPrepared => {
                formatter.write_str("the process main Looper is already prepared")
            }
            Self::MainLooperCannotQuit => formatter.write_str("main Looper is not allowed to quit"),
            Self::ThreadInitializationFailed(error) => {
                write!(formatter, "HandlerThread initialization failed: {error}")
            }
            Self::CallbackFailed(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for LooperError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::CallbackFailed(error) => Some(error), _ => None }
    }
}

/// Failure returned by a Handler operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HandlerError {
    /// The Looper has begun quitting and rejects new messages.
    QueueClosed,
    /// A shared Handler operation used a null token and could affect another consumer.
    NullTokenOnSharedHandler,
    /// Immediate execute-or-send dispatch failed in the calling owner.
    CallbackFailed(CallbackFailure),
}

impl fmt::Display for HandlerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("Handler is attached to a dead thread"),
            Self::NullTokenOnSharedHandler => {
                formatter.write_str("null argument is disallowed for a shared Handler")
            }
            Self::CallbackFailed(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for HandlerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::CallbackFailed(error) => Some(error), _ => None }
    }
}

/// Failure returned by synchronization-barrier operations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SyncBarrierError {
    /// The requested barrier token does not exist or was already removed.
    NotFound,
    /// The queue has already started quitting.
    QueueClosed,
}

impl fmt::Display for SyncBarrierError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => formatter.write_str("synchronization barrier was not found"),
            Self::QueueClosed => formatter.write_str("message queue has quit"),
        }
    }
}

impl std::error::Error for SyncBarrierError {}

/// Queue-level diagnostics corresponding to Android Looper fatal/wtf observations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LooperDiagnostic {
    /// A callback changed Binder calling identity across its dispatch.
    BinderIdentityChanged {
        /// Cleared identity established when the loop began.
        expected: i64,
        /// Identity observed after the callback completed.
        observed: i64,
    },
    /// A file-descriptor listener panicked before the panic resumed on the Looper thread.
    FileDescriptorCallbackPanicked(i32),
    /// An idle handler panicked and was removed, matching MessageQueue's catch-and-continue path.
    IdleHandlerPanicked(IdleHandlerToken),
    /// An idle callback returned a failure and was removed. Reporting is a separate obligation.
    IdleHandlerFailed(IdleHandlerToken, String),
    /// `loop` was entered recursively on the same Looper.
    RecursiveLoop,
}

/// Stable Native metadata supplied to the process-wide Looper observer for one dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct MessageDispatchInfo {
    /// Identity of the target Handler instance.
    pub handler_id: u64,
    /// Handler-local message code.
    pub what: i32,
    /// Absolute uptime at which the message became eligible.
    pub when_millis: u64,
    /// Whether the message represents a posted callback.
    pub is_callback: bool,
}

/// Process-wide observer corresponding to Android's `Looper.Observer` contract.
pub trait LooperObserver: Send + Sync {
    /// Called immediately before dispatch and returns a one-use observer token.
    fn message_dispatch_starting(&self, message: MessageDispatchInfo) -> Result<u64, CallbackFailure>;

    /// Called after successful dispatch with the exact token returned at start.
    fn message_dispatched(&self, token: u64, message: MessageDispatchInfo) -> Result<(), CallbackFailure>;

    /// Receives the exact dispatch failure; a failure here replaces the original propagated error.
    fn dispatching_failed(&self, token: u64, message: MessageDispatchInfo, error: &CallbackFailure) -> Result<(), CallbackFailure>;
}

/// Owner-specific typed event consumer.
pub trait TypedEventDispatcher<E>: Send + Sync {
    /// Consumes one event on the Handler's Looper thread.
    fn dispatch(&self, event: E);

    /// Explicit failure path, independent of the Rust panic strategy.
    fn try_dispatch(&self, event: E) -> Result<(), CallbackFailure> {
        self.dispatch(event);
        Ok(())
    }
}

impl<E, F> TypedEventDispatcher<E> for F
where
    F: Fn(E) + Send + Sync,
{
    fn dispatch(&self, event: E) {
        self(event);
    }
}

/// Callback invoked when a MessageQueue is about to block while idle.
pub trait IdleHandler: Send + Sync {
    /// Returns true to retain this registration, false to remove it.
    fn queue_idle(&self) -> Result<bool, CallbackFailure>;
}

/// Main-Looper callback whose actual owner need not be Send or Sync.
/// Registration and execution borrow that same owner on its original main thread.
pub trait LocalIdleHandler {
    /// Returns true to retain the registration, false to remove it.
    fn queue_idle(&self) -> Result<bool, CallbackFailure>;
}

/// The original main Handler's bound dispatcher; only its Send event producer crosses threads.
pub trait LocalTypedEventDispatcher<E> {
    /// Consumes an event on the original main Looper, retaining the whole component owner.
    fn try_dispatch(&self, event: E) -> Result<(), CallbackFailure>;
}

/// Borrowed internal ABI description of one original Callback dispatcher lease.
/// A successful binding consumes context; rejection leaves ownership with its creating caller.
#[repr(C)]
pub struct LocalDispatcherBinding {
    /// Opaque owner-allocated reference, never a Rust trait object across the ABI.
    pub context: *mut c_void,
    /// Releases on MAIN for a local Rc; resident Arc release is thread-safe.
    /// The independent source survives the entire foreign release RETURN.
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
    /// Constructor-issued actual shared Arc, not a MAIN Rc with a Send flag.
    pub resident:bool,
    /// Borrowed independent code/root, cloned before accepting context.
    pub source:*const native_application_abi::Reference,
}

impl<F> IdleHandler for F
where
    F: Fn() -> bool + Send + Sync,
{
    fn queue_idle(&self) -> Result<bool, CallbackFailure> {
        Ok(self())
    }
}

/// Callback invoked by libutils Looper for file-descriptor readiness.
pub trait FileDescriptorEventListener: Send + Sync {
    /// Returns the next event mask, or zero to unregister.
    fn on_file_descriptor_events(&self, fd: i32, events: i32) -> Result<i32, CallbackFailure>;
}

impl<F> FileDescriptorEventListener for F
where
    F: Fn(i32, i32) -> i32 + Send + Sync,
{
    fn on_file_descriptor_events(&self, fd: i32, events: i32) -> Result<i32, CallbackFailure> {
        Ok(self(fd, events))
    }
}

/// Result of one bounded Looper iteration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PollResult {
    /// One typed message was dispatched.
    Dispatched,
    /// The bounded poll returned before a message became dispatchable.
    Woken,
    /// The queue completed its quit contract.
    Quit,
}
