// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ConditionVariable.java
//   Copyright (C) 2006 The Android Open Source Project

//! SDK operations of the original ConditionVariable object; predicate/waiters remain in this owner.
use super::ConditionVariable;
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};

// API: C:android.os.ConditionVariable#<init>()
unsafe extern "C" fn retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<ConditionVariable>());
}
// API: C:android.os.ConditionVariable#<init>()
unsafe extern "C" fn release(owner: *const c_void) {
    drop(Arc::from_raw(owner.cast::<ConditionVariable>()));
}
/// Constructs the original initially closed object with one owned C reference.
// API: C:android.os.ConditionVariable#<init>()
#[no_mangle]
pub extern "C" fn native_condition_variable_sdk_new() -> Reference {
    unsafe { Reference::from_raw_parts(
        Arc::into_raw(Arc::new(ConditionVariable::new())).cast(),
        retain,
        release,
    ) }
}
/// Original open, including closed-to-open-only notification.
///
/// # Safety
/// Owner is a live original ConditionVariable reference for this synchronous call.
// API: M:android.os.ConditionVariable#open()
#[no_mangle]
pub unsafe extern "C" fn native_condition_variable_sdk_open(owner: *const c_void) {
    (*owner.cast::<ConditionVariable>()).open();
}
/// Indefinite predicate wait on this same native condition.
///
/// # Safety
/// Owner remains live for the full original blocking operation.
// API: M:android.os.ConditionVariable#block()
#[no_mangle]
pub unsafe extern "C" fn native_condition_variable_sdk_block(owner: *const c_void) {
    (*owner.cast::<ConditionVariable>()).block();
}

/// Original boolean constructor.
// API: C:android.os.ConditionVariable#<init>(boolean)
#[no_mangle]
pub extern "C" fn native_condition_variable_sdk_new_with_state(state: bool) -> Reference {
    unsafe { Reference::from_raw_parts(
        Arc::into_raw(Arc::new(ConditionVariable::with_state(state))).cast(),
        retain,
        release,
    ) }
}
/// Original close.
/// # Safety
/// Owner is a live ConditionVariable reference throughout this call.
// API: M:android.os.ConditionVariable#close()
#[no_mangle]
pub unsafe extern "C" fn native_condition_variable_sdk_close(owner: *const c_void) {
    (*owner.cast::<ConditionVariable>()).close();
}
/// Timed predicate wait; preserves zero/negative/wrapping deadlines.
/// # Safety
/// Owner remains live until the full wait returns.
// API: M:android.os.ConditionVariable#block(long)
#[no_mangle]
pub unsafe extern "C" fn native_condition_variable_sdk_block_timeout(
    owner: *const c_void,
    timeout: i64,
) -> bool {
    (*owner.cast::<ConditionVariable>()).block_timeout(timeout)
}
