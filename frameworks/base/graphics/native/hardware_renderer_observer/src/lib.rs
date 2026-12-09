// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/HardwareRendererObserver.java
// Copyright (C) 2019 The Android Open Source Project

//! Original HardwareRendererObserver, its weak native notification and Handler.post.
//! The ring remains in the original HWUI observer; this owner keeps the SAME
//! metrics array, listener and Handler. No observer thread or private queue exists.

#[cfg(not(native_framework_libcore))]
extern crate self as native_hardware_renderer_observer;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, Weak};

/// Original FrameMetrics.Index.FRAME_STATS_COUNT, paired with HWUI FrameInfo.h.
pub const FRAME_STATS_COUNT: usize = 23;

/// One original mutable long[] used by the observer and its listener.
pub struct FrameMetricsData(Mutex<Vec<i64>>);
impl FrameMetricsData {
    /// Original new long[count], without validating the eventual native format here.
    pub fn new(count: usize) -> Arc<Self> { Arc::new(Self(Mutex::new(vec![0; count]))) }
    /// Reads an actual element of this same array; the selected original index is in range.
    /// # Safety
    /// index is less than this array's immutable length.
    pub unsafe fn get(&self, index: usize) -> i64 {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index]
    }
}

/// Original OnFrameMetricsAvailableListener with its enclosing-object lease.
pub trait OnFrameMetricsAvailableListener: Send + Sync {
    /// Retains the same enclosing owner while an escaping Runnable is queued/executed.
    /// A resident inner-class listener uses a weak inward edge, not a permanent cycle.
    /// None means that complete enclosing object has already been collected; the
    /// selected native weak-observer notification must then stop listening.
    /// Source construction failures retain their actual error and are not retirement.
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure>;
    /// Original callback, on the supplied Handler's Looper, with the shared array populated.
    /// # Safety
    /// The caller holds callback_source's complete original owner/image through this call.
    unsafe fn on_frame_metrics_available(&self, dropped: i32) -> Result<(), CallbackFailure>;
}

#[repr(C)]
struct NativeObserverReference {
    context: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    notify: unsafe extern "C" fn(*const c_void, *mut *mut c_void) -> bool,
    pend_failure: unsafe extern "C" fn(*mut c_void),
}
struct NativeObserver(NonNull<c_void>);
// Same HWUI VirtualLightRefBase and SPSC ring, not an assertion about APP fields.
// Only retained native ownership crosses threads; consumption below is unsafe.
unsafe impl Send for NativeObserver {}
unsafe impl Sync for NativeObserver {}
impl Drop for NativeObserver {
    fn drop(&mut self) { unsafe { native_hwui_observer_release(self.0.as_ptr()); } }
}

/// Original observer allocation. Native holds only the weak reference to this object.
pub struct HardwareRendererObserver {
    native: NativeObserver,
    metrics: Option<Arc<FrameMetricsData>>,
    handler: Handler,
    listener: Option<Arc<dyn OnFrameMetricsAvailableListener>>,
}
struct DataAvailable {
    observer: Arc<HardwareRendererObserver>,
    // Per-post ownership, never a resident observer -> enclosing Root cycle.
    _source: Option<SourceLease>,
}
struct Dispatch(Arc<DataAvailable>);
impl TypedEventDispatcher<()> for Dispatch {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("original frame-metrics Runnable failure");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        self.run()
    }
}
impl Dispatch {
    fn run(&self) -> Result<(), CallbackFailure> {
        let event = &self.0;
        loop {
            let dropped = if let Some(metrics) = event.observer.metrics.as_ref() {
                // nGetNextBuffer only copies this array and never calls a listener.
                let mut data = metrics.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                unsafe { native_hwui_observer_get_next_buffer(event.observer.native.0.as_ptr(),
                    data.as_mut_ptr(), data.len()) }
            } else {
                // Original JNI GetArrayLength(null) reaches the same native
                // format fatal (length zero), rather than returning success.
                unsafe { native_hwui_observer_get_next_buffer(event.observer.native.0.as_ptr(),
                    std::ptr::null_mut(), 0) }
            };
            if dropped < 0 { return Ok(()); }
            let listener = event.observer.listener.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { listener.on_frame_metrics_available(dropped)?; }
        }
    }
}
impl HardwareRendererObserver {
    /// Original constructor: validate Handler/Looper, then publish the same fields
    /// and create the native observer. Handler always retains its original queue.
    /// Listener/metrics nullability is checked only by their original later consumers.
    pub fn new(listener: Option<Arc<dyn OnFrameMetricsAvailableListener>>,
        metrics: Option<Arc<FrameMetricsData>>, handler: Option<&Handler>, wait_for_present: bool)
        -> Result<Arc<Self>, CallbackFailure> {
        let handler = handler.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"handler and its looper cannot be null".to_utf16_vec())))?.clone();
        Ok(Arc::new_cyclic(|weak| {
            let weak = Arc::new(weak.clone());
            let callback = NativeObserverReference { context: Arc::as_ptr(&weak).cast(),
                retain: retain_weak, release: release_weak, notify, pend_failure };
            let native = unsafe { native_hwui_observer_create(&callback, wait_for_present) };
            Self { native: NativeObserver(NonNull::new(native).expect("original native observer")),
                listener, metrics, handler }
        }))
    }

    fn notify_data_available(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        let source = match self.listener.as_ref() {
            Some(listener) => match listener.callback_source()? {
                Some(source) => Some(source),
                // Collection of this same enclosing Root also collects the
                // original non-escaping observer. Do not enqueue a dead Root.
                None => return Ok(false),
            },
            None => None,
        };
        let event = Arc::new(DataAvailable { observer: self.clone(), _source: source });
        // Runtime's ForeignTarget retains its payload (including this per-post
        // dispatcher) through the complete MessageRecord observer/identity/
        // recycle tail, even after Pending.event is taken. There is no resident
        // observer/H -> enclosing Root ring, new C callback or owner projection.
        // Handler.post ignores its false result; this is not HandlerExecutor.
        match self.handler.typed(Arc::new(Dispatch(event))).send((), MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(true),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Borrows the original VirtualRefBasePtr under this complete observer's lease.
    /// # Safety
    /// This observer stays retained through the native renderer's handoff.
    pub unsafe fn borrowed_native_handle(&self) -> *mut c_void { self.native.0.as_ptr() }
}

// ABI-INTEROP: HardwareRendererObserver::HardwareRendererObserver
unsafe extern "C" fn retain_weak(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<Weak<HardwareRendererObserver>>());
}
// ABI-INTEROP: HardwareRendererObserver::~HardwareRendererObserver
unsafe extern "C" fn release_weak(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Weak<HardwareRendererObserver>>()));
}
// ABI-INTEROP: HardwareRendererObserver::notify
unsafe extern "C" fn notify(context: *const c_void, failure: *mut *mut c_void) -> bool {
    *failure = std::ptr::null_mut();
    let Some(observer) = (*context.cast::<Weak<HardwareRendererObserver>>()).upgrade() else { return false; };
    match observer.notify_data_available() {
        Ok(keep) => keep,
        Err(error) => { *failure = error.into_owned_handle(); false }
    }
}
// ABI-INTEROP: HardwareRendererObserver::notify
unsafe extern "C" fn pend_failure(owned: *mut c_void) {
    let failure = CallbackFailure::from_owned_handle(owned);
    let original = failure.uncaught().unwrap_or_else(|| {
        // Preserve the unavailable producer carrier, never guess a Throwable layout/class.
        // ABI-INTEROP: Thread::HandleUncaughtExceptions
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<CallbackFailure>()));
        }
        native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(failure.clone())).cast(),
                destroy: Some(release), describe: None }, thread_death: false, print_stack: None,
            readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        }
    });
    native_thread_client::pend_original_exception(original);
}
extern "C" {
    fn native_hwui_observer_create(callback: *const NativeObserverReference, wait: bool) -> *mut c_void;
    fn native_hwui_observer_release(observer: *mut c_void);
    fn native_hwui_observer_get_next_buffer(observer: *mut c_void, data: *mut i64, length: usize) -> i32;
}
