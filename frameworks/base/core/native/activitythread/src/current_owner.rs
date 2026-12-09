// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread's original process-current strong reference, in its existing shared DSO.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_thread_current_abi::{ProcessName, Reference};
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// ActivityThread's actual mCoreSettings and mCoreSettingsLock. This field is
/// owned by its Dispatcher; process-current publication only issues a reader
/// on that SAME state, never a second settings table or a fallback cache.
pub struct CoreSettingsState {
    monitor: parking_lot::ReentrantMutex<()>,
    value: Mutex<Option<crate::native_bundle_object::BundleReference>>,
}
impl Default for CoreSettingsState {
    fn default() -> Self { Self { monitor: parking_lot::ReentrantMutex::new(()), value: Mutex::new(None) } }
}
impl CoreSettingsState {
    /// Replace this same mCoreSettings under its original monitor; retire the old Bundle outside it.
    pub fn replace(&self, value: Option<crate::native_bundle_object::BundleReference>) {
        let retired = {
            let _original_lock = self.monitor.lock();
            std::mem::replace(&mut *self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner), value)
        };
        drop(retired);
    }
    /// Retain the same nullable original Bundle, not a copy of its settings.
    pub fn original(&self) -> Option<crate::native_bundle_object::BundleReference> {
        let _original_lock = self.monitor.lock();
        self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Read the original integer setting or default while retaining its Bundle.
    pub fn get_int(&self, key: &str, default: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let _original_lock = self.monitor.lock();
        let value = self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match value { None => Ok(default), Some(value) => value.get_int(key, default) }
    }
    /// Read the original float setting or default with the same monitor and Bundle failure guard.
    pub fn get_float(&self, key: &str, default: f32) -> Result<f32, native_handler_runtime::CallbackFailure> {
        let _original_lock = self.monitor.lock();
        let value = self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match value { None => Ok(default), Some(value) => value.get_float(key, default) }
    }
}

struct Current {
    reference: Reference,
    // A same-platform allocator-specific field reader, atomically published with its
    // original owner Reference. It is not a second mSystemThread value or registry.
    system_thread: unsafe fn(*const c_void) -> bool,
    package_name: unsafe fn(*const c_void) -> Option<String>,
    core_setting: unsafe fn(*const c_void, &str, i32) -> Result<i32, native_handler_runtime::CallbackFailure>,
    core_setting_float: unsafe fn(*const c_void, &str, f32) -> Result<f32, native_handler_runtime::CallbackFailure>,
    handler: unsafe fn(*const c_void) -> (native_handler_runtime::Handler,
        std::sync::Weak<dyn std::any::Any + Send + Sync>),
    instrumentation: unsafe fn(*const c_void) -> Option<Arc<dyn std::any::Any + Send + Sync>>,
    activity: unsafe fn(*const c_void, Option<&binder::SpIBinder>) -> Option<native_application_abi::Reference>,
    task_fragment: unsafe fn(*const c_void, Option<&binder::SpIBinder>) -> Option<binder::SpIBinder>,
}
// attach transfers a thread-safe owner reference. Callback code outlives all retained readers.
unsafe impl Send for Current {}
unsafe impl Sync for Current {}
impl Drop for Current {
    fn drop(&mut self) { unsafe { (self.reference.release)(self.reference.object); } }
}
static CURRENT: Mutex<Option<Arc<Current>>> = Mutex::new(None);

/// Same-platform strong lease on ActivityThread's one original process-current object.
/// It does not snapshot mSystemThread or construct another current-thread state.
#[derive(Clone)]
pub struct CurrentActivityThreadLease(Arc<Current>);
impl CurrentActivityThreadLease {
    /// Original getActivity on this same main-owned mActivities. No map is copied.
    /// # Safety
    /// Called on the attached main Looper, just like the original lifecycle consumer.
    pub unsafe fn get_activity(&self, token: Option<&binder::SpIBinder>)
        -> Option<native_application_abi::Reference> {
        (self.0.activity)(self.0.reference.object, token)
    }
    /// Reads getActivityClient(token).mTaskFragmentToken, or null for a missing record.
    /// # Safety
    /// Called on the same attached main Looper; no Rc/RefCell crosses threads.
    pub unsafe fn activity_task_fragment_token(&self, token: Option<&binder::SpIBinder>)
        -> Option<binder::SpIBinder> {
        (self.0.task_fragment)(self.0.reference.object, token)
    }
    /// Original getInstrumentation reads this same ActivityThread's nullable field.
    /// The temporary field clone does not publish a replacement or retain another thread.
    pub fn get_instrumentation(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        unsafe { (self.0.instrumentation)(self.0.reference.object) }
    }
    /// ActivityThread.getHandler's original resident H and constructor-issued
    /// enclosing allocation. WindowTokenClient keeps this inward binding, then
    /// roots that same enclosing owner only on its outgoing/queued H work.
    /// Storing a source-bearing H back into a Service field would form
    /// AT.services -> Service -> WindowToken.mH -> AT after removal of GC.
    pub fn get_handler_for_window_token(&self) -> (native_handler_runtime::Handler,
        std::sync::Weak<dyn std::any::Any + Send + Sync>) {
        unsafe { (self.0.handler)(self.0.reference.object) }
    }

    /// Invokes this same allocation's field reader while keeping its original owner alive.
    /// No consumer interprets the opaque Dispatcher layout or copies its Boolean state.
    pub fn is_system(&self) -> bool {
        unsafe { (self.0.system_thread)(self.0.reference.object) }
    }

    /// Reads this same ActivityThread's nullable bound ApplicationInfo package name.
    /// No Context package or synthetic system provider facts replace mBoundApplication.
    pub fn package_name(&self) -> Option<String> {
        unsafe { (self.0.package_name)(self.0.reference.object) }
    }

    /// Original ActivityThread.getIntCoreSetting under that same object's field lock.
    pub fn get_int_core_setting(&self, key: &str, default: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.core_setting)(self.0.reference.object, key, default) }
    }
    /// Read this same current ActivityThread's float core setting, retaining its owner on failure.
    pub fn get_float_core_setting(&self, key: &str, default: f32) -> Result<f32, native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.core_setting_float)(self.0.reference.object, key, default) }
    }
}

/// Original currentActivityThread: null before attach is legal. Readers retain the same
/// Current Arc, and no original-owner call or final release occurs under CURRENT's lock.
pub fn current_activity_thread() -> Option<CurrentActivityThreadLease> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().cloned()
        .map(CurrentActivityThreadLease)
}

/// Original ActivityThread.isSystem: no current instance before attach is legal false.
pub fn is_system() -> bool {
    current_activity_thread().map_or(false, |current| current.is_system())
}

/// AppGlobals.getIntCoreSetting: an absent current ActivityThread uses the original default.
/// The stored setting is read on the caller; there is no H hop or second settings cache.
pub fn get_int_core_setting(key: &str, default: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
    current_activity_thread().map_or(Ok(default), |current| current.get_int_core_setting(key, default))
}
/// Original AppGlobals.getFloatCoreSetting on the same nullable current owner.
pub fn get_float_core_setting(key: &str, default: f32) -> Result<f32, native_handler_runtime::CallbackFailure> {
    current_activity_thread().map_or(Ok(default), |current| current.get_float_core_setting(key, default))
}

/// # Safety
/// value transfers one non-null, retained ActivityThread reference satisfying its ABI;
/// system_thread reads only that allocating owner's canonical field on the calling thread.
/// package_name reads its original nullable bound ApplicationInfo while the same owner is live.
/// core_setting reads the same object's mCoreSettings under its original field lock.
/// handler reads its original resident mH and issues the same enclosing allocation's
/// inward weak binding. Every escaping/queued reader roots it before actual dispatch.
/// instrumentation clones the same owner's original mInstrumentation under its field lock.
/// activity/task_fragment read only the same main-owned records, on the original main Looper.
/// Call at attach's original sCurrentActivityThread assignment, after construction and before
/// RuntimeInit.setApplicationObject/AMS attach or system Application initialization.
// The existing owner reference and its selected typed callbacks are one original
// publication contract. Keep callers/signature unchanged rather than a parameter bag.
#[allow(clippy::too_many_arguments)]
pub unsafe fn publish_current_activity_thread(value: Reference,
    system_thread: unsafe fn(*const c_void) -> bool,
    package_name: unsafe fn(*const c_void) -> Option<String>,
    core_setting: unsafe fn(*const c_void, &str, i32) -> Result<i32, native_handler_runtime::CallbackFailure>,
    core_setting_float: unsafe fn(*const c_void, &str, f32) -> Result<f32, native_handler_runtime::CallbackFailure>,
    handler: unsafe fn(*const c_void) -> (native_handler_runtime::Handler,
        std::sync::Weak<dyn std::any::Any + Send + Sync>),
    instrumentation: unsafe fn(*const c_void) -> Option<Arc<dyn std::any::Any + Send + Sync>>,
    activity: unsafe fn(*const c_void, Option<&binder::SpIBinder>) -> Option<native_application_abi::Reference>,
    task_fragment: unsafe fn(*const c_void, Option<&binder::SpIBinder>) -> Option<binder::SpIBinder>) {
    let replacement = Arc::new(Current { reference: value, system_thread, package_name, core_setting, core_setting_float, handler,
        instrumentation, activity, task_fragment });
    let previous = CURRENT.lock().unwrap_or_else(|e| e.into_inner()).replace(replacement);
    // Neither an ActivityThread destructor nor a reader callback runs under the field lock.
    drop(previous);
}
#[no_mangle]
pub extern "C" fn native_activity_thread_current_acquire() -> *const c_void {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .map_or(std::ptr::null(), |value| Arc::into_raw(value.clone()).cast())
}
/// # Safety
/// current consumes one non-null acquired reference; other readers keep their own references.
#[no_mangle]
pub unsafe extern "C" fn native_activity_thread_current_release(current: *const c_void) {
    drop(Arc::from_raw(current.cast::<Current>()));
}
/// # Safety
/// current is retained through this synchronous call; report borrows the nullable UTF-16 name
/// only during the callback and cannot unwind. No process-field lock spans the owner callback.
#[no_mangle]
pub unsafe extern "C" fn native_activity_thread_current_name(current: *const c_void,
    context: *mut c_void, report: ProcessName) {
    let current = &(*current.cast::<Current>()).reference;
    (current.process_name)(current.object, context, report);
}
/// # Safety
/// current is retained through the call. report borrows the nullable UTF-16 package only
/// until it returns and cannot unwind; the original owner remains live during both reads.
// API: M:android.app.ActivityThread#currentPackageName()
#[no_mangle]
pub unsafe extern "C" fn native_activity_thread_current_package_name(current: *const c_void,
    context: *mut c_void, report: ProcessName) {
    let current = &*current.cast::<Current>();
    let package = (current.package_name)(current.reference.object)
        .map(|name| name.to_utf16_vec());
    let (units, length) = package.as_ref()
        .map_or((std::ptr::null(), 0), |name| (name.as_ptr(), name.len()));
    report(context, package.is_some(), units, length);
}
/// # Safety
/// current is retained for the call and implements the selected absent/inactive profiler path.
#[no_mangle]
pub unsafe extern "C" fn native_activity_thread_current_stop_profiling(current: *const c_void) {
    let current = &(*current.cast::<Current>()).reference;
    (current.stop_profiling)(current.object);
}
