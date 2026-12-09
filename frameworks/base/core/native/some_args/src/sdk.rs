// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/SomeArgs.java
// Copyright (C) 2012 The Android Open Source Project

//! Android API adapters for the same Framework SomeArgs allocation and pool.
use super::*;
use native_application_abi::Reference;
use native_handler_runtime::runnable_abi::Object as MessageObject;
use std::ffi::c_void;
use binder::{SpIBinder, unstable_api::{AIBinder, AsNative, new_spibinder}};
extern "C" { fn AIBinder_incStrong(value: *mut AIBinder); }

// API: M:com.android.internal.os.SomeArgs#obtain()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<SomeArgs>());
}
// API: M:com.android.internal.os.SomeArgs#obtain()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<SomeArgs>()));
}
fn reference(value: Arc<SomeArgs>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
pub(super) unsafe fn original<'a>(value: *const Reference) -> Result<&'a SomeArgs, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "NativeBoundary: SomeArgs reference has a different allocating class")));
    }
    Ok(&*value.as_ptr().cast::<SomeArgs>())
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Transfers one original pooled object. Output is writable and initially uninitialized.
// API: M:com.android.internal.os.SomeArgs#obtain()
#[no_mangle]
pub unsafe extern "C" fn native_some_args_sdk_obtain(output: *mut Reference) {
    output.write(reference(SomeArgs::obtain()));
}

/// A synchronous projection of the four fields selected by disable/transient bars.
/// Both arrays have four entries; no callback or final release runs under the field borrow.
// API: F:com.android.internal.os.SomeArgs#argi1, F:com.android.internal.os.SomeArgs#argi2, F:com.android.internal.os.SomeArgs#argi3, F:com.android.internal.os.SomeArgs#argi4
#[no_mangle]
pub unsafe extern "C" fn native_some_args_sdk_integer_fields(value: *const Reference,
    input: *const [i32; 4], output: *mut [i32; 4]) -> *mut c_void {
    complete((|| {
        let original = original(value)?;
        original.with_fields(|fields| {
            if let Some(input) = input.as_ref() { fields.integers[..4].copy_from_slice(input); }
            if let Some(output) = output.as_mut() { output.copy_from_slice(&fields.integers[..4]); }
        });
        Ok(())
    })())
}

/// Calls original recycle on this same object. It is never implicit in Message retirement.
// API: M:com.android.internal.os.SomeArgs#recycle()
#[no_mangle]
pub unsafe extern "C" fn native_some_args_sdk_recycle(value: *const Reference) -> *mut c_void {
    complete((|| {
        original(value)?;
        let value = &*value;
        (value.retain_operation())(value.as_ptr());
        Arc::from_raw(value.as_ptr().cast::<SomeArgs>()).recycle()
    })())
}

// API: M:java.lang.Object#toString()
unsafe extern "C" fn to_string(data: *const c_void, context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    complete((|| {
        let text = (&*data.cast::<SomeArgs>()).to_string_utf16()?;
        emit(context, text.as_ptr(), text.len());
        Ok(())
    })())
}

/// The same SomeArgs in Message.obj; Framework remains its allocator and only pool owner.
// API: F:android.os.Message#obj
#[no_mangle]
pub unsafe extern "C" fn native_some_args_sdk_message_object(value: *const Reference,
    output: *mut MessageObject) -> *mut c_void {
    complete((|| {
        let original = original(value)?;
        let value = &*value;
        output.write(MessageObject { instance: value.clone(),
            identity: original.object_token().as_raw(), to_string, source: value.clone() });
        Ok(())
    })())
}

/// The original arg1 as the IBinder selected by CommandQueue's IME message.
/// Input is borrowed; output adopts one Binder reference. Nullable writes replace
/// the actual object field, and final old-reference release occurs outside its lock.
// API: F:com.android.internal.os.SomeArgs#arg1
#[no_mangle]
pub unsafe extern "C" fn native_some_args_sdk_binder_arg1(value: *const Reference,
    write: bool, input: *mut AIBinder, output: *mut *mut AIBinder) -> *mut c_void {
    complete((|| {
        let original = original(value)?;
        if write {
            let binder = if input.is_null() { None } else {
                AIBinder_incStrong(input);
                new_spibinder(input).map(|binder| Arc::new(binder) as super::Object)
            };
            let retired = original.with_fields(|fields| std::mem::replace(&mut fields.objects[0], binder));
            drop(retired);
        }
        if let Some(output) = output.as_mut() {
            let object = original.with_fields(|fields| fields.objects[0].clone());
            *output = match object {
                None => std::ptr::null_mut(),
                Some(object) => {
                    let binder = object.downcast_ref::<SpIBinder>().ok_or_else(|| CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::InvalidInput,
                            "NativeBoundary: SomeArgs.arg1 was not supplied as the original IBinder")))?;
                    let raw = binder.as_native().cast_mut();
                    AIBinder_incStrong(raw);
                    raw
                },
            };
        }
        Ok(())
    })())
}

/// Original appTransitionStarting arg1/arg2 retain Core Long values, including
/// observable valueOf aliases. Native layout does not change reference equality.
// API: F:com.android.internal.os.SomeArgs#arg1, F:com.android.internal.os.SomeArgs#arg2
#[no_mangle]
pub unsafe extern "C" fn native_some_args_sdk_transition_times(value: *const Reference,
    write: bool, first: i64, second: i64, output: *mut [i64; 2]) -> *mut c_void {
    complete((|| {
        let original = original(value)?;
        if write { original.set_transition_times(first, second)?; }
        if let Some(output) = output.as_mut() { *output = original.transition_times()?; }
        Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
