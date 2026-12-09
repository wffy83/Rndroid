// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Settings.Config read behavior, using the same retained provider/client holder.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_settings_config_sdk::{Config, Entry, NativeDeviceConfigProperties, Received};
use native_context_sdk_abi::{Complete, Text, StatusRef};
use crate::native_content_runtime::{ContentError, ContentResolverClient, NativeContentResolver};
use std::{ffi::c_void, sync::Arc};

/// Retains the original system Context resolver; no lookup, cache or Settings flag is changed.
pub fn as_sdk(resolver: &NativeContentResolver) -> Config {
    // API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
    unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ContentResolverClient>()); }
    // API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
    unsafe extern "C" fn release(data: *const c_void) { Arc::decrement_strong_count(data.cast::<ContentResolverClient>()); }
    let resolver = unsafe { ContentResolverClient::from_owned(resolver.clone().into_c_reference()) };
    Config { object: unsafe { native_application_abi::SharedReference::from_owned(
        native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(Arc::new(resolver)).cast(), retain, release,
        ),
    ) }, read }
}
unsafe fn text<'a>(text: Text) -> &'a str {
    std::str::from_utf8_unchecked(if text.len == 0 { &[] } else { std::slice::from_raw_parts(text.bytes, text.len) })
}
// API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
unsafe extern "C" fn read(holder: *const c_void, context: *const native_application_abi::Context,
    namespace: Text, names: *const Text, len: usize, value: Received, result: Complete, out: *mut c_void) {
    let namespace = text(namespace);
    let names = if len == 0 { &[] } else { std::slice::from_raw_parts(names, len) };
    let names: Vec<_> = names.iter().map(|name| text(*name)).collect();
    let context = native_context_sdk::Context::from_borrowed(&*context);
    let output = (|| {
        // Original Settings.Config.enforceReadPermission BEFORE provider and identity clear.
        if context.check_calling_or_self_permission("android.permission.READ_DEVICE_CONFIG")
            .map_err(|error| ContentError::Original(error.into_callback_failure()))? != 0
            && !matches!(namespace, "textclassifier" | "runtime" | "statsd_java" | "statsd_java_boot"
                | "selection_toolbar" | "autofill" | "device_policy_manager" | "content_capture") {
            return Err(permission_denied());
        }
        let resolver = &*holder.cast::<ContentResolverClient>();
        let properties = super::NativeAppContextSettingsClient::from_resolver_client(
            resolver.as_sdk_reference().clone(), context.registration_user_id())?
            .config_strings(namespace, &names)?;
        Ok::<_, ContentError>(NativeDeviceConfigProperties { namespace: namespace.to_owned(),
            generation: 0, properties })
    })();
    match output { Ok(properties) => emit(&properties, value, out),
        Err(error) => {
            let error = native_binder_failure_sdk::callback_failure_to_status(error.into_callback_failure());
            result(out, StatusRef::borrow(&error), std::ptr::null_mut()); return;
        } }
    result(out, StatusRef::OK, std::ptr::null_mut());
}
fn emit(properties: &NativeDeviceConfigProperties, receive: Received, out: *mut c_void) {
    let entries: Vec<_> = properties.properties.iter().map(|(key, value)| Entry {
        key: Text::required(key), value: Text::optional(value.as_deref()) }).collect();
    unsafe { receive(out, Text::required(&properties.namespace), properties.generation, entries.as_ptr(), entries.len()); }
}
fn permission_denied() -> ContentError {
    let message = "Permission denial: reading from settings requires:android.permission.READ_DEVICE_CONFIG";
    #[cfg(target_os = "android")]
    { ContentError::Original(native_throwable_sdk::security_message(Some(
        &message.to_utf16_vec()))) }
    #[cfg(not(target_os = "android"))]
    { ContentError::PermissionDenied(message.to_owned()) }
}

/// Original app-process Settings.Config resolver path.
/// # Safety
/// The Application, text and result sinks remain live throughout the synchronous call.
// API: M:android.provider.Settings.Config#getStrings(String,java.util.List<java.lang.String>)
#[no_mangle]
pub unsafe extern "C" fn native_settings_config_sdk_app_get_strings(application: *const native_application_context_sdk::ApplicationReference,
    user: i32, namespace: Text, names: *const Text, len: usize,
    value: Received, result: native_settings_config_sdk::AppComplete, out: *mut c_void) {
    let reference = unsafe { application.as_ref() }.expect("original non-null Application");
    let application = native_application_client::Application::from(reference.clone());
    let output = (|| {
        // The no-resolver overload evaluates getContentResolver() before entering
        // the resolver overload and constructing its composite names and prefix.
        let resolver = application.content_resolver()
            .map_err(crate::native_content_runtime::ContentError::Original)?;
        let namespace = text(namespace);
        let names = if len == 0 { &[] } else { std::slice::from_raw_parts(names, len) };
        let names = names.iter().map(|name| format!("{namespace}/{}", text(*name)))
            .collect::<Vec<_>>();
        let prefix = format!("{namespace}/");
        // Original enforceReadPermission queries the actual Application Context before
        // testing the public namespace; a failed query is not a permission-denial value.
        let application_context = application.application_context()
            .map_err(crate::native_content_runtime::ContentError::Operation)?
            .ok_or_else(|| crate::native_content_runtime::ContentError::Original(
                native_context_sdk::null_pointer_failure()))?;
        let context = native_context_sdk::Context::from_borrowed(application_context.as_abi());
        if context.check_calling_or_self_permission("android.permission.READ_DEVICE_CONFIG")
            .map_err(|failure| crate::native_content_runtime::ContentError::Original(
                failure.into_callback_failure()))? != 0
            && !matches!(namespace, "textclassifier" | "runtime" | "statsd_java" | "statsd_java_boot"
                | "selection_toolbar" | "autofill" | "device_policy_manager" | "content_capture") {
            return Err(permission_denied());
        }
        // Keep the existing resolver-client user contract at its original call point.
        if user < 0 { return Err(ContentError::InvalidUser(user)); }
        let resolver = ContentResolverClient::from_sdk(resolver);
        let properties = super::name_value_cache::read_prefix(&resolver, user, &prefix, &names)?
            .into_iter().map(|(name, value)| (name[prefix.len()..].to_owned(), value)).collect();
        Ok::<_, crate::native_content_runtime::ContentError>(NativeDeviceConfigProperties {
            namespace: namespace.to_owned(), generation: 0, properties })
    })();
    match output {
        Ok(properties) => { emit(&properties, value, out); result(out, StatusRef::OK, std::ptr::null_mut()); }
        Err(error) => {
            let error = native_binder_failure_sdk::callback_failure_to_status(error.into_callback_failure());
            // Provider acquisition is outside NameValueCache's call RemoteException catch.
            // Its failures escape; only the original call path can return an empty/default value.
            result(out, StatusRef::borrow(&error), std::ptr::null_mut());
        }
    }
}
