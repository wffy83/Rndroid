// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings.Config getStrings API projection; original provider/cache state stays in the platform.
use native_application_abi::SharedReference;
use native_context_sdk_abi::{Complete, Text};
pub use native_device_config_values::{NativeDeviceConfigValue, NativeDeviceConfigSnapshot,
    NativeDeviceConfigProperties, NativeDeviceConfigBooleanSnapshot};
use std::ffi::c_void;
/// Original APP operation failure with its retained producer Status/Throwable lease.
#[derive(Debug)]
pub struct AppError { status: binder::Status }
impl AppError {
    /// Keeps the producer's failure; query RemoteException defaults are already handled there.
    pub fn from_status(status: binder::Status) -> Self {
        Self { status }
    }
    /// Transfers the same original Status and its local-exception reference.
    pub fn into_status(self) -> binder::Status { self.status }
    /// Transfers the existing Throwable instead of capturing this metadata wrapper anew.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        native_binder_failure_sdk::status_to_callback_failure(self.status)
    }
}
impl std::fmt::Display for AppError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.status.exception_message())
    }
}
impl std::error::Error for AppError {}
/// Non-null failures transfer one original CallbackFailure reference.
pub type AppComplete = unsafe extern "C" fn(*mut c_void, native_context_sdk_abi::StatusRef,
    *mut c_void);
/// Original nullable entry of the getStrings result.
#[repr(C)]
pub struct Entry {
    /// Original requested property key.
    pub key: Text,
    /// Present-null is distinct from omitted key.
    pub value: Text,
}
/// Synchronously borrows the original immutable namespace snapshot.
pub type Received = unsafe extern "C" fn(*mut c_void, Text, u64, *const Entry, usize);
/// The original Settings.Config operation on the same Context and provider holder.
pub type Read = unsafe extern "C" fn(*const c_void, *const native_application_abi::Context,
    Text, *const Text, usize, Received, Complete, *mut c_void);
/// Borrowed API view of the same process-shared Settings client; no cache/client copy here.
#[repr(C)]
#[derive(Clone)]
pub struct Config {
    /// Same provider/client holder and its original allocating owner operations.
    pub object: SharedReference,
    /// Actual Settings.Config#getStrings operation.
    pub read: Read,
}

extern "C" {
    fn native_settings_config_sdk_app_get_strings(application: *const native_application_context_sdk::ApplicationReference, user: i32,
        namespace: Text, names: *const Text, len: usize, value: Received, result: AppComplete, out: *mut c_void);
}
/// Original Application/ContentResolver read, retaining that same Application across the call.
pub fn app_properties(application: &native_application_context_sdk::ApplicationReference, user: i32,
    namespace: &str, names: &[&str]) -> Result<NativeDeviceConfigProperties, AppError> {
    let names: Vec<_> = names.iter().map(|name| Text::required(name)).collect();
    let mut output = AppResultSlot { value: None, result: None };
    unsafe { native_settings_config_sdk_app_get_strings(application, user,
        Text::required(namespace), names.as_ptr(), names.len(), app_received, app_complete,
        (&mut output as *mut AppResultSlot).cast()); }
    output.result.expect("original app Config completion")?;
    Ok(output.value.expect("original app Config snapshot"))
}
impl Config {
    /// Reads through the original holder, preserving permission, identity and default handling.
    pub fn read_properties(&self, context: &native_application_abi::Context, namespace: &str,
        names: &[&str]) -> binder::Result<NativeDeviceConfigProperties> {
        let names: Vec<_> = names.iter().map(|name| Text::required(name)).collect();
        let mut output = ResultSlot::default();
        unsafe { (self.read)(self.object.as_ptr(), context, Text::required(namespace), names.as_ptr(),
            names.len(), received, complete, (&mut output as *mut ResultSlot).cast()); }
        output.result.expect("original Settings.Config synchronous completion")?;
        Ok(output.value.expect("original Settings.Config snapshot"))
    }
}
#[derive(Default)]
struct ResultSlot { value: Option<NativeDeviceConfigProperties>, result: Option<binder::Result<()>> }
struct AppResultSlot { value: Option<NativeDeviceConfigProperties>, result: Option<Result<(), AppError>> }
// API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
unsafe extern "C" fn app_received(out: *mut c_void, namespace: Text, generation: u64,
    entries: *const Entry, len: usize) {
    (*out.cast::<AppResultSlot>()).value = Some(properties(namespace, generation, entries, len));
}
// API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
unsafe extern "C" fn app_complete(out: *mut c_void, status: native_context_sdk_abi::StatusRef,
    failure: *mut c_void) {
    (*out.cast::<AppResultSlot>()).result = Some(if failure.is_null() { status.copy_result() }
        else { Err(native_binder_failure_sdk::callback_failure_to_status(
            native_handler_runtime::CallbackFailure::from_owned_handle(failure))) }
        .map_err(AppError::from_status));
}
unsafe fn properties(namespace: Text, generation: u64, entries: *const Entry, len: usize)
    -> NativeDeviceConfigProperties {
    let entries = if len == 0 { &[] } else { std::slice::from_raw_parts(entries, len) };
    let text = |value: Text| std::str::from_utf8_unchecked(
        if value.len == 0 { &[] } else { std::slice::from_raw_parts(value.bytes, value.len) }).to_owned();
    NativeDeviceConfigProperties { namespace: text(namespace), generation,
        properties: entries.iter().map(|entry| (text(entry.key), entry.value.present.then(|| text(entry.value)))).collect() }
}
// API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
unsafe extern "C" fn received(out: *mut c_void, namespace: Text, generation: u64,
    entries: *const Entry, len: usize) {
    let entries = if len == 0 { &[] } else { std::slice::from_raw_parts(entries, len) };
    let text = |value: Text| std::str::from_utf8_unchecked(
        if value.len == 0 { &[] } else { std::slice::from_raw_parts(value.bytes, value.len) }).to_owned();
    (*out.cast::<ResultSlot>()).value = Some(NativeDeviceConfigProperties {
        namespace: text(namespace), generation,
        properties: entries.iter().map(|entry| (text(entry.key), entry.value.present.then(|| text(entry.value)))).collect(),
    });
}
// API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
unsafe extern "C" fn complete(out: *mut c_void, status: native_context_sdk_abi::StatusRef, failure: *mut c_void) {
    (*out.cast::<ResultSlot>()).result = Some(if failure.is_null() { status.copy_result() }
        else { Err(native_binder_failure_sdk::callback_failure_to_status(
            native_handler_runtime::CallbackFailure::from_owned_handle(failure))) });
}
