// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless AppStandbyInternal LocalService client. Controller state stays in its original owner.

#[cfg(not(native_services_image))]
extern crate self as native_appstandby_internal_client;

use native_framework::native_local_services::LocalService;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// Original LocalServices name.
pub const NAME: &str = "com.android.server.usage.AppStandbyInternal";
/// Provider methods consumed by the reached Alarm/AppStateTracker path.
#[repr(C)]
pub struct Table {
    /// Original current disabled-or-charging parole decision.
    pub is_in_parole: unsafe extern "C" fn(*mut c_void) -> bool,
    /// Adds one original identity, retaining it with no immediate replay.
    pub add_listener: unsafe extern "C" fn(*mut c_void, ListenerRegistration),
}

/// Original listener methods on AppStandby's Handler or current callback thread.
pub trait AppIdleStateChangeCallback: Send + Sync {
    /// An app's standby bucket changed.
    fn on_app_idle_state_changed(&self, package: &str, user: i32, idle: bool,
        bucket: i32, reason: i32) -> Result<(), CallbackFailure>;
    /// Default original optional callback.
    fn on_parole_state_changed(&self, _paroled: bool) -> Result<(), CallbackFailure> { Ok(()) }
    /// Optional notification after this same listener's bucket callback for a user interaction.
    fn on_user_interaction_started(&self, _package: &str, _user: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Default original optional quota-bump callback.
    fn trigger_temporary_quota_bump(&self, _package: &str, _user: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
}
/// One listener allocation. Clones retain its identity, not merely the callback function address.
#[derive(Clone)]
pub struct AppIdleStateChangeListener(Arc<Arc<dyn AppIdleStateChangeCallback>>);
impl AppIdleStateChangeListener {
    /// Creates a listener; does not register it or read controller state.
    pub fn new(callback: Arc<dyn AppIdleStateChangeCallback>) -> Self { Self(Arc::new(callback)) }
}
/// Provider-owned reference to the callback; no Rust object/vtable crosses this C boundary.
#[repr(C)]
pub struct ListenerRegistration {
    context: *const c_void,
    changed: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, bool, i32, i32) -> *mut c_void,
    paroled: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    user_interaction: unsafe extern "C" fn(*const c_void, *const u8, usize, i32) -> *mut c_void,
    quota: unsafe extern "C" fn(*const c_void, *const u8, usize, i32) -> *mut c_void,
    release: unsafe extern "C" fn(*const c_void),
}
/// Provider-side lease preserving the actual listener identity and exception carrier.
pub struct RetainedListener(ListenerRegistration);
unsafe impl Send for RetainedListener {}
unsafe impl Sync for RetainedListener {}
impl RetainedListener {
    /// # Safety
    /// Registration is unconsumed and its resident functions describe the same live listener.
    pub unsafe fn from_owned(registration: ListenerRegistration) -> Self { Self(registration) }
    /// Original object identity, shared by all references to this listener.
    pub fn identity(&self) -> *const c_void { self.0.context }
    /// Calls the original bucket callback without changing thread or identity.
    pub fn changed(&self, package: &str, user: i32, idle: bool, bucket: i32, reason: i32)
        -> Result<(), CallbackFailure> {
        outcome(unsafe { (self.0.changed)(self.0.context, package.as_ptr(), package.len(),
            user, idle, bucket, reason) })
    }
    /// Calls the optional original parole callback.
    pub fn paroled(&self, value: bool) -> Result<(), CallbackFailure> {
        outcome(unsafe { (self.0.paroled)(self.0.context, value) })
    }
    /// Calls the optional original user-interaction callback on the same listener object.
    pub fn user_interaction(&self, package: &str, user: i32) -> Result<(), CallbackFailure> {
        outcome(unsafe { (self.0.user_interaction)(self.0.context,
            package.as_ptr(), package.len(), user) })
    }
    /// Calls the optional original quota-bump callback.
    pub fn quota(&self, package: &str, user: i32) -> Result<(), CallbackFailure> {
        outcome(unsafe { (self.0.quota)(self.0.context, package.as_ptr(), package.len(), user) })
    }
}
impl Drop for RetainedListener {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}
fn outcome(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
fn transfer(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}
unsafe extern "C" fn changed(context: *const c_void, bytes: *const u8, length: usize,
    user: i32, idle: bool, bucket: i32, reason: i32) -> *mut c_void {
    let callback = &*context.cast::<Arc<dyn AppIdleStateChangeCallback>>();
    let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length));
    transfer(callback.on_app_idle_state_changed(package, user, idle, bucket, reason))
}
unsafe extern "C" fn paroled(context: *const c_void, value: bool) -> *mut c_void {
    transfer((*context.cast::<Arc<dyn AppIdleStateChangeCallback>>()).on_parole_state_changed(value))
}
unsafe extern "C" fn user_interaction(context: *const c_void, bytes: *const u8,
    length: usize, user: i32) -> *mut c_void {
    let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length));
    transfer((*context.cast::<Arc<dyn AppIdleStateChangeCallback>>())
        .on_user_interaction_started(package, user))
}
unsafe extern "C" fn quota(context: *const c_void, bytes: *const u8, length: usize, user: i32)
    -> *mut c_void {
    let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length));
    transfer((*context.cast::<Arc<dyn AppIdleStateChangeCallback>>())
        .trigger_temporary_quota_bump(package, user))
}
unsafe extern "C" fn release(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Arc<dyn AppIdleStateChangeCallback>>()));
}
/// Lease of the one registered AppStandbyController; no state or cache is copied.
pub struct AppStandbyInternal(LocalService);
impl AppStandbyInternal {
    /// Original nullable LocalServices lookup.
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(Self) }
    /// Reads the original live parole decision.
    pub fn is_in_parole(&self) -> bool {
        unsafe { (self.0.table::<Table>().is_in_parole)(self.0.context()) }
    }
    /// Registers by object identity. Provider consumes the reference even for a duplicate.
    pub fn add_listener(&self, listener: &AppIdleStateChangeListener) {
        let registration = ListenerRegistration { context: Arc::into_raw(listener.0.clone()).cast(),
            changed, paroled, user_interaction, quota, release };
        unsafe { (self.0.table::<Table>().add_listener)(self.0.context(), registration); }
    }
}
