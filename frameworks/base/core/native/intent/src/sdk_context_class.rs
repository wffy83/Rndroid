// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Intent(Context,Class) constructor. Context is borrowed only while
//! evaluating its actual getPackageName; Intent never retains that Context.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
/// # Safety
/// Getter is synchronous on its original Context owner; class is the actual
/// finite declaring name and all output storage is exclusive until return.
// API: C:android.content.Intent#<init>(android.content.Context,Class<?>)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_new_context_class(context: *mut c_void,
    get_package: unsafe extern "C" fn(*mut c_void, *mut c_void, TextReceiver) -> *mut c_void,
    class: *const u16, length: usize, present: bool, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        // Allocate this actual Intent before evaluating the nested ComponentName
        // constructor and Context getter. It is unpublished on every failure.
        let object = super::reference(super::Utf16Intent::default());
        let mut package: Option<Vec<u16>> = None;
        // API: M:android.content.Context#getPackageName()
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize, present: bool) -> *mut c_void {
            if !present { *output.cast::<Option<Vec<u16>>>() = None; return std::ptr::null_mut(); }
            let mut value = Vec::new();
            if value.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
            if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(text, length)); }
            *output.cast::<Option<Vec<u16>>>() = Some(value); std::ptr::null_mut()
        }
        let failure = get_package(context, (&mut package as *mut Option<Vec<u16>>).cast(), receive);
        if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
        // Original ComponentName(Context,Class) evaluates pkg.getPackageName
        // before cls.getName; it does not use the String/String null checks.
        if !present { return Err(native_throwable_sdk::null_pointer_failure()); }
        let package = package.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "ComponentName(Context,Class) null package field is unpaired")))?;
        let name = if length == 0 { &[] } else { std::slice::from_raw_parts(class, length) };
        let mut class = Vec::new();
        class.try_reserve_exact(name.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        class.extend_from_slice(name);
        let component = crate::native_intent::component_reference::ComponentReference::from_utf16_component(
            Arc::new(crate::native_intent::Utf16ComponentName::from_utf16(package, class)));
        let original = super::original(&object)?;
        original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.component = Some(component);
        output.write(object); Ok::<_, CallbackFailure>(())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Intent.toString on this selected component-only constructor's
/// value. Other observable fields remain an explicit unpaired formatter, not
/// a Debug spelling or data-suppressing successful Intent string.
/// # Safety
/// reference is a live canonical Intent from this original SDK issuer, retained
/// across the synchronous same-object field read, text result and CF return.
pub unsafe fn component_constructor_text(reference: &Reference) -> Result<Vec<u16>, CallbackFailure> {
    let original = super::original(reference)?;
    let value = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let intent = &value.value;
    if intent.action.is_some() || intent.data_uri.is_some() || intent.mime_type.is_some()
        || intent.identifier.is_some() || intent.package_name.is_some() || intent.categories.is_present()
        || intent.flags != 0 || value.extras.is_some() || value.selector.is_some()
        || value.original_intent.is_some() || value.source_bounds.is_some() {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Intent.toString selected constructor formatter has other original fields")));
    }
    let mut text: Vec<u16> = "Intent { ".to_utf16_vec();
    if let Some(component) = &intent.component {
        text.extend("cmp=".encode_utf16());
        let component = crate::native_intent::Utf16ComponentName::from_utf16(component.package_utf16()?, component.class_utf16()?);
        text.extend(component.flatten_to_short_utf16());
    }
    text.extend(" }".encode_utf16()); Ok(text)
}
