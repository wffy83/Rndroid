// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Choreographer.java
// Copyright (C) 2011 The Android Open Source Project

//! Stateless C reference to the shared Framework Choreographer; no TLS or frame state here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_choreographer_client;

#[cfg(not(native_framework_libcore))]
#[path = "callback_abi.rs"]
mod callback_abi;
#[cfg(native_framework_libcore)]
use crate::native_choreographer::callback_abi;
use callback_abi::Callback;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::{ManuallyDrop, MaybeUninit}, sync::{Arc, Weak}};
#[cfg(native_framework_libcore)]
use crate::native_choreographer::native_choreographer_frame_interval_nanos;
#[cfg(native_framework_libcore)]
use crate::native_choreographer::native_choreographer_get_sf_instance;
extern "C" {
    fn native_choreographer_get_instance(output: *mut Reference) -> *mut c_void;
    #[cfg(not(native_framework_libcore))]
    fn native_choreographer_get_sf_instance(output: *mut Reference) -> *mut c_void;
    fn native_choreographer_post(owner: *const c_void, category: i32, callback: *const Callback,
        token: u8, delay_millis: i64) -> *mut c_void;
    fn native_choreographer_remove(owner: *const c_void, category: i32, callback: *const Callback,
        token: i32) -> *mut c_void;
    fn native_choreographer_frame_time_nanos(owner: *const c_void, output: *mut i64) -> *mut c_void;
    #[cfg(not(native_framework_libcore))] fn native_choreographer_frame_interval_nanos(owner: *const c_void) -> i64;
    fn native_choreographer_vsync_id(owner: *const c_void) -> i64;
}
/// Original input phase.
pub const CALLBACK_INPUT: i32 = 0;
/// Original animation phase; FrameCallback actions are posted here.
pub const CALLBACK_ANIMATION: i32 = 1;
/// Original insets animation phase.
pub const CALLBACK_INSETS_ANIMATION: i32 = 2;
/// Original traversal phase.
pub const CALLBACK_TRAVERSAL: i32 = 3;
/// Original commit phase.
pub const CALLBACK_COMMIT: i32 = 4;

struct ClientAction { call: Box<dyn Fn(i64) -> Result<(), CallbackFailure> + Send + Sync> }
unsafe extern "C" fn action_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ClientAction>());
}
unsafe extern "C" fn action_release(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<ClientAction>());
}
unsafe extern "C" fn action_invoke(data: *const c_void, frame_time: i64) -> *mut c_void {
    match ((*data.cast::<ClientAction>()).call)(frame_time) {
        Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
    }
}
fn action(call: impl Fn(i64) -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Callback {
    let owner = Arc::new(ClientAction { call: Box::new(call) });
    Callback { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts( Arc::into_raw(owner).cast(), action_retain,
        action_release )) }, invoke: action_invoke }
}
/// One original FrameCallback object identity, retained until every posted callback is consumed.
pub struct FrameCallback { action: Callback }
impl Clone for FrameCallback {
    fn clone(&self) -> Self { Self { action: self.action.clone() } }
}
impl FrameCallback {
    /// The caller's action runs on the Choreographer's existing Looper, not a new executor.
    pub fn new(call: impl Fn(i64) -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        Self { action: action(call) }
    }
    /// Inward original-object binding. This keeps no queued/caller root by itself;
    /// upgrading an existing live action never creates another callback identity.
    pub fn downgrade(&self) -> FrameCallbackBinding {
        // This private action is constructed only by action(ClientAction) above.
        // ManuallyDrop borrows its existing owned strong without consuming it.
        let same = ManuallyDrop::new(unsafe {
            Arc::from_raw(self.action.object.as_ptr().cast::<ClientAction>())
        });
        FrameCallbackBinding { action: Arc::downgrade(&same) }
    }
}
/// Original FrameCallback's inward weak binding. Queued/active strong callbacks
/// still retain their actual action and its captured original handler/object roots.
pub struct FrameCallbackBinding { action: Weak<ClientAction> }
impl FrameCallbackBinding {
    /// Returns another strong lease of the same live action, with the original ops.
    /// A retired callback is not silently recreated or executed by this SDK.
    pub fn upgrade(&self) -> Option<FrameCallback> {
        self.action.upgrade().map(|same| FrameCallback { action: Callback {
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts( Arc::into_raw(same).cast(), action_retain,
                action_release )) }, invoke: action_invoke } })
    }
}
/// One original Runnable identity for postCallback/removeCallbacks.
pub struct RunnableCallback { action: Callback }
impl Clone for RunnableCallback {
    fn clone(&self) -> Self { Self { action: self.action.clone() } }
}
impl RunnableCallback {
    /// The action's frame time is available through its Choreographer during dispatch.
    pub fn new(call: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        Self { action: action(move |_| call()) }
    }
}
fn result(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

/// Retains the original per-thread owner across framework consumers in this process.
#[derive(Clone)]
pub struct Choreographer { owner: SharedReference }
impl Choreographer {
    /// Adopts one strong of the actual original shared owner without recreating it.
    /// # Safety
    /// reference transfers exactly one valid same-version getInstance/getSfInstance
    /// allocation or an original platform binding's retained strong, adopted once.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self { Self { owner: SharedReference::from_owned(reference) } }
    /// Retains this exact process-shared Choreographer for another Framework owner. The
    /// receiver must release the returned reference after its own lifetime ends.
    pub fn retained_owner_reference(&self) -> Reference { self.owner.clone().into_reference() }
    /// Original APP-source getInstance; requires the calling thread's existing Looper.
    pub fn get_instance() -> Result<Self, CallbackFailure> {
        Self::get(native_choreographer_get_instance)
    }
    /// Original independent SF-source ThreadLocal used by WindowAnimator and
    /// SurfaceAnimationRunner on their respective existing AnimationThread Loopers.
    pub fn get_sf_instance() -> Result<Self, CallbackFailure> {
        Self::get(native_choreographer_get_sf_instance)
    }
    fn get(call: unsafe extern "C" fn(*mut Reference) -> *mut c_void) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let error = unsafe { call(output.as_mut_ptr()) };
        if error.is_null() { Ok(unsafe { Self::from_owned_reference(output.assume_init()) }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
    /// Posts the same FrameCallback object for the next animation phase.
    pub fn post_frame_callback(&self, callback: &FrameCallback) -> Result<(), CallbackFailure> {
        self.post_frame_callback_delayed(callback, 0)
    }
    /// Original postFrameCallbackDelayed; delay is in Android uptime milliseconds.
    pub fn post_frame_callback_delayed(&self, callback: &FrameCallback, delay_millis: i64)
        -> Result<(), CallbackFailure> {
        result(unsafe { native_choreographer_post(self.owner.as_ptr(), CALLBACK_ANIMATION,
            &callback.action, 1, delay_millis) })
    }
    /// Removes every queued occurrence of this FrameCallback object; a scheduled vsync remains.
    pub fn remove_frame_callback(&self, callback: &FrameCallback) -> Result<(), CallbackFailure> {
        result(unsafe { native_choreographer_remove(self.owner.as_ptr(), CALLBACK_ANIMATION,
            &callback.action, 1) })
    }
    /// Posts a Runnable into one original Choreographer phase.
    pub fn post_callback(&self, category: i32, callback: &RunnableCallback,
        delay_millis: i64) -> Result<(), CallbackFailure> {
        result(unsafe { native_choreographer_post(self.owner.as_ptr(), category,
            &callback.action, 0, delay_millis) })
    }
    /// Removes matching Runnable callbacks in one phase, or all when callback is absent.
    pub fn remove_callbacks(&self, category: i32, callback: Option<&RunnableCallback>)
        -> Result<(), CallbackFailure> {
        result(unsafe { native_choreographer_remove(self.owner.as_ptr(), category,
            callback.map_or(std::ptr::null(), |value| &value.action), -1) })
    }
    /// Last delivered interval; before the first frame this matches Android's initial zero.
    pub fn get_frame_interval_nanos(&self) -> i64 {
        unsafe { native_choreographer_frame_interval_nanos(self.owner.as_ptr()) }
    }
    /// Valid only while a callback is executing on this Choreographer.
    pub fn get_frame_time_nanos(&self) -> Result<i64, CallbackFailure> {
        let mut value = 0;
        result(unsafe { native_choreographer_frame_time_nanos(self.owner.as_ptr(), &mut value) })?;
        Ok(value)
    }
    /// Original getFrameTime millisecond projection.
    pub fn get_frame_time(&self) -> Result<i64, CallbackFailure> {
        self.get_frame_time_nanos().map(|time| time / 1_000_000)
    }
    /// SurfaceFlinger frame-timeline identity retained for the current callback frame.
    pub fn get_vsync_id(&self) -> i64 {
        unsafe { native_choreographer_vsync_id(self.owner.as_ptr()) }
    }
}
