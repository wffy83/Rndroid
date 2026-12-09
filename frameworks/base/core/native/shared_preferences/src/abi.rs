// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/SharedPreferences.java
// Copyright (C) 2006 The Android Open Source Project

//! C ABI shared by the process-wide SharedPreferences implementation and Context cache.

#![deny(missing_docs)]
#![deny(warnings)]

use std::ffi::c_void;

/// Successful operation.
pub const STATUS_OK: i32 = 0;
/// A pointer, path, key, mode or output argument was invalid.
pub const STATUS_BAD_ARGUMENT: i32 = 1;
/// The initial SharedPreferences load thread could not be created.
pub const STATUS_THREAD_START: i32 = 2;
/// A loaded value exists but is not the requested String or Long type.
pub const STATUS_WRONG_TYPE: i32 = 3;

/// One byte allocation returned across the owner ABI.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OwnedBytes {
    /// Allocation start, or null for an absent value.
    pub data: *mut u8,
    /// Allocation length.
    pub len: usize,
}

/// Listener capture protocol accepted at the actual register API boundary.
pub const LISTENER_CAPTURE_SCHEMA: u32 = 2;
/// Original enclosing View metadata, issued by the actual Frame View owner.
pub const CAPTURE_VIEW: u32 = 1;
/// Original Activity() metadata, issued by that actual constructor owner.
pub const CAPTURE_ACTIVITY: u32 = 2;
/// Same published Application SourceBinding, never an Activity alias.
pub const CAPTURE_APPLICATION: u32 = 3;

/// Required original capture declared at registration. This owns only weak
/// issuer metadata/code, not a completed View/Activity/Application source.
#[repr(C)]
#[derive(Clone)]
pub struct PreferenceCaptureDeclaration {
    /// One CAPTURE_* role, checked before the callback is retained.
    pub kind: u32,
    /// Same actual weak metadata or Application binding object.
    pub object: native_application_abi::SharedReference,
    /// Application's original SourceBinding acquire; absent for other roles.
    pub application_acquire: Option<unsafe extern "C" fn(*const c_void,
        *mut native_application_abi::SharedReference) -> bool>,
    /// Same original published Application identity; zero for View/Activity.
    pub application_identity: usize,
    /// The original APP key also captures an APP-owned object (IconObserver's
    /// same LauncherAppState), which must be physically accepted with the key.
    pub requires_app_owner: bool,
}
/// Original weak-key snapshot receiver. The key transfers one owned reference;
/// app_owner is borrowed/null and is retained before returning to its issuer.
/// This runs synchronously in commitToMemory, accepts exactly once on true,
/// and may only perform pure physical capture, never complete source or invoke
/// Android business. False key promotion must not call this receiver.
pub type PreferenceKeyReceiver = unsafe extern "C" fn(*mut c_void,
    native_application_abi::SharedReference, *const native_application_abi::SharedReference);
/// One original weak-key listener, with its exact typed required capture.
#[repr(C)]
#[derive(Clone)]
pub struct PreferenceChangeListener {
    /// Actual allocating listener identity (not the transport adapter address).
    pub identity: usize,
    /// Weak APP key metadata and its same-image lifetime operations.
    pub object: native_application_abi::SharedReference,
    /// Exact original required target, not a complete source rooted inward.
    pub capture: PreferenceCaptureDeclaration,
    /// Pure same-key promotion. False only means the actual key has died;
    /// required target/owner capture failures are transported separately.
    pub promote: unsafe extern "C" fn(*const c_void, *mut c_void, PreferenceKeyReceiver) -> bool,
    /// Original same-key onSharedPreferenceChanged with borrowed prefs/key.
    pub on_change: unsafe extern "C" fn(*const c_void, *mut c_void,
        *const u8, usize, bool) -> *mut c_void,
}
/// Constructor-issued Editor over the same SharedPreferencesImpl.
#[repr(C)]
#[derive(Clone)]
pub struct EditorReference {
    /// Same Editor object and its allocating owner lifetime.
    pub object: native_application_abi::Reference,
    /// Original remove on this Editor's modified map.
    pub remove: unsafe extern "C" fn(*const c_void, *const u8, usize) -> *mut c_void,
    /// Original putBoolean on this Editor's modified map.
    pub put_boolean: unsafe extern "C" fn(*const c_void, *const u8, usize, bool) -> *mut c_void,
    /// Original synchronous commit and its actual disk result.
    pub commit: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original asynchronous apply, retaining its same finisher/disk work.
    pub apply: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}

extern "C" {
    /// Same mMap Set reference, not a client-side snapshot. Absence does not write output.
    pub fn native_shared_preferences_get_string_set(handle: *mut c_void,
        key: *const u8, length: usize, present: *mut bool,
        output: *mut native_array_set_sdk::StringCollection) -> *mut c_void;
    /// Same Editor copies the supplied actual Set at its original lock/copy point.
    pub fn native_shared_preferences_editor_put_string_set(data: *const c_void,
        key: *const u8, length: usize, value: *const native_array_set_sdk::StringCollection) -> *mut c_void;
    /// Original putString on this same Editor; a null value uses its remove sentinel.
    pub fn native_shared_preferences_editor_put_string(data: *const c_void,
        key: *const u8, key_len: usize, value: *const u8, value_len: usize,
        value_present: bool) -> *mut c_void;
    /// Original putLong on this existing Editor; its private reference table is unchanged.
    pub fn native_shared_preferences_editor_put_long(data: *const c_void,
        key: *const u8, length: usize, value: i64) -> *mut c_void;
    /// Original putInt on this same Editor without changing the reference layout.
    pub fn native_shared_preferences_editor_put_int(data: *const c_void,
        key: *const u8, length: usize, value: i32) -> *mut c_void;
    /// Registers an actual weak-key listener. The returned resident adapter
    /// remains owned by the registering listener, not by the weak-key map.
    pub fn native_shared_preferences_register_listener_captured(handle: *mut c_void,
        schema: u32, listener_bytes: usize, listener: *const PreferenceChangeListener,
        source: *const native_application_abi::Reference, main_handler: *const c_void,
        output: *mut native_application_abi::Reference) -> *mut c_void;
    /// Removes the same actual listener key; accepted snapshots remain live.
    pub fn native_shared_preferences_unregister_listener(handle: *mut c_void,
        identity: usize) -> *mut c_void;
    /// Original edit, after awaitLoaded, creates a distinct Editor over the same map.
    pub fn native_shared_preferences_edit(handle: *mut c_void, output: *mut EditorReference) -> *mut c_void;
    /// Original optional Boolean after load; no cross-type coercion.
    pub fn native_shared_preferences_get_boolean(handle: *mut c_void,
        key: *const u8, key_len: usize, present: *mut u8, value: *mut bool,
        failure: *mut *mut c_void) -> i32;
    /// Original optional Integer after load.
    pub fn native_shared_preferences_get_int(handle: *mut c_void,
        key: *const u8, key_len: usize, present: *mut u8, value: *mut i32,
        failure: *mut *mut c_void) -> i32;
    /// Original optional Float after load.
    pub fn native_shared_preferences_get_float(handle: *mut c_void,
        key: *const u8, key_len: usize, present: *mut u8, value: *mut f32,
        failure: *mut *mut c_void) -> i32;
    /// Returns another strong handle to an instance.
    pub fn native_shared_preferences_clone(handle: *mut c_void) -> *mut c_void;
    /// Releases one strong handle.
    pub fn native_shared_preferences_release(handle: *mut c_void);
    /// Reads one optional String value after waiting for the initial load.
    pub fn native_shared_preferences_get_string(
        handle: *mut c_void,
        key: *const u8,
        key_len: usize,
        present: *mut u8,
        value: *mut OwnedBytes,
        failure: *mut *mut c_void,
    ) -> i32;
    /// Tests whether the key is present, independent of its stored value type.
    pub fn native_shared_preferences_contains(
        handle: *mut c_void,
        key: *const u8,
        key_len: usize,
        present: *mut u8,
        failure: *mut *mut c_void,
    ) -> i32;
    /// Reads one optional Java long value after waiting for the initial load.
    pub fn native_shared_preferences_get_long(
        handle: *mut c_void,
        key: *const u8,
        key_len: usize,
        present: *mut u8,
        value: *mut i64,
        failure: *mut *mut c_void,
    ) -> i32;
    /// Commits one String mutation synchronously; `committed` is Java commit's boolean result.
    pub fn native_shared_preferences_put_string_commit(
        handle: *mut c_void,
        key: *const u8,
        key_len: usize,
        value: *const u8,
        value_len: usize,
        committed: *mut u8,
        failure: *mut *mut c_void,
    ) -> i32;
    /// Releases one allocation returned by `native_shared_preferences_get_string`.
    pub fn native_shared_preferences_release_bytes(value: OwnedBytes);
}
