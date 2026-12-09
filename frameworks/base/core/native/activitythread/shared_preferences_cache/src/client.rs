// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe client for ContextImpl's shared SharedPreferences cache and implementation owner.

#![deny(missing_docs)]
#![deny(warnings)]

use native_shared_preferences_abi::{
    native_shared_preferences_contains, native_shared_preferences_get_long,
    native_shared_preferences_get_string, native_shared_preferences_put_string_commit,
    native_shared_preferences_release, native_shared_preferences_release_bytes, OwnedBytes,
    STATUS_BAD_ARGUMENT, STATUS_OK, STATUS_THREAD_START, STATUS_WRONG_TYPE,
};
use std::ffi::c_void;
use std::ptr::NonNull;
use native_handler_runtime::CallbackFailure;
mod listener_client;
pub use listener_client::{OnSharedPreferenceChange, PreferenceChangeListener, PreferenceListenerKey};

/// Original listener registration's weak-key owner adapter. Keeping this SDK
/// Reference does not keep an APP listener alive: its callback points inward weakly.
pub struct PreferenceListenerRegistration {
    _reference: native_application_abi::SharedReference,
}
/// Original Editor capability, not a client-side map or SharedPreferences state.
pub struct Editor { reference: native_shared_preferences_abi::EditorReference }
fn owned_result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl Editor {
    /// Original putStringSet copies the actual supplied Set in the owner, NOW,
    /// before this returns the same Editor. No eager APP snapshot or commit.
    pub fn put_string_set(&self, key: &str, value: Option<&native_array_set_sdk::StringCollection>)
        -> Result<&Self, CallbackFailure> {
        owned_result(unsafe { native_shared_preferences_abi::native_shared_preferences_editor_put_string_set(
            self.reference.object.as_ptr(), key.as_ptr(), key.len(), value.map_or(std::ptr::null(), |value| value)) })?;
        Ok(self)
    }
    /// Original nullable putString, without prematurely committing or applying.
    pub fn put_string(&self, key: &str, value: Option<&str>) -> Result<&Self, CallbackFailure> {
        let (data, len) = value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        owned_result(unsafe { native_shared_preferences_abi::native_shared_preferences_editor_put_string(
            self.reference.object.as_ptr(), key.as_ptr(), key.len(), data, len, value.is_some()) })?;
        Ok(self)
    }
    /// Puts an Integer in the same Editor and returns it before commit/apply.
    pub fn put_int(&self, key: &str, value: i32) -> Result<&Self, CallbackFailure> {
        owned_result(unsafe { native_shared_preferences_abi::native_shared_preferences_editor_put_int(
            self.reference.object.as_ptr(), key.as_ptr(), key.len(), value) })?;
        Ok(self)
    }
    /// Puts a Long in the same Editor and returns it, without committing yet.
    pub fn put_long(&self, key: &str, value: i64) -> Result<&Self, CallbackFailure> {
        owned_result(unsafe { native_shared_preferences_abi::native_shared_preferences_editor_put_long(
            self.reference.object.as_ptr(), key.as_ptr(), key.len(), value) })?;
        Ok(self)
    }
    /// Removes a key in the same Editor's modified map and returns that Editor.
    pub fn remove(&self, key: &str) -> Result<&Self, CallbackFailure> {
        owned_result(unsafe { (self.reference.remove)(self.reference.object.as_ptr(), key.as_ptr(), key.len()) })?;
        Ok(self)
    }
    /// Puts a Boolean in the same Editor and returns that Editor.
    pub fn put_boolean(&self, key: &str, value: bool) -> Result<&Self, CallbackFailure> {
        owned_result(unsafe { (self.reference.put_boolean)(self.reference.object.as_ptr(),
            key.as_ptr(), key.len(), value) })?;
        Ok(self)
    }
    /// Actual synchronous disk result; false still leaves memory committed.
    pub fn commit(&self) -> Result<bool, CallbackFailure> {
        let mut committed = false;
        owned_result(unsafe { (self.reference.commit)(self.reference.object.as_ptr(), &mut committed) })?;
        Ok(committed)
    }
    /// Original apply publishes memory before queueing disk and notifying listeners.
    pub fn apply(&self) -> Result<(), CallbackFailure> {
        owned_result(unsafe { (self.reference.apply)(self.reference.object.as_ptr()) })
    }
}

/// Context.MODE_PRIVATE, the only mode admitted by the current USB consumer.
pub const MODE_PRIVATE: u32 = 0;

/// One SharedPreferencesImpl obtained from ContextImpl's static package/file cache.
pub struct NativeSharedPreferences {
    handle: NonNull<c_void>,
}

unsafe impl Send for NativeSharedPreferences {}
unsafe impl Sync for NativeSharedPreferences {}

impl NativeSharedPreferences {
    /// Original null-default getStringSet. Success retains the SAME stored Set
    /// object; ArraySet's later constructor performs its own independent copy.
    pub fn get_string_set(&self, key: &str) -> Result<Option<native_array_set_sdk::StringCollection>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        owned_result(unsafe { native_shared_preferences_abi::native_shared_preferences_get_string_set(
            self.handle.as_ptr(), key.as_ptr(), key.len(), &mut present, output.as_mut_ptr()) })?;
        Ok(if present { Some(unsafe { output.assume_init() }) } else { None })
    }

    /// Register one actual listener over an inward weak object projection. The
    /// supplied handler is this Context's existing AT H, not a new queue or UI H.
    pub fn register_listener(&self, listener: &PreferenceChangeListener,
        source: &native_application_abi::SharedReference, handler: &native_handler_runtime::Handler)
        -> Result<PreferenceListenerRegistration, CallbackFailure> {
        let handle = handler.clone().into_owned_native_handle();
        let borrowed = unsafe { native_handler_runtime::Handler::from_owned_native_handle(handle) };
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_shared_preferences_abi::native_shared_preferences_register_listener_captured(
            self.handle.as_ptr(), native_shared_preferences_abi::LISTENER_CAPTURE_SCHEMA,
            std::mem::size_of_val(&listener.declaration), &listener.declaration, source.as_reference(), handle,
            output.as_mut_ptr()) };
        drop(borrowed);
        owned_result(failure)?;
        Ok(PreferenceListenerRegistration { _reference: unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) } })
    }
    /// Remove the original weak-key entry without revoking accepted snapshots.
    pub fn unregister_listener(&self, key: PreferenceListenerKey) -> Result<(), CallbackFailure> {
        owned_result(unsafe { native_shared_preferences_abi::native_shared_preferences_unregister_listener(
            self.handle.as_ptr(), key.0) })
    }
    /// Original edit returns a new owner-allocated Editor after awaitLoaded.
    pub fn edit(&self) -> Result<Editor, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        owned_result(unsafe { native_shared_preferences_abi::native_shared_preferences_edit(
            self.handle.as_ptr(), output.as_mut_ptr()) })?;
        Ok(Editor { reference: unsafe { output.assume_init() } })
    }

    /// Original getBoolean; default is used only for an absent/null boxed value.
    pub fn get_boolean(&self, key: &str, default: bool) -> Result<bool, CallbackFailure> {
        let mut present = 0;
        let mut value = default;
        let mut failure = std::ptr::null_mut();
        let status = unsafe { native_shared_preferences_abi::native_shared_preferences_get_boolean(
            self.handle.as_ptr(), key.as_ptr(), key.len(), &mut present, &mut value, &mut failure) };
        check_failure(status, failure)?;
        Ok(if present == 0 { default } else { value })
    }

    /// Original getInt; default is used only for an absent/null boxed value.
    pub fn get_int(&self, key: &str, default: i32) -> Result<i32, CallbackFailure> {
        let mut present = 0;
        let mut value = default;
        let mut failure = std::ptr::null_mut();
        let status = unsafe { native_shared_preferences_abi::native_shared_preferences_get_int(
            self.handle.as_ptr(), key.as_ptr(), key.len(), &mut present, &mut value, &mut failure) };
        check_failure(status, failure)?;
        Ok(if present == 0 { default } else { value })
    }

    /// Original getFloat; default is used only for an absent/null boxed value.
    pub fn get_float(&self, key: &str, default: f32) -> Result<f32, CallbackFailure> {
        let mut present = 0;
        let mut value = default;
        let mut failure = std::ptr::null_mut();
        let status = unsafe { native_shared_preferences_abi::native_shared_preferences_get_float(
            self.handle.as_ptr(), key.as_ptr(), key.len(), &mut present, &mut value, &mut failure) };
        check_failure(status, failure)?;
        Ok(if present == 0 { default } else { value })
    }
    /// Transfers this existing shared-owner reference across a paired C boundary.
    pub fn into_raw(self) -> *mut c_void {
        let value = std::mem::ManuallyDrop::new(self);
        value.handle.as_ptr()
    }

    /// # Safety
    /// Adopts exactly one live owned reference returned by the shared preferences owner or
    /// transferred with `into_raw`. The allocating shared library must remain loaded.
    pub unsafe fn from_raw(handle: *mut c_void) -> Self {
        Self { handle: NonNull::new(handle).expect("owned SharedPreferences reference") }
    }

    /// Returns the String at `key`, or `default` when the key is absent.
    pub fn get_string(&self, key: &str, default: &str) -> Result<String, CallbackFailure> {
        self.get_string_optional(key).map(|value| value.unwrap_or_else(|| default.to_owned()))
    }

    /// Same getString read with an original null default; absent and empty differ.
    pub fn get_string_optional(&self, key: &str) -> Result<Option<String>, CallbackFailure> {
        let mut present = 0_u8;
        let mut value = OwnedBytes {
            data: std::ptr::null_mut(),
            len: 0,
        };
        let mut failure = std::ptr::null_mut();
        let status = unsafe {
            native_shared_preferences_get_string(
                self.handle.as_ptr(),
                key.as_ptr(),
                key.len(),
                &mut present,
                &mut value,
                &mut failure,
            )
        };
        check_failure(status, failure)?;
        if present == 0 {
            return Ok(None);
        }
        let bytes = if value.len == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(value.data, value.len) }
        };
        let result = String::from_utf8(bytes.to_vec())
            .map_err(|_| CallbackFailure::new(Boundary("SharedPreferences String value is not UTF-8")));
        unsafe { native_shared_preferences_release_bytes(value) };
        result.map(Some)
    }

    /// Implements SharedPreferences.contains without narrowing by stored value type.
    pub fn contains(&self, key: &str) -> Result<bool, CallbackFailure> {
        let mut present = 0_u8;
        let mut failure = std::ptr::null_mut();
        let status = unsafe { native_shared_preferences_contains(
            self.handle.as_ptr(), key.as_ptr(), key.len(), &mut present, &mut failure,
        ) };
        check_failure(status, failure)?;
        Ok(present != 0)
    }

    /// Implements SharedPreferences.getLong, including default-on-absence and wrong-type error.
    pub fn get_long(&self, key: &str, default: i64) -> Result<i64, CallbackFailure> {
        let mut present = 0_u8;
        let mut value = 0_i64;
        let mut failure = std::ptr::null_mut();
        let status = unsafe { native_shared_preferences_get_long(
            self.handle.as_ptr(), key.as_ptr(), key.len(), &mut present, &mut value, &mut failure,
        ) };
        check_failure(status, failure)?;
        Ok(if present == 0 { default } else { value })
    }

    /// Runs Editor.putString followed by synchronous `commit`, returning its disk result. The
    /// in-memory mutation remains visible when this returns false, matching API-34.
    pub fn put_string_commit(&self, key: &str, value: &str) -> Result<bool, CallbackFailure> {
        let mut committed = 0_u8;
        let mut failure = std::ptr::null_mut();
        let status = unsafe {
            native_shared_preferences_put_string_commit(
                self.handle.as_ptr(),
                key.as_ptr(),
                key.len(),
                value.as_ptr(),
                value.len(),
                &mut committed,
                &mut failure,
            )
        };
        check_failure(status, failure)?;
        Ok(committed != 0)
    }
}

impl Clone for NativeSharedPreferences {
    fn clone(&self)->Self{
        // Original binding's clone retains exactly this SharedPreferencesImpl.
        unsafe{Self::from_raw(native_shared_preferences_abi::native_shared_preferences_clone(self.handle.as_ptr()))}
    }
}
impl Drop for NativeSharedPreferences {
    fn drop(&mut self) {
        unsafe { native_shared_preferences_release(self.handle.as_ptr()) }
    }
}

#[derive(Debug)]
struct Boundary(&'static str);
impl std::fmt::Display for Boundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeBoundary: {}", self.0)
    }
}
impl std::error::Error for Boundary {}

fn check_failure(status: i32, failure: *mut c_void) -> Result<(), CallbackFailure> {
    if !failure.is_null() {
        return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
    }
    if status == STATUS_OK { return Ok(()); }
    let detail = match status {
        STATUS_BAD_ARGUMENT => "invalid preferences ABI argument without original exception",
        STATUS_THREAD_START => "load-thread original exception source unavailable",
        STATUS_WRONG_TYPE => "wrong-type original exception source unavailable",
        _ => "unknown preferences owner status",
    };
    Err(CallbackFailure::new(Boundary(detail)))
}
