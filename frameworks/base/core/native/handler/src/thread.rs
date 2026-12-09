// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/HandlerThread.java
//   Copyright (C) 2006 The Android Open Source Project


#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
/// queue / original mLooper's one-to-one queue view / retained / publication through
/// object end; thread_handler / original cached mHandler / retained / object end.
/// Neither field owns the Runnable or Thread, so publication creates no back-edge.
struct HandlerThreadPublished {
    queue: Option<MessageQueue>,
    thread_handler: Option<Handler>,
    tid: i32,
    finished: bool,
}

impl Default for HandlerThreadPublished {
    fn default() -> Self {
        Self {
            queue: None,
            thread_handler: None,
            tid: -1,
            finished: false,
        }
    }
}

/// published / original instance fields / strong / last object or running-body loan;
/// outcome / Native join diagnostic / strong original failure / join or final state release.
struct HandlerThreadShared {
    published: Mutex<HandlerThreadPublished>,
    publication: std::sync::Condvar,
    outcome: Mutex<Option<Result<(), LooperError>>>,
}

/// Complete HandlerThread-owned state; the actual superclass remains the shared Core Thread.
/// name / Native construction label only / owned / object end (Core owns its real name);
/// shared / instance fields / strong / object or running-body end;
/// join / same original Thread / strong / join or object end. The running Thread owns only
/// shared fields and its hooks, not this wrapper; dropping it does not quit or join.
/// Hooks must not strongly capture this same wrapper. Actual subclass/source owners detach
/// inward back-edges at their own lifecycle boundary; no GC or extra worker is introduced.
pub struct HandlerThread {
    name: String,
    priority: i32,
    shared: Arc<HandlerThreadShared>,
    join: Option<native_thread_client::Thread>,
}

impl HandlerThread {
    /// Original constructor, without Thread.start or waiting for a Looper. Callers may
    /// assign this object to their original field before starting it. The Thread reference
    /// stays in this object, not in its Runnable's fields (which would form a Native cycle).
    pub fn construct(name: impl Into<String>, priority: i32) -> io::Result<Self> {
        Self::construct_with_fallible_hooks(name, priority, || Ok(()), || {})
    }

    /// Original HandlerThread(String) overload, using Process.THREAD_PRIORITY_DEFAULT.
    pub fn construct_default(name: impl Into<String>) -> io::Result<Self> {
        Self::construct(name, THREAD_PRIORITY_DEFAULT)
    }

    /// Original String input preserves all UTF-16 units; null is checked by the actual
    /// superclass constructor, including its original message/trace/failure ownership.
    pub fn construct_utf16(name: Option<&[u16]>, priority: i32) -> io::Result<Self> {
        Self::construct_utf16_with_callbacks(name, priority, || Ok(()), || Ok(()))
    }

    /// Original Thread.start on the already-constructed object. A rejected start does not
    /// clear the owner's field, discard its Thread, or fabricate a queue. A caller that
    /// still retains this object observes the original isAlive/getLooper state.
    pub fn start_constructed(&self) -> io::Result<()> {
        let started = unsafe { self.join.as_ref().expect("constructed HandlerThread").start() };
        if started.code != 0 {
            let failure = native_thread_client::start_failure_uncaught(&started)
                .map(|original| unsafe { CallbackFailure::from_uncaught(original) })
                .unwrap_or_else(|| CallbackFailure::new(HandlerThreadStartFailure(started)));
            return Err(io::Error::new(io::ErrorKind::Other, failure));
        }
        Ok(())
    }
    /// Starts a named HandlerThread without waiting for Looper initialization.
    /// Queue access waits at the original `getLooper` boundary, before `onLooperPrepared`.
    pub fn start(name: impl Into<String>, priority: i32) -> io::Result<Self> {
        Self::start_with_hooks(name, priority, || {}, || {})
    }

    /// Starts a HandlerThread with the two AOSP lifecycle extension points.
    ///
    /// `before_prepare` runs before `Looper.prepare`; `on_prepared` runs after the Looper is
    /// published and the configured priority is applied, matching `HandlerThread.run`.
    #[doc(hidden)]
    pub fn start_with_hooks<B, P>(
        name: impl Into<String>,
        priority: i32,
        before_prepare: B,
        on_prepared: P,
    ) -> io::Result<Self>
    where
        B: FnOnce() + Send + 'static,
        P: FnOnce() + Send + 'static,
    {
        Self::start_with_fallible_hooks(
            name,
            priority,
            move || {
                before_prepare();
                Ok(())
            },
            on_prepared,
        )
    }

    /// Starts a HandlerThread whose pre-prepare owner hook can fail on the new thread.
    /// Only failure to spawn is returned here; owner execution errors remain the thread result.
    #[doc(hidden)]
    pub fn start_with_fallible_hooks<B, P>(
        name: impl Into<String>,
        priority: i32,
        before_prepare: B,
        on_prepared: P,
    ) -> io::Result<Self>
    where
        B: FnOnce() -> io::Result<()> + Send + 'static,
        P: FnOnce() + Send + 'static,
    {
        let thread = Self::construct_with_fallible_hooks(name, priority, before_prepare, on_prepared)?;
        thread.start_constructed()?;
        Ok(thread)
    }

    fn construct_with_fallible_hooks<B, P>(name: impl Into<String>, priority: i32,
        before_prepare: B, on_prepared: P) -> io::Result<Self>
    where B: FnOnce() -> io::Result<()> + Send + 'static, P: FnOnce() + Send + 'static {
        Self::construct_with_callbacks(name, priority,
            move || before_prepare().map_err(callback_failure_from_io),
            move || { on_prepared(); Ok(()) })
    }

    /// Original subclass run-before-super and onLooperPrepared hooks. Failures leave through
    /// this same Core Thread's uncaught boundary, preserving their original Throwable lease.
    /// Both hooks run on the new Thread; publication precedes priority and onLooperPrepared.
    pub fn construct_with_callbacks<B, P>(name: impl Into<String>, priority: i32,
        before_prepare: B, on_prepared: P) -> io::Result<Self>
    where B: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
          P: FnOnce() -> Result<(), CallbackFailure> + Send + 'static {
        let name = name.into();
        Self::construct_utf16_with_callbacks(Some(&name.to_utf16_vec()), priority,
            before_prepare, on_prepared)
    }

    fn construct_utf16_with_callbacks<B, P>(name: Option<&[u16]>, priority: i32,
        before_prepare: B, on_prepared: P) -> io::Result<Self>
    where B: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
          P: FnOnce() -> Result<(), CallbackFailure> + Send + 'static {
        let diagnostic_name = name.map(String::from_utf16_lossy).unwrap_or_default();
        let shared = Arc::new(HandlerThreadShared {
            published: Mutex::new(HandlerThreadPublished::default()),
            publication: std::sync::Condvar::new(),
            outcome: Mutex::new(None),
        });
        let thread_shared = Arc::clone(&shared);
        let body: HandlerThreadBody = Box::new(move || {
            // ServiceThread's overridden run() performs its policy setup before entering the
            // HandlerThread sequence. HandlerThread itself records mTid before Looper.prepare().
            before_prepare().map_err(LooperError::CallbackFailed)?;
            lock_unpoisoned(&thread_shared.published).tid = current_thread_tid();
            let looper = Looper::prepare_current_thread()?;
            let queue = looper.queue();
            {
                let mut published = lock_unpoisoned(&thread_shared.published);
                published.queue = Some(queue);
                thread_shared.publication.notify_all();
            }

            // HandlerThread publishes mLooper before applying its configured priority. The
            // platform call throws on failure, which terminates this owner thread before
            // onLooperPrepared/Looper.loop; do not turn that failure into a live queue with the
            // wrong scheduling policy.
            if let Err(error) = set_current_thread_priority(priority) {
                // Process already captured the original exception at its throw site. Preserve
                // its operations through Handler/Thread instead of erasing them into Display.
                let error = LooperError::CallbackFailed(unsafe {
                    CallbackFailure::from_uncaught(error.into_uncaught())
                });
                return Err(error);
            }
            on_prepared().map_err(LooperError::CallbackFailed)?;
            looper.run()?;
            lock_unpoisoned(&thread_shared.published).tid = -1;
            // Thread.start's actual CreateCallback owns uncaught dispatch and ExitPeer.
            Ok(())
        });
        let context = Box::into_raw(Box::new(HandlerThreadRun {
            body: Mutex::new(Some(body)), shared: Arc::downgrade(&shared) }));
        let run = native_thread_client::Run { context: context.cast(),
            invoke: handler_thread_run, release: handler_thread_release };
        let join = match unsafe { native_thread_client::Thread::from_construction(
            native_thread_abi::native_thread_create_named(
                name.map_or(std::ptr::null(), |name| name.as_ptr()), name.map_or(0, <[u16]>::len),
                0, &run, std::ptr::null())) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { handler_thread_release(run.context); }
                let failure = error.uncaught()
                    .map(|original| unsafe { CallbackFailure::from_uncaught(original) })
                    .unwrap_or_else(|| CallbackFailure::new(HandlerThreadCreationFailure(error)));
                return Err(io::Error::new(io::ErrorKind::Other, failure));
            }
        };
        Ok(Self {
            name: diagnostic_name,
            priority,
            shared,
            join: Some(join),
        })
    }

    /// Returns this thread's configured Android name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns this thread's configured Android priority.
    pub fn priority(&self) -> i32 {
        self.priority
    }

    /// Returns the Linux TID, or -1 before run or after a normal Looper exit.
    pub fn thread_id(&self) -> i32 {
        lock_unpoisoned(&self.shared.published).tid
    }

    /// Same superclass Thread, borrowed from this object. Inherited Native Thread operations
    /// use its original identity/state; no second wrapper or thread-local model is created.
    pub fn native_thread(&self) -> &native_thread_client::Thread {
        self.join.as_ref().expect("constructed HandlerThread")
    }

    /// Original inherited Thread.isAlive on this same superclass object.
    pub fn is_alive(&self) -> bool { self.native_thread().is_alive() }

    /// Native teardown's self-join guard reads the same superclass Thread identity; it does
    /// not allocate getThreadHandler or change its original nullable/failure behavior.
    pub fn is_current_thread(&self) -> bool {
        let thread = self.join.as_ref().expect("constructed HandlerThread");
        thread.as_ptr() == native_thread_client::Thread::current().as_ptr()
    }

    /// Original cached getThreadHandler: null getLooper fails at new Handler(null) before
    /// assigning the cache. No field loan crosses waiting, allocation or final retirement.
    pub fn thread_handler(&self) -> Result<Handler, CallbackFailure> {
        if let Some(handler) = lock_unpoisoned(&self.shared.published).thread_handler.clone() {
            return Ok(handler);
        }
        let queue = self.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref())?;
        let retired = lock_unpoisoned(&self.shared.published).thread_handler.replace(handler);
        drop(retired);
        Ok(lock_unpoisoned(&self.shared.published).thread_handler.as_ref()
            .expect("original non-null Handler assignment").clone())
    }

    /// Creates another Handler on this thread's one shared MessageQueue.
    pub fn create_handler(&self, asynchronous: bool, shared: bool) -> Handler {
        self.queue().create_handler(asynchronous, shared)
    }

    /// Implements `getLooper`: wait for publication while alive, or return no queue if already dead.
    pub fn looper_queue(&self) -> Option<MessageQueue> {
        let thread = self.join.as_ref().expect("constructed HandlerThread");
        if !thread.is_alive() { return None; }
        let mut published = lock_unpoisoned(&self.shared.published);
        // getLooper does not cancel on interruption. Native publication therefore leaves
        // the caller's interrupt state untouched instead of clearing/restoring a Java bit.
        // Completion also wakes a waiter when the before-prepare hook fails without a queue.
        while published.queue.is_none() && !published.finished {
            published = self.shared.publication.wait(published)
                .unwrap_or_else(|error| error.into_inner());
        }
        published.queue.clone()
    }

    /// Gets the queue for an owner that requires a live HandlerThread, waiting for publication.
    pub fn queue(&self) -> MessageQueue {
        self.looper_queue().expect("HandlerThread has no live Looper")
    }

    /// Requests immediate or safe Looper shutdown.
    pub fn quit(&self, safely: bool) -> Result<bool, LooperError> {
        match self.looper_queue() {
            Some(queue) => { queue.quit(safely)?; Ok(true) },
            None => Ok(false),
        }
    }

    /// Joins the HandlerThread after its Looper has been asked to quit.
    pub fn join(mut self) -> thread::Result<Result<(), LooperError>> {
        self.join.take().expect("HandlerThread Thread reference").join()
            .map_err(|error| Box::new(error) as Box<dyn std::any::Any + Send>)?;
        Ok(lock_unpoisoned(&self.shared.outcome).take().expect("HandlerThread.run outcome"))
    }
}

type HandlerThreadBody = Box<dyn FnOnce() -> Result<(), LooperError> + Send>;
struct HandlerThreadRun {
    body: Mutex<Option<HandlerThreadBody>>,
    shared: std::sync::Weak<HandlerThreadShared>,
}
unsafe extern "C" fn handler_thread_release(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<HandlerThreadRun>()));
}
unsafe extern "C" fn handler_thread_run(context: *mut std::ffi::c_void, _: *const std::ffi::c_void)
    -> native_thread_client::UncaughtFailure {
    let run = &*context.cast::<HandlerThreadRun>();
    let body = lock_unpoisoned(&run.body).take().expect("HandlerThread started once");
    let result = body();
    if let Some(shared) = run.shared.upgrade() {
        *lock_unpoisoned(&shared.outcome) = Some(result.clone());
        let mut published = lock_unpoisoned(&shared.published);
        published.finished = true;
        shared.publication.notify_all();
    }
    if let Err(LooperError::CallbackFailed(error)) = &result {
        return error.clone().into_uncaught();
    }
    match result {
        Ok(()) => native_thread_client::UncaughtFailure::success(),
        Err(error) => native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload: Box::into_raw(Box::new(error)).cast(),
                destroy: Some(handler_thread_error_release), describe: Some(handler_thread_error_describe) },
            thread_death: false, print_stack: Some(handler_thread_error_print),
            readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        },
    }
}
unsafe extern "C" fn handler_thread_error_release(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<LooperError>()));
}
unsafe extern "C" fn handler_thread_error_describe(context: *const std::ffi::c_void,
    output: *mut std::ffi::c_void, emit: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize)) {
    let text = (*context.cast::<LooperError>()).to_string(); emit(output, text.as_ptr(), text.len());
}
// Existing CallbackFailure preserves its owner cause but has no Throwable readout capability.
// Keep that missing diagnostic explicit, rather than inventing a stack at Thread.run/dispatch.
unsafe extern "C" fn handler_thread_error_print(_: *const std::ffi::c_void,
    _: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout)
}
#[derive(Debug)]
struct HandlerThreadCreationFailure(native_thread_client::ConstructionError);
impl fmt::Display for HandlerThreadCreationFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "Thread construction: {:?}", self.0) }
}
impl std::error::Error for HandlerThreadCreationFailure {}
struct HandlerThreadStartFailure(native_thread_client::StartResult);
impl fmt::Debug for HandlerThreadStartFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "Thread.start error {} (native {})", self.0.code, self.0.native_error) }
}
impl fmt::Display for HandlerThreadStartFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Debug::fmt(self, f) }
}
impl std::error::Error for HandlerThreadStartFailure {}
