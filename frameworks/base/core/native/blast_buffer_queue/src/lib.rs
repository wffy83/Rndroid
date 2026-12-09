// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BLASTBufferQueue wrapper over the existing libgui queue, not a new queue/pool.
use native_handler_runtime::CallbackFailure;
use crate::native_surface::Surface;
use crate::native_surface_control_client::{SurfaceControl, Transaction};
use std::{ffi::{c_char, c_void}, ptr::NonNull, sync::{Arc, Mutex}};

/// Original TransactionHangCallback; ViewRoot supplies its process-static callback.
pub trait TransactionHangCallback: Send + Sync {
    /// Runs the original hang callback synchronously on its actual attached callback thread.
    fn on_transaction_hang(&self, reason: &[u16]) -> Result<(), CallbackFailure>;
}
/// Original Consumer<Transaction>, receiving the actual owned new libgui Transaction.
pub trait TransactionReadyCallback: Send + Sync {
    /// Consumes the actual owned transaction on the queue's original callback thread.
    fn on_transaction_ready(&self, transaction: Transaction) -> Result<(), CallbackFailure>;
}
#[repr(C)]
struct HangFailure { original: *mut c_void, summary: *const c_char }
#[repr(C)]
struct HangCallback {
    context: *mut c_void,
    invoke: unsafe extern "C" fn(*mut c_void, *const c_char, *mut HangFailure),
    release: unsafe extern "C" fn(*mut c_void),
}
#[repr(C)]
struct SyncCallback {
    context: *mut c_void,
    invoke: unsafe extern "C" fn(*mut c_void, *mut c_void),
    release: unsafe extern "C" fn(*mut c_void),
}
struct NativeQueue {
    pointer: NonNull<c_void>,
    // Native destroy consumes the create strong even if its synchronous callback
    // leaves an exception pending. This bookkeeping is only the Rust final-drop
    // obligation, not another mNativeObject or a second queue authority.
    owns_create_reference: bool,
}
struct NativeQueueLease(NonNull<c_void>);
// libgui owns its original mMutex, producer and consumer.
unsafe impl Send for NativeQueue {}
unsafe impl Sync for NativeQueue {}
impl Drop for NativeQueueLease {
    fn drop(&mut self) { unsafe { native_blast_buffer_queue_release_borrow(self.0.as_ptr()); } }
}
/// One original BLASTBufferQueue object, including its mutable mNativeObject.
/// Root and renderer aliases refer to this same field. Explicit destroy releases
/// it without waiting for those object aliases; only an already-started native
/// invocation may keep its original native lease alive until that call returns.
pub struct BLASTBufferQueue(Mutex<Option<NativeQueue>>);
impl crate::native_surface::SurfaceBlastQueue for BLASTBufferQueue {
    unsafe fn with_native_queue(&self,callback:&mut dyn FnMut(*mut c_void)) {
        let native=self.native_lease();
        callback(native.as_ref().map_or(std::ptr::null_mut(),|native|native.0.as_ptr()));
        // Same started-call native strong retires only after mature return.
        drop(native);
    }
}
impl BLASTBufferQueue {
    fn native_lease(&self) -> Option<NativeQueueLease> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map(|queue| {
            // A started native invocation retains its OWN RefBase strong. It
            // never delays the explicit release of the constructor's strong.
            unsafe { native_blast_buffer_queue_retain_borrow(queue.pointer.as_ptr()); }
            NativeQueueLease(queue.pointer)
        })
    }
    /// Original constructor, including the caller's actual updateDestinationFrame flag.
    pub fn new(name: &[u16], update_destination_frame: bool) -> Self {
        let mut encoded = vec![0u8; unsafe {
            native_platform_string_encoded_length(name.as_ptr(), name.len()) } + 1];
        unsafe { native_platform_string_encode(name.as_ptr(), name.len(), encoded.as_mut_ptr().cast()); }
        let queue = unsafe {
            native_blast_buffer_queue_create(encoded.as_ptr().cast(), update_destination_frame) };
        Self(Mutex::new(Some(NativeQueue {
            pointer: NonNull::new(queue).expect("original BLAST native allocation"),
            owns_create_reference: true,
        })))
    }
    /// Original four-argument constructor: create first, then update the same
    /// native queue before the caller publishes its mBlastBufferQueue field.
    pub fn new_with_surface(name: &[u16], surface: &SurfaceControl,
        width: i32, height: i32, format: i32) -> Self {
        let queue = Self::new(name, true);
        queue.update(surface, width, height, format);
        queue
    }
    /// Original createSurface is the false-handle nativeGetSurface overload.
    pub fn create_surface(&self) -> Option<Arc<Surface>> { self.get_surface() }
    /// Original update, with the same SurfaceControl strong object and evaluated dimensions.
    pub fn update(&self, surface: &SurfaceControl, width: i32, height: i32, format: i32) {
        let queue = self.native_lease();
        let surface = surface.native_lease();
        unsafe { native_blast_buffer_queue_update(queue_pointer(&queue),
            surface.as_ref().map_or(std::ptr::null_mut(), |surface| surface.borrowed_native_handle()),
            width, height, format); }
    }
    /// Original isSameSurfaceControl using libgui's real handle identity.
    pub fn is_same_surface_control(&self, surface: &SurfaceControl) -> bool {
        let queue = self.native_lease();
        let surface = surface.native_lease();
        unsafe { native_blast_buffer_queue_is_same_surface_control(
            queue_pointer(&queue), surface.as_ref().map_or(std::ptr::null_mut(),
                |surface| surface.borrowed_native_handle())) }
    }
    /// Original getSurface(false), returning one independently constructed Surface value.
    pub fn get_surface(&self) -> Option<Arc<Surface>> {
        let queue = self.native_lease();
        let mut result: Option<Arc<Surface>> = None;
        unsafe { native_blast_buffer_queue_get_surface(queue_pointer(&queue),
            (&mut result as *mut Option<Arc<Surface>>).cast(), blast_construct_surface); }
        result
    }
    /// Original explicit destroy; existing libgui Surface references may still
    /// retain the native queue, but another Rust object alias does not retain
    /// mNativeObject. No field guard spans libgui destructor/callback release.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        let pointer = {
            let mut field = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            field.as_mut().map_or(std::ptr::null_mut(), |queue| {
                queue.owns_create_reference = false;
                queue.pointer.as_ptr()
            })
        };
        // Do not take a borrow strong here: nativeDestroy's original local sp
        // must be able to run the mature destructor BEFORE this call returns.
        // mNativeObject remains visible throughout its synchronous callbacks.
        unsafe {
            native_blast_buffer_queue_destroy(pointer);
            pending_exception()?;
        }
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Ok(())
    }
    /// Original setTransactionHangCallback. Clearing/replacement is performed only by libgui.
    pub fn set_transaction_hang_callback(&self, callback: Option<Arc<dyn TransactionHangCallback>>) {
        let queue = self.native_lease();
        let callback = callback.map(|callback| HangCallback {
            context: Box::into_raw(Box::new(callback)).cast(),
            invoke: blast_invoke_hang, release: blast_release_hang,
        });
        unsafe { native_blast_buffer_queue_set_transaction_hang_callback(
            queue_pointer(&queue), callback.as_ref().map_or(std::ptr::null(), |callback| callback)); }
    }
    /// Original syncNextTransaction(Consumer): acquireSingleBuffer=true. A rejected request
    /// returns false and releases its temporary callback, without claiming a queued transaction.
    pub fn sync_next_transaction(&self, callback: Arc<dyn TransactionReadyCallback>) -> bool {
        let queue = self.native_lease();
        unsafe { native_blast_buffer_queue_sync_next_transaction(queue_pointer(&queue), SyncCallback {
            context: Box::into_raw(Box::new(callback)).cast(),
            invoke: blast_invoke_sync, release: blast_release_sync,
        }) }
    }
    /// Same actual pending transaction map in libgui. Only the merge JNI
    /// projection clamps a negative frame number to zero.
    pub fn merge_with_next_transaction(&self, transaction: &mut Transaction, frame: i64) {
        let queue = self.native_lease();
        unsafe { native_blast_buffer_queue_merge_with_next_transaction(queue_pointer(&queue),
            transaction.borrowed_native_handle(), frame); }
    }
    /// Original long nativeTransaction overload used by WebViewOverlayProvider.
    /// The actual C++ callback lends its Transaction; this call never adopts,
    /// closes or creates a second Java/Rust Transaction wrapper around it.
    /// # Safety
    /// borrowed_transaction stays live through this synchronous mature merge.
    pub unsafe fn merge_with_next_native_transaction(&self, borrowed_transaction: *mut c_void, frame: i64) {
        let queue = self.native_lease();
        native_blast_buffer_queue_merge_with_next_transaction(queue_pointer(&queue), borrowed_transaction, frame);
    }
    /// Applies the original pending libgui transactions through the given frame.
    pub fn apply_pending_transactions(&self, frame: i64) {
        let queue = self.native_lease();
        unsafe { native_blast_buffer_queue_apply_pending_transactions(queue_pointer(&queue), frame); }
    }
    /// Gathers the original pending transactions into one newly owned Transaction.
    pub fn gather_pending_transactions(&self, frame: i64) -> Transaction {
        let queue = self.native_lease();
        let transaction = unsafe { native_blast_buffer_queue_gather_pending_transactions(queue_pointer(&queue), frame) };
        // Mature libgui always constructs and returns one new Transaction,
        // including the empty pending-map result.
        unsafe { Transaction::from_owned_native_handle(NonNull::new(transaction)
            .expect("original gatherPendingTransactions new Transaction")) }
    }
    /// Clears the same libgui queue's original synchronization transaction.
    pub fn clear_sync_transaction(&self) {
        let queue = self.native_lease();
        unsafe { native_blast_buffer_queue_clear_sync_transaction(queue_pointer(&queue)); }
    }
}
impl Drop for BLASTBufferQueue {
    fn drop(&mut self) {
        // Original finalizer's nativeDestroy, without a new finalizer thread.
        // Explicit destruction has already consumed that same create strong.
        if let Some(queue) = self.0.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut() {
            if queue.owns_create_reference {
                queue.owns_create_reference = false;
                unsafe { native_blast_buffer_queue_destroy(queue.pointer.as_ptr()); }
            }
        }
    }
}
fn queue_pointer(queue: &Option<NativeQueueLease>) -> *mut c_void {
    queue.as_ref().map_or(std::ptr::null_mut(), |queue| queue.0.as_ptr())
}
unsafe fn pending_exception() -> Result<(), CallbackFailure> {
    match native_thread_client::take_pending_original_failure() {
        Ok(Some(failure)) => Err(CallbackFailure::from_uncaught(failure)),
        Ok(None) => Ok(()),
        Err(pending) => Err(CallbackFailure::from_owned_handle(
            crate::native_handler_runtime_owner::CallbackFailure::from_pending_exception(pending)
                .into_owned_runtime_handle())),
    }
}
// ABI-BLAST: android.graphics.BLASTBufferQueue.TransactionHangCallback#onTransactionHang(String)
unsafe extern "C" fn blast_invoke_hang(context: *mut c_void, reason: *const c_char,
    output: *mut HangFailure) {
    // Reuse NewStringUTF's original shared validation/reporting and decoder, not lossy UTF-8.
    let length = native_string_utf_length(reason);
    let mut units = vec![0u16; length];
    let count = native_platform_string_decode(reason, units.as_mut_ptr());
    units.truncate(count);
    let failure = match (*context.cast::<Arc<dyn TransactionHangCallback>>()).on_transaction_hang(&units) {
        Ok(()) => HangFailure { original: std::ptr::null_mut(), summary: std::ptr::null() },
        Err(error) => {
            // Original GetStackTraceOrSummary tries the real printer, clears only a secondary
            // printing failure, then describes the SAME original exception. Both its owned
            // error and expanded diagnostic remain live through the immediate native fatal.
            let summary = crate::native_jni_help::get_stack_trace_or_summary_utf8(&error).into_boxed_slice();
            HangFailure { original: error.into_owned_handle(),
                summary: Box::into_raw(summary).cast::<u8>().cast() }
        }
    };
    output.write(failure);
}
// The only constructor callback is synchronous inside this same getSurface(false) invocation;
// it is not an exported Surface factory or an independently callable private constructor.
// ABI-BLAST: android.graphics.BLASTBufferQueue#getSurface(false):construct
unsafe extern "C" fn blast_construct_surface(context: *mut c_void, window: *mut c_void) -> bool {
    match Surface::from_native_window_before_acquire(
        NonNull::new(window).expect("original BLAST native Surface")) {
        Ok(surface) => {
            *context.cast::<Option<Arc<Surface>>>() = Some(surface);
            true
        }
        Err(error) => {
            // android_view_Surface_createFromSurface: LOGE_EX of the original exception,
            // clear it and return null; no native strong was transferred on this branch.
            __android_log_write(6, b"Surface\0".as_ptr().cast(),
                b"Could not create instance of Surface from IGraphicBufferProducer.\0".as_ptr().cast());
            let text = crate::native_jni_help::get_stack_trace_or_summary_utf8(&error);
            __android_log_write(6, b"Surface\0".as_ptr().cast(), text.as_ptr().cast());
            drop(error);
            false
        }
    }
}
// ABI-BLAST: android.graphics.BLASTBufferQueue.TransactionHangCallback#release
unsafe extern "C" fn blast_release_hang(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<dyn TransactionHangCallback>>()));
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#syncNextTransaction(Consumer)
unsafe extern "C" fn blast_invoke_sync(context: *mut c_void, transaction: *mut c_void) {
    let transaction = Transaction::from_owned_native_handle(
        NonNull::new(transaction).expect("original sync Transaction"));
    if let Err(error) = (*context.cast::<Arc<dyn TransactionReadyCallback>>())
        .on_transaction_ready(transaction) {
        // JNI leaves this error pending on the actual attached callback thread; it does not
        // raise at nativePollOnce, post to a Handler, or fabricate an exception from a string.
        let failure = error.uncaught().unwrap_or_else(|| unknown_uncaught(error));
        native_thread_client::pend_original_exception(failure);
    }
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#syncNextTransaction(Consumer):release
unsafe extern "C" fn blast_release_sync(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<dyn TransactionReadyCallback>>()));
}
fn unknown_uncaught(error: CallbackFailure) -> native_thread_abi::UncaughtFailure {
    native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(blast_release_unknown_failure),
            describe: Some(blast_describe_unknown_failure) },
        thread_death: false, print_stack: Some(blast_print_unknown_failure),
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
    }
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#syncNextTransaction(Consumer):failure-release
unsafe extern "C" fn blast_release_unknown_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CallbackFailure>()));
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#syncNextTransaction(Consumer):failure-describe
unsafe extern "C" fn blast_describe_unknown_failure(context: *const c_void, output: *mut c_void,
    emit: native_thread_abi::Text) {
    let text = (*context.cast::<CallbackFailure>()).to_string();
    emit(output, text.as_ptr(), text.len());
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#syncNextTransaction(Consumer):failure-print
unsafe extern "C" fn blast_print_unknown_failure(_: *const c_void,
    _: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_thread_abi::OutputResult {
    // An opaque producer retains its original error, but supplies no Throwable stack/class.
    native_thread_abi::OutputResult::FormatCode(
        native_throwable_print_abi::FormatCode::UnsupportedReadout)
}
extern "C" {
    fn native_blast_buffer_queue_create(name: *const c_char, update: bool) -> *mut c_void;
    fn native_blast_buffer_queue_destroy(queue: *mut c_void);
    fn native_blast_buffer_queue_retain_borrow(queue: *mut c_void);
    fn native_blast_buffer_queue_release_borrow(queue: *mut c_void);
    fn native_blast_buffer_queue_update(queue: *mut c_void, surface: *mut c_void,
        width: i32, height: i32, format: i32);
    fn native_blast_buffer_queue_is_same_surface_control(queue: *mut c_void, surface: *mut c_void) -> bool;
    fn native_blast_buffer_queue_get_surface(queue: *mut c_void, context: *mut c_void,
        construct: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool);
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, message: *const std::ffi::c_char) -> i32;
    fn native_blast_buffer_queue_sync_next_transaction(queue: *mut c_void, callback: SyncCallback) -> bool;
    fn native_blast_buffer_queue_merge_with_next_transaction(queue: *mut c_void, transaction: *mut c_void, frame: i64);
    fn native_blast_buffer_queue_apply_pending_transactions(queue: *mut c_void, frame: i64);
    fn native_blast_buffer_queue_gather_pending_transactions(queue: *mut c_void, frame: i64) -> *mut c_void;
    fn native_blast_buffer_queue_clear_sync_transaction(queue: *mut c_void);
    fn native_blast_buffer_queue_set_transaction_hang_callback(queue: *mut c_void, callback: *const HangCallback);
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}
