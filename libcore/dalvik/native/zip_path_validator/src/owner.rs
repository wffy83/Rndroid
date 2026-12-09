// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ZipPathValidator.sInstance: one process-shared publication point, original DEFAULT initially.
//! Snapshot ownership replaces reference reachability; no field lock spans callback/destruction.
#![allow(missing_docs)]
use crate::native_zip_path_validator_abi::{Callback,Failure};
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
struct Held(Callback);
unsafe impl Send for Held {}
unsafe impl Sync for Held {}
impl Drop for Held { fn drop(&mut self){unsafe{(self.0.release)(self.0.context);}} }
static INSTANCE: Mutex<Option<Arc<Held>>> = Mutex::new(None);

fn replace(callback: Callback) {
    let previous = INSTANCE.lock().unwrap().replace(Arc::new(Held(callback)));
    drop(previous);
}

/// Installs the original callback and adopts its context.
///
/// # Safety
/// The context must match its callbacks and support concurrent invocation and release.
#[cfg(native_framework_libcore)]
pub(super) unsafe fn set(callback: Callback) {
    replace(callback);
}

/// # Safety
/// callback is null or readable, transferring context; vtable contract is defined by the ABI.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_zip_path_validator_set(callback:*const Callback)->bool {
    let Some(callback) = callback.as_ref() else { return false };
    replace(Callback { context: callback.context, invoke: callback.invoke, release: callback.release });
    true
}
#[no_mangle]
pub extern "C" fn native_zip_path_validator_clear(){
    let previous=INSTANCE.lock().unwrap().take();drop(previous);
}

#[cfg(native_framework_libcore)]
pub(super) fn is_clear() -> bool {
    INSTANCE.lock().unwrap().is_none()
}

#[cfg(native_framework_libcore)]
pub(super) fn validate(path: &[u16]) -> Failure {
    let snapshot = INSTANCE.lock().unwrap().clone();
    let Some(snapshot) = snapshot else { return Failure::success() };
    let callback = &snapshot.0;
    // The original callback context stays alive through the complete invocation.
    unsafe { (callback.invoke)(callback.context, path.as_ptr(), path.len()) }
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_zip_path_validator_is_clear()->bool{INSTANCE.lock().unwrap().is_none()}
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_zip_path_validator_get()->*const c_void {
    INSTANCE.lock().unwrap().clone().map_or(std::ptr::null(),|c|Arc::into_raw(c).cast())
}
/// # Safety
/// Consumes one get snapshot, or the default null singleton.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_zip_path_validator_release(callback:*const c_void){
    if !callback.is_null(){drop(Arc::from_raw(callback.cast::<Held>()));}
}
/// # Safety
/// callback is an owned live snapshot, path follows that callback's input contract.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_zip_path_validator_invoke(callback:*const c_void,
    path:*const u16,length:usize)->Failure{
    if callback.is_null(){return Failure::success();}
    let callback=&(*callback.cast::<Held>()).0;
    (callback.invoke)(callback.context,path,length)
}
