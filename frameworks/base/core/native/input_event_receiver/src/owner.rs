// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputEventReceiver.java
// Copyright (C) 2011 The Android Open Source Project

//! Actual InputEventReceiver base instance and weak native callback binding.
//! All channel/consumer mutations retain the original Looper contract. Native
//! callback acquisition retains the whole actual Window Root and APP code source.

#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_core_libart::native_close_guard as guard;
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SourceLease;
use crate::native_framework_input_channel::InputChannel;
use native_handler_runtime::{CallbackFailure, MessageQueue};
use crate::native_input_event::InputEventReference;
use std::{collections::BTreeMap, ffi::{c_char, c_void, CStr}, panic::{catch_unwind, AssertUnwindSafe}, ptr::NonNull,
    sync::{Arc, Mutex, Weak}};

mod sender;
pub use sender::{InputEventSender, InputEventSenderCallbacks};

#[repr(C)]
struct ReceivedResult { event_obtained: bool, failure: *mut c_void }
#[repr(C)]
struct Callbacks {
    context: *mut c_void,
    acquire_receiver: unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> *mut c_void,
    release_receiver: unsafe extern "C" fn(*mut c_void),
    input_event: unsafe extern "C" fn(*mut c_void, u32, i32, *const c_void) -> ReceivedResult,
    focus: unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void,
    capture: unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void,
    drag: unsafe extern "C" fn(*mut c_void, bool, f32, f32) -> *mut c_void,
    touch_mode: unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void,
    batch_pending: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void,
    exception: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    release_context: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    fn native_input_event_receiver_init(channel: *mut c_void, queue: *const c_void,
        callbacks: *const Callbacks, output: *mut *mut c_void) -> *mut c_void;
    fn native_input_event_receiver_dispose(receiver: *mut c_void);
    fn native_input_event_receiver_release(receiver: *mut c_void);
    fn native_input_event_receiver_finish(receiver: *mut c_void, seq: u32, handled: bool) -> *mut c_void;
    fn native_input_event_receiver_consume_batch(receiver: *mut c_void, frame: i64,
        consumed: *mut bool) -> *mut c_void;
    fn native_input_event_receiver_report_timeline(receiver: *mut c_void, id: i32,
        gpu: i64, present: i64) -> *mut c_void;
}
struct NativeReceiver(NonNull<c_void>);
// Opaque native reference only; actual InputConsumer calls below remain unsafe
// original-Looper operations. Its final release removes the synchronized fd.
unsafe impl Send for NativeReceiver {}
unsafe impl Sync for NativeReceiver {}
impl Drop for NativeReceiver { fn drop(&mut self) {
    unsafe { native_input_event_receiver_release(self.0.as_ptr()); }
} }
struct Fields {
    native: Option<Arc<NativeReceiver>>,
    channel: Option<Arc<InputChannel>>,
    queue: Option<MessageQueue>,
    sequence_map: BTreeMap<i32, u32>,
}
/// The actual original receiver base, retaining its channel, queue and sequence map.
pub struct InputEventReceiver {
    guard: guard::CloseGuard,
    fields: Mutex<Fields>,
    callbacks: Weak<dyn InputEventReceiverCallbacks>,
}

/// The original receiver subclass virtual methods. The source hook is solely
/// the Native reference lease for that same allocation, not an Android query.
pub trait InputEventReceiverCallbacks: Send + Sync + 'static {
    /// Retains the complete actual subclass and its code for one native callback.
    /// Ok(None) is actual weak retirement; source construction failures escape.
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure>;
    /// # Safety
    /// Runs only on the original Receiver Looper while callback_source retains
    /// the complete actual component. No callback may unwind through C++.
    unsafe fn on_input_event(&self, receiver: &Arc<InputEventReceiver>, event: InputEventReference)
        -> Result<(), CallbackFailure>;
    /// Handles the original focus control event.
    ///
    /// # Safety
    /// Uses the same Looper and retained-component contract as on_input_event.
    unsafe fn on_focus_event(&self, has_focus: bool) -> Result<(), CallbackFailure>;
    /// Handles the original pointer-capture control event.
    ///
    /// # Safety
    /// Uses the same Looper and retained-component contract as on_input_event.
    unsafe fn on_pointer_capture_event(&self, enabled: bool) -> Result<(), CallbackFailure>;
    /// Handles the original drag control event.
    ///
    /// # Safety
    /// Uses the same Looper and retained-component contract as on_input_event.
    unsafe fn on_drag_event(&self, exiting: bool, x: f32, y: f32) -> Result<(), CallbackFailure>;
    /// Handles the original touch-mode control event.
    ///
    /// # Safety
    /// Uses the same Looper and retained-component contract as on_input_event.
    unsafe fn on_touch_mode_changed(&self, in_touch_mode: bool) -> Result<(), CallbackFailure>;
    /// Handles the original notification that the native consumer has a pending batch.
    ///
    /// # Safety
    /// Uses the same Looper and retained-component contract as on_input_event.
    unsafe fn on_batched_input_event_pending(&self, receiver: &Arc<InputEventReceiver>, source: i32)
        -> Result<(), CallbackFailure>;
}
struct Binding { receiver: Weak<InputEventReceiver> }
#[derive(Clone)]
struct CallbackLease {
    receiver: Arc<InputEventReceiver>,
    callbacks: Arc<dyn InputEventReceiverCallbacks>,
    // Released last, after the actual callback/superclass allocations.
    _source: SourceLease,
}
impl InputEventReceiver {
    /// # Safety
    /// callbacks refers to the actual receiver subclass; its weak binding and
    /// source represent that same component, never another projection or copied
    /// event consumer. Construction registers the supplied Looper's fd and may
    /// run on the constructing WMS thread, as for PointerEventDispatcher. The
    /// published callbacks and later consume/finish obey that original Looper's
    /// contract; construction does not migrate them onto the caller's Looper.
    pub unsafe fn new(channel: Option<Arc<InputChannel>>, queue: Option<MessageQueue>,
        callbacks: &Arc<dyn InputEventReceiverCallbacks>) -> Result<Arc<Self>, CallbackFailure> {
        let guard = guard::CloseGuard::get();
        let channel = channel.ok_or_else(|| argument("inputChannel must not be null"))?;
        let queue = queue.ok_or_else(|| argument("looper must not be null"))?;
        let receiver = Arc::new(Self { guard,
            fields: Mutex::new(Fields { native: None, channel: Some(channel.clone()),
                queue: Some(queue.clone()), sequence_map: BTreeMap::new() }),
            callbacks: Arc::downgrade(callbacks) });
        let binding = Box::into_raw(Box::new(Binding { receiver: Arc::downgrade(&receiver) }));
        let record = Callbacks { context: binding.cast(), acquire_receiver, release_receiver,
            input_event, focus, capture, drag, touch_mode, batch_pending, exception, release_context };
        let channel_lease = channel.retain_for_receiver();
        let mut raw = std::ptr::null_mut();
        let failure = native_input_event_receiver_init(channel_lease.as_ref()
            .map_or(std::ptr::null_mut(), |lease| lease.as_native_handle()),
            queue.into_owned_native_handle(), &record, &mut raw);
        if let Err(failure) = take_failure(failure) {
            // mInputChannel/mMessageQueue were already assigned. Failure must
            // clear the same wrapper (including retained aliases), not only
            // drop the opaque peer or this constructor's strong reference.
            receiver.dispose();
            return Err(failure);
        }
        let native = Arc::new(NativeReceiver(NonNull::new(raw).expect("nativeInit output")));
        receiver.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native = Some(native);
        if let Err(status) = receiver.guard.open_literal(guard::Closer::InputEventReceiverDispose, None) {
            receiver.dispose();
            return Err(CallbackFailure::new(GuardCaptureFailure(status)));
        }
        Ok(receiver)
    }
    fn native(&self) -> Option<Arc<NativeReceiver>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.clone()
    }
    pub(super) fn require_receiver_thread(&self) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.queue.as_ref().is_none_or(MessageQueue::is_current_thread) {
            Ok(())
        } else {
            Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))
        }
    }
    /// Original dispose(false). Its Android caller contract remains the actual
    /// Receiver Looper; no added thread check, H hop or new queue enforces it.
    /// Rust memory safety does not rely on that contract: only synchronized fd,
    /// guard and strong-reference fields are touched, never InputConsumer state.
    pub fn dispose(&self) {
        self.guard.close();
        let native = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.take();
        if let Some(native) = native {
            unsafe { native_input_event_receiver_dispose(native.0.as_ptr()); }
            drop(native);
        }
        let channel = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).channel.clone();
        if let Some(channel) = channel { channel.dispose(); }
        let (channel, queue) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.channel.take(), fields.queue.take())
        };
        drop(channel); drop(queue);
    }
    /// Original dispose(true): a thrown reporter failure escapes before close
    /// or native/channel disposal. The actual final-release caller must route
    /// this result; the underlying opaque native handle's Drop only guarantees
    /// fd/reference safety and does not claim Android finalization semantics.
    ///
    /// # Safety
    /// The caller supplies the original final-release exception/log boundary and
    /// keeps this actual receiver and its reporter code resident throughout it.
    pub unsafe fn finalize(&self) -> Result<(), CallbackFailure> {
        let failure = self.guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if !failure.payload.is_null() {
            return Err(CallbackFailure::new(GuardReporterFailure(failure)));
        }
        self.dispose();
        Ok(())
    }
    /// Borrows the connection token from the same retained InputChannel wrapper.
    pub fn token(&self) -> Option<binder::SpIBinder> {
        let channel = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).channel.clone();
        channel.as_ref().and_then(|channel| channel.token())
    }
    /// Original dispatchInputEvent commits the sequence mapping before virtual
    /// onInputEvent. Errors do not erase it, acknowledge or recycle the event.
    unsafe fn dispatch_input_event(self: &Arc<Self>, callbacks: &dyn InputEventReceiverCallbacks,
        sequence: u32, event: InputEventReference) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .sequence_map.insert(event.sequence_number(), sequence);
        callbacks.on_input_event(self, event)
    }
    /// # Safety
    /// Must run on the receiver's original Looper. Recycling is normal-only:
    /// a native finish failure escapes before recycleIfNeededAfterDispatch.
    pub unsafe fn finish_input_event(&self, event: Option<&InputEventReference>, handled: bool)
        -> Result<(), CallbackFailure> {
        let event = event.ok_or_else(|| argument("event must not be null"))?;
        match self.native() {
            None => warn("Attempted to finish an input event but the input event receiver has already been disposed.")?,
            Some(native) => {
                let sequence = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .sequence_map.remove(&event.sequence_number());
                match sequence {
                    None => warn("Attempted to finish an input event that is not in progress.")?,
                    Some(sequence) => take_failure(native_input_event_receiver_finish(native.0.as_ptr(), sequence, handled))?,
                }
            }
        }
        event.recycle_if_needed_after_dispatch()
    }
    /// Consumes the original pending native batch, returning its consumed result.
    ///
    /// # Safety
    /// Must run on this receiver's original Looper, with no concurrent consumer call.
    pub unsafe fn consume_batched_input_events(&self, frame: i64) -> Result<bool, CallbackFailure> {
        let Some(native) = self.native() else {
            warn("Attempted to consume batched input events but the input event receiver has already been disposed.")?;
            return Ok(false);
        };
        let mut consumed = false;
        take_failure(native_input_event_receiver_consume_batch(native.0.as_ptr(), frame, &mut consumed))?;
        Ok(consumed)
    }
    /// # Safety
    /// The actual frame metrics observer keeps this receiver undisposed for the
    /// call. Unlike finish/consume, original reportTimeline has no disposed guard.
    pub unsafe fn report_timeline(&self, event: i32, gpu: i64, present: i64)
        -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(4, Some("reportTimeline"));
        let native = self.native();
        take_failure(native_input_event_receiver_report_timeline(native.as_ref()
            .map_or(std::ptr::null_mut(), |receiver| receiver.0.as_ptr()), event, gpu, present))?;
        native_trace_client::trace_end(4);
        Ok(())
    }
}
impl Drop for InputEventReceiver {
    fn drop(&mut self) {
        // Last-release resource safety is the same native/channel disposal,
        // including the actual shared InputChannel wrapper. This does not
        // implement or claim finalize's warn/catch(Throwable)/log behavior.
        self.dispose();
    }
}
fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn warn(message: &str) -> Result<(), CallbackFailure> {
    // Original Log.w(String,String) is one record. A thrown logging failure escapes
    // before the original normal-only recycle/false return; no printlns separator is read.
    crate::native_log_output::warning_nullable(0, Some(&"InputEventReceiver".to_utf16_vec()),
        Some(&message.to_utf16_vec())).map(|_| ())
}
unsafe fn take_failure(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
}
#[derive(Debug)]
struct GuardCaptureFailure(i32);
impl std::fmt::Display for GuardCaptureFailure { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "InputEventReceiver CloseGuard stack capture failed: {}", self.0)
} }
impl std::error::Error for GuardCaptureFailure {}

// Preserve the actual legacy reporter carrier; no message recreation, guessed
// Throwable class or swallowed failure. Its immutable readout/release are the
// original reporter's cross-thread capability, resident in its supplied owner.
struct GuardReporterFailure(guard::Failure);
unsafe impl Send for GuardReporterFailure {}
unsafe impl Sync for GuardReporterFailure {}
impl Drop for GuardReporterFailure { fn drop(&mut self) {
    if let Some(release) = self.0.destroy { unsafe { release(self.0.payload); } }
} }
impl std::fmt::Display for GuardReporterFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.describe {
            Some(describe) => unsafe {
                let length = describe(self.0.payload, std::ptr::null_mut(), 0);
                let mut text = vec![0; length];
                let written = describe(self.0.payload, text.as_mut_ptr(), text.len());
                text.truncate(written.min(length));
                formatter.write_str(&String::from_utf8_lossy(&text))
            },
            None => formatter.write_str("CloseGuard original opaque reporter failure"),
        }
    }
}
impl std::fmt::Debug for GuardReporterFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, formatter) }
}
impl std::error::Error for GuardReporterFailure {}

// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn acquire_receiver(context: *mut c_void, output: *mut *mut c_void) -> *mut c_void {
    output.write(std::ptr::null_mut());
    let binding = &*context.cast::<Binding>();
    let Some(receiver) = binding.receiver.upgrade() else { return std::ptr::null_mut(); };
    let Some(callbacks) = receiver.callbacks.upgrade() else { return std::ptr::null_mut(); };
    match callback_boundary(|| callbacks.callback_source()) {
        Ok(Some(source)) => {
            output.write(Box::into_raw(Box::new(CallbackLease { receiver, callbacks, _source: source })).cast());
            std::ptr::null_mut()
        },
        Ok(None) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn release_receiver(receiver: *mut c_void) { drop(Box::from_raw(receiver.cast::<CallbackLease>())); }
// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn input_event(receiver: *mut c_void, sequence: u32, kind: i32,
    borrowed: *const c_void) -> ReceivedResult {
    let lease = &*receiver.cast::<CallbackLease>();
    let result = callback_boundary(|| {
        let event = match kind {
            1 => InputEventReference::new(crate::native_key_event::KeyEvent::from_native(borrowed)),
            2 => InputEventReference::new(crate::native_motion_event::MotionEvent::from_native(borrowed)),
            _ => unreachable!("native consumeEvents only calls input_event for KEY/MOTION"),
        };
        lease.receiver.dispatch_input_event(lease.callbacks.as_ref(), sequence, event)
    });
    ReceivedResult { event_obtained: true,
        failure: result.err().map_or(std::ptr::null_mut(), |failure|
            failure.into_owned_handle()) }
}
fn returned(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
#[derive(Debug)]
struct CallbackPanic;
impl std::fmt::Display for CallbackPanic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Native InputEventReceiver callback panicked")
    }
}
impl std::error::Error for CallbackPanic {}
// Native programming failures never unwind into libutils and are not forged
// into an Android exception class or treated as a successfully handled event.
fn callback_boundary<T>(body: impl FnOnce() -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(result) => result, Err(_) => Err(CallbackFailure::new(CallbackPanic)),
    }
}
// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn focus(receiver: *mut c_void, value: bool) -> *mut c_void {
    let lease = &*receiver.cast::<CallbackLease>(); returned(
        callback_boundary(|| lease.callbacks.on_focus_event(value)))
}
// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn capture(receiver: *mut c_void, value: bool) -> *mut c_void {
    let lease = &*receiver.cast::<CallbackLease>(); returned(
        callback_boundary(|| lease.callbacks.on_pointer_capture_event(value)))
}
// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn drag(receiver: *mut c_void, exiting: bool, x: f32, y: f32) -> *mut c_void {
    let lease = &*receiver.cast::<CallbackLease>(); returned(
        callback_boundary(|| lease.callbacks.on_drag_event(exiting, x, y)))
}
// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn touch_mode(receiver: *mut c_void, value: bool) -> *mut c_void {
    let lease = &*receiver.cast::<CallbackLease>(); returned(
        callback_boundary(|| lease.callbacks.on_touch_mode_changed(value)))
}
// ABI-INTEROP: NativeInputEventReceiver::consumeEvents
unsafe extern "C" fn batch_pending(receiver: *mut c_void, source: i32) -> *mut c_void {
    let lease = &*receiver.cast::<CallbackLease>(); returned( callback_boundary(||
        lease.callbacks.on_batched_input_event_pending(&lease.receiver, source)))
}
// ABI-INTEROP: nativeInit, nativeFinishInputEvent, nativeConsumeBatchedInputEvents, nativeReportTimeline
unsafe extern "C" fn exception(_context: *mut c_void, message: *const c_char) -> *mut c_void {
    let units = CStr::from_ptr(message).to_str().expect("original native input diagnostic is ASCII")
        .to_utf16_vec();
    native_throwable_sdk::runtime_exception_message(Some(&units)).into_owned_handle()
}
// ABI-INTEROP: NativeInputEventReceiver::~NativeInputEventReceiver
unsafe extern "C" fn release_context(context: *mut c_void) { drop(Box::from_raw(context.cast::<Binding>())); }

/// Selected InputEventReceiver API projection; the mature base/C++ peer stay here.
pub mod sdk_owner;
