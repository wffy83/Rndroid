// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK facade for the original Context-selected TetheringManager and callback objects.
mod abi;
use abi::{Callback, Complete, Executor, Work};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
/// Reached immutable Network wire value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Network {
    /// Original API-34 Network netId.
    pub net_id: i32,
}
/// Client-local implementation of the real callback interface; no registration map here.
pub struct UpstreamCallback(Callback);
impl UpstreamCallback {
    /// Same callback identity is retained by register, queued dispatch and unregister.
    pub fn new<F>(callback: F) -> Self
        where F: Fn(Option<Network>) -> Result<(), CallbackFailure> + Send + Sync + 'static {
        // API: M:android.net.TetheringManager.TetheringEventCallback#onUpstreamChanged(android.net.Network)
        unsafe extern "C" fn invoke<F>(data: *const c_void, present: bool, id: i32) -> *mut c_void
            where F: Fn(Option<Network>) -> Result<(), CallbackFailure> {
            (*data.cast::<F>())(present.then_some(Network { net_id: id })).err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        Self(Callback { object: reference(Arc::new(callback)), upstream: invoke::<F> })
    }
}
/// Original client-local Executor Runnable projection.
pub type UpstreamTask = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
/// Original Executor implementation; no platform queue or thread state is compiled here.
pub type UpstreamExecutor = Arc<dyn Fn(UpstreamTask) -> Result<(), CallbackFailure> + Send + Sync>;
/// Actual escaping failure with its producer-declared IllegalState catch membership.
pub struct TetheringCallbackError { failure: CallbackFailure, illegal_state: bool }
impl TetheringCallbackError {
    /// Exact original shutdown catch membership.
    pub fn is_illegal_state(&self) -> bool { self.illegal_state }
    /// Transfers the same allocating Throwable lease, without reformatting/capturing it.
    pub fn into_callback_failure(self) -> CallbackFailure { self.failure }
}
impl std::fmt::Display for TetheringCallbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.failure.fmt(f) }
}
impl std::fmt::Debug for TetheringCallbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.failure.fmt(f) }
}
impl std::error::Error for TetheringCallbackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.failure) }
}
fn reference<T: Send + Sync>(value: Arc<T>) -> SharedReference {
    // API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
    unsafe extern "C" fn retain<T>(data: *const c_void) { Arc::increment_strong_count(data.cast::<T>()); }
    // API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
    unsafe extern "C" fn release<T>(data: *const c_void) { Arc::decrement_strong_count(data.cast::<T>()); }
    unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(value).cast(), retain::<T>, release::<T>,
    )) }
}
extern "C" {
    fn native_tethering_manager_sdk_register(manager: *const c_void, executor: *const Executor,
        observer: *const Callback, receive: Complete, output: *mut c_void);
    fn native_tethering_manager_sdk_unregister(manager: *const c_void,
        observer: *const Callback, receive: Complete, output: *mut c_void);
}
/// One retained original owner instance; no supplier, connector or callback-map state here.
#[derive(Clone)]
pub struct TetheringManager(native_application_abi::SharedReference, Option<native_application_abi::SharedReference>);
impl TetheringManager {
    /// Actual getSystemService object, never a second manager constructor or cache.
    pub fn from_reference(value: &Reference) -> Arc<Self> { Arc::new(Self(unsafe { native_application_abi::SharedReference::from_owned(value.clone()) }, None)) }
    /// Outward getSystemService lease retains the exact Context; the cache reference remains weak.
    pub fn from_reference_with_context(value: &Reference, context: &Reference) -> Arc<Self> {
        Arc::new(Self(
            unsafe { native_application_abi::SharedReference::from_owned(value.clone()) },
            Some(unsafe { native_application_abi::SharedReference::from_owned(context.clone()) }),
        ))
    }
    /// Same original API object's opaque retained view.
    pub fn reference(&self) -> Reference { let _context = &self.1; self.0.as_reference().clone() }
    /// Original executor/callback API, with its same object identities and failure lease.
    pub fn register_upstream_callback(&self, executor: UpstreamExecutor,
        callback: Arc<UpstreamCallback>) -> Result<(), TetheringCallbackError> {
        // API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
        unsafe extern "C" fn execute(data: *const c_void, work: Work) -> *mut c_void {
            let executor = &*data.cast::<UpstreamExecutor>();
            executor(Box::new(move || {
                // Capture the complete owned Work, including its accepted Runnable lease.
                let work = &work;
                let failure = (work.run)(work.object.as_ptr());
                if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
            })).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let executor = Executor { object: reference(Arc::new(executor)), execute };
        self.call(|receive, out| unsafe { native_tethering_manager_sdk_register(self.0.as_ptr(),
            &executor, &callback.0, receive, out) })
    }
    /// Original remove-before-IPC, keeping the same callback identity.
    pub fn unregister_upstream_callback(&self, callback: &Arc<UpstreamCallback>)
        -> Result<(), TetheringCallbackError> {
        self.call(|receive, out| unsafe { native_tethering_manager_sdk_unregister(self.0.as_ptr(),
            &callback.0, receive, out) })
    }
    fn call(&self, call: impl FnOnce(Complete, *mut c_void)) -> Result<(), TetheringCallbackError> {
        // API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
        unsafe extern "C" fn receive(out: *mut c_void, failure: *mut c_void, illegal_state: bool) {
            *out.cast::<Option<Result<(), TetheringCallbackError>>>() = Some(if failure.is_null() { Ok(()) }
                else { Err(TetheringCallbackError { failure: CallbackFailure::from_owned_handle(failure), illegal_state }) });
        }
        let mut result = None;
        call(receive, (&mut result as *mut Option<Result<(), TetheringCallbackError>>).cast());
        result.expect("original callback API synchronous completion")
    }
}
