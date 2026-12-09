// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binary projections of the selected original DeviceConfig API objects.
pub use native_device_config_values::*;
pub use native_application_abi::Reference;
pub use native_settings_config_sdk::{Received, Entry, AppComplete, AppError};
pub use native_context_sdk_abi::{Complete, Text};
use std::ffi::c_void;
extern "C" {
    fn native_updatable_device_config_service_readiness_sdk_should_start() -> bool;
}
/// Calls the original Framework readiness owner; no result or state is cached in the consumer.
pub fn should_start_updatable_service() -> bool {
    unsafe { native_updatable_device_config_service_readiness_sdk_should_start() }
}
/// Stable original listener, immutable payload and owned failure projections.
pub mod listener_abi;
/// Original operation-error projection shared by this class's SDK and its sole producer.
pub mod listener_result;
/// Original immutable call source: same Context and Settings.Config client capability.
#[repr(C)]
#[derive(Clone)]
pub struct SystemSource {
    /// Same original Context, including its per-instance service/resolver cache.
    pub context: native_application_abi::Context,
    /// Same Settings.Config client/holder API object.
    pub config: native_settings_config_sdk::Config,
}
/// Exact scalar/API result; snapshot generation is the existing immutable wire projection.
#[repr(C)]
pub struct BooleanSnapshot {
    /// Existing namespace generation, not another cache.
    pub generation: u64,
    /// Actual getBoolean result.
    pub value: bool,
}
/// Actual typed boolean result borrowed during synchronous completion.
pub type BooleanResult = unsafe extern "C" fn(*mut c_void, BooleanSnapshot);
/// Actual scalar result receiver.
pub type IntResult = unsafe extern "C" fn(*mut c_void, i32);
/// Actual scalar result receiver.
pub type LongResult = unsafe extern "C" fn(*mut c_void, i64);
/// Actual scalar result receiver.
pub type FloatResult = unsafe extern "C" fn(*mut c_void, f32);
/// Actual nullable String result receiver.
pub type StringResult = unsafe extern "C" fn(*mut c_void, Text);
/// Same immutable API Properties result projected without owner fields.
/// # Safety
/// The synchronous receiver and its output remain valid until it returns.
pub unsafe fn emit(properties: &NativeDeviceConfigProperties, receive: Received, out: *mut c_void) {
    let entries: Vec<_> = properties.properties.iter().map(|(key, value)| Entry {
        key: Text::required(key), value: Text::optional(value.as_deref()) }).collect();
    receive(out, Text::required(&properties.namespace), properties.generation, entries.as_ptr(), entries.len());
}
/// Copies only immutable Properties wire values, not a manager or provider state.
/// # Safety
/// Views and backing must remain borrowed live through this call.
pub unsafe fn properties(namespace: Text, generation: u64, entries: *const Entry, len: usize) -> NativeDeviceConfigProperties {
    let entries = if len == 0 { &[] } else { std::slice::from_raw_parts(entries, len) };
    let text = |value: Text| std::str::from_utf8_unchecked(if value.len == 0 { &[] }
        else { std::slice::from_raw_parts(value.bytes, value.len) }).to_owned();
    NativeDeviceConfigProperties { namespace: text(namespace), generation,
        properties: entries.iter().map(|entry| (text(entry.key), entry.value.present.then(|| text(entry.value)))).collect() }
}
