// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Choreographer.java
// Copyright (C) 2011 The Android Open Source Project

//! Original Framework Choreographer constructor, process-shared thread identity and frame queue.
//! This is not NDK AChoreographer and must never be statically embedded in clients.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(not(native_framework_libcore))]
extern crate self as native_choreographer;
#[cfg(not(native_framework_libcore))]
extern crate native_display_manager_global;
#[cfg(not(native_framework_libcore))]
extern crate native_hardware_renderer;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub(crate) mod callback_abi;
mod frame;
use native_application_abi::Reference;
use crate::native_display_event_receiver::{DisplayEventReceiver, VsyncSource};
use native_handler_runtime::{CallbackFailure, Looper};
use std::{cell::RefCell, ffi::c_void, sync::{Arc, Mutex}};
use callback_abi::Callback;
use frame::{FrameDisplayEventReceiver, FrameRuntime};

#[derive(Clone)]
pub(in crate::native_choreographer) enum CallbackAction {
    Foreign(Callback),
    Rust(Arc<FrameAction>),
}
impl CallbackAction {
    fn identity(&self) -> usize {
        match self {
            Self::Foreign(callback) => callback.object.as_ptr() as usize,
            Self::Rust(callback) => callback.identity.unwrap_or(Arc::as_ptr(callback) as usize),
        }
    }
    unsafe fn invoke(&self, frame_time_nanos: i64) -> Result<(), CallbackFailure> {
        match self {
            Self::Foreign(callback) => {
                let error = (callback.invoke)(callback.object.as_ptr(), frame_time_nanos);
                if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
            },
            Self::Rust(callback) => (callback.call)(frame_time_nanos),
        }
    }
}

struct Configuration { use_vsync: bool, use_frame_time: bool, skip_warning: i32 }
static CONFIGURATION: once_cell::sync::OnceCell<Configuration> = once_cell::sync::OnceCell::new();
static MAIN: Mutex<Option<Arc<Choreographer>>> = Mutex::new(None);
thread_local! { static INSTANCE: RefCell<Option<Arc<Choreographer>>> = const { RefCell::new(None) }; }
thread_local! { static SF_INSTANCE: RefCell<Option<Arc<Choreographer>>> = const { RefCell::new(None) }; }

/// The one original per-thread Choreographer allocation. Framework's typed
/// consumers call this object directly; APPs continue to use their SDK reference.
pub struct Choreographer { frames: Arc<FrameRuntime> }
impl Choreographer {
    /// Whether this Choreographer delivers on the supplied original Looper.
    pub(crate) fn is_bound_to(&self, queue: &native_handler_runtime::MessageQueue) -> bool {
        self.frames.queue.is_same_queue(queue)
    }
}

// Original Choreographer.sFrameDelay, shared by compensation and the
// non-vsync fallback. It is not a per-consumer baked-in timer value.
static FRAME_DELAY_MILLIS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(10);
/// Original shared volatile Choreographer frame delay.
pub fn frame_delay_millis()->i64{FRAME_DELAY_MILLIS.load(std::sync::atomic::Ordering::SeqCst)}
/// Original subtractFrameDelay, with the same volatile read and signed long subtraction.
pub fn subtract_frame_delay(delay:i64)->i64{
    let frame=frame_delay_millis();if delay<=frame{0}else{delay.wrapping_sub(frame)}
}

/// One original private Runnable object, with a stable post/remove identity.
/// Its inward closure need not retain its enclosing Root between queued calls.
pub struct RunnableCallback { callback: CallbackAction }
impl RunnableCallback {
    /// The action executes on this Choreographer's original existing Looper.
    pub fn new(call: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        Self { callback: CallbackAction::Rust(Arc::new(FrameAction {
            call: Box::new(move |_| call()), identity: None,
        })) }
    }
    /// Same original Runnable object as a published Handler descriptor. This
    /// preserves post/remove identity without allocating another Runnable or
    /// keeping a callback table. Captures or the paired original queued source
    /// independently root that exact allocation through final release RETURN.
    /// # Safety
    /// `object` is the canonical nonnull original Runnable allocation. Every
    /// escaped callback must independently root that SAME allocation through
    /// invocation/cancellation/final release RETURN, using `call` captures or
    /// the original queue's paired source lease. An inward closure may be weak;
    /// its outward source must then retain both the actual Runnable and code.
    /// This method stores only its comparison identity, never dereferences it.
    pub unsafe fn with_original_object(object: *const c_void,
        call: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        Self { callback: CallbackAction::Rust(Arc::new(FrameAction {
            call: Box::new(move |_| call()), identity: Some(object as usize),
        })) }
    }
}

pub(in crate::native_choreographer) struct FrameAction {
    call: Box<dyn Fn(i64) -> Result<(), CallbackFailure> + Send + Sync>,
    identity: Option<usize>,
}
/// One same-owner original FrameCallback, independent of an enclosing Root's
/// resident weak back-edge. Each accepted frame has its own whole-source lease.
pub struct FrameCallback { callback: CallbackAction }
impl FrameCallback {
    pub fn new(call: impl Fn(i64) -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        let action = Arc::new(FrameAction { call: Box::new(call), identity: None });
        Self { callback: CallbackAction::Rust(action) }
    }
}
impl Choreographer {
    /// Internal strong lease of this exact same Choreographer allocation, using
    /// the original SDK object's retain/release pair rather than another owner.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
    /// Retains the original Choreographer passed to a Framework constructor.
    /// # Safety
    /// The reference is a live lease issued by this owner.
    pub unsafe fn from_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput, "Invalid Choreographer reference")));
        }
        retain(reference.as_ptr());
        Ok(Arc::from_raw(reference.as_ptr().cast()))
    }
    /// Original getInstance, sharing the same APP-source TLS/MAIN and FrameRuntime
    /// as the SDK. This creates neither a second cache nor a new native receiver.
    pub fn get_instance() -> Result<Arc<Self>, CallbackFailure> {
        instance(VsyncSource::App)
    }
    /// Original getMainThreadInstance: query only, including from Binder threads.
    pub fn get_main_thread_instance() -> Option<Arc<Self>> {
        MAIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original getSfInstance uses the separate existing SurfaceFlinger TLS,
    /// not a new constructor, main Choreographer or independently cached owner.
    pub fn get_sf_instance() -> Result<Arc<Self>, CallbackFailure> {
        instance(VsyncSource::SurfaceFlinger)
    }
    /// Same FrameRuntime's original getVsyncId, with its active-frame contract.
    pub fn vsync_id(&self) -> i64 { self.frames.vsync_id() }
    /// Original getFrameIntervalNanos on this captured Choreographer's same frame dispatcher.
    pub fn frame_interval_nanos(&self) -> i64 { self.frames.frame_interval_nanos() }
    /// Original getFrameTimeNanos, on this same FrameRuntime and active frame.
    pub fn frame_time_nanos(&self) -> Result<i64, CallbackFailure> {
        self.frames.frame_time_nanos()
    }
    /// The original mFrameInfo object shared by Roots on this Choreographer's
    /// Looper. The returned lease contains the same record, never a copy.
    pub fn frame_info(&self) -> Arc<Mutex<crate::native_frame_info::FrameInfo>> {
        self.frames.frame_info.clone()
    }
    /// Original postCallback with an owned Rust Runnable. Its captures own the
    /// callback data through invocation, cancellation and failure retirement.
    pub fn post_callback(&self, category: i32, callback: &RunnableCallback)
        -> Result<(), CallbackFailure> {
        self.frames.post_with_source(category, &callback.callback, 0, 0, None)
    }
    /// Original zero-delay postCallback with an independent whole-consumer lease.
    /// Keep matching by the same Runnable object, not by this source reference.
    /// The lease stays through callback execution, exception unwind or cancellation.
    pub fn post_callback_with_source(&self, category: i32, callback: &RunnableCallback,
        source: &native_application_abi::SourceLease) -> Result<(), CallbackFailure> {
        self.post_delayed_callback_with_source(category, callback, 0, source)
    }
    /// Original postCallbackDelayed with the same independently retained Runnable.
    pub(crate) fn post_delayed_callback_with_source(&self, category: i32, callback: &RunnableCallback,
        delay: i64, source: &native_application_abi::SourceLease) -> Result<(), CallbackFailure> {
        self.frames.post_with_source(category, &callback.callback, 0, delay, Some(source))
    }
    /// Original removeCallbacks(category, same Runnable, null token). Removal
    /// retires the queued callback and whole-consumer leases outside mLock.
    pub fn remove_callbacks(&self, category: i32, callback: &RunnableCallback)
        -> Result<(), CallbackFailure> {
        self.frames.remove_action(category, Some(&callback.callback), None)
    }
    /// Original postCallbackDelayed with a nonnull SAME Drawable/Object token.
    /// This is the original record's language representation, not a token table
    /// or a changed SDK encoding. Runnable and token sources retire outside mLock.
    /// # Safety
    /// token is the live unique API identity of the original object; token_source
    /// roots that SAME allocation, while source roots the actual Runnable/code.
    pub unsafe fn post_callback_with_object_token(&self, category: i32,
        callback: &RunnableCallback, token: *const c_void,
        token_source: &native_application_abi::SourceLease, delay_millis: i64,
        source: &native_application_abi::SourceLease) -> Result<(), CallbackFailure> {
        self.frames.post_with_object_token(category, &callback.callback, token as usize,
            token_source, delay_millis, source)
    }
    /// Original removeCallbacks(category, action-or-null, SAME nonnull object).
    /// Only the identity is compared; no Drawable getter/callback runs in mLock.
    /// # Safety
    /// token is the live same original nonnull object identity through removal.
    pub unsafe fn remove_callbacks_for_object_token(&self, category: i32,
        callback: Option<&RunnableCallback>, token: *const c_void)
        -> Result<(), CallbackFailure> {
        self.frames.remove_object_token(category,
            callback.map(|callback| &callback.callback), token as usize)
    }
    /// Original postFrameCallback posts at CALLBACK_ANIMATION with its non-null
    /// FRAME_CALLBACK_TOKEN. It uses the same original FrameRuntime mLock/queue.
    pub fn post_frame_callback_with_source(&self, callback: &FrameCallback,
        source: &native_application_abi::SourceLease) -> Result<(), CallbackFailure> {
        self.post_delayed_frame_callback_with_source(callback, 0, source)
    }
    /// Original postFrameCallbackDelayed with the same frame token and Looper.
    pub fn post_delayed_frame_callback_with_source(&self, callback: &FrameCallback,
        delay_millis: i64, source: &native_application_abi::SourceLease) -> Result<(), CallbackFailure> {
        self.frames.post_with_source(1, &callback.callback, 1, delay_millis, Some(source))
    }
    /// Original removeFrameCallback matches both the same callback and token,
    /// unlike removeCallbacks(Runnable, null)'s delayed-message removal branch.
    pub fn remove_frame_callback(&self, callback: &FrameCallback) -> Result<(), CallbackFailure> {
        self.frames.remove_action(1, Some(&callback.callback), Some(1))
    }
}

fn instance(source: VsyncSource) -> Result<Arc<Choreographer>, CallbackFailure> {
    let configuration = CONFIGURATION.get_or_try_init(|| -> Result<Configuration, CallbackFailure> {
        Ok(Configuration {
            use_vsync: native_system_properties::get_boolean("debug.choreographer.vsync", true).map_err(CallbackFailure::new)?,
            use_frame_time: native_system_properties::get_boolean("debug.choreographer.frametime", true).map_err(CallbackFailure::new)?,
            skip_warning: native_system_properties::get_int("debug.choreographer.skipwarning", 30).map_err(CallbackFailure::new)?,
        })
    })?;
    let existing = match source {
        VsyncSource::App => INSTANCE.with(|slot| slot.borrow().clone()),
        VsyncSource::SurfaceFlinger => SF_INSTANCE.with(|slot| slot.borrow().clone()),
    };
    if let Some(owner) = existing { return Ok(owner); }
    let queue = Looper::current_queue().ok_or_else(|| native_throwable_sdk::illegal_state_message(
        Some(&"The current thread must have a looper!".to_utf16_vec())))?;
    let handler = queue.create_handler(false, false);
    let frames = FrameRuntime::new(queue.clone(), handler, configuration.use_vsync,
        configuration.use_frame_time, configuration.skip_warning);
    let receiver = if configuration.use_vsync {
        Some(DisplayEventReceiver::new_vsync(&queue,
            Arc::new(FrameDisplayEventReceiver::new(&frames)), source).map_err(|status|
            native_throwable_sdk::runtime_exception_message(Some(
                &format!("Failed to initialize display event receiver.  status={status}").to_utf16_vec())))?)
    } else { None };
    if let Some(receiver) = receiver { frames.install_receiver(receiver); }
    // Choreographer and DisplayManagerGlobal are owners in the same Framework
    // product: use the existing Rust getter/cache and its original owned failure,
    // not the old projection C bridge's CreationError wrapped as a native error.
    let display_manager = crate::native_display_manager_global::global_instance()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let display_info = display_manager.get_display_info(0)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let refresh_rate = display_info.refresh_rate()
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let frame_interval = (1_000_000_000_f32 / refresh_rate) as i64;
    let divisor = native_system_properties::get_int("debug.hwui.fps_divisor", 1).map_err(CallbackFailure::new)?.max(1);
    // HardwareRenderer.setFPSDivisor's actual original Native owner operation. It does not
    // create a RenderThread, duplicate Properties, or bypass an existing RenderThread queue.
    frames.set_constructor_values(frame_interval, divisor);
    // Original inherited HardwareRenderer static call also uses its already
    // shared initialization/hook. Keep the Rust owner boundary rather than
    // skipping it with another private Rust->C language call.
    crate::native_hardware_renderer::set_rt_animations_enabled(divisor <= 1);
    let owner = Arc::new(Choreographer { frames });
    owner.frames.install_original_owner(&owner);
    match source {
        VsyncSource::App => {
            if Looper::is_current_main_thread() {
                *MAIN.lock().unwrap_or_else(|error| error.into_inner()) = Some(owner.clone());
            }
            INSTANCE.with(|slot| *slot.borrow_mut() = Some(owner.clone()));
        }
        VsyncSource::SurfaceFlinger => SF_INSTANCE.with(|slot| *slot.borrow_mut() = Some(owner.clone())),
    }
    Ok(owner)
}

unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Choreographer>()); }
unsafe extern "C" fn release(data: *const c_void) { Arc::decrement_strong_count(data.cast::<Choreographer>()); }

/// Native inward binding to the same original Choreographer. TLS/MAIN and escaped/
/// active leases retain the original owner; a callback-member cache cannot close a
/// Choreographer→queued callback→AnimationHandler→Choreographer permanent Arc cycle.
// Erased at this cross-owner inward edge: a concrete Weak<Choreographer> would make
// every holder's auto-trait proof descend through the whole frame-callback state.
pub struct ChoreographerBinding { owner: std::sync::Weak<dyn std::any::Any + Send + Sync> }
impl ChoreographerBinding {
    /// Borrows the exact original owner allocation without consuming its SDK strong.
    /// # Safety
    /// reference is a live same-version SDK object produced by this Choreographer's
    /// real getInstance/getSfInstance. Function checks are defense in depth, not proof
    /// that an arbitrary caller-created raw Reference points to a valid allocation.
    pub unsafe fn from_sdk_reference(reference: &Reference) -> Option<Self> {
        if !reference.has_class(REFERENCE_CLASS.identity()) { return None; }
        let same = std::mem::ManuallyDrop::new(Arc::from_raw(reference.as_ptr().cast::<Choreographer>()));
        let strong: Arc<Choreographer> = Arc::clone(&same);
        let erased: Arc<dyn std::any::Any + Send + Sync> = strong;
        Some(Self { owner: Arc::downgrade(&erased) })
    }
    /// One owned strong of the same live owner. No TLS construction, new FrameRuntime
    /// or replacement object is performed when the original allocation has retired.
    pub fn rooted(&self) -> Option<Reference> {
        let same = self.owner.upgrade()?.downcast::<Choreographer>().ok()?;
        Some(unsafe { Reference::from_class_parts(Arc::into_raw(same).cast(), retain, release, REFERENCE_CLASS.identity()) })
    }
}

/// # Safety
/// Output is writable for the synchronous call; success transfers one shared owner reference.
// API: M:android.view.Choreographer#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_choreographer_get_instance(output: *mut Reference) -> *mut c_void {
    get_instance(VsyncSource::App, output)
}

/// Separate SurfaceFlinger-source ThreadLocal identity used by WMS animation threads.
/// # Safety
/// Output is writable for the synchronous call; success transfers one shared owner reference.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_choreographer_get_sf_instance(output: *mut Reference) -> *mut c_void {
    get_instance(VsyncSource::SurfaceFlinger, output)
}

unsafe fn get_instance(source: VsyncSource, output: *mut Reference) -> *mut c_void {
    match instance(source) {
        Ok(owner) => { output.write(unsafe { Reference::from_class_parts(Arc::into_raw(owner).cast(), retain, release, REFERENCE_CLASS.identity()) }); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// # Safety
/// `owner` is a retained Choreographer reference; `callback` is borrowed for this call.
#[no_mangle]
pub unsafe extern "C" fn native_choreographer_post(owner: *const c_void, category: i32,
    callback: *const Callback, token: u8, delay_millis: i64) -> *mut c_void {
    match (*owner.cast::<Choreographer>()).frames.post(category, &*callback, token, delay_millis) {
        Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
    }
}

/// # Safety
/// `owner` is retained; `callback` is null or borrowed for this call.
#[no_mangle]
pub unsafe extern "C" fn native_choreographer_remove(owner: *const c_void, category: i32,
    callback: *const Callback, token: i32) -> *mut c_void {
    let callback = callback.as_ref();
    let token = (token >= 0).then_some(token as u8);
    match (*owner.cast::<Choreographer>()).frames.remove(category, callback, token) {
        Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
    }
}

/// # Safety
/// `owner` is retained; `output` is writable for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_choreographer_frame_time_nanos(owner: *const c_void,
    output: *mut i64) -> *mut c_void {
    match (*owner.cast::<Choreographer>()).frames.frame_time_nanos() {
        Ok(time) => { output.write(time); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// # Safety
/// `owner` is a retained Choreographer reference.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_choreographer_frame_interval_nanos(owner: *const c_void) -> i64 {
    (*owner.cast::<Choreographer>()).frames.frame_interval_nanos()
}

/// # Safety
/// `owner` is a retained Choreographer reference.
#[no_mangle]
pub unsafe extern "C" fn native_choreographer_vsync_id(owner: *const c_void) -> i64 {
    (*owner.cast::<Choreographer>()).frames.vsync_id()
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
