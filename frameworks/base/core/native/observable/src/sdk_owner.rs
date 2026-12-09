// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/database/Observable.java
// Copyright (C) 2007 The Android Open Source Project

//! Observable's original API constructor and protected live-array loan.
use super::*;
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
pub(super) fn check(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
unsafe fn receiver(value: *const Reference) -> Result<Arc<Observable>, CallbackFailure> {
    let value = value.as_ref().filter(|value| value.has_class(OBSERVABLE_REFERENCE_CLASS.identity()))
        .ok_or_else(|| unpaired("same Observable constructor reference required"))?;
    Arc::increment_strong_count(value.as_ptr().cast::<Observable>());
    Ok(Arc::from_raw(value.as_ptr().cast::<Observable>()))
}
// API: C:android.database.Observable#<init>()
unsafe extern "C" fn retain_observable(data: *const c_void) { Arc::increment_strong_count(data.cast::<Observable>()); }
// API: C:android.database.Observable#<init>()
unsafe extern "C" fn release_observable(data: *const c_void) { drop(Arc::from_raw(data.cast::<Observable>())); }

/// # Safety
/// The output is writable storage for one owned Observable reference.
// API: C:android.database.Observable#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_database_observable_sdk_new_v2(output: *mut Reference) -> *mut c_void {
    complete((|| { let value = Arc::new(Observable::new());
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain_observable, release_observable, OBSERVABLE_REFERENCE_CLASS.identity()) }); Ok(()) })())
}
/// # Safety
/// Local observer metadata with actual owned data and valid capture metadata.
// API: M:android.database.Observable#registerObserver(T)
#[no_mangle]
pub unsafe extern "C" fn native_database_observable_sdk_register(value: *const Reference, observer: *const abi::Observer) -> *mut c_void {
    complete(receiver(value).and_then(|value| value.register(observer.as_ref())))
}
/// # Safety
/// Same original observer object/identity, without reconstructing it from fields.
// API: M:android.database.Observable#unregisterObserver(T)
#[no_mangle]
pub unsafe extern "C" fn native_database_observable_sdk_unregister(value: *const Reference, observer: *const abi::Observer) -> *mut c_void {
    complete(receiver(value).and_then(|value| value.unregister(observer.as_ref())))
}
/// # Safety
/// Same original Observable and mObservers monitor through retirement.
// API: M:android.database.Observable#unregisterAll()
#[no_mangle]
pub unsafe extern "C" fn native_database_observable_sdk_unregister_all(value: *const Reference) -> *mut c_void {
    complete(receiver(value).and_then(|value| value.unregister_all()))
}
/// Native projection of the protected field's current size.
/// # Safety
/// Valid Observable reference. Output is initialized only on success.
// API: F:android.database.Observable#mObservers
#[no_mangle]
pub unsafe extern "C" fn native_database_observable_sdk_observers_size(value: *const Reference, output: *mut i32) -> *mut c_void {
    complete((|| { output.write(receiver(value)?.observers.size()); Ok(()) })())
}
/// Fresh indexed read of that SAME Core list. Index failure is not null/empty.
/// # Safety
/// Valid Observable and synchronous receiver on this observer's original Looper.
// API: F:android.database.Observable#mObservers
#[no_mangle]
pub unsafe extern "C" fn native_database_observable_sdk_observers_get(
    value: *const Reference, index: i32, data: *mut c_void, receive: abi::ReceiveObserver,
) -> *mut c_void {
    complete(receiver(value).and_then(|value| value.visit(index, |observer| check(receive(data, observer)))))
}

static OBSERVABLE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
