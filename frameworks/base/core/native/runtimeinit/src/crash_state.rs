// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! RuntimeInit's original mApplicationObject/mCrashing/mCrashCount, unique in each Native process.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use std::{ffi::c_void, sync::{Mutex, atomic::{AtomicBool, AtomicI32, Ordering}}};

#[cfg(target_os = "android")]
use binder::unstable_api::AIBinder;
#[cfg(not(target_os = "android"))]
type AIBinder = c_void;

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AIBinder_decStrong(binder: *mut AIBinder);
}
struct ApplicationObject(*mut AIBinder);
// The mature Binder owner supplies concurrent strong references; this is not Binder state.
unsafe impl Send for ApplicationObject {}
impl Drop for ApplicationObject {
    fn drop(&mut self) { unsafe { AIBinder_decStrong(self.0); } }
}
static APPLICATION_OBJECT: Mutex<Option<ApplicationObject>> = Mutex::new(None);
static CRASHING: AtomicBool = AtomicBool::new(false);
static CRASH_COUNT: AtomicI32 = AtomicI32::new(0);

/// LoggingHandler's system-process counter, after crash-buffer logging. No private property cache.
/// False preserves a property failure for the pre-handler caller's original catch boundary.
#[no_mangle]
pub extern "C" fn native_runtimeinit_increment_system_crash_count() -> bool {
    const PROPERTY: &str = "sys.system_server.crash_java";
    let previous = match native_system_properties::get_int(PROPERTY, 0) {
        Ok(value) => value,
        Err(_) => return false,
    };
    // Original getInt + assignment + String.valueOf(field), not atomic fetch_add/transaction.
    CRASH_COUNT.store(previous.wrapping_add(1), Ordering::Relaxed);
    #[cfg(target_os="android")]
    { crate::native_system_properties_values_owner::SystemProperties::set_str(PROPERTY, &CRASH_COUNT.load(Ordering::Relaxed).to_string()).is_ok() }
    #[cfg(not(target_os="android"))]
    { native_system_properties::set(PROPERTY, &CRASH_COUNT.load(Ordering::Relaxed).to_string()).is_ok() }
}

/// # Safety
/// binder is null or borrowed live for this call. No Rust object representation is accepted.
#[no_mangle]
pub unsafe extern "C" fn native_runtimeinit_set_application_object(binder: *mut c_void) {
    let binder = binder.cast::<AIBinder>();
    let next = if binder.is_null() { None } else {
        AIBinder_incStrong(binder);
        Some(ApplicationObject(binder))
    };
    let previous = {
        let mut field = APPLICATION_OBJECT.lock().unwrap();
        std::mem::replace(&mut *field, next)
    };
    // Final Binder release may execute the local owner's destructor and reenter RuntimeInit.
    // Never retain the short publication lock across that release.
    drop(previous);
}

#[cfg(native_framework_libcore)]
pub(crate) fn application_binder() -> Option<binder::SpIBinder> {
    // acquire_application_object transfers one owned strong reference.
    unsafe { binder::unstable_api::new_spibinder(acquire_application_object()) }
}

#[no_mangle]
pub extern "C" fn native_runtimeinit_application_object_acquire() -> *mut c_void {
    acquire_application_object().cast()
}

fn acquire_application_object() -> *mut AIBinder {
    let field = APPLICATION_OBJECT.lock().unwrap();
    match &*field {
        None => std::ptr::null_mut(),
        Some(binder) => {
            // This is a non-final strong increment on a retained mature Binder, not user code.
            unsafe { AIBinder_incStrong(binder.0); }
            binder.0
        }
    }
}
#[no_mangle]
pub extern "C" fn native_runtimeinit_is_crashing() -> bool {
    CRASHING.load(Ordering::SeqCst)
}
#[no_mangle]
pub extern "C" fn native_runtimeinit_begin_uncaught_crash() -> bool {
    if CRASHING.load(Ordering::SeqCst) { return false; }
    CRASHING.store(true, Ordering::SeqCst);
    true
}
