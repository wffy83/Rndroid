// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ViewCapture's finite live field reads. The complete Frame receiver
//! has been admitted on MAIN before SA acceptance. No APP class borrow, source
//! reacquisition, field snapshot, setter or alternate scheduling occurs here.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Complete original receiver through the same MAIN tree-read or accepted SA
/// field-reader lease; output is writable. Does not authorize other worker APIs.
// API: F:android.view.View#mPrivateFlags
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_private_flags(input:*const Reference,output:*mut i32)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|{output.write(view.view().fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).private_flags);})
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original hierarchy caller, or original ViewCapture SA read under its
/// already-admitted source. Calls the unchanged HWUI staging getter, just as
/// the original JNI read; does not serialize/replace live observations.
// API: M:android.view.View#getElevation()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_elevation(input:*const Reference,output:*mut f32)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).and_then(|view|{
        output.write(view.view().elevation()?); Ok(()) })
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same complete finite read lease; flags are read under their original short
/// Frame field guard, never from the MAIN application payload or a mirror.
// API: M:android.view.View#willNotDraw()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_will_not_draw(input:*const Reference,output:*mut bool)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|{output.write(view.view().fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).view_flags&0x80!=0);})
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// Only immutable text is retained; no View, APP payload or Class object escapes.
// API: M:java.lang.Class#getName()
unsafe extern "C" fn retain_name(data: *const c_void) {
    std::sync::Arc::increment_strong_count(data.cast::<Vec<u16>>());
}
// API: M:java.lang.Class#getName()
unsafe extern "C" fn release_name(data: *const c_void) {
    drop(std::sync::Arc::from_raw(data.cast::<Vec<u16>>()));
}
// Framework literals belong to this same resident framework artifact and have
// static storage. Their value loan needs no heap holder or class/cache state.
// API: M:java.lang.Class#getName()
unsafe extern "C" fn retain_literal(_: *const c_void) {}
// API: M:java.lang.Class#getName()
unsafe extern "C" fn release_literal(_: *const c_void) {}

/// Actual declaration text folded from getClass().getName(), with no Class API.
/// # Safety
/// Same complete MAIN receiver or accepted SA capture read/source through
/// RETURN; output is aligned exclusive storage for one owning immutable value.
// API: M:java.lang.Class#getName()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_declaration_name(input: *const Reference,
    output: *mut native_java_lang_string_sdk::Utf16String) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::object_owner::capture_receiver(input)?;
        let value = if let Some(declaration) = view.view().application_class() {
            // Converted once during actual APP constructor metadata admission.
            let name = declaration.declaration_name()?.clone();
            let data = name.as_ptr();
            let length = name.len();
            let owner = unsafe { Reference::from_raw_parts( std::sync::Arc::into_raw(name).cast(),
                retain_name, release_name ) };
            native_java_lang_string_sdk::Utf16String::from_owned_parts(owner, data, length)
        } else {
            let name = view.framework_declaration_name()?;
            let owner = unsafe { Reference::from_raw_parts( name.as_ptr().cast(),
                retain_literal, release_literal ) };
            native_java_lang_string_sdk::Utf16String::from_owned_parts(owner, name.as_ptr(), name.len())
        };
        output.write(value);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
const _: crate::native_view::class_abi::DeclarationNameApi = native_view_sdk_declaration_name;
