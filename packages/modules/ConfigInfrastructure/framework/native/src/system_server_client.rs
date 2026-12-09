// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK view of the original DeviceConfig APIs and original supplied Settings holder.
use native_device_config_sdk_abi::*;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigChangeListener, HandlerListener};
use native_application_abi::Context;
use std::{ffi::c_void, sync::Arc};
/// Original caller-selected Context and same Settings.Config API view, with no owner state.
#[derive(Clone)]
pub struct SystemServerDeviceConfig { source: SystemSource }
impl SystemServerDeviceConfig {
    /// Borrows Integration's same client holder; never creates a service/provider connection.
    pub fn new(context: impl Into<Context>, client: native_settings_config_sdk::Config) -> Self {
        Self { source: SystemSource { context: context.into(), config: client } }
    }
    /// Retains the same holder with the exact newly selected Context.
    pub fn with_context(&self, context: impl Into<Context>) -> Self { Self::new(context, self.source.config.clone()) }
    /// Immutable full Properties API, including absent and present-null distinctions.
    pub fn read_properties(&self, namespace: &str, names: &[&str]) -> binder::Result<NativeDeviceConfigProperties> {
        let names: Vec<_> = names.iter().map(|name| Text::required(name)).collect();
        call(|value, result, out| unsafe { native_device_config_sdk_system_properties(&self.source,
            Text::required(namespace), names.as_ptr(), names.len(), value, result, out) }, receive_properties)
    }
    /// Projects only the already-returned immutable property field; does not rerun a class parser.
    pub fn read_property(&self, namespace: &str, name: &str) -> binder::Result<NativeDeviceConfigValue> {
        Ok(match self.read_properties(namespace, &[name])?.properties.remove(name) {
            Some(value) => NativeDeviceConfigValue::Present(value), None => NativeDeviceConfigValue::Absent })
    }
    /// Original single-read getBoolean plus the existing generation carrier.
    pub fn get_boolean_snapshot(&self, namespace: &str, name: &str, default: bool)
        -> binder::Result<NativeDeviceConfigBooleanSnapshot> {
        call(|value, result, out| unsafe { native_device_config_sdk_system_boolean(&self.source,
            Text::required(namespace), Text::required(name), default, value, result, out) }, receive_boolean)
    }
    /// Original selected source for the class's listener API, not a Root Context layout.
    pub fn as_abi(&self) -> &SystemSource { &self.source }
    /// Original addOnPropertiesChangedListener with the caller's same Executor and listener.
    pub fn register_namespace_listener(&self, namespace: &str,
        executor: Arc<dyn native_handler_runtime::Executor>,
        listener: Arc<dyn NativeDeviceConfigChangeListener>)
        -> binder::Result<NativeDeviceConfigListenerRegistration> {
        native_device_config_read::register_namespace_listener(&self.source, namespace, executor, listener)
    }
    /// Original Handler-backed Executor; all membership remains in the class owner.
    pub fn register_handler_namespace_listener(&self, namespace: &str,
        executor: native_handler_runtime::HandlerExecutor, listener: Arc<HandlerListener>)
        -> binder::Result<NativeDeviceConfigListenerRegistration> {
        native_device_config_read::register_handler_namespace_listener(&self.source, namespace, executor, listener)
    }
    /// Same static listener identity with the actual enclosing owner's outward
    /// callback source, independently retained by the table/accepted Handler work.
    pub fn register_handler_namespace_listener_with_outward(&self,namespace:&str,
        executor:native_handler_runtime::HandlerExecutor,listener:Arc<HandlerListener>,outward:Arc<HandlerListener>)
        ->binder::Result<NativeDeviceConfigListenerRegistration>{
        NativeDeviceConfigListenerRegistration::register_handler_with_outward(
            &self.source,namespace,executor,listener,outward)
    }
}
struct Slot<T> { value: Option<T>, result: Option<binder::Result<()>> }
fn call<T, R: Copy>(call: impl FnOnce(R, Complete, *mut c_void), receiver: R) -> binder::Result<T> {
    let mut slot = Slot { value: None, result: None };
    call(receiver, complete::<T>, (&mut slot as *mut Slot<T>).cast());
    slot.result.expect("original DeviceConfig synchronous completion")?;
    Ok(slot.value.expect("original DeviceConfig typed result"))
}
// API: M:android.provider.DeviceConfig#getProperties(String,java.lang.String...)
unsafe extern "C" fn complete<T>(out: *mut c_void, status: native_context_sdk_abi::StatusRef, failure: *mut c_void) {
    (*out.cast::<Slot<T>>()).result = Some(if failure.is_null() { status.copy_result() }
        else { Err(native_binder_failure_sdk::callback_failure_to_status(
            native_handler_runtime::CallbackFailure::from_owned_handle(failure))) });
}
// API: M:android.provider.DeviceConfig#getProperties(String,java.lang.String...)
unsafe extern "C" fn receive_properties(out: *mut c_void, namespace: Text, generation: u64, entries: *const Entry, len: usize) {
    (*out.cast::<Slot<NativeDeviceConfigProperties>>()).value = Some(properties(namespace, generation, entries, len));
}
// API: M:android.provider.DeviceConfig#getBoolean(String,String,boolean)
unsafe extern "C" fn receive_boolean(out: *mut c_void, value: BooleanSnapshot) {
    (*out.cast::<Slot<NativeDeviceConfigBooleanSnapshot>>()).value =
        Some(NativeDeviceConfigBooleanSnapshot { generation: value.generation, value: value.value });
}
extern "C" {
    fn native_device_config_sdk_system_properties(source: *const SystemSource, namespace: Text,
        names: *const Text, count: usize, value: Received, result: Complete, out: *mut c_void);
    fn native_device_config_sdk_system_boolean(source: *const SystemSource, namespace: Text,
        name: Text, default: bool, value: BooleanResult, result: Complete, out: *mut c_void);
    fn native_device_config_sdk_system_string(source: *const SystemSource, namespace: Text, name: Text,
        value: StringResult, result: Complete, out: *mut c_void);
    fn native_device_config_sdk_system_int(source: *const SystemSource, namespace: Text, name: Text,
        default: i32, value: IntResult, result: Complete, out: *mut c_void);
    fn native_device_config_sdk_system_long(source: *const SystemSource, namespace: Text, name: Text,
        default: i64, value: LongResult, result: Complete, out: *mut c_void);
    fn native_device_config_sdk_system_float(source: *const SystemSource, namespace: Text, name: Text,
        default: f32, value: FloatResult, result: Complete, out: *mut c_void);
}

// API: M:android.provider.DeviceConfig#getProperty(String,String)
unsafe extern "C" fn receive_string(out: *mut c_void, value: Text) {
    (*out.cast::<Slot<Option<String>>>()).value = Some(value.present.then(|| std::str::from_utf8_unchecked(if value.len == 0 { &[] } else { std::slice::from_raw_parts(value.bytes, value.len) }).to_owned()));
}

// API: M:android.provider.DeviceConfig#getInt(String,String,int)
unsafe extern "C" fn receive_int(out: *mut c_void, value: i32) {
    (*out.cast::<Slot<i32>>()).value = Some(value);
}

// API: M:android.provider.DeviceConfig#getLong(String,String,long)
unsafe extern "C" fn receive_long(out: *mut c_void, value: i64) {
    (*out.cast::<Slot<i64>>()).value = Some(value);
}

// API: M:android.provider.DeviceConfig#getFloat(String,String,float)
unsafe extern "C" fn receive_float(out: *mut c_void, value: f32) {
    (*out.cast::<Slot<f32>>()).value = Some(value);
}
impl DeviceConfigInterface for SystemServerDeviceConfig {
    fn get_string(&self, namespace: &str, name: &str) -> binder::Result<Option<String>> {
        call(|value, result, out| unsafe { native_device_config_sdk_system_string(&self.source,
            Text::required(namespace), Text::required(name), value, result, out) }, receive_string)
    }
    fn get_int(&self, namespace: &str, name: &str, default: i32) -> binder::Result<i32> {
        call(|value, result, out| unsafe { native_device_config_sdk_system_int(&self.source,
            Text::required(namespace), Text::required(name), default, value, result, out) }, receive_int)
    }
    fn get_long(&self, namespace: &str, name: &str, default: i64) -> binder::Result<i64> {
        call(|value, result, out| unsafe { native_device_config_sdk_system_long(&self.source,
            Text::required(namespace), Text::required(name), default, value, result, out) }, receive_long)
    }
    fn get_float(&self, namespace: &str, name: &str, default: f32) -> binder::Result<f32> {
        call(|value, result, out| unsafe { native_device_config_sdk_system_float(&self.source,
            Text::required(namespace), Text::required(name), default, value, result, out) }, receive_float)
    }
    fn get_boolean(&self, namespace: &str, name: &str, default: bool) -> binder::Result<bool> {
        self.get_boolean_snapshot(namespace, name, default).map(|snapshot| snapshot.value)
    }
}
