// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached TetheringManager APIs, using its original single owner and callback maps.
use super::*;
use abi::{Callback, Complete, Created, Executor, PackageName, Supplier, Work};

unsafe fn reference<T>(value: Arc<T>) -> Reference {
    // API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
    unsafe extern "C" fn retain<T>(data: *const c_void) { Arc::increment_strong_count(data.cast::<T>()); }
    // API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
    unsafe extern "C" fn release<T>(data: *const c_void) { Arc::decrement_strong_count(data.cast::<T>()); }
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain::<T>, release::<T>) }
}
impl TetheringManager {
    /// Retains the same registry-created owner for the Context SDK projection.
    pub fn to_reference(self: &Arc<Self>) -> Reference {
        unsafe { reference(Arc::clone(self)) }
    }
}
// API: C:android.net.TetheringManager#<init>(android.content.Context,java.util.function.Supplier<android.os.IBinder>)
#[no_mangle]
/// Original public module-lib constructor with its real supplied lookup object.
/// # Safety
/// Context and supplier are non-null live API references, not Rust layouts.
pub unsafe extern "C" fn native_tethering_manager_sdk_new(context: *const Reference,
    package: PackageName, supplier: *const Supplier, receive: Created, output: *mut c_void) {
    let result = TetheringManager::new_with_supplier((*context).clone(), package, Some((*supplier).clone()));
    match result {
        Ok(manager) => { let manager = manager.to_reference(); receive(output, &manager, std::ptr::null_mut()); }
        Err(failure) => receive(output, std::ptr::null(), failure.into_owned_handle()),
    }
}
fn callback(value: &Callback) -> Arc<UpstreamCallback> {
    let dispatch = value.clone();
    let identity = value.object.clone();
    Arc::new(UpstreamCallback { api_identity: Some(identity), on_upstream: Arc::new(move |network| {
        // Borrow the whole callback so its reference, not a raw field, is captured.
        let dispatch = &dispatch;
        let failure = unsafe { (dispatch.upstream)(dispatch.object.as_ptr(),
            network.is_some(), network.map_or(0, |network| network.net_id)) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }) })
}
unsafe fn complete(result: Result<(), TetheringCallbackError>, receive: Complete, output: *mut c_void) {
    match result { Ok(()) => receive(output, std::ptr::null_mut(), false),
        Err(error) => { let illegal = error.is_illegal_state();
            receive(output, error.into_callback_failure().into_owned_handle(), illegal); } }
}
// API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
#[no_mangle]
/// Original registration, preserving package-before-monitor and map-after-accepted request.
/// # Safety
/// Manager/callback/executor are borrowed live API objects.
pub unsafe extern "C" fn native_tethering_manager_sdk_register(manager: *const c_void,
    executor: *const Executor, observer: *const Callback, receive: Complete, output: *mut c_void) {
    let executor = (*executor).clone();
    let executor: UpstreamExecutor = Arc::new(move |task| {
        // Retain the complete Executor across every accepted execution.
        let executor = &executor;
        let task = SharedReference::from_owned(reference(Arc::new(Mutex::new(Some(task)))));
        // API: M:android.net.TetheringManager#registerTetheringEventCallback(java.util.concurrent.Executor,android.net.TetheringManager.TetheringEventCallback)
        unsafe extern "C" fn run(data: *const c_void) -> *mut c_void {
            let task = lock(&*data.cast::<Mutex<Option<UpstreamTask>>>()).take()
                .expect("one original Runnable execution");
            task().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let failure = (executor.execute)(executor.object.as_ptr(), Work { object: task, run });
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    });
    complete((*manager.cast::<TetheringManager>()).register_upstream_callback(executor,
        callback(&*observer)), receive, output);
}
// API: M:android.net.TetheringManager#unregisterTetheringEventCallback(android.net.TetheringManager.TetheringEventCallback)
#[no_mangle]
/// Original remove-before-IPC on the same supplied callback identity.
/// # Safety
/// The same live callback API object is borrowed until synchronous completion.
pub unsafe extern "C" fn native_tethering_manager_sdk_unregister(manager: *const c_void,
    observer: *const Callback, receive: Complete, output: *mut c_void) {
    complete((*manager.cast::<TetheringManager>()).unregister_upstream_callback(&callback(&*observer)),
        receive, output);
}
