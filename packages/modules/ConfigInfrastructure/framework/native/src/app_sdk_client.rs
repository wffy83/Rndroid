// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! APP SDK projection of DeviceConfig; the original Application owns its resolver and cache.
use native_application_context_sdk::ApplicationReference as Application;
use native_device_config_sdk_abi::*;
use std::ffi::c_void;

/// Original static DeviceConfig.getProperty. Its real current-Application
/// lookup and shared Settings cache execute in the ConfigInfrastructure owner.
pub fn get_property(namespace: &str, name: &str) -> Result<Option<String>, AppError> {
    call(|value, result, out| unsafe { native_device_config_sdk_get_property(
        Text::required(namespace), Text::required(name), value, result, out) }, receive_string)
}
/// Original static DeviceConfig.getBoolean with the same default and class parser.
pub fn get_boolean(namespace: &str, name: &str, default: bool) -> Result<bool, AppError> {
    call(|value, result, out| unsafe { native_device_config_sdk_get_boolean(
        Text::required(namespace), Text::required(name), default, value, result, out) }, receive_boolean)
}

/// Same Application reference and selected user, with no provider or class-policy state.
#[derive(Clone)]
pub struct ApplicationDeviceConfig {
    pub(super) application: Application,
    pub(super) user_id: i32,
}
impl ApplicationDeviceConfig {
    /// Retains the caller's original Application, without constructing another Context.
    pub fn new(application: impl Into<Application>, user_id: i32) -> Self {
        Self { application: application.into(), user_id }
    }
    /// Original atomic getProperties, including omitted and present-null records.
    pub fn read_properties(&self, namespace: &str, names: &[&str])
        -> Result<NativeDeviceConfigProperties, AppError> {
        let names: Vec<_> = names.iter().map(|name| Text::required(name)).collect();
        call(|value, result, out| unsafe {
            native_device_config_sdk_app_properties(&self.application, self.user_id,
                Text::required(namespace), names.as_ptr(), names.len(), value, result, out)
        }, receive_properties)
    }
    /// Original nullable getProperty; permission and lookup remain in the original owner.
    pub fn read_property(&self, namespace: &str, name: &str) -> Result<Option<String>, AppError> {
        call(|value, result, out| unsafe {
            native_device_config_sdk_app_string(&self.application, self.user_id,
                Text::required(namespace), Text::required(name), value, result, out)
        }, receive_string)
    }
    /// Original getBoolean; parsing and its default branch execute in the class owner.
    pub fn get_boolean(&self, namespace: &str, name: &str, default: bool) -> Result<bool, AppError> {
        call(|value, result, out| unsafe {
            native_device_config_sdk_app_boolean(&self.application, self.user_id,
                Text::required(namespace), Text::required(name), default, value, result, out)
        }, receive_boolean)
    }
    /// Original getInt, including its original malformed-value log/default branch.
    pub fn get_int(&self, namespace: &str, name: &str, default: i32) -> Result<i32, AppError> {
        call(|value, result, out| unsafe {
            native_device_config_sdk_app_int(&self.application, self.user_id,
                Text::required(namespace), Text::required(name), default, value, result, out)
        }, receive_int)
    }
    /// Original getLong, without a local parser or property cache.
    pub fn get_long(&self, namespace: &str, name: &str, default: i64) -> Result<i64, AppError> {
        call(|value, result, out| unsafe {
            native_device_config_sdk_app_long(&self.application, self.user_id,
                Text::required(namespace), Text::required(name), default, value, result, out)
        }, receive_long)
    }
}

struct Slot<T> { value: Option<T>, result: Option<Result<(), AppError>> }
fn call<T, R: Copy>(call: impl FnOnce(R, AppComplete, *mut c_void), receiver: R) -> Result<T, AppError> {
    let mut slot = Slot { value: None, result: None };
    call(receiver, complete::<T>, (&mut slot as *mut Slot<T>).cast());
    slot.result.expect("original DeviceConfig synchronous completion")?;
    Ok(slot.value.expect("original DeviceConfig typed result"))
}
// API: M:android.provider.DeviceConfig#getProperties(String,java.lang.String...)
unsafe extern "C" fn complete<T>(out: *mut c_void, status: native_context_sdk_abi::StatusRef,
    failure: *mut c_void) {
    (*out.cast::<Slot<T>>()).result = Some((if failure.is_null() { status.copy_result() }
        else { Err(native_binder_failure_sdk::callback_failure_to_status(
            native_handler_runtime::CallbackFailure::from_owned_handle(failure))) })
        .map_err(AppError::from_status));
}
// API: M:android.provider.DeviceConfig#getProperties(String,java.lang.String...)
unsafe extern "C" fn receive_properties(out: *mut c_void, namespace: Text, generation: u64,
    entries: *const Entry, len: usize) {
    (*out.cast::<Slot<NativeDeviceConfigProperties>>()).value =
        Some(properties(namespace, generation, entries, len));
}
// API: M:android.provider.DeviceConfig#getProperty(String,String)
unsafe extern "C" fn receive_string(out: *mut c_void, value: Text) {
    (*out.cast::<Slot<Option<String>>>()).value = Some(value.present.then(||
        std::str::from_utf8_unchecked(if value.len == 0 { &[] }
            else { std::slice::from_raw_parts(value.bytes, value.len) }).to_owned()));
}
// API: M:android.provider.DeviceConfig#getBoolean(String,String,boolean)
unsafe extern "C" fn receive_boolean(out: *mut c_void, value: BooleanSnapshot) {
    (*out.cast::<Slot<bool>>()).value = Some(value.value);
}
// API: M:android.provider.DeviceConfig#getInt(String,String,int)
unsafe extern "C" fn receive_int(out: *mut c_void, value: i32) {
    (*out.cast::<Slot<i32>>()).value = Some(value);
}
// API: M:android.provider.DeviceConfig#getLong(String,String,long)
unsafe extern "C" fn receive_long(out: *mut c_void, value: i64) {
    (*out.cast::<Slot<i64>>()).value = Some(value);
}
extern "C" {
    fn native_device_config_sdk_get_property(namespace: Text, name: Text,
        value: StringResult, result: AppComplete, out: *mut c_void);
    fn native_device_config_sdk_get_boolean(namespace: Text, name: Text, default: bool,
        value: BooleanResult, result: AppComplete, out: *mut c_void);
    fn native_device_config_sdk_app_properties(application: *const native_application_context_sdk::ApplicationReference, user: i32,
        namespace: Text, names: *const Text, count: usize, value: Received,
        result: AppComplete, out: *mut c_void);
    fn native_device_config_sdk_app_string(application: *const native_application_context_sdk::ApplicationReference, user: i32,
        namespace: Text, name: Text, value: StringResult, result: AppComplete, out: *mut c_void);
    fn native_device_config_sdk_app_boolean(application: *const native_application_context_sdk::ApplicationReference, user: i32,
        namespace: Text, name: Text, default: bool, value: BooleanResult,
        result: AppComplete, out: *mut c_void);
    fn native_device_config_sdk_app_int(application: *const native_application_context_sdk::ApplicationReference, user: i32,
        namespace: Text, name: Text, default: i32, value: IntResult,
        result: AppComplete, out: *mut c_void);
    fn native_device_config_sdk_app_long(application: *const native_application_context_sdk::ApplicationReference, user: i32,
        namespace: Text, name: Text, default: i64, value: LongResult,
        result: AppComplete, out: *mut c_void);
}
