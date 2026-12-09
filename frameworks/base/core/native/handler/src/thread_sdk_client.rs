// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque HandlerThread SDK facade: no run/getLooper/priority/queue/TLS state is copied here.
use super::CallbackFailure;
#[cfg(target_os = "android")]
use super::{MessageQueue, LooperError};
use std::io;
#[cfg(target_os = "android")]
use std::{ffi::c_void, ptr::NonNull};

/// Constructs the original named Thread with its Runnable and supplying owner retained.
#[cfg(target_os = "android")]
pub fn new_named_thread<F>(
    name: &[u16], source: &native_application_abi::SharedReference, body: F,
) -> Result<native_thread_client::Thread, native_thread_client::ConstructionError>
where F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static {
    // API: M:java.lang.Runnable#run()
    unsafe extern "C" fn invoke<F>(data: *mut c_void, _thread: *const c_void)
        -> native_thread_client::UncaughtFailure
    where F: Fn() -> Result<(), CallbackFailure> {
        let body = unsafe { &*data.cast::<F>() };
        match body() {
            Ok(()) => native_thread_client::UncaughtFailure::success(),
            Err(error) => error.uncaught()
                .unwrap_or_else(|| error.into_future_completion().clone_failure()),
        }
    }
    // API: M:java.lang.Thread#start()
    unsafe extern "C" fn release<F>(data: *mut c_void) {
        drop(unsafe { Box::from_raw(data.cast::<F>()) });
    }
    let target = unsafe { native_thread_client::ThreadTarget::from_raw(native_thread_client::Run {
        context: Box::into_raw(Box::new(body)).cast(), invoke: invoke::<F>, release: release::<F>,
    }) };
    native_thread_client::Thread::with_target(name, 0, target, Some(source))
}

/// Starts the retained Thread and transfers its original start failure.
#[cfg(target_os = "android")]
pub fn start_thread(thread: &native_thread_client::Thread,
    unavailable: impl FnOnce(native_thread_client::StartResult) -> CallbackFailure)
    -> Result<(), CallbackFailure> {
    let started = unsafe { thread.start() };
    if started.code == 0 { return Ok(()); }
    Err(match native_thread_client::start_failure_uncaught(&started) {
        Some(error) => unsafe { CallbackFailure::from_uncaught(error) },
        None => unavailable(started),
    })
}

/// Starts the original named Thread with a shared Rust task and retained APP source.
#[cfg(target_os = "android")]
pub fn start_named_thread<F>(
    name: &[u16], source: &native_application_abi::SharedReference, body: F,
) -> Result<(), CallbackFailure>
where F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static {
    let thread = new_named_thread(name, source, body)
        .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
    start_thread(&thread, |_| CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidData,
        "Thread.start original failure has no paired Throwable readout")))
}

/// Complete original constructor shape, shared with the same producer's const type check.
pub type HandlerThreadConstructor = unsafe extern "C" fn(*const u16, usize, i32,
    *mut *const std::ffi::c_void) -> *mut std::ffi::c_void;

#[cfg(target_os = "android")]
extern "C" {
    fn native_handler_thread_sdk_construct(name: *const u16, length: usize, priority: i32,
        output: *mut *const c_void) -> *mut c_void;
    fn native_handler_thread_sdk_release(thread: *const c_void);
    fn native_handler_thread_sdk_start(thread: *const c_void) -> *mut c_void;
    fn native_handler_thread_sdk_get_looper(thread: *const c_void) -> *const c_void;
    fn native_handler_thread_sdk_get_thread_id(thread: *const c_void) -> i32;
    fn native_handler_thread_sdk_get_thread_handler(thread: *const c_void,
        output: *mut *const c_void) -> *mut c_void;
}
#[cfg(target_os = "android")]
const _: HandlerThreadConstructor = native_handler_thread_sdk_construct;
/// Original HandlerThread API object allocated once in Framework; clone users use local Arc.
#[cfg(target_os = "android")]
pub struct HandlerThread { owner: NonNull<c_void> }
// The original Thread/HandlerThread API supports these concurrent operations; all state and
// waiting remain with the resident producer. The local pointer is never interpreted.
#[cfg(target_os = "android")]
unsafe impl Send for HandlerThread {}
#[cfg(target_os = "android")]
unsafe impl Sync for HandlerThread {}
#[cfg(target_os = "android")]
impl HandlerThread {
    /// Constructs without start, allowing the original owner to assign its field first.
    pub fn construct(name: impl Into<String>, priority: i32) -> io::Result<Self> {
        let name = name.into();
        Self::construct_utf16(Some(&name.encode_utf16().collect::<Vec<_>>()), priority)
    }
    /// Original nullable String input; the resident superclass preserves every UTF-16 unit.
    pub fn construct_utf16(name: Option<&[u16]>, priority: i32) -> io::Result<Self> {
        let mut output = std::ptr::null();
        let failure = unsafe { native_handler_thread_sdk_construct(
            name.map_or(std::ptr::null(), |name| name.as_ptr()), name.map_or(0, <[u16]>::len),
            priority, &mut output) };
        if !failure.is_null() { return Err(io::Error::new(io::ErrorKind::Other,
            unsafe { CallbackFailure::from_owned_handle(failure) })); }
        Ok(Self { owner: NonNull::new(output.cast_mut()).expect("successful HandlerThread constructor") })
    }
    /// Original single-name constructor overload.
    pub fn construct_default(name: impl Into<String>) -> io::Result<Self> {
        Self::construct(name, super::THREAD_PRIORITY_DEFAULT)
    }
    /// Starts this same object; failure leaves the original constructed field and Thread alive.
    pub fn start_constructed(&self) -> io::Result<()> {
        let failure = unsafe { native_handler_thread_sdk_start(self.owner.as_ptr()) };
        if failure.is_null() { Ok(()) } else { Err(io::Error::new(io::ErrorKind::Other,
            unsafe { CallbackFailure::from_owned_handle(failure) })) }
    }
    /// Constructs then starts, without waiting for getLooper or manufacturing another queue.
    pub fn start(name: impl Into<String>, priority: i32) -> io::Result<Self> {
        let thread = Self::construct(name, priority)?;
        thread.start_constructed()?;
        Ok(thread)
    }
    /// Original nullable/blocking getLooper, retaining the returned original queue lease.
    pub fn looper_queue(&self) -> Option<MessageQueue> {
        let pointer = unsafe { native_handler_thread_sdk_get_looper(self.owner.as_ptr()) };
        if pointer.is_null() { None } else { Some(unsafe { MessageQueue::from_owned_native_handle(pointer) }) }
    }
    /// Original getThreadId, without a local published-TID mirror.
    pub fn thread_id(&self) -> i32 { unsafe { native_handler_thread_sdk_get_thread_id(self.owner.as_ptr()) } }
    /// Original cached Handler on this same Thread, with its actual getLooper
    /// wait/null failure. No client-side cache, Thread or queue is introduced.
    pub fn thread_handler(&self) -> Result<super::Handler, CallbackFailure> {
        let mut output = std::ptr::null();
        let failure = unsafe { native_handler_thread_sdk_get_thread_handler(self.owner.as_ptr(), &mut output) };
        if failure.is_null() { Ok(unsafe { super::Handler::from_owned_native_handle(output) }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original quit/quitSafely uses this same nullable Looper; no implicit shutdown on Drop.
    pub fn quit(&self, safely: bool) -> Result<bool, LooperError> {
        match self.looper_queue() {
            Some(queue) => { queue.quit(safely)?; Ok(true) },
            None => Ok(false),
        }
    }
}
#[cfg(target_os = "android")]
impl Drop for HandlerThread {
    fn drop(&mut self) { unsafe { native_handler_thread_sdk_release(self.owner.as_ptr()); } }
}
/// Preserves the known SDK construct/start failure's original Throwable instead of recapture.
/// Other actual IO failures retain their existing diagnostic/cause, without class inference.
pub fn callback_failure_from_io(error: io::Error) -> CallbackFailure {
    error.get_ref().and_then(|value| value.downcast_ref::<CallbackFailure>()).cloned()
        .unwrap_or_else(|| CallbackFailure::new(error))
}
