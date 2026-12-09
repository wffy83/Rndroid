// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceConfig's existing SDK entry points.
use crate::{native_activity_thread_package_manager, native_application_activity_facet};
use super::read;
use super::system_server::SystemServerDeviceConfig;
use native_application_context_sdk::ApplicationReference;
use native_device_config_sdk_abi::*;
use std::ffi::c_void;

unsafe fn app(reference: *const ApplicationReference, user: i32)
    -> read::ApplicationDeviceConfig {
    let reference = unsafe { reference.as_ref() }.expect("original Application lease");
    read::ApplicationDeviceConfig::new(reference.clone(), user)
}

fn with_current_app<T>(run: impl FnOnce(read::ApplicationDeviceConfig)
    -> Result<T, AppError>) -> Result<T, AppError> {
    // Original Settings.Config no-resolver API reads currentApplication. The
    // existing AT field lease invokes the allocating Application's real reader;
    // neither a Root Context nor another owner's opaque payload is substituted.
    let current = native_activity_thread_package_manager::current_application_lease()
        .ok_or_else(|| AppError::from_status(native_binder_failure_sdk::callback_failure_to_status(
            native_throwable_sdk::null_pointer_failure())))?;
    let current = std::sync::Arc::new(current);
    let attempt = (|| {
        let object = current.application_object();
        let application = native_application_activity_facet::activity_application_from_owner(object.owner())
            .map_err(|original| AppError::from_status(
                native_binder_failure_sdk::callback_failure_to_status(original)))?;
        let context = application.context_reference().map_err(|original| AppError::from_status(
            native_binder_failure_sdk::callback_failure_to_status(original)))?;
        let user = unsafe { (context.user_id)(context.object.as_ptr()) };
        run(read::ApplicationDeviceConfig::new(
            application.application_reference(), user))
    })();
    // The code/object root covers all allocator callbacks and an escaping
    // failure's final foreign release, not merely the lookup that issued it.
    attempt.map_err(|error| AppError::from_status(native_binder_failure_sdk::callback_failure_to_status(
        error.into_callback_failure())))
}

// API: M:android.provider.DeviceConfig#getProperty(String,String)
#[no_mangle]
/// Original static getProperty through the actual current Application and the
/// existing shared Settings.Config provider, permission and generation cache.
/// # Safety
/// Namespace/name and result sinks are synchronously borrowed until return.
pub unsafe extern "C" fn native_device_config_sdk_get_property(namespace: Text,
    name: Text, value: StringResult, result: AppComplete, out: *mut c_void) {
    let attempted = with_current_app(|app| app.read_property(text(namespace), text(name)))
        .map(|value_text| value(out, Text::optional(value_text.as_deref())));
    complete_app(attempted, result, out);
}

// API: M:android.provider.DeviceConfig#getBoolean(String,String,boolean)
#[no_mangle]
/// Original static getBoolean; this same class owner's parser/default rule
/// follows a separate property read at every actual call.
/// # Safety
/// Borrowed inputs and sinks remain live throughout synchronous completion.
pub unsafe extern "C" fn native_device_config_sdk_get_boolean(namespace: Text,
    name: Text, default: bool, value: BooleanResult, result: AppComplete, out: *mut c_void) {
    let attempted = with_current_app(|app| app.get_boolean(text(namespace), text(name), default))
        .map(|value_bool| value(out, BooleanSnapshot { generation: 0, value: value_bool }));
    complete_app(attempted, result, out);
}
// API: M:android.provider.DeviceConfig#getProperties(String,java.lang.String...)
#[no_mangle]
/// Original APP getProperties through the caller's Application.
/// # Safety
/// The Application and synchronous argument/result views remain live through the call.
pub unsafe extern "C" fn native_device_config_sdk_app_properties(application: *const ApplicationReference,
    user: i32, namespace: Text, names: *const Text, count: usize,
    value: Received, result: AppComplete, out: *mut c_void) {
    let names = if count == 0 { &[] } else { std::slice::from_raw_parts(names, count) };
    let names: Vec<_> = names.iter().map(|value| text(*value)).collect();
    complete_app(app(application, user).read_properties(text(namespace), &names)
        .map(|properties| emit(&properties, value, out)), result, out);
}
// API: M:android.provider.DeviceConfig#getProperty(String,String)
#[no_mangle]
/// Original APP getProperty, preserving the same resolver and permission/error operation.
/// # Safety
/// The Application and synchronous result sinks remain live through the call.
pub unsafe extern "C" fn native_device_config_sdk_app_string(application: *const ApplicationReference,
    user: i32, namespace: Text, name: Text, value: StringResult, result: AppComplete, out: *mut c_void) {
    complete_app(app(application, user).read_property(text(namespace), text(name))
        .map(|output| value(out, Text::optional(output.as_deref()))), result, out);
}

// API: M:android.provider.DeviceConfig#getInt(String,String,int)
#[no_mangle]
/// Original APP scalar operation, with class parsing/default/logging in this sole owner.
/// # Safety
/// The Application and synchronous inputs/result sinks remain live through the call.
pub unsafe extern "C" fn native_device_config_sdk_app_int(application: *const ApplicationReference,
    user: i32, namespace: Text, name: Text, default: i32, value: IntResult, result: AppComplete, out: *mut c_void) {
    complete_app(app(application, user).get_int(text(namespace), text(name), default)
        .map(|output| value(out, output)), result, out);
}

// API: M:android.provider.DeviceConfig#getLong(String,String,long)
#[no_mangle]
/// Original APP scalar operation, with class parsing/default/logging in this sole owner.
/// # Safety
/// The Application and synchronous inputs/result sinks remain live through the call.
pub unsafe extern "C" fn native_device_config_sdk_app_long(application: *const ApplicationReference,
    user: i32, namespace: Text, name: Text, default: i64, value: LongResult, result: AppComplete, out: *mut c_void) {
    complete_app(app(application, user).get_long(text(namespace), text(name), default)
        .map(|output| value(out, output)), result, out);
}

// API: M:android.provider.DeviceConfig#getBoolean(String,String,boolean)
#[no_mangle]
/// Original APP scalar operation, with class parsing/default/logging in this sole owner.
/// # Safety
/// The Application and synchronous inputs/result sinks remain live through the call.
pub unsafe extern "C" fn native_device_config_sdk_app_boolean(application: *const ApplicationReference,
    user: i32, namespace: Text, name: Text, default: bool, value: BooleanResult, result: AppComplete, out: *mut c_void) {
    complete_app(app(application, user).get_boolean(text(namespace), text(name), default)
        .map(|output| value(out, BooleanSnapshot { generation: 0, value: output })), result, out);
}

// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
#[no_mangle]
/// Same listener-table insertion and original Context's namespace-observer registration.
/// # Safety
/// Source and callbacks remain live synchronously; table retains accepted listener callbacks.
pub unsafe extern "C" fn native_device_config_sdk_system_add_listener(source: *const SystemSource,
    id: u64, namespace: listener_abi::View, callback: listener_abi::Listener,
    error: listener_abi::ErrorSink) -> bool {
    read::add_listener(std::sync::Arc::new(system(source)),
        id, namespace, callback, error)
}
// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
#[no_mangle]
/// Same APP listener insertion, keeping the original Application and target-SDK source lease.
/// # Safety
/// Borrows the Application during registration. Accepted callbacks retain their original consumer lifetime.
pub unsafe extern "C" fn native_device_config_sdk_app_add_listener(application: *const ApplicationReference,
    user: i32, target: i32, id: u64, namespace: listener_abi::View,
    callback: listener_abi::Listener, error: listener_abi::ErrorSink) -> bool {
    read::add_listener(
        read::app_reader(app(application, user), target),
        id, namespace, callback, error)
}

// The original listener-table object owns this callback/code lease together.
// Code is held OUTSIDE every foreign retain/execute/release, including their return.
struct RootedListener { callback: listener_abi::Listener, _source: Reference }
unsafe impl Send for RootedListener {}
unsafe impl Sync for RootedListener {}
impl Drop for RootedListener {
    fn drop(&mut self) { unsafe { (self.callback.release)(self.callback.context); } }
}
// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
unsafe extern "C" fn retain_rooted_listener(data: *mut c_void) {
    std::sync::Arc::increment_strong_count(data.cast::<RootedListener>());
}
// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
unsafe extern "C" fn release_rooted_listener(data: *mut c_void) {
    drop(std::sync::Arc::from_raw(data.cast::<RootedListener>()));
}
// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
unsafe extern "C" fn execute_rooted_listener(data: *mut c_void, properties: *const listener_abi::Properties,
    error: listener_abi::ErrorSink) -> bool {
    let owner = &*data.cast::<RootedListener>();
    (owner.callback.execute)(owner.callback.context, properties, error)
}
/// Original static add: listener put precedes currentApplication lookup for a NEW namespace.
/// # Safety
/// Callback/source views are live through synchronous admission; accepted membership retains them.
// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
#[no_mangle]
pub unsafe extern "C" fn native_device_config_sdk_current_add_listener(id: u64,
    namespace: listener_abi::View, callback: listener_abi::Listener,
    source: *const Reference, error: listener_abi::ErrorSink) -> bool {
    let source = source.as_ref().expect("same-version listener code lease").clone();
    (callback.retain)(callback.context);
    let rooted = std::sync::Arc::new(RootedListener { callback, _source: source });
    let listener = listener_abi::Listener { context: std::sync::Arc::as_ptr(&rooted).cast_mut().cast(),
        retain: retain_rooted_listener, release: release_rooted_listener, execute: execute_rooted_listener };
    // The factory is evaluated inside incrementNamespace, not before the original put.
    let factory = std::sync::Arc::new(|| with_current_app(|app|
        Ok(read::app_reader_current(app))).map_err(AppError::into_status));
    read::add_listener_deferred(factory, id, namespace, listener, error)
}
unsafe fn complete_app(result: Result<(), AppError>, receive: AppComplete, out: *mut c_void) {
    match result {
        Ok(()) => receive(out, native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut()),
        Err(error) => {
            let status = error.into_status();
            receive(out, native_context_sdk_abi::StatusRef::borrow(&status), std::ptr::null_mut());
        }
    }
}
unsafe fn system(source: *const SystemSource) -> SystemServerDeviceConfig {
    SystemServerDeviceConfig::new((*source).context.clone(),
        (*source).config.clone())
}
unsafe fn text<'a>(value: Text) -> &'a str {
    std::str::from_utf8_unchecked(if value.len == 0 { &[] } else { std::slice::from_raw_parts(value.bytes, value.len) })
}
unsafe fn complete(result: binder::Result<()>, receive: Complete, out: *mut c_void) {
    match result { Ok(()) => receive(out, native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut()),
        Err(error) => receive(out, native_context_sdk_abi::StatusRef::borrow(&error), std::ptr::null_mut()) }
}
// API: M:android.provider.DeviceConfig#getProperties(String,java.lang.String...)
#[no_mangle]
/// Original getProperties with its existing requested-name and null-value distinctions.
/// # Safety
/// Source, names and result sinks remain live until synchronous completion.
pub unsafe extern "C" fn native_device_config_sdk_system_properties(source: *const SystemSource,
    namespace: Text, names: *const Text, count: usize, value: Received, result: Complete, out: *mut c_void) {
    let names = if count == 0 { &[] } else { std::slice::from_raw_parts(names, count) };
    let names: Vec<_> = names.iter().map(|value| text(*value)).collect();
    let output = system(source).read_properties(text(namespace), &names);
    complete(output.map(|properties| emit(&properties, value, out)), result, out);
}

// API: M:android.provider.DeviceConfig#getProperty(String,String)
#[no_mangle]
/// Original selected DeviceConfig.getProperty; parsing/default/log behavior stays in this class.
/// # Safety
/// Source/inputs and synchronous result callbacks are borrowed live.
pub unsafe extern "C" fn native_device_config_sdk_system_string(source: *const SystemSource,
    namespace: Text, name: Text, value: StringResult, result: Complete, out: *mut c_void) {
    let output = system(source).get_string(text(namespace), text(name));
    complete(output.map(|output| value(out, Text::optional(output.as_deref()))), result, out);
}

// API: M:android.provider.DeviceConfig#getInt(String,String,int)
#[no_mangle]
/// Original selected DeviceConfig.getInt; parsing/default/log behavior stays in this class.
/// # Safety
/// Source/inputs and synchronous result callbacks are borrowed live.
pub unsafe extern "C" fn native_device_config_sdk_system_int(source: *const SystemSource,
    namespace: Text, name: Text, default: i32, value: IntResult, result: Complete, out: *mut c_void) {
    let output = system(source).get_int(text(namespace), text(name), default);
    complete(output.map(|output| value(out, output)), result, out);
}

// API: M:android.provider.DeviceConfig#getLong(String,String,long)
#[no_mangle]
/// Original selected DeviceConfig.getLong; parsing/default/log behavior stays in this class.
/// # Safety
/// Source/inputs and synchronous result callbacks are borrowed live.
pub unsafe extern "C" fn native_device_config_sdk_system_long(source: *const SystemSource,
    namespace: Text, name: Text, default: i64, value: LongResult, result: Complete, out: *mut c_void) {
    let output = system(source).get_long(text(namespace), text(name), default);
    complete(output.map(|output| value(out, output)), result, out);
}

// API: M:android.provider.DeviceConfig#getFloat(String,String,float)
#[no_mangle]
/// Original selected DeviceConfig.getFloat; parsing/default/log behavior stays in this class.
/// # Safety
/// Source/inputs and synchronous result callbacks are borrowed live.
pub unsafe extern "C" fn native_device_config_sdk_system_float(source: *const SystemSource,
    namespace: Text, name: Text, default: f32, value: FloatResult, result: Complete, out: *mut c_void) {
    let output = system(source).get_float(text(namespace), text(name), default);
    complete(output.map(|output| value(out, output)), result, out);
}

// API: M:android.provider.DeviceConfig#getBoolean(String,String,boolean)
#[no_mangle]
/// Original getBoolean plus its pre-existing typed generation projection from one read.
/// # Safety
/// Same source and synchronous result borrowing.
pub unsafe extern "C" fn native_device_config_sdk_system_boolean(source: *const SystemSource,
    namespace: Text, name: Text, default: bool, value: BooleanResult, result: Complete, out: *mut c_void) {
    complete(system(source).get_boolean_snapshot(text(namespace), text(name), default)
        .map(|snapshot| value(out, BooleanSnapshot { generation: snapshot.generation, value: snapshot.value })),
        result, out);
}
