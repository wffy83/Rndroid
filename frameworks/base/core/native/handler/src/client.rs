// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Handler.java
//   Copyright (C) 2006 The Android Open Source Project

//! Stateless typed clients selected by the product graph for the original Handler owner.
//! Error reporting and actual image lifetimes still require verification; no queue/TLS lives here.
//! Owner-only deterministic clock/diagnostic test helpers are not a client product dependency.
use std::ffi::c_void;
use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;

pub use native_handler_failure_client::CallbackFailure;
#[path = "client/abi.rs"]
mod ffi;
#[allow(missing_docs)]
pub mod messenger_abi;
pub mod message_abi;
#[allow(missing_docs)]
pub mod runnable_abi;

include!("types.rs");
include!("executor.rs");
mod executor_contract;
pub use executor_contract::{Executor, ExecutorError, ExecutorTask};
mod thread_sdk_client;
#[cfg(target_os = "android")]
pub use thread_sdk_client::{new_named_thread, start_named_thread, start_thread, HandlerThread};
pub use thread_sdk_client::callback_failure_from_io;
pub use thread_sdk_client::HandlerThreadConstructor;

/// Owned result of Context.getMainExecutor(), retaining the ActivityThread's
/// existing executor. Work runs on the executor's original Handler.
#[derive(Clone)]
#[repr(transparent)]
pub struct ContextMainExecutor(native_application_abi::SharedReference);

fn allocate_object_token() -> u64 { unsafe { ffi::native_handler_runtime_object_token() } }
fn allocate_callback_token() -> u64 { unsafe { ffi::native_handler_runtime_callback_token() } }
fn owned(pointer: *const c_void) -> NonNull<c_void> {
    NonNull::new(pointer.cast_mut()).expect("Runtime returned an owned handle")
}

fn transfer_result(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}
fn looper_error(code: i32, error: *mut c_void) -> LooperError {
    match code {
        -1 => LooperError::NativeInitializationFailed, -2 => LooperError::WrongThread,
        -3 => LooperError::AlreadyPrepared, -4 => LooperError::MainLooperAlreadyPrepared,
        -5 => LooperError::MainLooperCannotQuit,
        -7 => LooperError::CallbackFailed(unsafe { CallbackFailure::from_owned_handle(error) }),
        _ => unreachable!("invalid Runtime Looper status {code}"),
    }
}

// Canonical raw-Runnable APIs are SDK views of the shared Frame Message path.
// Owner-only legacy tests include executor.rs over their separate local Handler;
// they retain that existing typed-task surface, rather than inventing a second post engine.
impl HandlerExecutor {
    /// Original Executor.execute(Runnable), including null Runnable's real post/Message
    /// branch. This is not converted to a no-op task or rejected before Handler.post.
    #[cfg(target_os = "android")]
    pub fn execute_runnable(&self, runnable: Option<&runnable_abi::SharedRunnable<'_>>,
        source: &native_application_abi::SharedReference) -> Result<(), CallbackFailure> {
        let descriptor = runnable.map(runnable_abi::SharedRunnable::descriptor);
        if unsafe { self.handler.handler().post(descriptor.as_ref(), source.as_reference()) }? { Ok(()) }
        else { Err(self.handler.handler().executor_rejected(
            self.original_class_name.as_deref().unwrap_or(""))) }
    }
}

#[cfg(target_os = "android")]
impl runnable_abi::SharedRunnable<'static> {
    fn from_task<F>(task: F) -> Self
    where F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static {
        use parking_lot::Mutex;
        type Task<F> = Mutex<Option<F>>;

        // API: M:java.lang.Runnable#run()
        unsafe extern "C" fn retain<F>(data: *const c_void) {
            unsafe { Arc::increment_strong_count(data.cast::<Task<F>>()) };
        }
        // API: M:java.lang.Runnable#run()
        unsafe extern "C" fn release<F>(data: *const c_void) {
            drop(unsafe { Arc::from_raw(data.cast::<Task<F>>()) });
        }
        // API: M:java.lang.Runnable#run()
        unsafe extern "C" fn run<F>(data: *const c_void) -> *mut c_void
        where F: FnOnce() -> Result<(), CallbackFailure> {
            let task = unsafe { &*data.cast::<Task<F>>() }.lock().take();
            let Some(task) = task else {
                return task_already_ran();
            };
            task().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        #[cold]
        #[inline(never)]
        fn task_already_ran() -> *mut c_void {
            CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidData, "Handler task already ran"))
                .into_owned_handle()
        }
        let instance = unsafe {
            native_application_abi::SharedReference::from_owned(native_application_abi::Reference::from_raw_parts(
                Arc::into_raw(Arc::new(Mutex::new(Some(task)))).cast(), retain::<F>, release::<F>,
            ))
        };
        unsafe { Self::from_owned(instance, CallbackToken::new(), run::<F>, &[]) }
    }
}

/// One Handler identity retained in the shared owner, never a client-local queue.
pub struct Handler { raw: NonNull<c_void> }
unsafe impl Send for Handler {}
unsafe impl Sync for Handler {}
impl Clone for Handler {
    fn clone(&self) -> Self {
        unsafe { ffi::native_handler_runtime_handler_retain(self.raw.as_ptr()) };
        Self { raw: self.raw }
    }
}
impl Drop for Handler {
    fn drop(&mut self) { unsafe { ffi::native_handler_runtime_handler_release(self.raw.as_ptr()) }; }
}
/// An original Runnable executed by its target Handler.
pub trait RunnableAction: 'static {
    /// Runs the original callback.
    fn run(&self) -> Result<(), CallbackFailure>;
}

/// The original shared object stored in Message.obj.
#[cfg(target_os = "android")]
pub trait MessageObjectValue: Send + Sync + 'static {
    /// The original object's nullable diagnostic text.
    fn text(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
}

/// Retains the original Message.obj identity and readout together.
#[cfg(target_os = "android")]
pub struct SharedMessageObject(runnable_abi::Object);

#[cfg(target_os = "android")]
impl SharedMessageObject {
    /// Pairs the same object with its original queue matching token and source.
    pub fn new<T: MessageObjectValue>(value: Arc<T>, token: ObjectToken,
        source: &native_application_abi::SharedReference) -> Self {
        // API: M:android.os.Handler#postAtTime(Runnable,Object,long)
        unsafe extern "C" fn retain<T: MessageObjectValue>(data: *const c_void) {
            unsafe { Arc::increment_strong_count(data.cast::<T>()) };
        }
        // API: M:android.os.Handler#postAtTime(Runnable,Object,long)
        unsafe extern "C" fn release<T: MessageObjectValue>(data: *const c_void) {
            drop(unsafe { Arc::from_raw(data.cast::<T>()) });
        }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn text<T: MessageObjectValue>(data: *const c_void, output: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let value = unsafe { &*data.cast::<T>() };
                if let Some(text) = value.text()? {
                    unsafe { receive(output, text.as_ptr(), text.len()) };
                }
                Ok(())
            })).unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Message.obj toString panicked"))));
            result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let instance = unsafe {
            native_application_abi::Reference::from_raw_parts(Arc::into_raw(value).cast(), retain::<T>, release::<T>)
        };
        Self(runnable_abi::Object { instance, identity: token.as_raw(), to_string: text::<T>,
            source: source.as_reference().clone() })
    }
}

#[cfg(target_os = "android")]
impl<'name> runnable_abi::SharedRunnable<'name> {
    /// Retains the original shared Runnable and its caller-issued identity.
    pub fn new<T: RunnableAction + Send + Sync>(callback: Arc<T>, token: CallbackToken,
        class_name: &'name [u16]) -> Self {
        // API: M:android.os.Handler#post(Runnable)
        unsafe extern "C" fn retain<T: Send + Sync>(data: *const c_void) {
            unsafe { Arc::increment_strong_count(data.cast::<T>()) };
        }
        // API: M:android.os.Handler#post(Runnable)
        unsafe extern "C" fn release<T: Send + Sync>(data: *const c_void) {
            drop(unsafe { Arc::from_raw(data.cast::<T>()) });
        }
        let instance = unsafe { native_application_abi::SharedReference::from_owned(
            native_application_abi::Reference::from_raw_parts(Arc::into_raw(callback).cast(), retain::<T>, release::<T>)) };
        unsafe { Self::from_owned(instance, token, run_runnable::<T>, class_name) }
    }

    /// Invokes this exact shared Runnable synchronously on the caller's thread.
    pub fn run(&self) -> Result<(), CallbackFailure> {
        let runnable = self.descriptor();
        let failure = unsafe { (runnable.run)(runnable.instance.as_ptr()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

#[cfg(target_os = "android")]
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn run_runnable<T: RunnableAction>(data: *const c_void) -> *mut c_void {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let value = unsafe { &*data.cast::<T>() };
        value.run()
    })).unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Runnable callback panicked"))));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl runnable_abi::Runnable {
    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn from_local<T: RunnableAction>(value: Rc<T>, token: CallbackToken) -> Self {
        // API: M:android.os.Handler#postDelayed(Runnable,long)
        unsafe extern "C" fn retain<T>(data: *const c_void) {
            unsafe { Rc::increment_strong_count(data.cast::<T>()) };
        }
        // API: M:android.os.Handler#postDelayed(Runnable,long)
        unsafe extern "C" fn release<T>(data: *const c_void) {
            drop(unsafe { Rc::from_raw(data.cast::<T>()) });
        }
        let instance = unsafe {
            native_application_abi::Reference::from_raw_parts(Rc::into_raw(value).cast(), retain::<T>, release::<T>)
        };
        Self { instance, callback_token: token.as_raw(), run: run_runnable::<T>,
            class_name: std::ptr::null(), class_name_length: 0, owner_local: true }
    }
}

impl Handler {
    /// Sends the original Message with Handler.sendMessageDelayed semantics.
    /// # Safety
    /// The Message must be the actual live owner object and cannot be mutated after acceptance.
    #[cfg(target_os = "android")]
    pub unsafe fn send_message_delayed(&self, message: *const c_void, delay: i64)
        -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_handler_sdk_send_message_delayed(handler: *const c_void, message: *const c_void,
                delay: i64, accepted: *mut bool) -> *mut c_void;
        }
        let mut accepted = false;
        let failure = native_handler_sdk_send_message_delayed(self.raw.as_ptr(), message, delay, &mut accepted);
        if failure.is_null() { Ok(accepted) }
        else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
    /// Original public Handler.post with same Message callback identity/source.
    /// # Safety
    /// Original declaring owner supplies truthful Looper-local or shared metadata;
    /// source is its independently rooted complete enclosing object/image.
    #[cfg(target_os = "android")]
    unsafe fn post(&self,runnable:Option<&runnable_abi::Runnable>,
        source:&native_application_abi::Reference)->Result<bool,CallbackFailure>{
        extern "C" { fn native_handler_sdk_post(handler:*const c_void,
            runnable:*const runnable_abi::Runnable,source:*const native_application_abi::Reference,
            accepted:*mut bool)->*mut c_void; }
        let mut accepted=false;
        let failure=native_handler_sdk_post(self.raw.as_ptr(),
            runnable.map_or(std::ptr::null(),|runnable|runnable),source,&mut accepted);
        if failure.is_null(){Ok(accepted)}else{Err(CallbackFailure::from_owned_handle(failure))}
    }

    /// Posts a one-shot Rust callback on this Handler, retaining its original source.
    #[cfg(target_os = "android")]
    pub fn post_task<F>(
        &self, source: &native_application_abi::SharedReference, task: F,
    ) -> Result<bool, CallbackFailure>
    where F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static {
        let runnable = runnable_abi::SharedRunnable::from_task(task);
        // The descriptor owns the task and the original Handler holds the source
        // through acceptance, execution and final release.
        unsafe { self.post(Some(&runnable.descriptor()), source.as_reference()) }
    }
    /// Queues this local Runnable on its current Handler, including a worker Looper.
    #[cfg(target_os = "android")]
    pub fn post_delayed_local<T: RunnableAction>(&self, callback: Rc<T>, token: CallbackToken,
        delay: i64, source: &native_application_abi::SharedReference) -> Result<bool, CallbackFailure> {
        if !self.is_current_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let callback = runnable_abi::Runnable::from_local(callback, token);
        unsafe { self.post_delayed(Some(&callback), delay, source.as_reference()) }
    }

    /// Queues a local Runnable at the front of its original Handler queue.
    #[cfg(target_os = "android")]
    pub fn post_front_local<T: RunnableAction>(&self, callback: Rc<T>, token: CallbackToken,
        source: &native_application_abi::SharedReference) -> Result<bool, CallbackFailure> {
        if !self.is_current_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let callback = runnable_abi::Runnable::from_local(callback, token);
        unsafe { self.post_at_front_of_queue(&callback, source.as_reference()) }
    }

    /// Queues this local Runnable and the original Message.obj at its absolute uptime.
    #[cfg(target_os = "android")]
    pub fn post_local_at_time<T: RunnableAction>(&self, callback: Rc<T>, token: CallbackToken,
        name: &[u16], object: &SharedMessageObject, uptime: u64,
        source: &native_application_abi::SharedReference) -> Result<bool, CallbackFailure> {
        if !self.is_current_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let mut callback = runnable_abi::Runnable::from_local(callback, token);
        callback.class_name = name.as_ptr();
        callback.class_name_length = name.len();
        unsafe { self.post_at_time(Some(&callback), Some(&object.0), uptime, source.as_reference()) }
    }

    /// Queues the same shared Runnable from any posting thread.
    #[cfg(target_os = "android")]
    pub fn post_shared(&self, callback: &runnable_abi::SharedRunnable<'_>,
        source: &native_application_abi::SharedReference) -> Result<bool, CallbackFailure> {
        unsafe { self.post(Some(&callback.descriptor()), source.as_reference()) }
    }

    /// Queues the same shared Runnable with its original delay and cancellation identity.
    #[cfg(target_os = "android")]
    pub fn post_delayed_shared(&self, callback: &runnable_abi::SharedRunnable<'_>, delay: i64,
        source: &native_application_abi::SharedReference) -> Result<bool, CallbackFailure> {
        unsafe { self.post_delayed(Some(&callback.descriptor()), delay, source.as_reference()) }
    }

    /// Original postDelayed keeps this Runnable identity and complete source
    /// through callback, rejection, recycle and deferred owner release RETURN.
    /// # Safety
    /// Truthful Looper-local or shared descriptor, live Handler and complete source.
    #[cfg(target_os = "android")]
    unsafe fn post_delayed(&self,runnable:Option<&runnable_abi::Runnable>,delay:i64,
        source:&native_application_abi::Reference)->Result<bool,CallbackFailure>{
        extern "C"{fn native_handler_sdk_post_delayed(handler:*const c_void,runnable:*const runnable_abi::Runnable,
            delay:i64,source:*const native_application_abi::Reference,accepted:*mut bool)->*mut c_void;}
        let mut accepted=false;
        let failure=native_handler_sdk_post_delayed(self.raw.as_ptr(),runnable.map_or(std::ptr::null(),|value|value),
            delay,source,&mut accepted);
        if failure.is_null(){Ok(accepted)}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Original Handler.sendMessage(Message), with one canonical public Message
    /// owner supplying its actual callback, target, queue and pool lifecycle.
    /// # Safety
    /// message borrows this cohort's live Message; caller obeys send/recycle rules.
    #[cfg(target_os = "android")]
    pub unsafe fn send_message(&self, message: *const c_void) -> Result<bool, CallbackFailure> {
        self.send_message_with_source(message, None)
    }
    /// Transport-only full enclosing source on this actual queued Message.
    /// # Safety
    /// Same Message/Handler and complete source; never a scheduling/thread choice.
    #[cfg(target_os = "android")]
    pub unsafe fn send_message_with_source(&self, message: *const c_void,
        source: Option<&native_application_abi::Reference>) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_handler_sdk_send_message(handler: *const c_void,
            message: *const c_void, source: *const native_application_abi::Reference,
            accepted: *mut bool) -> *mut c_void; }
        let mut accepted=false;
        let failure=native_handler_sdk_send_message(self.raw.as_ptr(),message,
            source.map_or(std::ptr::null(), |source| source), &mut accepted);
        if failure.is_null(){Ok(accepted)}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Original Handler.postAtFrontOfQueue. The Runnable's instance and its
    /// actual full enclosing Activity source stay rooted through Message retirement.
    /// # Safety
    /// A local Runnable is borrowed on its original prepared Looper.
    #[cfg(target_os = "android")]
    unsafe fn post_at_front_of_queue(&self, runnable: &runnable_abi::Runnable,
        source: &native_application_abi::Reference) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_handler_sdk_post_at_front(handler: *const c_void,
            runnable: *const runnable_abi::Runnable, source: *const native_application_abi::Reference,
            accepted: *mut bool) -> *mut c_void; }
        let mut accepted = false;
        let failure = native_handler_sdk_post_at_front(self.raw.as_ptr(), runnable, source, &mut accepted);
        if failure.is_null() { Ok(accepted) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
    /// Original Handler.postAtTime(Runnable,Object,long), including real
    /// Message.obj retention/readback rather than only an ObjectToken match.
    /// # Safety
    /// Both descriptors are the same original allocations with truthful
    /// Looper-local or shared transport, and full source independently covers release RETURN.
    #[cfg(target_os = "android")]
    unsafe fn post_at_time(&self,runnable:Option<&runnable_abi::Runnable>,
        object:Option<&runnable_abi::Object>,uptime:u64,source:&native_application_abi::Reference)
        ->Result<bool,CallbackFailure>{
        extern "C"{fn native_handler_sdk_post_at_time(handler:*const c_void,
            runnable:*const runnable_abi::Runnable,object:*const runnable_abi::Object,uptime:u64,
            source:*const native_application_abi::Reference,accepted:*mut bool)->*mut c_void;}
        let mut accepted=false;
        let failure=native_handler_sdk_post_at_time(self.raw.as_ptr(),runnable.map_or(std::ptr::null(),|value|value),
            object.map_or(std::ptr::null(),|value|value),uptime,source,&mut accepted);
        if failure.is_null(){Ok(accepted)}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Original new Handler(looper) with nullable getLooper; failure keeps its real Throwable.
    pub fn new_on_queue(queue: Option<&MessageQueue>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_handler_sdk_new_on_queue(queue: *const c_void,
            output: *mut *const c_void) -> *mut c_void; }
        let mut output = std::ptr::null();
        let failure = unsafe { native_handler_sdk_new_on_queue(
            queue.map_or(std::ptr::null(), |queue| queue.raw.as_ptr()), &mut output) };
        if failure.is_null() { Ok(unsafe { Self::from_owned_native_handle(output) }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original public Message lifecycle, including ignored-false callers.
    #[cfg(target_os = "android")]
    pub fn send_empty_message(&self,what:i32,source:&native_application_abi::Reference)->Result<bool,CallbackFailure>{
        extern "C"{fn native_handler_sdk_send_empty_message(handler:*const c_void,what:i32,
            source:*const native_application_abi::Reference,accepted:*mut bool)->*mut c_void;}
        let mut accepted=false;
        let failure=unsafe{native_handler_sdk_send_empty_message(self.raw.as_ptr(),what,source,&mut accepted)};
        if failure.is_null(){Ok(accepted)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original Handler(Looper, Callback), not a subclass handleMessage binding.
    /// # Safety
    /// Callback retain/release and fields are Send-safe and retain the original
    /// instance; independent source covers release RETURN. Dispatch runs on the
    /// selected Looper, without moving a main-local APP object to that thread.
    pub unsafe fn new_callback_on_queue(queue:Option<&MessageQueue>,
        callback:Option<&message_abi::HandlerCallbackReference>,
        source:Option<&native_application_abi::Reference>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_handler_sdk_new_callback_on_queue(queue:*const c_void,
            callback:*const message_abi::HandlerCallbackReference,source:*const native_application_abi::Reference,
            output:*mut *const c_void)->*mut c_void;}
        let mut output=std::ptr::null();
        let failure=native_handler_sdk_new_callback_on_queue(queue.map_or(std::ptr::null(),|queue|queue.raw.as_ptr()),
            callback.map_or(std::ptr::null(),|callback|callback),source.map_or(std::ptr::null(),|source|source),&mut output);
        if failure.is_null(){Ok(Self::from_owned_native_handle(output))}
        else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Constructs the original Handler(Looper) subclass without an intermediate base Handler.
    /// The nullable Looper keeps this constructor's NullPointerException, not Handler()'s
    /// missing-current-Looper RuntimeException. No queue or thread is constructed.
    ///
    /// # Safety
    /// Dispatch obeys HandlerDispatchReference's original-owner/code lifetime contract;
    /// its resident retain/release operations preserve the same subclass through dispatch.
    /// An unloadable APP supplies its constructor-issued resident source. An inward member
    /// uses SourceBinding.object (weak Application plus independent image code); each escaping
    /// message separately acquires the full Application through SourceBinding.rooted().
    /// The shared owner retains that root outside the APP callback allocation, until after
    /// its final release function returns. None is only for permanently resident producers.
    pub unsafe fn new_message_on_queue(queue: Option<&MessageQueue>,
        dispatch: &message_abi::HandlerDispatchReference,
        source: Option<&native_application_abi::Reference>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_handler_sdk_new_message_on_queue(queue: *const c_void,
            dispatch: *const message_abi::HandlerDispatchReference,
            source: *const native_application_abi::Reference,
            output: *mut *const c_void) -> *mut c_void; }
        let mut output = std::ptr::null();
        let failure = native_handler_sdk_new_message_on_queue(
            queue.map_or(std::ptr::null(), |queue| queue.raw.as_ptr()), dispatch,
            source.map_or(std::ptr::null(), |source| source), &mut output);
        if failure.is_null() { Ok(Self::from_owned_native_handle(output)) }
        else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
    /// Creates the original synchronous Handler subclass on this Handler's existing Looper.
    /// # Safety
    /// dispatch obeys HandlerDispatchReference's original-owner lifetime and callback contract.
    pub unsafe fn create_message_handler(&self, dispatch: &message_abi::HandlerDispatchReference) -> Self {
        extern "C" {
            fn native_handler_runtime_create_message_handler(source: *const c_void,
                dispatch: *const message_abi::HandlerDispatchReference) -> *const c_void;
        }
        Self::from_owned_native_handle(native_handler_runtime_create_message_handler(self.raw.as_ptr(), dispatch))
    }
    /// Calls the bound subclass, not a dispatcher attached by the sender to this single event.
    /// # Safety
    /// message is a live borrowed shared Message without a Runnable callback; caller obeys
    /// Handler.dispatchMessage precedence and original dispatch/exception/thread rules.
    pub unsafe fn handle_message(&self, message: *const c_void) -> Result<(), CallbackFailure> {
        extern "C" { fn native_handler_runtime_handle_message(handler: *const c_void,
            message: *const c_void) -> *mut c_void; }
        let error = native_handler_runtime_handle_message(self.raw.as_ptr(), message);
        if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
    }
    /// Original bound Handler class metadata, retained by this Handler reference.
    pub fn message_class_name(&self) -> &str {
        extern "C" { fn native_handler_runtime_message_class_name(handler: *const c_void,
            length: *mut usize) -> *const u8; }
        let mut length = 0;
        unsafe {
            let data = native_handler_runtime_message_class_name(self.raw.as_ptr(), &mut length);
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, length))
        }
    }
    /// Original Handler.toString, including this same object's actual subclass.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        extern "C" { fn native_handler_sdk_object_to_string(handler: *const c_void,
            context: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void; }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(output: *mut c_void, units: *const u16, length: usize) {
            let output = &mut *output.cast::<Vec<u16>>();
            if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(units, length)); }
        }
        let mut output = Vec::new();
        let failure = unsafe { native_handler_sdk_object_to_string(self.raw.as_ptr(),
            (&mut output as *mut Vec<u16>).cast(), receive) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Restores Message.getTarget's full Handler while preserving the existing Messenger Binder.
    /// # Safety
    /// self is MessengerImpl's original private send target, and existing is a borrowed lease
    /// from that SAME original Binder owner. The owner must not create a new Binder to promote.
    pub unsafe fn promote_messenger_target(&self, existing: &messenger_abi::MessengerReference) -> Self {
        extern "C" {
            fn native_handler_runtime_promote_messenger_target(handler: *const c_void,
                existing: *const messenger_abi::MessengerReference) -> *const c_void;
        }
        Self::from_owned_native_handle(native_handler_runtime_promote_messenger_target(
            self.raw.as_ptr(), existing))
    }
    /// Sends an original Message through this same queue, including in-use and recycle points.
    /// # Safety
    /// context is Send+Sync and owns one Message/dispatcher lease; release consumes it once, even
    /// on rejection. Lifecycle follows message_abi's contract; callbacks never unwind. The
    /// caller must use a public Handler and not send this Message by the ordinary per-event
    /// typed payload API as well. Messenger's private send target must first be promoted while
    /// retaining the same Binder cache identity; it must not leak through Message.getTarget.
    pub unsafe fn enqueue_message(
        &self, context: *mut c_void, options: MessageOptions,
        lifecycle: &message_abi::Lifecycle,
        dispatch: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        release: unsafe extern "C" fn(*mut c_void),
    ) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_handler_runtime_enqueue_message(handler: *const c_void,
                options: *const ffi::SchedulingOptions, context: *mut c_void,
                lifecycle: *const message_abi::Lifecycle,
                dispatch: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
                release: unsafe extern "C" fn(*mut c_void), error: *mut *mut c_void) -> i32;
        }
        let options = ffi::SchedulingOptions {
            what: options.what, flags: u32::from(options.asynchronous)
                | (u32::from(options.object_token.is_some()) << 1)
                | (u32::from(options.object_equality_key.is_some()) << 2)
                | (u32::from(options.callback_token.is_some()) << 3),
            object_token: options.object_token.map_or(0, |token| token.0),
            equality_key: options.object_equality_key.unwrap_or(0),
            callback_token: options.callback_token.map_or(0, |token| token.0),
        };
        let mut error = std::ptr::null_mut();
        match native_handler_runtime_enqueue_message(self.raw.as_ptr(), &options,
            context, lifecycle, dispatch, release, &mut error) {
            0 => Ok(true), -1 => Ok(false),
            -7 => Err(CallbackFailure::from_owned_handle(error)),
            _ => unreachable!("paired Message enqueue contract"),
        }
    }
    /// Internal shared MessengerImpl constructor path. The returned reference is owned by
    /// the caller; repeated calls on this Handler return the same cached owner object.
    /// # Safety
    /// factory follows MessengerFactory's construction/ownership contract. Its private send
    /// target may only be retained and used for scheduling, never exposed as another Handler.
    pub unsafe fn get_imessenger(&self, factory: messenger_abi::MessengerFactory,
        context: *mut c_void) -> Result<messenger_abi::MessengerReference, CallbackFailure> {
        extern "C" {
            fn native_handler_runtime_get_imessenger(handler: *const c_void,
                factory: messenger_abi::MessengerFactory, context: *mut c_void,
                output: *mut messenger_abi::MessengerReference) -> *mut c_void;
        }
        let mut result = messenger_abi::MessengerReference::EMPTY;
        let failure = native_handler_runtime_get_imessenger(self.raw.as_ptr(), factory, context,
            &mut result);
        if failure.is_null() { Ok(result) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }

    /// Original rejection for this SAME Handler, using its real owner identity.
    pub fn executor_rejected(&self, class_name: &str) -> CallbackFailure {
        unsafe { CallbackFailure::from_owned_handle(ffi::native_handler_runtime_executor_rejected(
            self.raw.as_ptr(), class_name.as_ptr(), class_name.len())) }
    }

    /// Transfers one owned handle from the original shared Handler owner across a C boundary.
    pub fn into_owned_native_handle(self) -> *const c_void {
        let pointer = self.raw.as_ptr();
        std::mem::forget(self);
        pointer
    }
    /// Receives one owned handle from the original shared Handler owner.
    ///
    /// # Safety
    /// The pointer must be a live, owned shared-owner Handler handle. Ownership is transferred
    /// to this object; the sender must neither release nor transfer that reference again.
    pub unsafe fn from_owned_native_handle(pointer: *const c_void) -> Self {
        Self { raw: owned(pointer) }
    }
    /// Creates a distinct synchronous Handler on the original Looper.
    pub fn new(looper: &Looper) -> Self { Self::with_options(looper, false, false) }
    /// Original implicit `new Handler()` at the caller's current-thread evaluation point.
    /// No Looper yields the original RuntimeException with Thread.toString in its UTF-16 message;
    /// this never substitutes the main Looper or a pre-created main Handler.
    pub fn new_current() -> Result<Self, CallbackFailure> {
        let mut handler = std::ptr::null();
        let failure = unsafe { ffi::native_handler_runtime_new_current(&mut handler) };
        if failure.is_null() {
            Ok(Self { raw: owned(handler) })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Creates a Handler with the original asynchronous/shared flags.
    pub fn with_options(looper: &Looper, asynchronous: bool, shared: bool) -> Self {
        looper.queue().create_handler(asynchronous, shared)
    }
    /// Creates a distinct identity on the same queue, not a clone of this Handler.
    pub fn create_handler(&self, asynchronous: bool, shared: bool) -> Self {
        Self { raw: owned(unsafe { ffi::native_handler_runtime_derive_handler(self.raw.as_ptr(), asynchronous, shared, std::ptr::null()) }) }
    }
    /// Binds the owner's typed dispatcher; the Runtime receives only per-event C capabilities.
    pub fn typed<E: Send + 'static>(&self, dispatcher: Arc<dyn TypedEventDispatcher<E>>) -> TypedHandler<E> {
        TypedHandler { handler: self.clone(), dispatcher:Some(dispatcher),resident_bound:false }
    }
    /// The same Handler identity with its real shared Callback kept by Frame.
    /// Only image code is normally needed here; messages keep their own actual
    /// outer Application source. No APP dispatcher remains bare while idle.
    pub fn typed_with_code_source<E:Send+'static>(&self,dispatcher:Arc<dyn TypedEventDispatcher<E>>,
        code:&native_application_abi::Reference)->TypedHandler<E>{
        let source=code.clone();
        let context=Box::into_raw(Box::new(dispatcher)).cast();
        let binding=LocalDispatcherBinding{context,release:Some(release_capability::<Arc<dyn TypedEventDispatcher<E>>>),
            resident:true,source:&source};
        let raw=unsafe{ffi::native_handler_runtime_derive_handler(self.raw.as_ptr(),false,false,&binding)};
        if raw.is_null(){unsafe{release_capability::<Arc<dyn TypedEventDispatcher<E>>>(context)};
            panic!("valid resident typed Callback binding was rejected");}
        TypedHandler{handler:Handler{raw:owned(raw)},dispatcher:None,resident_bound:true}
    }
    /// Binds one main-only dispatcher while returning only a Send-event producer.
    /// The original Handler identity/queue is retained; no per-event local object is copied.
    pub fn typed_local<E: Send + 'static>(&self, dispatcher: Rc<dyn LocalTypedEventDispatcher<E>>)
        -> Result<LocalTypedHandler<E>, LooperError> {
        let context = Box::into_raw(Box::new(dispatcher)).cast();
        let binding = LocalDispatcherBinding { context,
            release: Some(release_capability::<Rc<dyn LocalTypedEventDispatcher<E>>>),
            resident:false,source:std::ptr::null() };
        let raw = unsafe { ffi::native_handler_runtime_derive_handler(self.raw.as_ptr(), false,
            false, &binding) };
        if raw.is_null() {
            unsafe { release_capability::<Rc<dyn LocalTypedEventDispatcher<E>>>(context) };
            Err(LooperError::WrongThread)
        } else {
            Ok(LocalTypedHandler { handler: Handler { raw: owned(raw) }, _event: PhantomData })
        }
    }
    /// Retains the existing Handler.getLooper().getQueue() in the same shared owner.
    pub fn queue(&self) -> MessageQueue {
        MessageQueue { raw: owned(unsafe { ffi::native_handler_runtime_handler_queue(self.raw.as_ptr()) }) }
    }
    /// Compares thread identity in the Runtime's TLS, not this image's Rust std instance.
    pub fn is_current_thread(&self) -> bool { unsafe { ffi::native_handler_runtime_handler_on_current_thread(self.raw.as_ptr()) } }
    /// Runs on this Handler's Looper and waits like Android Handler.runWithScissors.
    /// A timed-out task remains queued and may still run later.
    pub fn run_with_scissors<F>(&self, task: F, timeout_ms: u64) -> Result<bool, HandlerError>
    where
        F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
    {
        self.run_with_scissors_source(task, timeout_ms, None)
    }
    /// Same original BlockingRunnable, retaining the caller's actual supplying
    /// Application through inline execution or the posted Message's final recycle.
    /// Timeout leaves accepted work and its original code/error/release lease queued.
    pub fn run_with_scissors_with_source<F>(&self, task: F, timeout_ms: u64,
        source: &native_application_abi::Reference) -> Result<bool, HandlerError>
    where F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
    {
        self.run_with_scissors_source(task, timeout_ms, Some(source))
    }
    fn run_with_scissors_source<F>(&self, task: F, timeout_ms: u64,
        source: Option<&native_application_abi::Reference>) -> Result<bool, HandlerError>
    where F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
    {
        if self.is_current_thread() {
            task().map_err(HandlerError::CallbackFailed)?;
            return Ok(true);
        }

        // BlockingRunnable's monitor belongs to this call, while the posted work stays on
        // the existing shared Handler queue. Its finally block wakes waiters on failure too.
        struct Completion {
            monitor: native_monitor_client::Monitor,
            done: std::sync::atomic::AtomicBool,
        }
        let completed = Arc::new(Completion {
            monitor: native_monitor_client::Monitor::new(),
            done: std::sync::atomic::AtomicBool::new(false),
        });
        let posted_completion = Arc::clone(&completed);
        let task = move || {
            struct NotifyOnExit(Arc<Completion>);
            impl Drop for NotifyOnExit {
                fn drop(&mut self) {
                    let monitor = self.0.monitor.enter();
                    self.0.done.store(true, std::sync::atomic::Ordering::Relaxed);
                    monitor.notify_all();
                }
            }
            let _notify = NotifyOnExit(posted_completion);
            task()
        };
        let message = HandlerTask(Some(Box::new(task)));
        let options = MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        };
        let handler = self.typed(Arc::new(HandlerTaskDispatcher));
        let posted = match source {
            Some(source) => handler.send_delayed_with_source(message, 0, options, source),
            None => handler.send(message, options),
        };
        match posted {
            Ok(()) => {}
            Err(HandlerError::QueueClosed) => return Ok(false),
            Err(error) => return Err(error),
        }

        let monitor = completed.monitor.enter();
        if timeout_ms == 0 {
            while !completed.done.load(std::sync::atomic::Ordering::Relaxed) {
                match monitor.wait(0, 0) {
                    // Original catch ignores InterruptedException. The existing
                    // owner has cleared the flag and restored this same monitor.
                    Ok(()) | Err(native_monitor_client::WaitError::Interrupted) => {}
                    Err(error) => return Err(HandlerError::CallbackFailed(CallbackFailure::new(error))),
                }
            }
        } else {
            let deadline = uptime_millis().saturating_add(timeout_ms);
            while !completed.done.load(std::sync::atomic::Ordering::Relaxed) {
                let remaining = deadline.saturating_sub(uptime_millis());
                if remaining == 0 {
                    return Ok(false);
                }
                match monitor.wait(remaining.min(i64::MAX as u64) as i64, 0) {
                    Ok(()) | Err(native_monitor_client::WaitError::Interrupted) => {}
                    Err(error) => return Err(HandlerError::CallbackFailed(CallbackFailure::new(error))),
                }
            }
        }
        Ok(true)
    }
    /// Compares original queue identity in the shared owner.
    pub fn is_same_looper(&self, other: &Self) -> bool { unsafe { ffi::native_handler_runtime_same_looper(self.raw.as_ptr(), other.raw.as_ptr()) } }
    /// Original Handler object identity, not equality of its Looper or C wrapper allocation.
    pub fn is_same_handler(&self, other: &Self) -> bool { unsafe { ffi::native_handler_runtime_same_handler(self.raw.as_ptr(), other.raw.as_ptr()) } }
}

struct Pending<E> {
    event: Option<E>,
    // Message.obj references are retired at the queue's existing recycle/discard point,
    // not when the by-value dispatch argument returns. None keeps ordinary typed-task
    // ownership unchanged. This is the same event allocation, never a copied field state.
    _retirement: Option<Arc<dyn Send + Sync>>,
    dispatcher: Option<Arc<dyn TypedEventDispatcher<E>>>,
    resident_bound:bool,
}
unsafe extern "C" fn dispatch_payload<E: Send + 'static>(context: *mut c_void,
    local_dispatcher: *mut c_void) -> *mut c_void {
    let pending = &mut *context.cast::<Pending<E>>();
    let event = pending.event.take().expect("one dispatch per event");
    transfer_result(match &pending.dispatcher {
        Some(dispatcher) => dispatcher.try_dispatch(event),
        None if pending.resident_bound => (*local_dispatcher.cast::<Arc<dyn TypedEventDispatcher<E>>>()).try_dispatch(event),
        None => (*local_dispatcher.cast::<Rc<dyn LocalTypedEventDispatcher<E>>>()).try_dispatch(event),
    })
}
unsafe extern "C" fn release_payload<E>(context: *mut c_void) { drop(Box::from_raw(context.cast::<Pending<E>>())); }
/// Typed event producer. Business data/dispatchers remain in their original image and allocator.
pub struct TypedHandler<E> { handler: Handler, dispatcher: Option<Arc<dyn TypedEventDispatcher<E>>>,resident_bound:bool }
impl<E> Clone for TypedHandler<E> {
    fn clone(&self) -> Self { Self { handler: self.handler.clone(), dispatcher: self.dispatcher.clone(),resident_bound:self.resident_bound } }
}
impl<E: Send + 'static> TypedHandler<E> {
    /// Returns the shared-owner Handler identity.
    pub fn handler(&self) -> &Handler { &self.handler }
    fn enqueue(&self, event: E, options: MessageOptions, schedule: u32, when: u64) -> Result<(), HandlerError> {
        enqueue_typed(&self.handler, Pending { event: Some(event), _retirement: None,
            dispatcher: self.dispatcher.clone(),resident_bound:self.resident_bound },
            options, schedule, when, None)
    }
    /// Enqueues at the shared queue's current uptime.
    pub fn send(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 1, 0) }
    /// Computes the delay in the original queue clock, not a client clock.
    pub fn send_delayed(&self, event: E, delay: u64, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 1, delay) }
    /// Original delayed send with a resident outer component/image root through discard/dispatch.
    pub fn send_delayed_with_source(&self, event: E, delay: u64, options: MessageOptions,
        source: &native_application_abi::Reference) -> Result<(), HandlerError> {
        enqueue_typed(&self.handler, Pending { event: Some(event), _retirement: None,
            dispatcher: self.dispatcher.clone(),resident_bound:self.resident_bound },
            options, 1, delay, Some(source))
    }
    /// Enqueues at an absolute uptime deadline.
    pub fn send_at_time(&self, event: E, when: u64, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 0, when) }
    /// Posts at the original queue front.
    pub fn send_at_front(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 2, 0) }
    /// Performs the owner-thread check and immediate dispatch in the shared Runtime.
    pub fn execute_or_send(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 3, 0) }
}

impl<E: Send + Sync + 'static> TypedHandler<Arc<E>> {
    /// Sends the original Message at the front of this Handler's queue.
    /// Its accepted component source also covers discard and callback release.
    pub fn send_message_at_front_with_source(&self, event: Arc<E>, options: MessageOptions,
        source: &native_application_abi::Reference) -> Result<(), HandlerError> {
        let retirement: Arc<dyn Send + Sync> = event.clone();
        enqueue_typed(&self.handler, Pending {
            event: Some(event),
            _retirement: Some(retirement),
            dispatcher: self.dispatcher.clone(),
            resident_bound: self.resident_bound,
        }, options, 2, 0, Some(source))
    }
    /// Sends an original owner-specific Message whose obj/fields remain in this SAME Arc
    /// through Looper cleanup and recycling. Dispatch borrows it by cloning only this
    /// reference. Queue rejection/failure/cancellation use the existing payload retirement,
    /// under the caller-issued outer component/image root; no callback library is installed.
    pub fn send_message_with_source(&self, event: Arc<E>, options: MessageOptions,
        source: &native_application_abi::Reference) -> Result<(), HandlerError> {
        self.send_message_delayed_with_source(event, 0, options, source)
    }
    /// Same original Message.obj and source retention, including delayed
    /// acceptance/rejection/cancellation and the foreign release return.
    pub fn send_message_delayed_with_source(&self, event: Arc<E>, delay: u64,
        options: MessageOptions, source: &native_application_abi::Reference) -> Result<(), HandlerError> {
        let retirement: Arc<dyn Send + Sync> = event.clone();
        enqueue_typed(&self.handler, Pending { event: Some(event),
            _retirement: Some(retirement), dispatcher: self.dispatcher.clone(),resident_bound:self.resident_bound },
            options, 1, delay, Some(source))
    }
}

/// Send-only event producer for a dispatcher owned by the published main Queue.
/// The non-Send dispatcher and its whole Activity record never enter the event payload.
pub struct LocalTypedHandler<E> { handler: Handler, _event: PhantomData<fn(E)> }
impl<E> Clone for LocalTypedHandler<E> {
    fn clone(&self) -> Self { Self { handler: self.handler.clone(), _event: PhantomData } }
}
impl<E: Send + 'static> LocalTypedHandler<E> {
    /// Borrows the original same-identity Handler.
    pub fn handler(&self) -> &Handler { &self.handler }
    fn enqueue(&self, event: E, options: MessageOptions, schedule: u32, when: u64) -> Result<(), HandlerError> {
        enqueue_typed(&self.handler, Pending { event: Some(event), _retirement: None,
            dispatcher: None,resident_bound:false }, options, schedule, when, None)
    }
    /// Sends at the original queue's current uptime.
    pub fn send(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 1, 0) }
    /// Sends on this same local H while Message.obj's original root survives
    /// event dispatch until recycle/discard. No local dispatcher is replaced.
    pub fn send_with_retirement(&self,event:E,options:MessageOptions,
        retirement:Arc<dyn Send+Sync>)->Result<(),HandlerError>{
        enqueue_typed(&self.handler,Pending{event:Some(event),_retirement:Some(retirement),
            dispatcher:None,resident_bound:false},options,1,0,None)
    }
    /// Sends with the original uptime delay.
    pub fn send_delayed(&self, event: E, delay: u64, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 1, delay) }
    /// Original delayed send with a resident outer component/image root through discard/dispatch.
    pub fn send_delayed_with_source(&self, event: E, delay: u64, options: MessageOptions,
        source: &native_application_abi::Reference) -> Result<(), HandlerError> {
        enqueue_typed(&self.handler, Pending { event: Some(event), _retirement: None, dispatcher: None,resident_bound:false },
            options, 1, delay, Some(source))
    }
    /// Sends at an absolute uptime deadline.
    pub fn send_at_time(&self, event: E, when: u64, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 0, when) }
    /// Sends at the original queue front.
    pub fn send_at_front(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 2, 0) }
    /// Dispatches immediately only on the original owner, otherwise enqueues a Send event.
    pub fn execute_or_send(&self, event: E, options: MessageOptions) -> Result<(), HandlerError> { self.enqueue(event, options, 3, 0) }
}

fn enqueue_typed<E: Send + 'static>(handler: &Handler, pending: Pending<E>, options: MessageOptions,
    schedule: u32, when: u64,
    source: Option<&native_application_abi::Reference>) -> Result<(), HandlerError> {
    let payload = EventPayload {
        context: Box::into_raw(Box::new(pending)).cast(),
        dispatch: dispatch_payload::<E>,
        release: release_payload::<E>,
    };
    enqueue_event(handler, payload, options, schedule, when, source)
}

struct EventPayload {
    context: *mut c_void,
    dispatch: ffi::TypedDispatch,
    release: ffi::Release,
}

// Every typed event allocates its original Pending<E> once. Share the queue
// option encoding and status handling across its existing dispatch capabilities.
#[inline(never)]
fn enqueue_event(handler: &Handler, payload: EventPayload, options: MessageOptions,
    schedule: u32, when: u64,
    source: Option<&native_application_abi::Reference>) -> Result<(), HandlerError> {
    let options = ffi::SchedulingOptions {
        what: options.what,
        flags: u32::from(options.asynchronous)
            | (u32::from(options.object_token.is_some()) << 1)
            | (u32::from(options.object_equality_key.is_some()) << 2)
            | (u32::from(options.callback_token.is_some()) << 3),
        object_token: options.object_token.map_or(0, |token| token.0),
        equality_key: options.object_equality_key.unwrap_or(0),
        callback_token: options.callback_token.map_or(0, |token| token.0),
    };
    let mut error = std::ptr::null_mut();
    let status = unsafe { ffi::native_handler_runtime_enqueue(handler.raw.as_ptr(), &options,
        schedule, when, payload.context, Some(payload.dispatch), Some(payload.release),
        &mut error, source.map_or(std::ptr::null(), |source| source)) };
    match status {
        0 => Ok(()),
        -1 => Err(HandlerError::QueueClosed),
        -7 => Err(HandlerError::CallbackFailed(unsafe { CallbackFailure::from_owned_handle(error) })),
        -22 => {
            unsafe { (payload.release)(payload.context) };
            panic!("invalid internal enqueue arguments")
        }
        _ => unreachable!("invalid Runtime enqueue status"),
    }
}

/// Retained queue reference in the shared owner.
pub struct MessageQueue { raw: NonNull<c_void> }
unsafe impl Send for MessageQueue {}
unsafe impl Sync for MessageQueue {}
impl Clone for MessageQueue {
    fn clone(&self) -> Self { unsafe { ffi::native_handler_runtime_queue_retain(self.raw.as_ptr()) }; Self { raw: self.raw } }
}
impl Drop for MessageQueue {
    fn drop(&mut self) { unsafe { ffi::native_handler_runtime_queue_release(self.raw.as_ptr()) }; }
}
impl MessageQueue {
    /// Transfers an owned queue reference to another client of this same shared Runtime.
    pub fn into_owned_native_handle(self) -> *const c_void {
        let pointer = self.raw.as_ptr();
        std::mem::forget(self);
        pointer
    }
    /// Adopts the reference transferred by `into_owned_native_handle`.
    ///
    /// # Safety
    /// Pointer must be a live owned queue handle from this shared Runtime, transferred once.
    pub unsafe fn from_owned_native_handle(pointer: *const c_void) -> Self {
        Self { raw: owned(pointer) }
    }
    /// Checks identity in the original owner thread.
    pub fn is_current_thread(&self) -> bool { unsafe { ffi::native_handler_runtime_queue_on_current_thread(self.raw.as_ptr()) } }
    /// Original Looper.getThread retains the same CoreOj Thread; its mutable
    /// getName is evaluated by the actual Assert consumer, not snapshotted here.
    pub fn looper_thread(&self) -> native_thread_client::Thread {
        unsafe { native_thread_client::Thread::acquire(
            ffi::native_handler_sdk_looper_get_thread(self.raw.as_ptr())) }
    }
    /// Original Looper.toString on this same Looper: its current Thread name,
    /// logical Thread ID and complete Looper allocation identity, not queue text.
    pub fn looper_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        unsafe extern "C" fn receive(context: *mut c_void, units: *const u16,
            length: usize) -> bool {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() { return false; }
            output.extend_from_slice(std::slice::from_raw_parts(units, length));
            true
        }
        let mut output = Vec::new();
        let failure = unsafe { ffi::native_handler_sdk_looper_to_string(self.raw.as_ptr(),
            (&mut output as *mut Vec<u16>).cast(), receive) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Compares original queue identity, not wrapper pointers.
    pub fn is_same_queue(&self, other: &Self) -> bool { unsafe { ffi::native_handler_runtime_same_queue(self.raw.as_ptr(), other.raw.as_ptr()) } }
    /// Configures the original queue's trace tag.
    pub fn set_trace_tag(&self, tag: u64) { unsafe { ffi::native_handler_runtime_queue_trace_configure(self.raw.as_ptr(), tag) }; }
    /// Configures the original queue's slow thresholds.
    pub fn set_slow_log_thresholds(&self, dispatch: u64, delivery: u64) { unsafe { ffi::native_handler_runtime_queue_slow_configure(self.raw.as_ptr(), dispatch, delivery) }; }
    /// Creates a distinct Handler on this queue.
    pub fn create_handler(&self, asynchronous: bool, shared: bool) -> Handler {
        Handler { raw: owned(unsafe { ffi::native_handler_runtime_queue_handler(self.raw.as_ptr(), asynchronous, shared) }) }
    }
    /// Reads idle state using the queue's clock and original head.
    pub fn is_idle(&self) -> bool { unsafe { ffi::native_handler_runtime_queue_idle(self.raw.as_ptr()) } }
    /// Reads the original native polling state.
    pub fn is_polling(&self) -> bool { unsafe { ffi::native_handler_runtime_queue_polling(self.raw.as_ptr()) } }
    /// Reads the shared Looper owner's full Native thread construction name.
    /// This is the retained construction name, not a mutable Thread API or Linux's truncated comm.
    pub fn thread_name(&self) -> String {
        unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
            *context.cast::<String>() = String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)).into_owned();
        }
        let mut name = String::new();
        unsafe { ffi::native_handler_runtime_queue_thread_name(self.raw.as_ptr(), receive,
            (&mut name as *mut String).cast()); }
        name
    }
    fn barrier(&self, current: bool, when: u64) -> Result<SyncBarrierToken, SyncBarrierError> {
        let mut token = 0;
        match unsafe { ffi::native_handler_runtime_barrier_post(self.raw.as_ptr(), current, when, &mut token) } {
            0 => Ok(SyncBarrierToken(token)), -1 => Err(SyncBarrierError::QueueClosed),
            _ => unreachable!("invalid barrier post status"),
        }
    }
    /// Posts a barrier at current owner uptime.
    pub fn post_sync_barrier(&self) -> Result<SyncBarrierToken, SyncBarrierError> { self.barrier(true, 0) }
    /// Posts a barrier at absolute uptime.
    pub fn post_sync_barrier_at(&self, when: u64) -> Result<SyncBarrierToken, SyncBarrierError> { self.barrier(false, when) }
    /// Removes the exact original barrier token.
    pub fn remove_sync_barrier(&self, token: SyncBarrierToken) -> Result<(), SyncBarrierError> {
        match unsafe { ffi::native_handler_runtime_barrier_remove(self.raw.as_ptr(), token.0) } {
            0 => Ok(()), -1 => Err(SyncBarrierError::QueueClosed), -2 => Err(SyncBarrierError::NotFound),
            _ => unreachable!("invalid barrier removal status"),
        }
    }
    /// Uses the original safe/immediate quit state machine and main restriction.
    pub fn quit(&self, safely: bool) -> Result<(), LooperError> {
        match unsafe { ffi::native_handler_runtime_quit(self.raw.as_ptr(), safely) } {
            0 => Ok(()), code => Err(looper_error(code, std::ptr::null_mut())),
        }
    }
}
/// Thread-affine Looper handle. TLS registration and disposal remain in the original owner.
pub struct Looper { raw: NonNull<c_void>, is_main: bool, _thread_affinity: PhantomData<Rc<()>> }
impl Drop for Looper {
    fn drop(&mut self) { unsafe { ffi::native_handler_runtime_looper_release(self.raw.as_ptr()) }; }
}
impl Looper {
    fn prepare(main: bool) -> Result<Self, LooperError> {
        let mut raw = std::ptr::null_mut();
        let thread = thread::current();
        // Original Thread identity is read by the shared producer at this same call point.
        let name = thread.name().unwrap_or(if main { "main" } else { "unknown" });
        match unsafe { ffi::native_handler_runtime_prepare(main, name.as_ptr(), name.len(), &mut raw) } {
            0 => Ok(Self { raw: owned(raw), is_main: main, _thread_affinity: PhantomData }),
            code => Err(looper_error(code, std::ptr::null_mut())),
        }
    }
    /// Prepares the current thread in the single shared owner.
    pub fn prepare_current_thread() -> Result<Self, LooperError> { Self::prepare(false) }
    /// Publishes the original process main Looper.
    pub fn prepare_main_thread() -> Result<Self, LooperError> { Self::prepare(true) }
    /// Queries original TLS, including its teardown behavior.
    pub fn current_queue() -> Option<MessageQueue> {
        NonNull::new(unsafe { ffi::native_handler_runtime_current_queue() }.cast_mut()).map(|raw| MessageQueue { raw })
    }
    /// Tests the original main Looper field without allocating a Handler.
    pub fn has_main_looper() -> bool { unsafe { ffi::native_handler_runtime_has_main_looper() } }
    /// Retains Looper.getMainLooper().getQueue(), without a client-local queue or new Handler.
    pub fn main_queue() -> Option<MessageQueue> {
        NonNull::new(unsafe { ffi::native_handler_runtime_main_queue() }.cast_mut())
            .map(|raw| MessageQueue { raw })
    }
    /// Checks original main-thread identity without a client-local TLS copy or new Handler.
    pub fn is_current_main_thread() -> bool {
        unsafe { ffi::native_handler_runtime_is_current_main_thread() }
    }
    /// Creates a distinct synchronous Handler on the original main queue.
    pub fn main_handler() -> Option<Handler> {
        NonNull::new(unsafe { ffi::native_handler_runtime_main_handler() }.cast_mut()).map(|raw| Handler { raw })
    }
    /// Retains the original queue.
    pub fn queue(&self) -> MessageQueue { MessageQueue { raw: owned(unsafe { ffi::native_handler_runtime_looper_queue(self.raw.as_ptr()) }) } }
    /// Checks original thread identity.
    pub fn is_current_thread(&self) -> bool { self.queue().is_current_thread() }
    /// Returns the successful main designation.
    pub fn is_main(&self) -> bool { self.is_main }
    /// Configures original tracing.
    pub fn set_trace_tag(&self, tag: u64) { self.queue().set_trace_tag(tag); }
    /// Configures original slow thresholds.
    pub fn set_slow_log_thresholds(&self, dispatch: u64, delivery: u64) { self.queue().set_slow_log_thresholds(dispatch, delivery); }
    /// Polls and dispatches in the original queue.
    pub fn poll_once(&self, wait: i32) -> Result<PollResult, LooperError> {
        let mut error = std::ptr::null_mut();
        match unsafe { ffi::native_handler_runtime_poll_once(self.raw.as_ptr(), wait, &mut error) } {
            0 => Ok(PollResult::Dispatched), 1 => Ok(PollResult::Woken), 2 => Ok(PollResult::Quit),
            code => Err(looper_error(code, error)),
        }
    }
    /// Runs the original loop, not a client reimplementation of polling policy.
    pub fn run(&self) -> Result<(), LooperError> {
        let mut error = std::ptr::null_mut();
        match unsafe { ffi::native_handler_runtime_run(self.raw.as_ptr(), &mut error) } {
            2 => Ok(()), code => Err(looper_error(code, error)),
        }
    }
}

include!("client/matching.rs");
include!("client/listeners.rs");

/// Android uptime, read in the original Runtime bridge.
pub fn uptime_millis() -> u64 { unsafe { ffi::native_handler_runtime_uptime_millis() } }
/// Android elapsed realtime, read in the original Runtime bridge.
pub fn elapsed_realtime_millis() -> u64 { unsafe { ffi::native_handler_runtime_elapsed_realtime_millis() } }
/// Calling Linux TID from the original platform helper.
pub fn current_thread_tid() -> i32 { unsafe { ffi::native_handler_runtime_current_tid() } }
fn platform_result(code: i32) -> io::Result<()> { if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code.abs())) } }
/// Moves the original Linux thread to the system cpuset.
pub fn move_thread_to_system_cpuset(tid: i32) -> io::Result<()> { platform_result(unsafe { ffi::native_handler_runtime_move_thread_to_system_cpuset(tid) }) }
/// Applies the original top-app scheduling group operation.
pub fn move_thread_to_top_app_sched_group(tid: i32) -> io::Result<()> { platform_result(unsafe { ffi::native_handler_runtime_move_thread_to_top_app_sched_group(tid) }) }
