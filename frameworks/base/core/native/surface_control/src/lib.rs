// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SurfaceControl display queries over the original shared libgui implementation.
//! These are physical snapshots, NOT DisplayInfo, DMS authority, or a display-state fallback.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_build_time;

use crate::native_floating_decimal as native_float_client;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_surface_control_client;
#[cfg(not(native_framework_libcore))]
extern crate native_device_product_info;
#[cfg(not(native_framework_libcore))]
extern crate native_display_mode;
#[cfg(not(native_framework_libcore))]
extern crate native_hardware_buffer;
#[cfg(not(native_framework_libcore))]
extern crate native_input_window_handle;
#[cfg(not(native_framework_libcore))]
extern crate native_jni_help;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_surface_control_range;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::{AIBinder, AsNative};
use binder::SpIBinder;
use native_color_space_client::NamedColorSpace;
use crate::native_overlay_properties::OverlayProperties;
use crate::native_device_product_info::{DeviceProductInfo, ManufactureDate};
use crate::native_display_mode::hdr::HdrCapabilities;
use crate::native_surface_session_client::{SurfaceSession, SurfaceSessionClient};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use native_handler_runtime::CallbackFailure;
mod jank_listener;
pub use jank_listener::{JankData, JankListener};
use crate::native_rect::Rect;
use native_core_libart::native_close_guard as guard;
use native_monitor_client::Monitor;
use crate::native_input_window_handle::{InputWindowHandle, NativeInputWindowInfo};
use crate::native_surface_control_reparent_state::{ReparentedSurfaceReference, ReparentedSurfaces};
mod out_of_resources;
#[cfg(target_os = "android")]
pub mod capture_layers;
pub mod sdk_transaction;
mod depth_transaction;
mod depth_sdk;
pub mod registry;

/// Original TransactionCommittedListener, invoked on libgui's callback thread.
/// The supplied concrete enclosing object/code is retained until native return
/// and its original listener release, not moved to a new executor or queue.
pub trait TransactionCommittedListener: Send + Sync {
    /// Invokes this same listener at its original libgui transaction-commit callback.
    ///
    /// # Safety
    /// The caller must hold the listener and all its original source leases through
    /// invocation and failure handling, on the original callback thread with its
    /// required Native Thread peer attached. No storage guard may cross the call.
    unsafe fn on_transaction_committed(&self) -> Result<(), CallbackFailure>;
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure>;
}
struct CommittedLease {
    listener: Arc<dyn TransactionCommittedListener>,
    _roots: Vec<native_application_abi::SourceLease>,
}
#[repr(C)]
struct NativeCommittedFailure { original: *mut c_void, summary: *const std::ffi::c_char }
#[repr(C)]
struct NativeCommittedReference {
    context: *mut c_void,
    invoke: unsafe extern "C" fn(*mut c_void, *mut NativeCommittedFailure),
    release: unsafe extern "C" fn(*mut c_void),
}
// ABI-INTEROP: nativeAddTransactionCommittedListener
unsafe extern "C" fn invoke_committed(context: *mut c_void, output: *mut NativeCommittedFailure) {
    let lease = &*context.cast::<CommittedLease>();
    let failure = match lease.listener.on_transaction_committed() {
        Ok(()) => NativeCommittedFailure { original: std::ptr::null_mut(), summary: std::ptr::null() },
        Err(error) => {
            // DieIfException is the immediate native boundary. This lease and
            // same original failure remain live through shared printing/fatal.
            let summary = crate::native_jni_help::get_stack_trace_or_summary_utf8(&error).into_boxed_slice();
            NativeCommittedFailure { original: error.into_owned_handle(),
                summary: Box::into_raw(summary).cast::<u8>().cast() }
        },
    };
    output.write(failure);
}
// ABI-INTEROP: TransactionCommittedListenerWrapper
unsafe extern "C" fn release_committed(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CommittedLease>()));
}
extern "C" {
    // ABI-INTEROP: original SurfaceControl nativeGetGpuContextPriority.
    fn native_surface_control_get_gpu_context_priority() -> i32;
    fn native_surface_control_transaction_add_committed_listener(transaction: *mut c_void,
        callback: NativeCommittedReference);
}

/// Original SurfaceFlinger GPU priority query through the same libgui client.
// API: M:android.view.SurfaceControl#getGPUContextPriority()
#[no_mangle]
pub extern "C" fn native_surface_control_sdk_get_gpu_context_priority() -> i32 {
    unsafe { native_surface_control_get_gpu_context_priority() }
}

const HIDDEN: i32 = 0x0000_0004;
const OPAQUE: i32 = 0x0000_0400;
const NO_COLOR_FILL: i32 = 0x0000_4000;
const FX_SURFACE_MASK: i32 = 0x000f_0000;
const FX_SURFACE_EFFECT: i32 = 0x0002_0000;
const FX_SURFACE_BLAST: i32 = 0x0004_0000;
const FX_SURFACE_CONTAINER: i32 = 0x0008_0000;
const PIXEL_FORMAT_OPAQUE: i32 = -1;

// Original SurfaceControl.sDebugUsageAfterRelease; this field remains in Frame.
static DEBUG_USAGE_AFTER_RELEASE: AtomicBool = AtomicBool::new(false);
/// Original setter gates on Build before mutating the shared class field.
pub fn set_debug_usage_after_release(debug: bool) -> Result<(), CallbackFailure> {
    if !native_build_time::is_debuggable().map_err(CallbackFailure::new)? { return Ok(()); }
    DEBUG_USAGE_AFTER_RELEASE.store(debug, Ordering::Relaxed);
    Ok(())
}
/// Original SurfaceControl static setter; no APK copy of Build or this flag.
// API: M:android.view.SurfaceControl#setDebugUsageAfterRelease(boolean)
#[no_mangle]
pub extern "C" fn native_surface_control_sdk_set_debug_usage_after_release(debug: bool) -> *mut c_void {
    set_debug_usage_after_release(debug).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Surface rotation to producer transform, including its diagnostic
/// for an unknown rotation. This is not a display-orientation authority.
pub fn rotation_to_buffer_transform(rotation: i32) -> i32 {
    match rotation {
        0 => 0, 1 => 4, 2 => 3, 3 => 7,
        _ => {
            crate::native_log_output::error(crate::native_log_output::MAIN, "SurfaceControl",
                &format!("Trying to convert unknown rotation={rotation}"));
            0
        },
    }
}

/// The one native `SurfaceControl` strong reference returned by the original libgui client.
/// DisplayArea and DisplayContent retain this same object in their layer hierarchy.
pub struct SurfaceControl {
    object_hash:AtomicI32,
    same_object: Weak<SurfaceControl>,
    monitor: Monitor,
    native: Mutex<Option<Arc<NativeControl>>>,
    native_handle: AtomicUsize,
    close_guard: guard::CloseGuard,
    name: Mutex<Option<Vec<u16>>>,
    width: AtomicI32,
    height: AtomicI32,
    _callsite: Mutex<String>,
    release_stack: Mutex<Option<native_throwable_sdk::Throwable>>,
}

struct NativeControl(NonNull<c_void>);
// The original libgui SurfaceControl is thread-safe. This inner Arc owns exactly one
// create strong; transient loans mirror native call retention, not another Android object.
unsafe impl Send for NativeControl {}
unsafe impl Sync for NativeControl {}
impl Drop for NativeControl {
    fn drop(&mut self) { unsafe { native_surface_control_release_created(self.0.as_ptr()); } }
}
/// Synchronous same-object native strong loan. No field Mutex spans native code/callbacks,
/// and concurrent explicit release cannot invalidate the native pointer during this loan.
pub struct SurfaceControlNativeLease(Arc<NativeControl>);
impl SurfaceControlNativeLease {
    /// Borrows the libgui pointer only while this original create-lease loan stays live.
    pub fn borrowed_native_handle(&self) -> *mut c_void { self.0.0.as_ptr() }
}
impl crate::native_input_window_handle::InputWindowCropSurface for SurfaceControl {
    fn with_native_surface(&self, visitor: &mut dyn FnMut(*mut std::ffi::c_void)) {
        let lease = self.native_lease();
        visitor(lease.as_ref().map_or(std::ptr::null_mut(), |lease| lease.borrowed_native_handle()));
    }
}

impl SurfaceControl {
    /// Original post-receipt CloseGuard callsite update on this same wrapper.
    pub fn set_unreleased_warning_call_site(&self, callsite: &str) -> Result<(), CallbackFailure> {
        if !self.is_valid() { return Ok(()); }
        if let Err(code) = self.close_guard.open_literal(
            guard::Closer::SurfaceControlRelease, Some(callsite),
        ) {
            return Err(if code == -12 { native_throwable_sdk::out_of_memory_failure() }
                else { CallbackFailure::new(std::io::Error::from_raw_os_error(-code)) });
        }
        *self._callsite.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = callsite.to_owned();
        Ok(())
    }
    /// Original empty SurfaceControl() output object used by ViewRoot field
    /// initialization. It has its own unopened CloseGuard and null native/name
    /// fields; no layer, composer client or dummy native control is created.
    pub fn new_uninitialized() -> Arc<Self> {
        let close_guard = guard::CloseGuard::get();
        Arc::new_cyclic(|same_object| Self {
            object_hash:AtomicI32::new(0),
            same_object: same_object.clone(), monitor: Monitor::new(),
            native: Mutex::new(None), native_handle: AtomicUsize::new(0), close_guard,
            name: Mutex::new(None), width: AtomicI32::new(0), height: AtomicI32::new(0),
            _callsite: Mutex::new(String::new()),
            release_stack: Mutex::new(None),
        })
    }

    /// Original SurfaceControl(other, callsite) constructor. The Framework object,
    /// CloseGuard and mature libgui SurfaceControl allocation are new, while the
    /// underlying layer is shared. Copying a released source remains invalid.
    pub fn copy_of(other: &Self, callsite: &str) -> Result<Arc<Self>, CallbackFailure> {
        let copy = Self::new_uninitialized();
        let name = other.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        *copy.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = name;
        copy.width.store(other.width.load(Ordering::Relaxed), Ordering::Relaxed);
        copy.height.store(other.height.load(Ordering::Relaxed), Ordering::Relaxed);
        // Original mLocalOwnerView remains null for InsetsControl leashes: no
        // SurfaceView producer has assigned that separate member on this path.
        let source = other.native_lease();
        let native = NonNull::new(unsafe { native_surface_control_copy_from_surface_control(
            source.as_ref().map_or(std::ptr::null_mut(), SurfaceControlNativeLease::borrowed_native_handle)) })
            .map(|pointer| Arc::new(NativeControl(pointer)));
        drop(source);
        *copy.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = native;
        let native = copy.native_lease();
        let handle = native.as_ref().map_or(0, |native| unsafe {
            native_surface_control_get_layer_handle(native.borrowed_native_handle()) });
        copy.native_handle.store(handle, Ordering::Relaxed);
        drop(native);
        copy.assign_release_stack()?;
        if copy.is_valid() {
            if let Err(code) = copy.close_guard.open_literal(
                guard::Closer::SurfaceControlRelease, Some(callsite),
            ) {
                return Err(if code == -12 { native_throwable_sdk::out_of_memory_failure() }
                    else { CallbackFailure::new(std::io::Error::from_raw_os_error(-code)) });
            }
            *copy._callsite.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = callsite.to_owned();
            registry::add(&copy)?;
        }
        Ok(copy)
    }

    /// Original copyFrom mutates this existing output wrapper. Its layer copy is
    /// obtained before assignNativeObject releases this wrapper's old allocation.
    pub fn copy_from(&self, other: &Self, callsite: &str) -> Result<(), CallbackFailure> {
        let name = other.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let previous = std::mem::replace(&mut *self.name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), name);
        drop(previous);
        self.width.store(other.width.load(Ordering::Relaxed), Ordering::Relaxed);
        self.height.store(other.height.load(Ordering::Relaxed), Ordering::Relaxed);
        // The reached WSC buffer has no SurfaceView mLocalOwnerView producer.
        let source = other.native_lease();
        let native = NonNull::new(unsafe { native_surface_control_copy_from_surface_control(
            source.as_ref().map_or(std::ptr::null_mut(), SurfaceControlNativeLease::borrowed_native_handle)) })
            .map(|pointer| Arc::new(NativeControl(pointer)));
        drop(source);
        if self.is_valid() { self.release()?; }
        let previous = std::mem::replace(&mut *self.native.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), native);
        drop(previous);
        let native = self.native_lease();
        let handle = native.as_ref().map_or(0, |native| unsafe {
            native_surface_control_get_layer_handle(native.borrowed_native_handle()) });
        self.native_handle.store(handle, Ordering::Relaxed);
        drop(native);
        self.assign_release_stack()?;
        if self.is_valid() {
            if let Err(code) = self.close_guard.open_literal(
                guard::Closer::SurfaceControlRelease, Some(callsite),
            ) {
                return Err(if code == -12 { native_throwable_sdk::out_of_memory_failure() }
                    else { CallbackFailure::new(std::io::Error::from_raw_os_error(-code)) });
            }
            *self._callsite.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = callsite.to_owned();
            registry::add(self)?;
        }
        Ok(())
    }

    /// Retains this exact wrapper, including its explicit-release state. This
    /// is not SurfaceControl(other): no native object or Java identity is copied.
    pub fn retain_same_object(&self) -> Arc<Self> {
        self.same_object.upgrade().expect("same live SurfaceControl wrapper")
    }
    /// Original mNativeObject value projection, with a temporary native strong loan rather
    /// than a pointer which could outlive explicit release. None is the actual released zero.
    pub fn native_lease(&self) -> Option<SurfaceControlNativeLease> {
        self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().map(SurfaceControlNativeLease)
    }

    /// Original isValid tests mNativeObject != 0, not libgui's isValid/remote state.
    pub fn is_valid(&self) -> bool {
        self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    /// Original setTransformHint has no Java checkNotReleased. The native
    /// null branch remains a no-op; an active call borrows the same strong.
    pub fn set_transform_hint(&self, hint: i32) {
        let native = self.native_lease();
        unsafe { native_surface_control_set_transform_hint(native.as_ref()
            .map_or(std::ptr::null_mut(), SurfaceControlNativeLease::borrowed_native_handle), hint); }
    }
    /// Original isSameSurface compares the live mNativeHandle integers without
    /// checkNotReleased; two released or uninitialized objects therefore match.
    pub fn is_same_surface(&self, other: &Self) -> bool {
        other.native_handle.load(Ordering::Relaxed) == self.native_handle.load(Ordering::Relaxed)
    }

    /// Original Object identity hash of this Framework wrapper, not its layer.
    /// The construction allocation remains the identity after native release
    /// and distinct copy-constructor wrappers retain independent identities.
    pub fn identity_hash_code(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }

    fn checked_native_lease(&self) -> Result<SurfaceControlNativeLease, CallbackFailure> {
        self.native_lease().ok_or_else(|| {
            let stack = self.release_stack.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let mut object: Vec<u16> = "Surface(name=".to_utf16_vec();
            let name = self.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match name { Some(name) => object.extend(name), None => object.extend("null".encode_utf16()) }
            object.extend(format!(")/@0x{:x}", self.identity_hash_code() as u32).encode_utf16());
            match stack {
                Some(stack) => {
                    let mut message: Vec<u16> = "Invalid usage after release of ".to_utf16_vec();
                    message.extend(object);
                    native_throwable_sdk::illegal_state_message_cause(Some(&message), stack.into_cause())
                },
                None => {
                    let mut message: Vec<u16> = "mNativeObject of ".to_utf16_vec();
                    message.extend(object);
                    message.extend(" is null. Have you called release() already?".encode_utf16());
                    native_throwable_sdk::null_pointer_message(Some(&message))
                },
            }
        })
    }

    fn assign_release_stack(&self) -> Result<(), CallbackFailure> {
        let stack = if DEBUG_USAGE_AFTER_RELEASE.load(Ordering::Relaxed) && !self.is_valid() {
            Some(native_throwable_sdk::throwable_message(Some(
                &"Assigned invalid nativeObject".to_utf16_vec()))?)
        } else { None };
        let retired = std::mem::replace(&mut *self.release_stack.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), stack);
        drop(retired);
        Ok(())
    }

    /// Explicit original release acts on this object, so every Arc alias becomes invalid.
    /// In-flight native calls retain only their own temporary loan. The same native create
    /// strong is freed once, without holding the field guard during libgui destruction.
    pub fn release(&self) -> Result<(), CallbackFailure> {
        let native = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if native.is_some() {
            drop(native);
            self.native_handle.store(0, Ordering::Relaxed);
            if DEBUG_USAGE_AFTER_RELEASE.load(Ordering::Relaxed) {
                let stack = native_throwable_sdk::throwable_message(Some(
                    &"Released".to_utf16_vec()))?;
                let retired = self.release_stack.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(stack);
                drop(retired);
            }
            self.close_guard.close();
            // Original mChoreographer starts null and no admitted getter creates it here.
            registry::remove(self);
        }
        Ok(())
    }

    /// Framework's debugging name retained on the same object as its native handle.
    pub fn name(&self) -> Option<String> {
        self.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|value| String::from_utf16_lossy(value))
    }

    /// Original getWidth: the wrapper's recorded creation/Parcel width, even
    /// after release. This is not a layer bounds or native-buffer query.
    pub fn width(&self) -> i32 {
        let _lock = self.monitor.enter();
        self.width.load(Ordering::Relaxed)
    }
    /// Original getHeight, with the same wrapper-field semantics as getWidth.
    pub fn height(&self) -> i32 {
        let _lock = self.monitor.enter();
        self.height.load(Ordering::Relaxed)
    }

    /// Original toString, retaining raw UTF16 name units for Framework logging.
    /// All aliases share this original object's lazy identity hash after release.
    pub fn description_utf16(&self) -> Vec<u16> {
        let mut result: Vec<u16> = "Surface(name=".to_utf16_vec();
        let name = self.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match name {
            Some(name) => result.extend(name),
            None => result.extend("null".encode_utf16()),
        }
        result.extend(")/@0x".encode_utf16());
        result.extend(format!("{:x}", self.identity_hash_code() as u32).encode_utf16());
        result
    }

    /// Original public readFromParcel mutates this same output object. Name and
    /// dimensions commit before the native read/assignment, including a failed
    /// libgui read which originally yields a null native object without throwing.
    pub fn read_from_parcel(&self, parcel: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<(), CallbackFailure> {
        let parcel = parcel.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"source must not be null".to_utf16_vec())))?;
        let name = native_binder_death::proxy::read_string8_utf16(parcel);
        let previous = std::mem::replace(&mut *self.name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), name);
        drop(previous);
        self.width.store(native_binder_death::proxy::read_int(parcel), Ordering::Relaxed);
        self.height.store(native_binder_death::proxy::read_int(parcel), Ordering::Relaxed);
        let native = if native_binder_death::proxy::read_int(parcel) != 0 {
            NonNull::new(unsafe { native_surface_control_read_from_parcel(
                parcel.as_native().cast_mut().cast()) }).map(|pointer| Arc::new(NativeControl(pointer)))
        } else { None };
        // assignNativeObject releases the previous original allocation first. It
        // must not run libgui/CloseGuard cleanup under the Rust field mutex.
        self.release()?;
        let previous = std::mem::replace(&mut *self.native.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), native);
        drop(previous);
        let native = self.native_lease();
        let handle = native.as_ref().map_or(0, |native| unsafe {
            native_surface_control_get_layer_handle(native.borrowed_native_handle()) });
        self.native_handle.store(handle, Ordering::Relaxed);
        drop(native);
        self.assign_release_stack()?;
        if self.is_valid() {
            let callsite = "readFromParcel";
            if let Err(code) = self.close_guard.open_literal(
                guard::Closer::SurfaceControlRelease, Some(callsite),
            ) {
                return Err(if code == -12 { native_throwable_sdk::out_of_memory_failure() }
                    else { CallbackFailure::new(std::io::Error::from_raw_os_error(-code)) });
            }
            *self._callsite.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                = callsite.to_owned();
            registry::add(self)?;
        }
        Ok(())
    }

    /// Original public writeToParcel prefix, mature libgui payload and normal-only
    /// PARCELABLE_WRITE_RETURN_VALUE release. Primitive writer failures retain
    /// their original owned Throwable; the native payload write status is ignored
    /// exactly as in the JNI method, not converted into an extra Status failure.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>,
        flags: i32) -> Result<(), CallbackFailure> {
        use native_binder_death::proxy::{write_int, write_string8_utf16};
        let name = self.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        write_string8_utf16(parcel, name.as_deref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        write_int(parcel, self.width.load(Ordering::Relaxed))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        write_int(parcel, self.height.load(Ordering::Relaxed))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let native = self.native_lease();
        write_int(parcel, i32::from(native.is_some()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        unsafe { native_surface_control_write_to_parcel(native.as_ref()
            .map_or(std::ptr::null_mut(), SurfaceControlNativeLease::borrowed_native_handle),
            parcel.as_native_mut().cast()); }
        // The transient loan only roots a synchronous native call, not the
        // returned parcel's Android SurfaceControl or the output-object state.
        drop(native);
        if flags & 1 != 0 { self.release()?; }
        Ok(())
    }
}
impl ReparentedSurfaceReference for SurfaceControl {
    fn object_identity(&self) -> usize { self as *const Self as usize }
    fn reparent_monitor(&self) -> &Monitor { &self.monitor }
}
impl Drop for SurfaceControl {
    fn drop(&mut self) {
        // Original finalize warns; it does NOT call release(). The native allocation's
        // separate cleanup is owned by NativeControl's final strong, after this prefix.
        let failure = self.close_guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if !failure.payload.is_null() {
            let mut message = b"Uncaught exception thrown by finalizer: ".to_vec();
            if let Some(describe) = failure.describe {
                unsafe {
                    let length = describe(failure.payload, std::ptr::null_mut(), 0);
                    let offset = message.len();
                    message.resize(offset + length, 0);
                    describe(failure.payload, message.as_mut_ptr().add(offset), length);
                }
            }
            message.push(0);
            unsafe {
                __android_log_write(6, b"System\0".as_ptr().cast(), message.as_ptr().cast());
                failure.destroy.expect("original CloseGuard failure release")(failure.payload);
            }
            return;
        }
        registry::remove(self);
    }
}

/// Framework Builder validation and native create failure categories for the reached WMS path.
#[derive(Debug)]
pub enum SurfaceCreateError {
    /// Same original constructor Throwable from its resource/CloseGuard prefix.
    Original(CallbackFailure),
    /// The original SurfaceSession was killed before building a surface.
    ReleasedSession,
    /// Builder/constructor rejected a missing or invalid name.
    IllegalArgument(&'static str),
    /// Builder rejected invalid dimensions or buffer size on a nonbuffer layer.
    IllegalState(&'static str),
    /// libgui rejected the parent handle (NAME_NOT_FOUND).
    ParentNotFound,
    /// libgui could not allocate the requested surface; the native status is retained.
    OutOfResources(i32),
}
impl std::fmt::Display for SurfaceCreateError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(error) => std::fmt::Display::fmt(error, out),
            Self::ReleasedSession => out.write_str("SurfaceSession was killed before SurfaceControl creation"),
            Self::IllegalArgument(message) | Self::IllegalState(message) => out.write_str(message),
            Self::ParentNotFound => out.write_str("SurfaceControl parent was not found"),
            Self::OutOfResources(status) => write!(out, "SurfaceControl native allocation failed: {status}"),
        }
    }
}
impl std::error::Error for SurfaceCreateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(error) => Some(error), _ => None }
    }
}
impl SurfaceCreateError {
    /// Moves a constructor's original failure rather than hiding it in a Native wrapper.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(error) => error,
            Self::IllegalArgument(message) => native_throwable_sdk::illegal_argument_message(
                Some(&message.to_utf16_vec())),
            Self::IllegalState(message) => native_throwable_sdk::illegal_state_message(
                Some(&message.to_utf16_vec())),
            Self::ParentNotFound => native_throwable_sdk::illegal_argument_message(None),
            error => CallbackFailure::new(error),
        }
    }
}

/// The original `SurfaceControl.Builder` for this WMS consumer. It owns a temporary lease on
/// the same per-DisplayContent SurfaceSession rather than substituting the global libgui client.
pub struct SurfaceControlBuilder {
    session: Option<SurfaceSessionClient>,
    flags: i32,
    width: i32,
    height: i32,
    format: i32,
    name: Option<Vec<u16>>,
    parent: Option<Arc<SurfaceControl>>,
    metadata: std::collections::BTreeMap<i32, i32>,
    callsite: String,
}
impl SurfaceControlBuilder {
    /// Constructs the original hidden, unset-size, OPAQUE-format Builder.
    pub fn new(session: &SurfaceSession) -> Result<Self, SurfaceCreateError> {
        let client = session.client().ok_or(SurfaceCreateError::ReleasedSession)?;
        Ok(Self { session: Some(client), flags: HIDDEN, width: 0, height: 0,
            format: PIXEL_FORMAT_OPAQUE, name: None, parent: None,
            metadata: std::collections::BTreeMap::new(),
            callsite: "SurfaceControl.Builder".to_owned() })
    }

    /// Original no-argument Builder delegates to Builder(null). The existing
    /// libgui default client is evaluated at nativeCreate, not a new session.
    pub fn new_without_session() -> Self {
        Self { session: None, flags: HIDDEN, width: 0, height: 0,
            format: PIXEL_FORMAT_OPAQUE, name: None, parent: None,
            metadata: std::collections::BTreeMap::new(),
            callsite: "SurfaceControl.Builder".to_owned() }
    }

    /// Original `Builder.setOpaque` flag update.
    pub fn set_opaque(&mut self, opaque: bool) -> &mut Self {
        if opaque { self.flags |= OPAQUE; } else { self.flags &= !OPAQUE; }
        self
    }

    /// Original InputSink Builder.setHidden(false), preserving every other creation flag.
    pub fn set_hidden(&mut self, hidden: bool) -> &mut Self {
        if hidden { self.flags |= HIDDEN; } else { self.flags &= !HIDDEN; }
        self
    }

    /// Original `Builder.setContainerLayer`, which clears any buffer size first.
    pub fn set_container_layer(&mut self) -> &mut Self {
        self.width = 0;
        self.height = 0;
        self.flags = (self.flags & !FX_SURFACE_MASK) | FX_SURFACE_CONTAINER;
        self
    }

    /// Original Builder.setEffectLayer creates an effect layer with no initial color.
    pub fn set_effect_layer(&mut self) -> &mut Self {
        self.flags |= NO_COLOR_FILL;
        self.set_color_layer()
    }

    /// Original Builder.setColorLayer clears buffer size and selects the effect
    /// type, retaining all existing non-type flags.
    pub fn set_color_layer(&mut self) -> &mut Self {
        self.width = 0;
        self.height = 0;
        self.flags = (self.flags & !FX_SURFACE_MASK) | FX_SURFACE_EFFECT;
        self
    }

    /// Original Builder.setFormat, without a second format validation policy.
    pub fn set_format(&mut self, format: i32) -> &mut Self {
        self.format = format;
        self
    }

    /// Original Builder.setFlags replaces the creation flags as a whole.
    pub fn set_flags(&mut self, flags: i32) -> &mut Self {
        self.flags = flags;
        self
    }

    /// Original Builder.setBLASTLayer changes only the surface-type bits.
    pub fn set_blast_layer(&mut self) -> &mut Self {
        self.flags = (self.flags & !FX_SURFACE_MASK) | FX_SURFACE_BLAST;
        self
    }

    /// Sets the Java Builder's diagnostic callsite before its build call.
    pub fn set_callsite(&mut self, callsite: &str) -> &mut Self {
        self.callsite = callsite.to_owned();
        self
    }

    /// Sets the surface name; a missing name remains an original build-time error.
    pub fn set_name(&mut self, name: &str) -> &mut Self {
        self.set_name_utf16(&name.to_utf16_vec())
    }

    /// Same Builder.setName field, retaining raw Java string units for window titles.
    pub fn set_name_utf16(&mut self, name: &[u16]) -> &mut Self {
        self.name = Some(name.to_vec());
        self
    }

    /// Retains the same native parent `SurfaceControl` until `build` evaluates its handle.
    pub fn set_parent(&mut self, parent: Arc<SurfaceControl>) -> &mut Self {
        self.set_parent_nullable(Some(parent))
    }

    /// Same Builder.setParent field; a null parent is allowed by nativeCreate.
    pub fn set_parent_nullable(&mut self, parent: Option<Arc<SurfaceControl>>) -> &mut Self {
        self.parent = parent;
        self
    }

    /// Task.setInitialSurfaceControlProperties sets METADATA_TASK_ID on its effect layer
    /// before Builder.build passes the metadata to the same libgui createSurfaceChecked call.
    pub fn set_task_id_metadata(&mut self, task_id: i32) -> &mut Self {
        self.set_metadata(3, task_id)
    }

    /// Original sparse integer metadata: replacing a key preserves its one value.
    /// The same build passes the sorted key/value pairs to libgui LayerMetadata.
    pub fn set_metadata(&mut self, key: i32, data: i32) -> &mut Self {
        self.metadata.insert(key, data);
        self
    }

    /// Validates in Builder order, then invokes the same session's libgui createSurfaceChecked.
    pub fn build(&mut self) -> Result<Arc<SurfaceControl>, SurfaceCreateError> {
        if self.width < 0 || self.height < 0 {
            return Err(SurfaceCreateError::IllegalState("width and height must be positive or unset"));
        }
        if (self.width > 0 || self.height > 0)
            && matches!(self.flags & FX_SURFACE_MASK, FX_SURFACE_EFFECT | FX_SURFACE_CONTAINER) {
            return Err(SurfaceCreateError::IllegalState("Only buffer layers can set a valid buffer size."));
        }
        if self.name.is_none() {
            out_of_resources::warn_missing_surface_name().map_err(SurfaceCreateError::Original)?;
        }
        // Builder commits this before calling the SurfaceControl constructor;
        // constructor failures must not leave the Builder in NORMAL surface mode.
        if self.flags & FX_SURFACE_MASK == 0 { self.set_blast_layer(); }
        let name = self.name.as_deref().ok_or(SurfaceCreateError::IllegalArgument("name must not be null"))?;
        // nativeCreate uses ScopedUtfChars, i.e. modified UTF-8, not a Rust UTF-8
        // CString check. U+0000 and unpaired surrogates remain original units.
        let mut encoded = vec![0u8; unsafe {
            native_platform_string_encoded_length(name.as_ptr(), name.len()) } + 1];
        unsafe {
            native_platform_string_encode(name.as_ptr(), name.len(), encoded.as_mut_ptr().cast());
        }
        let parent = self.parent.as_ref().and_then(|surface| surface.native_lease());
        let parent_handle = parent.as_ref().map_or(std::ptr::null_mut(),
            SurfaceControlNativeLease::borrowed_native_handle);
        let mut status = 0;
        let metadata: Vec<NativeMetadataInt> = self.metadata.iter().map(|(&key, &data)|
            NativeMetadataInt { key, data }).collect();
        let mut native_message: Option<Result<Vec<u16>, CallbackFailure>> = None;
        // Original SurfaceControl constructor initializes one CloseGuard before nativeCreate.
        let close_guard = guard::CloseGuard::get();
        let native = unsafe { native_surface_control_create_for_session(
            self.session.as_ref().map_or(std::ptr::null_mut(), SurfaceSessionClient::as_native),
            encoded.as_ptr().cast(), self.width, self.height, self.format,
            self.flags, parent_handle, metadata.as_ptr(), metadata.len(), &mut status,
            receive_native_create_error,
            (&mut native_message as *mut Option<Result<Vec<u16>, CallbackFailure>>).cast()) };
        if status == -2 { return Err(SurfaceCreateError::ParentNotFound); }
        if status != 0 {
            let message = native_message.expect("nativeCreate emits its original statusToString on failure");
            return Err(SurfaceCreateError::Original(match message {
                Ok(message) => out_of_resources::new_message(Some(&message)),
                Err(failure) => failure,
            }));
        }
        let native = NonNull::new(native).ok_or_else(|| SurfaceCreateError::Original(
            out_of_resources::new_message(Some(&
                "Couldn't allocate SurfaceControl native object".to_utf16_vec()))))?;
        let surface = Arc::new_cyclic(|same_object| SurfaceControl {
            object_hash:AtomicI32::new(0),
            same_object: same_object.clone(), monitor: Monitor::new(),
            native: Mutex::new(Some(Arc::new(NativeControl(native)))),
            native_handle: AtomicUsize::new(unsafe { native_surface_control_get_layer_handle(native.as_ptr()) }),
            close_guard, name: Mutex::new(Some(name.to_vec())),
            width: AtomicI32::new(self.width), height: AtomicI32::new(self.height),
            _callsite: Mutex::new(self.callsite.clone()), release_stack: Mutex::new(None) });
        if let Err(code) = surface.close_guard.open_literal(
            guard::Closer::SurfaceControlRelease, Some(&self.callsite),
        ) {
            return Err(SurfaceCreateError::Original(if code == -12 {
                native_throwable_sdk::out_of_memory_failure()
            } else { CallbackFailure::new(std::io::Error::from_raw_os_error(-code)) }));
        }
        registry::add(&surface).map_err(SurfaceCreateError::Original)?;
        Ok(surface)
    }
}

#[repr(C)]
struct NativeMetadataInt {
    key: i32,
    data: i32,
}

// API: M:android.view.SurfaceControl.Builder#build()
// This receiver is the existing nativeCreate result's synchronous message loan.
// The original NewStringUTF codec validates/copies before the C++ local is destroyed.
unsafe extern "C" fn receive_native_create_error(output: *mut c_void,
    message: *const std::ffi::c_char) {
    let length = native_string_utf_length(message);
    let result = if length > i32::MAX as usize {
        Err(native_throwable_sdk::out_of_memory_failure())
    } else {
        let mut units = Vec::new();
        if units.try_reserve_exact(length).is_err() {
            Err(native_throwable_sdk::out_of_memory_failure())
        } else {
            units.resize(length, 0);
            let used = native_platform_string_decode(message, units.as_mut_ptr());
            units.truncate(used);
            Ok(units)
        }
    };
    *output.cast::<Option<Result<Vec<u16>, CallbackFailure>>>() = Some(result);
}

/// Owns the original libgui Transaction, not a second transaction accumulator.
pub struct Transaction(*mut c_void, ReparentedSurfaces);
// Access remains serialized by the containing owner, as with SurfaceControl.Transaction.
unsafe impl Send for Transaction {}
impl Transaction {
    /// Original process-shared mature libgui default apply token, with its owned Binder lease.
    pub fn default_apply_token() -> Option<binder::SpIBinder> {
        extern "C" { fn native_surface_control_transaction_default_apply_token()
            -> *mut binder::unstable_api::AIBinder; }
        unsafe { binder::unstable_api::new_spibinder(native_surface_control_transaction_default_apply_token()) }
    }
    /// Original nativeSetDefaultApplyToken null log/return and same libgui static assignment.
    pub fn set_default_apply_token(token: Option<&binder::SpIBinder>) {
        extern "C" { fn native_surface_control_transaction_set_default_apply_token(
            token: *mut binder::unstable_api::AIBinder); }
        unsafe { native_surface_control_transaction_set_default_apply_token(
            token.map_or(std::ptr::null_mut(), |token| token.as_native() as *mut _)); }
    }
    /// Original listenerInner executes its consumer's same Executor directly.
    /// Source roots are acquired at this actual GlobalRef/publication point.
    pub fn add_transaction_committed_listener(&mut self, listener: Arc<dyn TransactionCommittedListener>)
        -> Result<(), CallbackFailure> {
        let roots = listener.source_roots()?;
        let lease = Box::new(CommittedLease { listener, _roots: roots });
        unsafe { native_surface_control_transaction_add_committed_listener(self.0,
            NativeCommittedReference { context: Box::into_raw(lease).cast(),
                invoke: invoke_committed, release: release_committed }); }
        Ok(())
    }
    /// Adopt the original new Transaction delivered by BLAST's Consumer callback.
    /// # Safety
    /// This is one uniquely owned non-null SurfaceComposerClient::Transaction pointer.
    /// No other wrapper may delete it; final release uses the existing same native destroy.
    pub unsafe fn from_owned_native_handle(native: NonNull<c_void>) -> Self {
        Self(native.as_ptr(), ReparentedSurfaces::new())
    }

    pub fn new() -> Self {
        Self(NonNull::new(unsafe { native_surface_control_transaction_create() })
            .expect("SurfaceControl native transaction allocation").as_ptr(), ReparentedSurfaces::new())
    }

    /// Original Transaction.CREATOR constructor. Zero native-presence produces
    /// a closed Transaction wrapper, not an allocated successful replacement.
    pub fn from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Self, CallbackFailure> {
        let native = if native_binder_death::proxy::read_int(parcel) != 0 {
            let native = unsafe { native_surface_control_transaction_read_from_parcel(
                parcel.as_native().cast_mut().cast()) };
            if native.is_null() {
                // Original NativeAllocationRegistry's nonzero-allocation check,
                // including the exact malformed native read failure point.
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"nativePtr is null".to_utf16_vec())));
            }
            native
        } else { std::ptr::null_mut() };
        Ok(Self(native, ReparentedSurfaces::new()))
    }

    /// Original Transaction.writeToParcel. The internal marker is distinct from
    /// AIDL's nullable-typed-object marker; return-value flags clear only native
    /// transaction contents, not the Java-equivalent wrapper's reparent maps.
    pub fn write_to_parcel(&mut self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        native_binder_death::proxy::write_int(parcel, i32::from(!self.0.is_null()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if !self.0.is_null() {
            unsafe { native_surface_control_transaction_write_to_parcel(self.0,
                parcel.as_native().cast_mut().cast(), flags & 1 != 0); }
        }
        Ok(())
    }

    /// Borrow the same libgui object for a synchronous owner-specific C ABI call.
    /// The receiver must neither retain nor delete it, and must finish before this borrow ends.
    pub fn borrowed_native_handle(&mut self) -> *mut c_void { self.0 }

    /// Borrows this same transaction for synchronous platform operations.
    pub fn borrowed(&mut self) -> BorrowedTransaction<'_> {
        // The exclusive borrow keeps the original libgui allocation live.
        unsafe { BorrowedTransaction::from_borrowed_native_handle(self.0) }
    }

    /// Original Transaction.sanitize uses the caller's captured pid/uid before
    /// WMS clears Binder identity. It does not add a closed-transaction check.
    pub fn sanitize(&mut self, pid: i32, uid: i32) {
        unsafe { native_surface_control_transaction_sanitize(self.0, pid, uid); }
    }

    /// Original clear withdraws the wrapper's reparent references before the
    /// mature native clear. The selected transactions have no resized-surface
    /// producer; a closed native object is the original no-op branch.
    pub fn clear(&mut self) {
        self.1.clear();
        if !self.0.is_null() { unsafe { native_surface_control_transaction_clear(self.0); } }
    }

    /// Original unsetBuffer does not use Transaction.checkPreconditions.
    /// Retain only a synchronous native lease; a released SurfaceControl still
    /// passes its original zero native object to the mature libgui operation.
    pub fn unset_buffer(&mut self, surface: &SurfaceControl) -> &mut Self {
        let native = surface.native_lease();
        unsafe { native_surface_control_transaction_unset_buffer(self.0,
            native.as_ref().map_or(std::ptr::null_mut(), SurfaceControlNativeLease::borrowed_native_handle)); }
        self
    }

    /// Original explicit close clears the wrapper maps before freeing native
    /// resources. The original free Runnable is idempotent; nativeObject is
    /// then zero, and later Drop does not free this allocation a second time.
    pub fn close(&mut self) {
        self.1.clear();
        if !self.0.is_null() { unsafe { native_surface_control_transaction_destroy(self.0); } }
        self.0 = std::ptr::null_mut();
    }

    /// Same four-float matrix setter. Matrix.getValues belongs to its caller
    /// and occurs before this method's original checkNotReleased.
    pub fn set_matrix(&mut self, surface: &SurfaceControl, dsdx: f32, dtdx: f32,
        dtdy: f32, dsdy: f32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_matrix(self.0,
            native.borrowed_native_handle(), dsdx, dtdx, dtdy, dsdy); }
        Ok(self)
    }

    /// Original integer layer metadata on this transaction and SurfaceControl.
    pub fn set_metadata_int(&mut self, surface: &SurfaceControl, key: i32, value: i32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        let status = unsafe { native_surface_control_transaction_set_metadata_int(self.0,
            native.borrowed_native_handle(), key, value) };
        if status != 0 {
            return Err(CallbackFailure::new(std::io::Error::from_raw_os_error(status.saturating_neg())));
        }
        Ok(self)
    }

    /// Same frame-timeline mutation, with no range check or Surface lookup.
    pub fn set_frame_timeline_vsync(&mut self, vsync_id: i64) -> &mut Self {
        unsafe { native_surface_control_transaction_set_frame_timeline_vsync(self.0, vsync_id); }
        self
    }

    /// Original nativeSetAnimationTransaction on this same libgui transaction.
    pub fn set_animation_transaction(&mut self) -> &mut Self {
        unsafe { native_surface_control_transaction_set_animation_transaction(self.0); }
        self
    }

    /// Original checkPreconditions(sc), followed by the two ratio checks in
    /// argument order. The same Transaction and SurfaceControl enter libgui.
    pub fn set_extended_range_brightness(&mut self, surface: &SurfaceControl,
        current_buffer_ratio: f32, desired_ratio: f32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        for (value, name) in [(current_buffer_ratio, "currentBufferRatio"),
            (desired_ratio, "desiredRatio")] {
            if !value.is_finite() || value < 1.0 {
                let message = format!("{name} must be finite && >= 1.0f; got {}",
                    native_float_client::to_string(value)).to_utf16_vec();
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        }
        unsafe { native_surface_control_transaction_set_extended_range_brightness(self.0,
            native.borrowed_native_handle(), current_buffer_ratio, desired_ratio); }
        Ok(self)
    }

    /// Same focus request. A null token returns in the original native method;
    /// the native peer encodes the caller's nullable Java name without loss.
    pub fn set_focused_window(&mut self, token: Option<&SpIBinder>, name: Option<&[u16]>,
        display_id: i32) -> &mut Self {
        let mut encoded = name.map(|name| {
            let mut bytes = vec![0u8; unsafe {
                native_platform_string_encoded_length(name.as_ptr(), name.len()) } + 1];
            unsafe { native_platform_string_encode(name.as_ptr(), name.len(), bytes.as_mut_ptr().cast()); }
            bytes
        });
        unsafe { native_surface_control_transaction_set_focused_window(self.0,
            token.map_or(std::ptr::null_mut(), |token| token.as_native().cast_mut()),
            encoded.as_mut().map_or(std::ptr::null(), |bytes| bytes.as_ptr().cast()), display_id); }
        self
    }

    /// Same null focus request on this display, retaining native monotonic time.
    pub fn remove_current_input_focus(&mut self, display_id: i32) -> &mut Self {
        unsafe { native_surface_control_transaction_remove_current_input_focus(self.0, display_id); }
        self
    }

    /// Original Transaction.setOpaque, including SurfaceControl checkNotReleased.
    pub fn set_opaque(&mut self, surface: &SurfaceControl, opaque: bool) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_opaque(self.0,
            native.borrowed_native_handle(), opaque); }
        Ok(self)
    }

    /// Original `Transaction.setLayer` mutation on the same libgui transaction.
    pub fn set_layer(&mut self, surface: &SurfaceControl, layer: i32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_layer(
            self.0, native.borrowed_native_handle(), layer) };
        Ok(self)
    }

    /// Original `Transaction.setRelativeLayer` on the same libgui transaction.
    /// Only the target is checked: the relative object's released-zero field is
    /// passed through, as in the original Java nativeSetRelativeLayer call.
    pub fn set_relative_layer(&mut self, surface: &SurfaceControl, relative: &SurfaceControl,
        layer: i32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        let relative_native = relative.native_lease();
        unsafe { native_surface_control_transaction_set_relative_layer(
            self.0, native.borrowed_native_handle(),
            relative_native.as_ref().map_or(std::ptr::null_mut(),
                SurfaceControlNativeLease::borrowed_native_handle), layer) };
        Ok(self)
    }

    /// Original `Transaction.setLayerStack` mutation.
    pub fn set_layer_stack(&mut self, surface: &SurfaceControl, stack: i32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_layer_stack(
            self.0, native.borrowed_native_handle(), stack) };
        Ok(self)
    }

    /// Original `Transaction.show`, clearing SURFACE_HIDDEN without changing other flags.
    pub fn show(&mut self, surface: &SurfaceControl) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_show(self.0,
            native.borrowed_native_handle(), true) };
        Ok(self)
    }

    /// Original hide only sets SURFACE_HIDDEN in the same native flags mutation.
    pub fn hide(&mut self, surface: &SurfaceControl) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_show(self.0,
            native.borrowed_native_handle(), false) };
        Ok(self)
    }

    /// Original public setPosition: check the same object before copying both floats.
    pub fn set_position(&mut self, surface: &SurfaceControl, x: f32, y: f32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_position(self.0,
            native.borrowed_native_handle(), x, y) };
        Ok(self)
    }

    /// Original public Transaction.setAlpha: annotations do not add runtime
    /// checks. After the same surface check, every float goes to mature libgui.
    pub fn set_alpha(&mut self, surface: &SurfaceControl, alpha: f32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_alpha(self.0,
            native.borrowed_native_handle(), alpha) };
        Ok(self)
    }

    /// Original public Transaction.setScale. The surface check precedes the two
    /// original argument checks; NaN fails `>= 0`, while positive infinity passes.
    pub fn set_scale(&mut self, surface: &SurfaceControl, scale_x: f32, scale_y: f32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        if scale_x.is_nan() || scale_x < 0.0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Negative value passed in for scaleX".to_utf16_vec())));
        }
        if scale_y.is_nan() || scale_y < 0.0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Negative value passed in for scaleY".to_utf16_vec())));
        }
        unsafe { native_surface_control_transaction_set_scale(self.0,
            native.borrowed_native_handle(), scale_x, scale_y) };
        Ok(self)
    }

    /// Same diagonal-matrix native operation used by the original internal
    /// magnification/WindowState callers. Unlike public setScale, their original
    /// setMatrix entry does not add scale argument validation.
    pub fn set_diagonal_matrix(&mut self, surface: &SurfaceControl,
        scale_x: f32, scale_y: f32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_scale(self.0,
            native.borrowed_native_handle(), scale_x, scale_y) };
        Ok(self)
    }

    /// Original `Transaction.reparent` on this same native transaction.
    pub fn reparent(&mut self, surface: &SurfaceControl, parent: &SurfaceControl)
        -> Result<&mut Self, CallbackFailure> {
        self.reparent_nullable(surface, Some(parent))
    }
    /// Same public Transaction.reparent operation with the original permitted null parent.
    /// The transaction retains the same objects until its original commit/clear lifecycle.
    pub fn reparent_nullable(&mut self, surface: &SurfaceControl, parent: Option<&SurfaceControl>)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        let parent_native = parent.map(SurfaceControl::checked_native_lease).transpose()?;
        unsafe { native_surface_control_transaction_reparent(
            self.0, native.borrowed_native_handle(),
            parent_native.as_ref().map_or(std::ptr::null_mut(), SurfaceControlNativeLease::borrowed_native_handle)) };
        drop(self.1.put(surface.retain_same_object(),
            parent.map(|surface| surface.retain_same_object() as Arc<dyn ReparentedSurfaceReference>)));
        Ok(self)
    }

    /// Original remove: reparent(null) first, then release the same argument object.
    pub fn remove(&mut self, surface: &SurfaceControl) -> Result<&mut Self, CallbackFailure> {
        self.reparent_nullable(surface, None)?;
        surface.release()?;
        Ok(self)
    }

    /// Original nativeSetColor, after checkNotReleased, on this same libgui Transaction.
    pub fn set_color(&mut self, surface: &SurfaceControl, color: [f32; 3]) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_color(self.0, native.borrowed_native_handle(), color.as_ptr()); }
        Ok(self)
    }
    /// Original unsetColor passes INVALID_COLOR to the same nativeSetColor;
    /// negative RGB removes the fill, rather than painting it black.
    pub fn unset_color(&mut self, surface: &SurfaceControl) -> Result<&mut Self, CallbackFailure> {
        self.set_color(surface, [-1.0; 3])
    }
    /// Original nativeSetFixedTransformHint on this same transaction and checked surface.
    pub fn set_fixed_transform_hint(&mut self, surface: &SurfaceControl, rotation: i32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_fixed_transform_hint(self.0, native.borrowed_native_handle(), rotation); }
        Ok(self)
    }
    /// Original unsetFixedTransformHint uses nativeSetFixedTransformHint with -1.
    pub fn unset_fixed_transform_hint(&mut self, surface: &SurfaceControl) -> Result<&mut Self, CallbackFailure> {
        self.set_fixed_transform_hint(surface, -1)
    }
    /// ActivityRecord's pending Transaction uses the original libgui color-transform owner.
    /// Matrix and translation are copied synchronously, as by Java's nativeSetColorTransform.
    pub fn set_color_transform(&mut self, surface: &SurfaceControl, matrix: &[f32; 9],
        translation: &[f32; 3]) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_color_transform(self.0,
            native.borrowed_native_handle(), matrix.as_ptr(), translation.as_ptr()) };
        Ok(self)
    }

    /// Original hidden operation, authorized for the actual Home surface path.
    /// SurfaceControl.checkNotReleased precedes the same libgui transaction call;
    /// false is still a submitted value, not an absent operation.
    pub fn set_color_space_agnostic(&mut self, surface: &SurfaceControl, agnostic: bool)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_color_space_agnostic(self.0,
            native.borrowed_native_handle(), agnostic) };
        Ok(self)
    }

    pub fn set_secure(&mut self, surface: &SurfaceControl, secure: bool)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_secure(self.0, native.borrowed_native_handle(), secure); }
        Ok(self)
    }

    /// Original nullable crop: null submits the same empty crop, after the live
    /// SurfaceControl check. Its native lease survives the synchronous libgui call.
    pub fn set_crop(&mut self, surface: &SurfaceControl, crop: Option<Rect>)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        if crop.as_ref().map_or(false, |crop| crop.left > crop.right || crop.top > crop.bottom) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&
                "Crop isn't valid.".to_utf16_vec())));
        }
        let crop = crop.unwrap_or_default();
        unsafe { native_surface_control_transaction_set_crop(self.0, native.borrowed_native_handle(),
            crop.left, crop.top, crop.right, crop.bottom); }
        Ok(self)
    }
    /// Original deprecated Rect setWindowCrop overload. Unlike setCrop, it
    /// passes any supplied coordinates through without a new bounds check.
    pub fn set_window_crop_rect(&mut self, surface: &SurfaceControl, crop: Option<Rect>)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        let crop = crop.unwrap_or_default();
        unsafe { native_surface_control_transaction_set_crop(self.0,
            native.borrowed_native_handle(), crop.left, crop.top, crop.right, crop.bottom); }
        Ok(self)
    }
    /// Original integer setWindowCrop overload checks only the SurfaceControl,
    /// unlike the Rect overload's explicit invalid-rectangle check.
    pub fn set_window_crop(&mut self, surface: &SurfaceControl, width: i32, height: i32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_crop(self.0,
            native.borrowed_native_handle(), 0, 0, width, height); }
        Ok(self)
    }
    /// Original radius value is passed to the same libgui Transaction unchanged.
    pub fn set_corner_radius(&mut self, surface: &SurfaceControl, radius: f32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_corner_radius(self.0,
            native.borrowed_native_handle(), radius); }
        Ok(self)
    }

    pub fn set_shadow_radius(&mut self, surface: &SurfaceControl, radius: f32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_shadow_radius(self.0,
            native.borrowed_native_handle(), radius); }
        Ok(self)
    }

    /// Same original SurfaceControl check and libgui transaction priority. The
    /// hidden caller does not add a priority range check or skip unset (-1).
    /// Original setDefaultFrameRateCompatibility checks this same SurfaceControl
    /// before mutation; the mature native transaction narrows to int8.
    pub fn set_default_frame_rate_compatibility(&mut self, surface: &SurfaceControl,
        compatibility: i32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_default_frame_rate_compatibility(
            self.0, native.borrowed_native_handle(), compatibility); }
        Ok(self)
    }

    pub fn set_frame_rate_selection_priority(&mut self, surface: &SurfaceControl, priority: i32)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_frame_rate_selection_priority(
            self.0, native.borrowed_native_handle(), priority) };
        Ok(self)
    }

    /// Original Transaction.setFrameRate only checks the SurfaceControl before
    /// its JNI operation; annotations do not reject NaN, negative rates or enums.
    pub fn set_frame_rate(&mut self, surface: &SurfaceControl, rate: f32,
        compatibility: i32, strategy: i32) -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_frame_rate(self.0,
            native.borrowed_native_handle(), rate, compatibility, strategy) };
        Ok(self)
    }

    /// Original InputSink setInputWindowInfo: precondition first, then synchronous same
    /// handle update/copy. The WMS wrapper clears its changed bit only after this succeeds.
    pub fn set_input_window_info(&mut self, surface: &SurfaceControl, handle: &InputWindowHandle)
        -> Result<&mut Self, CallbackFailure> {
        let native = surface.checked_native_lease()?;
        handle.with_native_info(|info| unsafe {
            native_surface_control_transaction_set_input_window_info(
                self.0, native.borrowed_native_handle(), info);
        });
        Ok(self)
    }

    /// Original `Transaction.merge`: moves the other object's pending composer
    /// state into this transaction; both Java-equivalent objects remain valid.
    pub fn merge(&mut self, other: &mut Transaction) -> &mut Self {
        drop(self.1.merge(&mut other.1));
        unsafe { native_surface_control_transaction_merge(self.0, other.0) };
        self
    }

    /// Original void `Transaction.apply`; libgui status is ignored by the Framework call.
    pub fn apply(&mut self) {
        // Actual Home Builder objects have no InlineContentView/SplashScreen listener.
        // Keep their original wrapper map/lifetime and mLock even for this empty-list path.
        // Non-empty onReparent listeners and setBufferSize/clear APIs remain unported.
        while let Some(entry) = self.1.take_last() {
            let monitor = entry.child.reparent_monitor().enter();
            drop(entry.parent);
            drop(monitor);
            drop(entry.child);
        }
        unsafe { native_surface_control_transaction_apply(self.0) }
    }
}
impl Drop for Transaction {
    fn drop(&mut self) { self.close(); }
}
impl Default for Transaction { fn default() -> Self { Self::new() } }

/// Synchronous lease on another owner's same Transaction; never allocates or deletes it.
pub struct BorrowedTransaction<'a> {
    native: NonNull<c_void>,
    lifetime: std::marker::PhantomData<&'a mut c_void>,
}
impl<'a> BorrowedTransaction<'a> {
    /// # Safety
    /// The opaque pointer must be a live, non-null libgui Transaction exclusively borrowed
    /// for `'a`. The owner retains it; this lease cannot outlive the synchronous C ABI call.
    pub unsafe fn from_borrowed_native_handle(native: *mut c_void) -> Self {
        Self { native: NonNull::new(native).expect("paired borrowed SurfaceControl Transaction"),
            lifetime: std::marker::PhantomData }
    }

    pub fn set_display_layer_stack(&mut self, token: Option<&SpIBinder>, stack: i32)
        -> binder::Result<&mut Self> {
        let token = checked_display_token(token)?;
        unsafe { native_surface_control_transaction_set_display_layer_stack(
            self.native.as_ptr(), token.as_native().cast_mut(), stack) };
        Ok(self)
    }

    pub fn set_display_flags(&mut self, token: Option<&SpIBinder>, flags: i32)
        -> binder::Result<&mut Self> {
        let token = checked_display_token(token)?;
        unsafe { native_surface_control_transaction_set_display_flags(
            self.native.as_ptr(), token.as_native().cast_mut(), flags) };
        Ok(self)
    }

    pub fn set_display_projection(&mut self, token: Option<&SpIBinder>, orientation: i32,
        layer_stack_rect: Option<&[i32; 4]>, display_rect: Option<&[i32; 4]>)
        -> binder::Result<&mut Self> {
        // SurfaceControl.Transaction checks in this order before entering its native method.
        let token = checked_display_token(token)?;
        let layer_stack_rect = layer_stack_rect.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("layerStackRect must not be null")))?;
        let display_rect = display_rect.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("displayRect must not be null")))?;
        unsafe { native_surface_control_transaction_set_display_projection(
            self.native.as_ptr(), token.as_native().cast_mut(), orientation,
            layer_stack_rect.as_ptr(), display_rect.as_ptr()) };
        Ok(self)
    }
}

fn checked_display_token(token: Option<&SpIBinder>) -> binder::Result<&SpIBinder> {
    token.ok_or_else(|| binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("displayToken must not be null")))
}

/// Same original Transaction.setSecure operation on the process-resident
/// GlobalTransaction, whose allocation remains owned by SurfaceControl.class.
/// # Safety
/// The pointer is the actual live libgui Transaction, and mutation is serialized
/// under the original caller's transaction contract; this function never frees it.
pub unsafe fn set_secure_borrowed_transaction(transaction: NonNull<c_void>,
    surface: &SurfaceControl, secure: bool) -> Result<(), CallbackFailure> {
    let native = surface.checked_native_lease()?;
    native_surface_control_transaction_set_secure(transaction.as_ptr(),
        native.borrowed_native_handle(), secure);
    Ok(())
}

/// Original Transaction.setOpaque on the same class-owned global transaction.
/// # Safety
/// The original caller serializes mutation of this live libgui Transaction.
pub unsafe fn set_opaque_borrowed_transaction(transaction: NonNull<c_void>,
    surface: &SurfaceControl, opaque: bool) -> Result<(), CallbackFailure> {
    let native = surface.checked_native_lease()?;
    native_surface_control_transaction_set_opaque(transaction.as_ptr(),
        native.borrowed_native_handle(), opaque);
    Ok(())
}

/// Original Transaction.hide on the same class-owned global transaction.
/// # Safety
/// The caller retains and serializes this actual libgui Transaction; it is not
/// released or applied here. The same SurfaceControl release check is retained.
pub unsafe fn hide_borrowed_transaction(transaction: NonNull<c_void>, surface: &SurfaceControl)
    -> Result<(), CallbackFailure> {
    let native = surface.checked_native_lease()?;
    native_surface_control_transaction_show(transaction.as_ptr(), native.borrowed_native_handle(), false);
    Ok(())
}

/// NullPointerException from using the global Transaction before its first openTransaction.
#[derive(Debug)]
pub struct GlobalTransactionNull;
impl std::fmt::Display for GlobalTransactionNull {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("SurfaceControl global Transaction is null")
    }
}
impl std::error::Error for GlobalTransactionNull {}

/// Opens the original process-shared global Transaction under SurfaceControl's class monitor.
pub fn open_transaction() { native_surface_control_open_transaction(); }

/// Moves the source's pending operations into that same global Transaction without releasing it.
pub fn merge_to_global_transaction(source: &mut Transaction) -> Result<(), GlobalTransactionNull> {
    match unsafe { native_surface_control_merge_to_global_transaction(source.0,
        (&mut source.1 as *mut ReparentedSurfaces).cast()) } {
        0 => Ok(()), _ => Err(GlobalTransactionNull),
    }
}

/// Applies at the outer close. An unmatched close logs and applies, as in AOSP; only a
/// never-created global Transaction is null, not an unmatched-close policy exception.
pub fn close_transaction() -> Result<(), GlobalTransactionNull> {
    match native_surface_control_close_transaction() {
        0 => Ok(()), _ => Err(GlobalTransactionNull),
    }
}

/// Original fixed-size SurfaceControl color validation failure.
#[derive(Debug)]
pub struct ShadowColorError;

impl std::fmt::Display for ShadowColorError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Color must be specified as a float array with four values to represent r, g, b, a in range [0..1]")
    }
}

impl std::error::Error for ShadowColorError {}

/// Uses the original process-shared SurfaceComposerClient for WMS shadow
/// settings. The native status is ignored, matching the Java/JNI void call.
/// NaN passes Java's `< 0 || > 1` validation, while infinities do not.
#[allow(clippy::manual_range_contains)] // Range::contains would reject NaN unlike Java.
pub fn set_global_shadow_settings(
    ambient: [f32; 4], spot: [f32; 4], light_pos_y: f32,
    light_pos_z: f32, light_radius: f32,
) -> Result<(), ShadowColorError> {
    for color in [ambient, spot] {
        for value in color {
            if value < 0.0 || value > 1.0 {
                return Err(ShadowColorError);
            }
        }
    }
    unsafe { native_surface_control_set_global_shadow_settings(
        ambient.as_ptr(), spot.as_ptr(), light_pos_y, light_pos_z, light_radius) };
    Ok(())
}

use crate::native_surface_control_globals::native_surface_control_close_transaction;
use crate::native_surface_control_globals::native_surface_control_merge_to_global_transaction;
use crate::native_surface_control_globals::native_surface_control_open_transaction;
extern "C" {
    fn native_surface_control_transaction_set_default_frame_rate_compatibility(
        transaction: *mut c_void, surface: *mut c_void, compatibility: i32);
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_surface_control_set_transform_hint(surface: *mut c_void, hint: i32);
    fn native_platform_string_encode(input: *const u16, length: usize,
        output: *mut std::ffi::c_char) -> usize;
    fn native_surface_control_boot_finished() -> bool;
    fn native_surface_control_transaction_set_display_layer_stack(transaction: *mut c_void,
        token: *mut AIBinder, stack: i32);
    fn native_surface_control_transaction_set_display_flags(transaction: *mut c_void,
        token: *mut AIBinder, flags: i32);
    fn native_surface_control_transaction_set_display_projection(transaction: *mut c_void,
        token: *mut AIBinder, orientation: i32, layer_stack_rect: *const i32,
        display_rect: *const i32);
    fn native_surface_control_create_for_session(session: *mut c_void, name: *const std::ffi::c_char,
        width: i32, height: i32, format: i32, flags: i32, parent: *mut c_void,
        metadata: *const NativeMetadataInt, metadata_count: usize,
        status: *mut i32,
        receive_error: unsafe extern "C" fn(*mut c_void, *const std::ffi::c_char),
        output: *mut c_void) -> *mut c_void;
    fn native_surface_control_release_created(surface: *mut c_void);
    // API: M:android.view.SurfaceControl#readFromParcel(android.os.Parcel)
    fn native_surface_control_read_from_parcel(parcel: *mut c_void) -> *mut c_void;
    fn native_surface_control_copy_from_surface_control(surface: *mut c_void) -> *mut c_void;
    fn native_surface_control_get_layer_handle(surface: *mut c_void) -> usize;
    // API: M:android.view.SurfaceControl#writeToParcel(android.os.Parcel,int)
    fn native_surface_control_write_to_parcel(surface: *mut c_void, parcel: *mut c_void);
    fn native_surface_control_transaction_set_layer(transaction: *mut c_void,
        surface: *mut c_void, layer: i32);
    fn native_surface_control_transaction_set_relative_layer(transaction: *mut c_void,
        surface: *mut c_void, relative: *mut c_void, layer: i32);
    fn native_surface_control_transaction_set_layer_stack(transaction: *mut c_void,
        surface: *mut c_void, stack: i32);
    fn native_surface_control_transaction_show(transaction: *mut c_void, surface: *mut c_void, visible: bool);
    fn native_surface_control_transaction_set_color(transaction: *mut c_void, surface: *mut c_void, color: *const f32);
    fn native_surface_control_transaction_set_fixed_transform_hint(transaction: *mut c_void, surface: *mut c_void, rotation: i32);
    fn native_surface_control_transaction_set_position(transaction: *mut c_void,
        surface: *mut c_void, x: f32, y: f32);
    fn native_surface_control_transaction_set_matrix(transaction: *mut c_void,
        surface: *mut c_void, dsdx: f32, dtdx: f32, dtdy: f32, dsdy: f32);
    fn native_surface_control_transaction_set_metadata_int(transaction: *mut c_void,
        surface: *mut c_void, key: i32, value: i32) -> i32;
    fn native_surface_control_transaction_set_extended_range_brightness(transaction: *mut c_void,
        surface: *mut c_void, current_buffer_ratio: f32, desired_ratio: f32);
    fn native_surface_control_transaction_set_frame_timeline_vsync(transaction: *mut c_void, vsync_id: i64);
    // ABI-INTEROP: nativeSetAnimationTransaction
    fn native_surface_control_transaction_set_animation_transaction(transaction: *mut c_void);
    fn native_surface_control_transaction_set_focused_window(transaction: *mut c_void,
        token: *mut AIBinder, name: *const std::ffi::c_char, display_id: i32);
    fn native_surface_control_transaction_remove_current_input_focus(transaction: *mut c_void, display_id: i32);
    // API: M:android.view.SurfaceControl.Transaction#setScale(android.view.SurfaceControl,float,float)
    fn native_surface_control_transaction_set_scale(transaction: *mut c_void,
        surface: *mut c_void, scale_x: f32, scale_y: f32);
    // API: M:android.view.SurfaceControl.Transaction#setAlpha(android.view.SurfaceControl,float)
    fn native_surface_control_transaction_set_alpha(transaction: *mut c_void,
        surface: *mut c_void, alpha: f32);
    fn native_surface_control_transaction_set_color_space_agnostic(transaction: *mut c_void,
        surface: *mut c_void, agnostic: bool);
    fn native_surface_control_transaction_set_secure(transaction: *mut c_void,
        surface: *mut c_void, secure: bool);
    fn native_surface_control_transaction_set_opaque(transaction: *mut c_void,
        surface: *mut c_void, opaque: bool);
    fn native_surface_control_transaction_set_crop(transaction: *mut c_void,
        surface: *mut c_void, left: i32, top: i32, right: i32, bottom: i32);
    fn native_surface_control_transaction_set_corner_radius(transaction: *mut c_void,
        surface: *mut c_void, radius: f32);
    fn native_surface_control_transaction_set_shadow_radius(transaction: *mut c_void,
        surface: *mut c_void, radius: f32);
    fn native_surface_control_transaction_set_frame_rate_selection_priority(transaction: *mut c_void,
        surface: *mut c_void, priority: i32);
    fn native_surface_control_transaction_set_frame_rate(transaction: *mut c_void,
        surface: *mut c_void, rate: f32, compatibility: i32, strategy: i32);
    fn native_surface_control_transaction_set_input_window_info(transaction: *mut c_void,
        surface: *mut c_void, info: *const NativeInputWindowInfo);
    fn native_surface_control_transaction_reparent(transaction: *mut c_void,
        surface: *mut c_void, parent: *mut c_void);
    fn native_surface_control_transaction_set_color_transform(transaction: *mut c_void,
        surface: *mut c_void, matrix: *const f32, translation: *const f32);
    fn native_surface_control_transaction_merge(transaction: *mut c_void, other: *mut c_void);
    fn native_surface_control_transaction_apply(transaction: *mut c_void);
    fn native_surface_control_transaction_create() -> *mut c_void;
    fn native_surface_control_transaction_destroy(transaction: *mut c_void);
    fn native_surface_control_transaction_read_from_parcel(parcel: *mut c_void) -> *mut c_void;
    fn native_surface_control_transaction_write_to_parcel(transaction: *mut c_void,
        parcel: *mut c_void, clear_after_write: bool);
    fn native_surface_control_transaction_sanitize(transaction: *mut c_void, pid: i32, uid: i32);
    fn native_surface_control_transaction_clear(transaction: *mut c_void);
    fn native_surface_control_transaction_unset_buffer(transaction: *mut c_void, surface: *mut c_void);
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, message: *const std::ffi::c_char) -> i32;
    fn native_surface_control_set_global_shadow_settings(ambient: *const f32, spot: *const f32,
        light_pos_y: f32, light_pos_z: f32, light_radius: f32);
    fn native_surface_control_composition_dataspaces(values: *mut i32) -> bool;
    fn native_surface_control_overlay_support() -> *mut c_void;
    fn native_surface_control_boot_mode_support() -> bool;
    fn native_surface_control_set_boot_mode(binder: *mut AIBinder, mode: i32);
    fn native_surface_control_clear_boot_mode(binder: *mut AIBinder);
    fn native_surface_control_static_info(id: i64) -> *mut c_void;
    fn native_surface_control_static_release(info: *mut c_void);
    fn native_surface_control_static_fields(info: *const c_void) -> StaticFields;
    fn native_surface_control_product_info(info: *const c_void, context: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, *const ProductFields));
    fn native_string_utf_length(input: *const std::ffi::c_char) -> usize;
    fn native_platform_string_decode(input: *const std::ffi::c_char, output: *mut u16) -> usize;
    fn native_surface_control_dynamic_info(id: i64) -> *mut c_void;
    fn native_surface_control_dynamic_release(info: *mut c_void);
    fn native_surface_control_dynamic_fields(info: *const c_void) -> DynamicFields;
    fn native_surface_control_modes(info: *const c_void, context: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, ModeFields, *const i32, usize));
    fn native_surface_control_color_modes(info: *const c_void, context: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, *const i32, usize));
    fn native_surface_control_hdr_capabilities(info: *const c_void, context: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, *const i32, usize, f32, f32, f32));
    fn native_surface_control_desired_mode_specs(binder: *mut AIBinder, out: *mut ModeSpecs) -> bool;
    fn native_surface_control_set_desired_mode_specs(binder: *mut AIBinder, specs: *const ModeSpecs) -> bool;
    fn native_surface_control_set_active_color_mode(binder: *mut AIBinder, mode: i32) -> bool;
    fn native_surface_control_set_auto_low_latency(binder: *mut AIBinder, on: bool);
    fn native_surface_control_set_game_content(binder: *mut AIBinder, on: bool);
    fn native_surface_control_brightness_support(binder: *mut AIBinder) -> bool;
    fn native_surface_control_set_brightness(binder: *mut AIBinder, sdr: f32, sdr_nits: f32, value: f32, nits: f32) -> bool;
    fn native_surface_control_set_power_mode(binder: *mut AIBinder, mode: i32);
}

/// Original SurfaceControl.bootFinished boolean; libgui's SurfaceComposerClient issues the
/// mature SurfaceFlinger Binder request and returns false for any non-OK native status.
pub fn boot_finished() -> bool {
    unsafe { native_surface_control_boot_finished() }
}

#[derive(Debug)]
pub enum CompositionError {
    /// Native returned null; the original Java dataspace-array dereference fails, not SRGB success.
    NullDataspaces,
    ColorSpace(native_color_space_client::Error),
}
impl std::fmt::Display for CompositionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NullDataspaces => f.write_str("SurfaceControl composition dataspaces are null"),
            Self::ColorSpace(status) => write!(f, "ColorSpace construction failed: {status}"),
        }
    }
}
impl std::error::Error for CompositionError {}

pub fn composition_color_spaces() -> Result<[NamedColorSpace; 2], CompositionError> {
    let mut dataspaces = [0; 2];
    let present = unsafe { native_surface_control_composition_dataspaces(dataspaces.as_mut_ptr()) };
    // Original obtains SRGB after the Native call but before dereferencing the nullable array.
    let srgb = NamedColorSpace::from_ordinal(0).map_err(CompositionError::ColorSpace)?;
    if !present { return Err(CompositionError::NullDataspaces); }
    let mut result = [srgb; 2];
    for (index, data) in dataspaces.into_iter().enumerate() {
        if let Some(color) = NamedColorSpace::from_dataspace(data).map_err(CompositionError::ColorSpace)? {
            result[index] = color;
        }
    }
    Ok(result)
}

pub fn overlay_support() -> Option<OverlayProperties> {
    let value = unsafe { native_surface_control_overlay_support() };
    if value.is_null() { None } else {
        // Same gui allocation, released by the existing OverlayProperties owner.
        Some(unsafe { OverlayProperties::from_native(value) })
    }
}

pub fn boot_display_mode_support() -> bool { unsafe { native_surface_control_boot_mode_support() } }
/// Original SurfaceControl operation: the native SurfaceComposerClient status is ignored.
pub fn set_boot_display_mode(token: &SpIBinder, mode: i32) {
    unsafe { native_surface_control_set_boot_mode(token.as_native().cast_mut(), mode); }
}
/// Original clear operation on the same token, without a private preferred-mode cache.
pub fn clear_boot_display_mode(token: &SpIBinder) {
    unsafe { native_surface_control_clear_boot_mode(token.as_native().cast_mut()); }
}

/// Original Framework static value, fully converted before LocalDisplayAdapter observes it.
#[derive(Clone, Debug, PartialEq)]
pub struct StaticDisplayInfo { pub fields: StaticFields, pub device_product_info: Option<Arc<DeviceProductInfo>> }
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticFields {
    pub is_internal: bool, pub density: f32, pub secure: bool, pub install_orientation: i32,
}
impl StaticDisplayInfo {
    pub fn query(id: i64) -> std::io::Result<Option<Self>> {
        let Some(raw) = NonNull::new(unsafe { native_surface_control_static_info(id) }) else { return Ok(None); };
        let raw = StaticSnapshot(raw);
        let fields = unsafe { native_surface_control_static_fields(raw.0.as_ptr()) };
        let mut product: std::io::Result<Option<DeviceProductInfo>> = Ok(None);
        unsafe { native_surface_control_product_info(raw.0.as_ptr(),
            (&mut product as *mut std::io::Result<Option<DeviceProductInfo>>).cast(), receive_product) };
        Ok(Some(Self { fields, device_product_info: product?.map(Arc::new) }))
    }
    pub fn fields(&self) -> StaticFields { self.fields }
}
struct StaticSnapshot(NonNull<c_void>);
impl Drop for StaticSnapshot {
    fn drop(&mut self) { unsafe { native_surface_control_static_release(self.0.as_ptr()) }; }
}

#[repr(C)]
struct ProductFields {
    name: *const std::ffi::c_char, pnp: *const std::ffi::c_char, product: *const std::ffi::c_char,
    date_kind: i32, year: i32, week: i32, connection: i32,
}
unsafe fn platform_string(text: *const std::ffi::c_char) -> std::io::Result<Vec<u16>> {
    let length = native_string_utf_length(text);
    if length > i32::MAX as usize { return Err(std::io::Error::new(std::io::ErrorKind::OutOfMemory, "String length exceeds limit")); }
    let mut units = Vec::new();
    units.try_reserve_exact(length).map_err(|e| std::io::Error::new(std::io::ErrorKind::OutOfMemory, e))?;
    units.resize(length, 0);
    let used = native_platform_string_decode(text, units.as_mut_ptr());
    assert_eq!(length, used, "paired platform String decoder");
    Ok(units)
}
unsafe extern "C" fn receive_product(context: *mut c_void, fields: *const ProductFields) {
    let fields = &*fields;
    *context.cast::<std::io::Result<Option<DeviceProductInfo>>>() = (|| {
        let name = Some(platform_string(fields.name)?);
        let manufacturer_pnp_id = Some(platform_string(fields.pnp)?);
        let product_id = Some(platform_string(fields.product)?);
        let (model_year, manufacture_date) = match fields.date_kind {
            0 => (Some(fields.year), None),
            1 => (None, Some(ManufactureDate { week: None, year: Some(fields.year) })),
            2 => (None, Some(ManufactureDate { week: Some(fields.week), year: Some(fields.year) })),
            _ => unreachable!("paired DeviceProductInfo variant"),
        };
        Ok(Some(DeviceProductInfo { name, manufacturer_pnp_id, product_id, model_year,
            manufacture_date, connection_to_sink_type: fields.connection }))
    })();
}

/// One materialized query result. Fields/arrays retain identity rather than being recreated by getters.
pub struct DynamicDisplayInfo {
    fields: DynamicFields, modes: Vec<Arc<DisplayMode>>, color_modes: Vec<i32>, hdr: Arc<HdrCapabilities>,
}
struct DynamicSnapshot(NonNull<c_void>);
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DynamicFields {
    pub active_mode: i32, pub render_frame_rate: f32, pub active_color_mode: i32,
    pub auto_low_latency_mode_supported: bool, pub game_content_type_supported: bool,
    pub preferred_boot_display_mode: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ModeFields {
    pub id: i32, pub width: i32, pub height: i32, pub x_dpi: f32, pub y_dpi: f32,
    pub refresh_rate: f32, pub app_vsync_offset: i64, pub presentation_deadline: i64, pub group: i32,
}
#[derive(Clone, Debug)]
pub struct DisplayMode { pub fields: ModeFields, pub supported_hdr_types: Vec<i32> }
unsafe fn copy_ints(values: *const i32, count: usize) -> Vec<i32> {
    if count == 0 { Vec::new() } else { std::slice::from_raw_parts(values, count).to_vec() }
}
impl DynamicDisplayInfo {
    pub fn query(id: i64) -> Option<Self> {
        let raw = DynamicSnapshot(NonNull::new(unsafe { native_surface_control_dynamic_info(id) })?);
        let fields = unsafe { native_surface_control_dynamic_fields(raw.0.as_ptr()) };
        let modes = raw.modes();
        let color_modes = raw.color_modes();
        let hdr = Arc::new(raw.hdr_capabilities());
        Some(Self { fields, modes, color_modes, hdr })
    }
    pub fn fields(&self) -> DynamicFields { self.fields }
    pub fn modes(&self) -> &[Arc<DisplayMode>] { &self.modes }
    pub fn color_modes(&self) -> &[i32] { &self.color_modes }
    pub fn hdr_capabilities(&self) -> &Arc<HdrCapabilities> { &self.hdr }
}
impl DynamicSnapshot {
    fn modes(&self) -> Vec<Arc<DisplayMode>> {
        unsafe extern "C" fn accept(context: *mut c_void, fields: ModeFields, types: *const i32, count: usize) {
            (*context.cast::<Vec<Arc<DisplayMode>>>()).push(Arc::new(DisplayMode { fields, supported_hdr_types: copy_ints(types, count) }));
        }
        let mut result = Vec::new();
        unsafe { native_surface_control_modes(self.0.as_ptr(), (&mut result as *mut Vec<Arc<DisplayMode>>).cast(), accept) };
        result
    }
    fn color_modes(&self) -> Vec<i32> {
        unsafe extern "C" fn accept(context: *mut c_void, modes: *const i32, count: usize) {
            *context.cast::<Vec<i32>>() = copy_ints(modes, count);
        }
        let mut result = Vec::new();
        unsafe { native_surface_control_color_modes(self.0.as_ptr(), (&mut result as *mut Vec<i32>).cast(), accept) };
        result
    }
    fn hdr_capabilities(&self) -> HdrCapabilities {
        unsafe extern "C" fn accept(context: *mut c_void, types: *const i32, count: usize, max: f32, avg: f32, min: f32) {
            *context.cast::<HdrCapabilities>() = HdrCapabilities::new(copy_ints(types, count), max, avg, min);
        }
        let mut result = HdrCapabilities::default();
        unsafe { native_surface_control_hdr_capabilities(self.0.as_ptr(), (&mut result as *mut HdrCapabilities).cast(), accept) };
        result
    }
}
impl Drop for DynamicSnapshot {
    fn drop(&mut self) { unsafe { native_surface_control_dynamic_release(self.0.as_ptr()) }; }
}

pub fn display_brightness_support(token: &SpIBinder) -> bool {
    unsafe { native_surface_control_brightness_support(token.as_native().cast_mut()) }
}

/// Original SurfaceControl.setDisplayPowerMode: caller supplies a non-null display token;
/// no Binder identity clearing, error-status reinterpretation, or retry is introduced.
pub fn set_display_power_mode(token: &SpIBinder, mode: i32) {
    unsafe { native_surface_control_set_power_mode(token.as_native().cast_mut(), mode) }
}

/// Original Framework argument checks precede the Native operation, display before SDR.
pub fn set_display_brightness(token: &SpIBinder, sdr: f32, sdr_nits: f32, value: f32, nits: f32) -> binder::Result<bool> {
    for (name, level) in [("displayBrightness", value), ("sdrBrightness", sdr)] {
        if level.is_nan() || level > 1.0 || (level < 0.0 && level != -1.0) {
            let space = if name == "displayBrightness" { "  " } else { " " };
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("{name} must be a number between 0.0f{space}and 1.0f, or -1 to turn the backlight off: {}",
                    native_float_client::to_string(level)))));
        }
    }
    Ok(unsafe { native_surface_control_set_brightness(token.as_native().cast_mut(), sdr, sdr_nits, value, nits) })
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ModeSpecs {
    pub default_mode: i32, pub allow_group_switching: bool,
    pub primary_physical_min: f32, pub primary_physical_max: f32,
    pub primary_render_min: f32, pub primary_render_max: f32,
    pub app_physical_min: f32, pub app_physical_max: f32,
    pub app_render_min: f32, pub app_render_max: f32,
}

/// Original native SurfaceControl setter; these are SF config IDs, not logical mode IDs.
/// Native status becomes the original boolean, without changing the caller's locking policy.
pub fn set_desired_display_mode_specs(token: &SpIBinder, specs: &ModeSpecs) -> bool {
    unsafe { native_surface_control_set_desired_mode_specs(token.as_native().cast_mut(), specs) }
}
/// Original synchronous native color-mode setter.
pub fn set_active_color_mode(token: &SpIBinder, mode: i32) -> bool {
    unsafe { native_surface_control_set_active_color_mode(token.as_native().cast_mut(), mode) }
}
/// Original native ALLM request on the same display token.
pub fn set_auto_low_latency_mode(token: &SpIBinder, on: bool) {
    unsafe { native_surface_control_set_auto_low_latency(token.as_native().cast_mut(), on) };
}
/// Original native game-content request, including devices without reported support.
pub fn set_game_content_type(token: &SpIBinder, on: bool) {
    unsafe { native_surface_control_set_game_content(token.as_native().cast_mut(), on) };
}

/// A non-null Binder token is required by SurfaceControl's Java entry as well.
pub fn desired_display_mode_specs(token: &SpIBinder) -> Option<ModeSpecs> {
    let mut out = ModeSpecs::default();
    // libbinder's conversion only retains a reference; it does not mutate the borrowed handle.
    let present = unsafe { native_surface_control_desired_mode_specs(token.as_native().cast_mut(), &mut out) };
    if !present { return None; }
    // JNI constructs RefreshRateRange, rather than copying native ranges directly into fields.
    for (min, max) in [
        (&mut out.primary_physical_min, &mut out.primary_physical_max),
        (&mut out.primary_render_min, &mut out.primary_render_max),
        (&mut out.app_physical_min, &mut out.app_physical_max),
        (&mut out.app_render_min, &mut out.app_render_max),
    ] {
        let range = crate::native_surface_control_range::RefreshRateRange::new(*min, *max);
        *min = range.min; *max = range.max;
    }
    Some(out)
}
