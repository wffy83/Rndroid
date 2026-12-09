// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/SharedPreferences.java
// Copyright (C) 2006 The Android Open Source Project

//! Original SharedPreferences API facade; all state and operations stay in the one implementation DSO.
#![deny(missing_docs)]
#![deny(warnings)]
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_shared_preferences_abi::{OwnedBytes, STATUS_BAD_ARGUMENT, STATUS_OK};
use std::ffi::c_void;

/// Original getStringSet's nullable SAME mMap HashSet.
/// # Safety
/// preferences/key are retained loans; present/output are exclusive success slots.
// API: M:android.content.SharedPreferences#getStringSet(String,java.util.Set<java.lang.String>)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_get_string_set(handle: *mut c_void,
    key: *const u8, length: usize, present: *mut bool,
    output: *mut native_array_set_sdk::StringCollection) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let preferences = crate::native_shared_preferences_impl::borrow_owned_handle(handle)
            .ok_or_else(|| boundary("SharedPreferences Set owner is absent"))?;
        let key = string(key, length).ok_or_else(|| boundary("invalid preferences Set key"))?;
        let value = preferences.get_string_set(&key)?;
        // This actual Core StringSet Reference and all three callbacks share
        // the same owner-issued data layout and retain the original live Set.
        if let Some(value) = value { output.write(native_array_set_sdk::StringCollection::from_parts(
            value.original_reference()?, copy_set_strings,
            set_size, open_set_iterator ));present.write(true); }
        else{present.write(false);}
        Ok(())
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
// API: M:android.content.SharedPreferences#getStringSet(String,java.util.Set<java.lang.String>)
unsafe extern "C" fn copy_set_strings(data: *const c_void, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> bool) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let values = native_core_oj::native_hash_set::sdk_owner::copied_string_values(data);
        for value in values {
            if !receive(context, value.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
                value.as_ref().map_or(0, Vec::len), value.is_some()) {
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
        }
        Ok(())
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
// API: M:java.util.Collection#size()
unsafe extern "C" fn set_size(data:*const c_void,output:*mut i32)->*mut c_void{
    output.write(native_core_oj::native_hash_set::sdk_owner::string_collection_size(data));
    std::ptr::null_mut()
}
// API: M:java.util.Collection#iterator()
unsafe extern "C" fn open_set_iterator(data:*const c_void,
    output:*mut native_array_set_sdk::StringIterator)->*mut c_void{
    // The original Core StringIterator Reference is bound to that same owner's
    // hasNext/next accessors, not to the collection's different data layout.
    output.write(native_array_set_sdk::StringIterator::from_parts(
        native_core_oj::native_hash_set::sdk_owner::string_collection_iterator(data),
        set_iterator_has_next,set_iterator_next));std::ptr::null_mut()
}
// API: M:java.util.Iterator#hasNext()
unsafe extern "C" fn set_iterator_has_next(data:*const c_void,output:*mut bool)->*mut c_void{
    output.write(native_core_oj::native_hash_set::sdk_owner::string_iterator_has_next(data));
    std::ptr::null_mut()
}
// API: M:java.util.Iterator#next()
unsafe extern "C" fn set_iterator_next(data:*const c_void,context:*mut c_void,
    receive:native_array_set_sdk::StringReceive)->*mut c_void{
    match native_core_oj::native_hash_set::sdk_owner::string_iterator_next(data){
        Err(cause)=>cause.into_owned_handle(),
        Ok(value)=>receive(context,value.as_ref().map_or(std::ptr::null(),Vec::as_ptr),
            value.as_ref().map_or(0,Vec::len),value.is_some()),
    }
}
/// Original putStringSet; defensive HashSet copy belongs to the original Editor.
/// # Safety
/// data/key/value are the actual retained Editor and collection, borrowed through return.
// API: M:android.content.SharedPreferences.Editor#putStringSet(String,java.util.Set<java.lang.String>)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_editor_put_string_set(data: *const c_void,
    key: *const u8, length: usize, value: *const native_array_set_sdk::StringCollection) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let editor = data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref()
            .ok_or_else(|| boundary("preferences Editor Set receiver is absent"))?;
        let key = string(key, length).ok_or_else(|| boundary("invalid preferences Set key"))?;
        editor.put_string_set(key, value.as_ref())
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Original registerOnSharedPreferenceChangeListener, preserving weak map keys.
/// # Safety
/// The handle/callback/source and actual AT Handler are live throughout this call;
/// output receives one owned resident adapter Reference on success only.
// API: M:android.content.SharedPreferences#registerOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_register_listener_captured(handle: *mut c_void,
    schema: u32, listener_bytes: usize,
    callback: *const native_shared_preferences_abi::PreferenceChangeListener,
    source: *const native_application_abi::Reference, main_handler: *const c_void,
    output: *mut native_application_abi::Reference) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let preferences = crate::native_shared_preferences_impl::borrow_owned_handle(handle)
            .ok_or_else(|| boundary("SharedPreferences listener owner is absent"))?;
        // Validate the real API wire BEFORE forming a reference to its layout.
        // The distinct entry name also rejects a mismatched SDK at binding time.
        if schema != native_shared_preferences_abi::LISTENER_CAPTURE_SCHEMA
            || listener_bytes != std::mem::size_of::<native_shared_preferences_abi::PreferenceChangeListener>() {
            return Err(boundary("SharedPreferences listener capture schema/size mismatch"));
        }
        let callback = callback.as_ref().ok_or_else(|| boundary("missing preferences listener"))?;
        let source = source.as_ref().ok_or_else(|| boundary("missing preferences listener code root"))?;
        if callback.object.as_ptr().is_null() || source.as_ptr().is_null() || main_handler.is_null() || output.is_null() {
            return Err(boundary("invalid preferences listener reference"));
        }
        let capture = &callback.capture;
        if capture.object.as_ptr().is_null() || !matches!((capture.kind, capture.application_acquire.is_some()),
            (native_shared_preferences_abi::CAPTURE_VIEW, false)
            | (native_shared_preferences_abi::CAPTURE_ACTIVITY, false)
            | (native_shared_preferences_abi::CAPTURE_APPLICATION, true))
            || (capture.kind == native_shared_preferences_abi::CAPTURE_APPLICATION) != (capture.application_identity != 0) {
            return Err(boundary("invalid SharedPreferences required capture declaration"));
        }
        let adapter = std::sync::Arc::new(PreferenceCaptureAdapter { declaration: capture.clone() });
        // Borrow then clone the same supplied AT H; no new Handler identity is made.
        let borrowed = std::mem::ManuallyDrop::new(
            native_handler_runtime::Handler::from_owned_native_handle(main_handler));
        let listener = preferences.register_listener(callback.clone(),
            native_application_abi::SharedReference::from_owned(source.clone()),
            native_handler_runtime::Handler::clone(&borrowed), adapter);
        output.write(unsafe { native_application_abi::Reference::from_raw_parts(
            std::sync::Arc::into_raw(listener).cast(), retain_listener, release_listener,
        ) });
        Ok(())
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
// Source acquisition stays in the original Frame API adapter; the shared
// preferences engine sees only the opaque common-leaf result, never View code.
struct PreferenceCaptureAdapter {
    declaration: native_shared_preferences_abi::PreferenceCaptureDeclaration,
}
impl crate::native_shared_preferences_impl::PreferenceCaptureSource for PreferenceCaptureAdapter {
    fn capture(&self) -> native_application_abi::fields::PayloadCapture {
        use native_shared_preferences_abi::{CAPTURE_VIEW, CAPTURE_ACTIVITY, CAPTURE_APPLICATION};
        let declaration = &self.declaration;
        match declaration.kind {
            CAPTURE_VIEW => crate::native_view::object_owner::capture_payload(declaration.object.as_reference()),
            CAPTURE_ACTIVITY => crate::native_activity::capture_payload(declaration.object.as_reference()),
            CAPTURE_APPLICATION => unsafe {
                native_application_abi::SourceBinding::from_owner_parts(
                    declaration.object.clone(),
                    declaration.application_acquire.expect("validated Application declaration"),
                    declaration.application_identity,
                )
            }.capture_payload(),
            _ => unreachable!("validated registration capture role"),
        }
    }
}
// API: M:android.content.SharedPreferences#registerOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
unsafe extern "C" fn retain_listener(data: *const c_void) {
    std::sync::Arc::increment_strong_count(data.cast::<crate::native_shared_preferences_impl::RegisteredListener>());
}
// API: M:android.content.SharedPreferences#registerOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
unsafe extern "C" fn release_listener(data: *const c_void) {
    drop(std::sync::Arc::from_raw(data.cast::<crate::native_shared_preferences_impl::RegisteredListener>()));
}
/// Original unregister removes the same key; it does not revoke an accepted commit snapshot.
/// # Safety
/// handle borrows a live SharedPreferencesImpl during this call.
// API: M:android.content.SharedPreferences#unregisterOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_unregister_listener(handle: *mut c_void,
    identity: usize) -> *mut c_void {
    match crate::native_shared_preferences_impl::borrow_owned_handle(handle) {
        Some(preferences) => { preferences.unregister_listener(identity); std::ptr::null_mut() }
        None => boundary("SharedPreferences listener owner is absent").into_owned_handle(),
    }
}
/// Original edit: after awaitLoaded, return this new Editor's API capability.
/// # Safety
/// handle is live and output is writable uninitialized EditorReference storage.
// API: M:android.content.SharedPreferences#edit()
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_edit(handle: *mut c_void,
    output: *mut native_shared_preferences_abi::EditorReference) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let preferences = crate::native_shared_preferences_impl::retained_owner(handle)
            .ok_or_else(|| boundary("SharedPreferences Editor owner is absent"))?;
        if output.is_null() { return Err(boundary("SharedPreferences Editor output is absent")); }
        let editor = preferences.edit()?;
        output.write(native_shared_preferences_abi::EditorReference {
            object: unsafe { native_application_abi::Reference::from_raw_parts( std::sync::Arc::into_raw(editor).cast(),
                retain_editor, release_editor ) },
            remove: editor_remove, put_boolean: editor_put_boolean, commit: editor_commit, apply: editor_apply,
        });
        Ok(())
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
fn boundary(message: &'static str) -> native_handler_runtime::CallbackFailure {
    native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
// API: M:android.content.SharedPreferences#edit()
unsafe extern "C" fn retain_editor(data: *const c_void) {
    std::sync::Arc::increment_strong_count(data.cast::<crate::native_shared_preferences_impl::Editor>());
}
// API: M:android.content.SharedPreferences#edit()
unsafe extern "C" fn release_editor(data: *const c_void) {
    drop(std::sync::Arc::from_raw(data.cast::<crate::native_shared_preferences_impl::Editor>()));
}
// API: M:android.content.SharedPreferences.Editor#remove(String)
unsafe extern "C" fn editor_remove(data: *const c_void, key: *const u8, length: usize) -> *mut c_void {
    match (data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref(), string(key, length)) {
        (Some(editor), Some(key)) => { editor.remove(key); std::ptr::null_mut() }
        _ => boundary("invalid SharedPreferences Editor remove reference").into_owned_handle(),
    }
}
// API: M:android.content.SharedPreferences.Editor#putBoolean(String,boolean)
unsafe extern "C" fn editor_put_boolean(data: *const c_void, key: *const u8, length: usize,
    value: bool) -> *mut c_void {
    match (data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref(), string(key, length)) {
        (Some(editor), Some(key)) => { editor.put_boolean(key, value); std::ptr::null_mut() }
        _ => boundary("invalid SharedPreferences Editor putBoolean reference").into_owned_handle(),
    }
}
/// Original Editor.putString on the same modified map, independently of commit/apply.
/// # Safety
/// data is a live Editor; key and any present value are borrowed UTF-8 Strings.
// API: M:android.content.SharedPreferences.Editor#putString(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_editor_put_string(data: *const c_void,
    key: *const u8, key_len: usize, value: *const u8, value_len: usize,
    value_present: bool) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let editor = data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref()
            .ok_or_else(|| boundary("invalid SharedPreferences Editor putString reference"))?;
        let key = string(key, key_len).ok_or_else(|| boundary("invalid preferences key"))?;
        if value_present {
            let value = string(value, value_len).ok_or_else(|| boundary("invalid preferences String"))?;
            editor.put_string(key, value);
        } else {
            // commitToMemory treats Editor.putString(k,null) and remove(k)'s
            // sentinel identically; no preference state is changed until then.
            editor.remove(key);
        }
        Ok(())
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Original Editor.putLong on the constructor-issued same Editor.
/// # Safety
/// data borrows a live original Editor and key is a readable UTF-8 String.
// API: M:android.content.SharedPreferences.Editor#putLong(String,long)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_editor_put_long(
    data: *const c_void, key: *const u8, length: usize, value: i64) -> *mut c_void {
    match (data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref(), string(key, length)) {
        (Some(editor), Some(key)) => { editor.put_long(key, value); std::ptr::null_mut() }
        _ => boundary("invalid SharedPreferences Editor putLong reference").into_owned_handle(),
    }
}
/// Original Editor.putInt on the constructor-issued same Editor.
/// # Safety
/// data is a live original Editor and key is a readable UTF-8 String.
// API: M:android.content.SharedPreferences.Editor#putInt(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_editor_put_int(
    data: *const c_void, key: *const u8, length: usize, value: i32) -> *mut c_void {
    match (data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref(), string(key, length)) {
        (Some(editor), Some(key)) => { editor.put_int(key, value); std::ptr::null_mut() }
        _ => boundary("invalid SharedPreferences Editor putInt reference").into_owned_handle(),
    }
}
// API: M:android.content.SharedPreferences.Editor#commit()
unsafe extern "C" fn editor_commit(data: *const c_void, committed: *mut bool) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let editor = data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref()
            .ok_or_else(|| boundary("SharedPreferences Editor reference is absent"))?;
        let output = committed.as_mut().ok_or_else(|| boundary("SharedPreferences commit output is absent"))?;
        *output = editor.commit()?; Ok(())
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
// API: M:android.content.SharedPreferences.Editor#apply()
unsafe extern "C" fn editor_apply(data: *const c_void) -> *mut c_void {
    (|| -> Result<(), native_handler_runtime::CallbackFailure> {
        let editor = data.cast::<crate::native_shared_preferences_impl::Editor>().as_ref()
            .ok_or_else(|| boundary("SharedPreferences Editor reference is absent"))?;
        editor.apply()
    })().err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Original SharedPreferences.getBoolean, including typed cast failure.
/// # Safety
/// Same live owner handle and valid borrowed key; outputs writable for this call.
// API: M:android.content.SharedPreferences#getBoolean(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_get_boolean(
    handle: *mut c_void, key: *const u8, key_len: usize,
    present: *mut u8, value: *mut bool, failure: *mut *mut c_void) -> i32 {
    let Some(failure) = failure.as_mut() else { return STATUS_BAD_ARGUMENT; };
    *failure = std::ptr::null_mut();
    let (Some(handle), Some(key), Some(present), Some(value)) = (
        crate::native_shared_preferences_impl::retained_owner(handle),
        string(key, key_len), present.as_mut(), value.as_mut(),
    ) else { return STATUS_BAD_ARGUMENT; };
    *present = 0;
    match handle.get_boolean(&key) {
        Ok(None) => STATUS_OK,
        Ok(Some(actual)) => { *value = actual; *present = 1; STATUS_OK }
        Err(error) => { *failure = error.into_owned_handle(); STATUS_BAD_ARGUMENT }
    }
}

/// Original SharedPreferences.getInt, including typed cast failure.
/// # Safety
/// Same live owner handle and valid borrowed key; outputs writable for this call.
// API: M:android.content.SharedPreferences#getInt(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_get_int(
    handle: *mut c_void, key: *const u8, key_len: usize,
    present: *mut u8, value: *mut i32, failure: *mut *mut c_void) -> i32 {
    let Some(failure) = failure.as_mut() else { return STATUS_BAD_ARGUMENT; };
    *failure = std::ptr::null_mut();
    let (Some(handle), Some(key), Some(present), Some(value)) = (
        crate::native_shared_preferences_impl::borrow_owned_handle(handle),
        string(key, key_len), present.as_mut(), value.as_mut(),
    ) else { return STATUS_BAD_ARGUMENT; };
    *present = 0;
    match handle.get_int(&key) {
        Ok(None) => STATUS_OK,
        Ok(Some(actual)) => { *value = actual; *present = 1; STATUS_OK }
        Err(error) => { *failure = error.into_owned_handle(); STATUS_BAD_ARGUMENT }
    }
}

/// Original SharedPreferences.getFloat, including typed cast failure.
/// # Safety
/// Same live owner handle and valid borrowed key; outputs writable for this call.
// API: M:android.content.SharedPreferences#getFloat(String,float)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_get_float(
    handle: *mut c_void, key: *const u8, key_len: usize,
    present: *mut u8, value: *mut f32, failure: *mut *mut c_void) -> i32 {
    let Some(failure) = failure.as_mut() else { return STATUS_BAD_ARGUMENT; };
    *failure = std::ptr::null_mut();
    let (Some(handle), Some(key), Some(present), Some(value)) = (
        crate::native_shared_preferences_impl::borrow_owned_handle(handle),
        string(key, key_len), present.as_mut(), value.as_mut(),
    ) else { return STATUS_BAD_ARGUMENT; };
    *present = 0;
    match handle.get_float(&key) {
        Ok(None) => STATUS_OK,
        Ok(Some(actual)) => { *value = actual; *present = 1; STATUS_OK }
        Err(error) => { *failure = error.into_owned_handle(); STATUS_BAD_ARGUMENT }
    }
}

unsafe fn bytes<'a>(data: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        Some(&[])
    } else if data.is_null() {
        None
    } else {
        Some(std::slice::from_raw_parts(data, len))
    }
}

unsafe fn string(data: *const u8, len: usize) -> Option<String> {
    String::from_utf8(bytes(data, len)?.to_vec()).ok()
}

/// Returns another strong handle to an instance.
/// # Safety
/// A non-null handle must be live and originate from this owner's create/clone functions.
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_clone(handle: *mut c_void) -> *mut c_void {
    crate::native_shared_preferences_impl::clone_owned_handle(handle)
}

/// Releases one strong handle.
/// # Safety
/// A non-null handle must be owned by the caller and released exactly once with no active calls.
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_release(handle: *mut c_void) {
    crate::native_shared_preferences_impl::release_owned_handle(handle);
}

/// Reads one optional String value after waiting for the initial load.
/// # Safety
/// The handle must remain live, key bytes readable, and output pointers writable and unaliased.
// API: M:android.content.SharedPreferences#getString(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_get_string(
    handle: *mut c_void,
    key: *const u8,
    key_len: usize,
    present: *mut u8,
    value: *mut OwnedBytes,
    failure: *mut *mut c_void,
) -> i32 {
    let Some(failure) = failure.as_mut() else { return STATUS_BAD_ARGUMENT };
    *failure = std::ptr::null_mut();
    let (Some(handle), Some(key), Some(present), Some(value)) = (
        crate::native_shared_preferences_impl::borrow_owned_handle(handle),
        string(key, key_len),
        present.as_mut(),
        value.as_mut(),
    ) else {
        return STATUS_BAD_ARGUMENT;
    };
    *present = 0;
    *value = OwnedBytes {
        data: std::ptr::null_mut(),
        len: 0,
    };
    match handle.get_string(&key) {
        Ok(None) => STATUS_OK,
        Ok(Some(text)) => {
            let bytes = text.into_bytes().into_boxed_slice();
            value.len = bytes.len();
            value.data = Box::into_raw(bytes) as *mut u8;
            *present = 1;
            STATUS_OK
        }
        Err(error) => { *failure = error.into_owned_handle(); STATUS_BAD_ARGUMENT }
    }
}

/// Tests key presence after the same initial load, regardless of the value type.
/// # Safety
/// The handle must remain live, key bytes readable, and `present` writable.
// API: M:android.content.SharedPreferences#contains(String)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_contains(
    handle: *mut c_void,
    key: *const u8,
    key_len: usize,
    present: *mut u8,
    failure: *mut *mut c_void,
) -> i32 {
    let Some(failure) = failure.as_mut() else { return STATUS_BAD_ARGUMENT };
    *failure = std::ptr::null_mut();
    let (Some(handle), Some(key), Some(present)) = (
        crate::native_shared_preferences_impl::borrow_owned_handle(handle),
        string(key, key_len), present.as_mut(),
    ) else { return STATUS_BAD_ARGUMENT };
    match handle.contains(&key) {
        Ok(value) => { *present = u8::from(value); STATUS_OK }
        Err(error) => { *failure = error.into_owned_handle(); STATUS_BAD_ARGUMENT }
    }
}

/// Reads one optional long without converting another persisted value type.
/// # Safety
/// The handle must remain live, key bytes readable, and outputs writable and unaliased.
// API: M:android.content.SharedPreferences#getLong(String,long)
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_get_long(
    handle: *mut c_void,
    key: *const u8,
    key_len: usize,
    present: *mut u8,
    value: *mut i64,
    failure: *mut *mut c_void,
) -> i32 {
    let Some(failure) = failure.as_mut() else { return STATUS_BAD_ARGUMENT };
    *failure = std::ptr::null_mut();
    let (Some(handle), Some(key), Some(present), Some(value)) = (
        crate::native_shared_preferences_impl::borrow_owned_handle(handle),
        string(key, key_len), present.as_mut(), value.as_mut(),
    ) else { return STATUS_BAD_ARGUMENT };
    *present = 0;
    match handle.get_long(&key) {
        Ok(None) => STATUS_OK,
        Ok(Some(number)) => { *value = number; *present = 1; STATUS_OK }
        Err(error) => { *failure = error.into_owned_handle(); STATUS_BAD_ARGUMENT }
    }
}

/// Commits one String mutation synchronously.
/// # Safety
/// The handle must remain live; input ranges must be readable and `committed` writable.
// API: M:android.content.SharedPreferences.Editor#putString(String,String), M:android.content.SharedPreferences.Editor#commit()
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_put_string_commit(
    handle: *mut c_void,
    key: *const u8,
    key_len: usize,
    value: *const u8,
    value_len: usize,
    committed: *mut u8,
    failure: *mut *mut c_void,
) -> i32 {
    let Some(failure) = failure.as_mut() else { return STATUS_BAD_ARGUMENT };
    *failure = std::ptr::null_mut();
    let (Some(handle), Some(key), Some(value), Some(committed)) = (
        crate::native_shared_preferences_impl::retained_owner(handle),
        string(key, key_len),
        string(value, value_len),
        committed.as_mut(),
    ) else {
        return STATUS_BAD_ARGUMENT;
    };
    match handle.put_string_commit(key, value) {
        Ok(result) => {
            *committed = u8::from(result);
            STATUS_OK
        }
        Err(error) => { *failure = error.into_owned_handle(); STATUS_BAD_ARGUMENT }
    }
}

/// Releases one allocation returned by `native_shared_preferences_get_string`.
/// # Safety
/// `value` must be an unchanged owner-returned allocation, released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_shared_preferences_release_bytes(value: OwnedBytes) {
    if !value.data.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            value.data, value.len,
        )));
    }
}
