// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! ComponentName API transport: the original Intent owner performs all parsing.

#[cfg(not(native_framework_libcore))]
extern crate self as native_component_name_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;

use native_application_abi::Reference;
use crate::native_intent::component_reference::ComponentReference;
use crate::native_intent::Utf16ComponentName;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
/// Transfer the same canonical immutable allocation through its existing API.
/// No object row, allocation, identity signing or payload reconstruction occurs.
pub fn reference(value: ComponentReference) -> Reference { value.into_reference() }
use std::ffi::c_void;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void;
mod component_cold_owner;
/// Original package String.hashCode plus class String.hashCode.
/// # Safety
/// Receiver is canonical and output is exclusive writable storage.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_hash_code(
    reference: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    match original(reference) {
        Ok(value) => {
            output.write(value.hash_code());
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
/// Original instanceof and ordered two String.equals operations.
/// # Safety
/// The receiver is a live ComponentName. Other may be any live reference or null.
/// Output is writable.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_equals(
    reference: *const Reference,
    other: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let receiver = original(reference)?;
        Ok(receiver.equals_reference(other.as_ref()))
    })();
    match result {
        Ok(value) => {
            output.write(value);
            std::ptr::null_mut()
        }
        Err(original) => native_handler_runtime::CallbackFailure::into_owned_handle(original),
    }
}
/// Original two-String constructor, including its ordered explicit null checks.
/// # Safety
/// Nullable strings are synchronous loans; output receives the owned original on success.
// API: C:android.content.ComponentName#<init>(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_new(
    package: *const u16,
    package_length: usize,
    package_present: bool,
    class: *const u16,
    class_length: usize,
    class_present: bool,
    output: *mut Reference,
) -> *mut c_void {
    if !package_present {
        return native_throwable_sdk::null_pointer_message(Some(
            &"package name is null".to_utf16_vec(),
        ))
        .into_owned_handle();
    }
    if !class_present {
        return native_throwable_sdk::null_pointer_message(Some(
            &"class name is null".to_utf16_vec(),
        ))
        .into_owned_handle();
    }
    let package = if package_length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(package, package_length)
    };
    let class = if class_length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(class, class_length)
    };
    let value = Utf16ComponentName::from_utf16(package.to_vec(), class.to_vec());
    output.write(reference(ComponentReference::from_utf16_name(&value)));
    std::ptr::null_mut()
}
/// Original unflatten invokes the existing immutable ComponentName parser and allocator.
/// # Safety
/// Present UTF-16 input is live; both outputs are aligned writable storage.
// API: M:android.content.ComponentName#unflattenFromString(String)
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_unflatten(
    input: *const u16,
    length: usize,
    present: bool,
    output: *mut Reference,
    found: *mut bool,
) -> *mut c_void {
    found.write(false);
    if !present {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    }
    let value = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(input, length)
    };
    if let Some(component) = Utf16ComponentName::unflatten_utf16(value) {
        output.write(reference(ComponentReference::from_utf16_name(&component)));
        found.write(true);
    }
    std::ptr::null_mut()
}
unsafe fn original(
    reference: *const Reference,
) -> Result<ComponentReference, native_handler_runtime::CallbackFailure> {
    let reference = reference
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    ComponentReference::from_borrowed_reference(reference)
}
unsafe fn formatted(
    reference: *const Reference,
    context: *mut c_void,
    receive: TextReceiver,
    diagnostic: bool,
) -> *mut c_void {
    let result = (|| {
        let component = original(reference)?;
        let text = if diagnostic {
            component.java_to_string_utf16()?
        } else {
            component.flatten_utf16()?
        };
        let failure = receive(context, text.as_ptr(), text.len());
        if failure.is_null() {
            Ok(())
        } else {
            Err(native_handler_runtime::CallbackFailure::from_owned_handle(
                failure,
            ))
        }
    })();
    result.err().map_or(
        std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle,
    )
}
/// Original persistent package/class String, produced by the same owner.
/// # Safety
/// Canonical receiver and text loan are live through synchronous return.
// API: M:android.content.ComponentName#flattenToString()
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_flatten(
    reference: *const Reference,
    context: *mut c_void,
    receive: TextReceiver,
) -> *mut c_void {
    formatted(reference, context, receive, false)
}
/// Original flattenToShortString, using this same owner's ComponentName values.
/// # Safety
/// Canonical receiver and synchronous text loan remain live through return.
// API: M:android.content.ComponentName#flattenToShortString()
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_flatten_short(
    reference: *const Reference,
    context: *mut c_void,
    receive: TextReceiver,
) -> *mut c_void {
    let result = (|| {
        let component = original(reference)?;
        let text = component.flatten_short_utf16()?;
        let failure = receive(context, text.as_ptr(), text.len());
        if failure.is_null() {
            Ok(())
        } else {
            Err(native_handler_runtime::CallbackFailure::from_owned_handle(
                failure,
            ))
        }
    })();
    result.err().map_or(
        std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle,
    )
}
/// Original ComponentInfo{package/class} text, not a Rust Debug rendering.
/// # Safety
/// Same canonical receiver and synchronous text loan as flattenToString.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_to_string(
    reference: *const Reference,
    context: *mut c_void,
    receive: TextReceiver,
) -> *mut c_void {
    formatted(reference, context, receive, true)
}
/// Original compareTo on the same immutable ComponentName allocations.
/// # Safety
/// Nullable other is borrowed; output is written only on successful comparison.
// API: M:android.content.ComponentName#compareTo(android.content.ComponentName)
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_compare_to(
    reference: *const Reference,
    other: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    let result = (|| {
        let receiver = original(reference)?;
        let other = original(other)?;
        output.write(receiver.compare_to(&other)?);
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(
        std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle,
    )
}
/// Original immutable package String, without parsing the flattened form again.
/// # Safety
/// The same SDK reference and synchronous receiver remain live through this call.
// API: M:android.content.ComponentName#getPackageName()
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_package_name(
    reference: *const Reference,
    context: *mut c_void,
    receive: TextReceiver,
) -> *mut c_void {
    match original(reference) {
        Ok(component) => match component.package_utf16() {
            Ok(value) => receive(context, value.as_ptr(), value.len()),
            Err(cause) => cause.into_owned_handle(),
        },
        Err(cause) => cause.into_owned_handle(),
    }
}
/// Original immutable class String, retaining unflatten's original expansion.
/// # Safety
/// Same reference/receiver contract as getPackageName.
// API: M:android.content.ComponentName#getClassName()
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_class_name(
    reference: *const Reference,
    context: *mut c_void,
    receive: TextReceiver,
) -> *mut c_void {
    match original(reference) {
        Ok(component) => match component.class_utf16() {
            Ok(value) => receive(context, value.as_ptr(), value.len()),
            Err(cause) => cause.into_owned_handle(),
        },
        Err(cause) => cause.into_owned_handle(),
    }
}
