// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/BinderInternal.java
//   Copyright (C) 2008 The Android Open Source Project

//! Original BinderInternal class state, embedded once in the shared Framework image.
//! Mature BpBinder tracking remains in libbinder; no copy is linked into system_server.
use std::{ffi::c_void, io, ptr, sync::{Arc, Mutex, Once}};
use std::sync::atomic::{AtomicI32, Ordering};
use native_application_abi::{SharedReference, SourceBinding};
use native_binder_constructor_abi::ProxyLimitListener;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher};

extern "C" {
    fn native_binder_internal_proxy_counts(context: *mut c_void,
        append: unsafe extern "C" fn(*mut c_void, i32, i32)) -> i32;
    fn native_binder_internal_proxy_limit_callback(callback: unsafe extern "C" fn(i32)) -> i32;
    fn native_binder_internal_proxy_watermarks(high: i32, low: i32) -> i32;
    fn native_binder_internal_proxy_count_enabled(enabled: bool) -> i32;
}

/// Original nGetBinderProxyPerUidCounts, in SparseIntArray's signed UID order.
/// Reads the existing tracking state once; it does not enable tracking or filter UidRecords.
/// The original AMS consumer decides which returned UIDs have live UidRecords.
pub fn binder_proxy_per_uid_counts() -> io::Result<Vec<(i32, i32)>> {
    initialize_proxy_callback()?;
    unsafe extern "C" fn append(context: *mut c_void, uid: i32, count: i32) {
        let counts = &mut *context.cast::<Vec<(i32, i32)>>();
        counts.push((uid, count));
    }
    let mut counts: Vec<(i32, i32)> = Vec::new();
    let status = unsafe { native_binder_internal_proxy_counts(
        (&mut counts as *mut Vec<(i32, i32)>).cast(), append) };
    binder_status(status)?;
    // Native tracking uses an unordered map. Original JNI SparseIntArray.put restores
    // signed-key order; copying the C++ iteration order would change the observation.
    counts.sort_unstable_by_key(|entry| entry.0);
    Ok(counts)
}

/// Original BinderInternal listener; receives the actual BpBinder UID on its supplied Handler.
pub trait BinderProxyLimitListener: Send + Sync {
    /// Runs on that same Handler's Looper, with failures returned to its original Runtime.
    fn on_limit_reached(&self, uid: i32) -> Result<(), CallbackFailure>;

    /// An SDK listener's source lease for the accepted Handler runnable.
    fn application_source(&self) -> Result<Option<SharedReference>, CallbackFailure> { Ok(None) }
}

// Original static sBinderProxyLimitListenerDelegate. Replacing/clearing the listener changes
// queued Runnables' live field read; it must not snapshot the old listener into each event.
struct Delegate {
    listener: Option<Arc<dyn BinderProxyLimitListener>>,
    handler: Option<Handler>,
}
static DELEGATE: Mutex<Delegate> = Mutex::new(Delegate { listener: None, handler: None });
static CALLBACK_INIT: Once = Once::new();
static CALLBACK_STATUS: AtomicI32 = AtomicI32::new(0);

struct LimitRunnable;
impl TypedEventDispatcher<i32> for LimitRunnable {
    fn dispatch(&self, _: i32) { unreachable!("BinderInternal uses fallible dispatch"); }
    fn try_dispatch(&self, uid: i32) -> Result<(), CallbackFailure> {
        let listener = DELEGATE.lock().unwrap_or_else(|error| error.into_inner())
            .listener.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        listener.on_limit_reached(uid)
    }
}

// ABI-INTEROP: android_os_BinderInternal_proxyLimitcallback
unsafe extern "C" fn proxy_limit_from_native(uid: i32) {
    let state = DELEGATE.lock().unwrap_or_else(|error| error.into_inner());
    let Some(listener) = state.listener.as_ref() else { return; };
    // The original delegate holds its monitor through post and ignores false on rejection.
    // The resident Runnable dispatcher stays in Pending until recycle, even after uid.take.
    let handler = state.handler.as_ref().expect("setListener supplies the same nonnull Handler");
    let dispatcher = handler.typed(Arc::new(LimitRunnable));
    let options = MessageOptions {
        // Original Handler.post creates one fresh Runnable callback identity.
        callback_token: Some(native_handler_runtime::CallbackToken::new()),
        ..MessageOptions::default()
    };
    let result = match listener.application_source() {
        Ok(Some(source)) => dispatcher.send_delayed_with_source(uid, 0, options, source.as_reference()),
        Ok(None) => dispatcher.send(uid, options),
        Err(error) => Err(HandlerError::CallbackFailed(error)),
    };
    drop(state);
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => {},
        Err(HandlerError::CallbackFailed(error)) =>
            native_binder_death::report_proxy_limit_callback_failure(error),
        Err(error) => native_binder_death::report_proxy_limit_callback_failure(
            CallbackFailure::new(error)),
    }
}

fn initialize_proxy_callback() -> io::Result<()> {
    CALLBACK_INIT.call_once(|| {
        CALLBACK_STATUS.store(unsafe {
            native_binder_internal_proxy_limit_callback(proxy_limit_from_native)
        }, Ordering::Release);
    });
    binder_status(CALLBACK_STATUS.load(Ordering::Acquire))
}

fn binder_status(status: i32) -> io::Result<()> {
    if status == 0 { Ok(()) }
    else { Err(io::Error::from_raw_os_error(status.saturating_abs())) }
}

/// Original BinderInternal.nSetBinderProxyCountWatermarks over the same BpBinder tracking map.
pub fn set_binder_proxy_count_watermarks(high: i32, low: i32) -> io::Result<()> {
    initialize_proxy_callback()?;
    binder_status(unsafe { native_binder_internal_proxy_watermarks(high, low) })
}

/// Original BinderInternal.nSetBinderProxyCountEnabled; does not rebuild or clear tracking.
pub fn set_binder_proxy_count_enabled(enabled: bool) -> io::Result<()> {
    initialize_proxy_callback()?;
    binder_status(unsafe { native_binder_internal_proxy_count_enabled(enabled) })
}

/// Sets the original static delegate fields with the caller's actual same Handler identity.
pub fn set_binder_proxy_count_callback(listener: Arc<dyn BinderProxyLimitListener>,
    handler: &Handler) -> io::Result<()> {
    initialize_proxy_callback()?;
    set_listener(Some(listener), Some(handler.clone()));
    Ok(())
}

/// Original clearBinderProxyCountCallback; already queued Runnables still read the live slot.
pub fn clear_binder_proxy_count_callback() {
    set_listener(None, None);
}

fn set_listener(listener: Option<Arc<dyn BinderProxyLimitListener>>, handler: Option<Handler>) {
    let retired = {
        let mut state = DELEGATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut *state, Delegate { listener, handler })
    };
    drop(retired);
}

struct SdkListener {
    // Field order preserves the code lease through the foreign listener's drop.
    object: SharedReference,
    invoke: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    source: SourceBinding,
}

impl BinderProxyLimitListener for SdkListener {
    fn application_source(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        self.source.rooted_shared().map(Some).ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::BrokenPipe, "Binder proxy limit listener Application retired")))
    }

    fn on_limit_reached(&self, uid: i32) -> Result<(), CallbackFailure> {
        // The queued Runnable reads the live listener. A replacement listener
        // needs its own current source through callback and failure return.
        let _source = self.application_source()?;
        let failure = unsafe { (self.invoke)(self.object.as_reference().as_ptr(), uid) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

fn sdk_result(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// App binding to the original libbinder count flag.
// API: M:com.android.internal.os.BinderInternal#nSetBinderProxyCountEnabled(boolean)
#[no_mangle]
pub extern "C" fn native_binder_internal_sdk_set_proxy_count_enabled(enabled: bool) -> *mut c_void {
    sdk_result(set_binder_proxy_count_enabled(enabled).map_err(CallbackFailure::new))
}

/// App binding to the original high and low watermarks.
// API: M:com.android.internal.os.BinderInternal#nSetBinderProxyCountWatermarks(int,int)
#[no_mangle]
pub extern "C" fn native_binder_internal_sdk_set_proxy_count_watermarks(high: i32, low: i32) -> *mut c_void {
    sdk_result(set_binder_proxy_count_watermarks(high, low).map_err(CallbackFailure::new))
}

/// Installs the original listener into the same process BinderInternal delegate.
/// # Safety
/// Nonnull listener and source are the paired, borrowed SDK metadata; nonnull
/// handler transfers one owned handle from the original shared Handler owner.
// API: M:com.android.internal.os.BinderInternal#setBinderProxyCountCallback(com.android.internal.os.BinderInternal.BinderProxyLimitListener,android.os.Handler)
#[no_mangle]
pub unsafe extern "C" fn native_binder_internal_sdk_set_proxy_count_callback(
    listener: *const ProxyLimitListener, source: *const SourceBinding,
    handler: *const c_void) -> *mut c_void {
    sdk_result((|| {
        if handler.is_null() {
            return Err(native_throwable_sdk::null_pointer_message(Some(&
                "Must provide NonNull Handler to setBinderProxyCountCallback when setting BinderProxyLimitListener"
                    .encode_utf16().collect::<Vec<_>>())));
        }
        let handler = Handler::from_owned_native_handle(handler);
        let mut installed: Option<Arc<dyn BinderProxyLimitListener>> = None;
        if let Some(listener) = listener.as_ref() {
            let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if listener.object.as_reference().as_ptr().is_null() || source.reference().as_ptr().is_null() {
                return Err(native_throwable_sdk::null_pointer_failure());
            }
            installed = Some(Arc::new(SdkListener {
                object: listener.object.clone(), invoke: listener.on_limit_reached, source: source.clone(),
            }));
        }
        initialize_proxy_callback().map_err(CallbackFailure::new)?;
        set_listener(installed, Some(handler));
        Ok(())
    })())
}
