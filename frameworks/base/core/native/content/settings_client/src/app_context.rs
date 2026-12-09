// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! APP-Context Settings.Global/Secure reads through the process-shared NameValueCache holder.
//!
//! This client has no provider or scalar static state. The single shared Settings DSO retains
//! Global/Secure/System holders; the actual Context resolver supplies every call attribution.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;
#[cfg(native_framework_libcore)]
use crate::native_long as native_long_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path="search_setting.rs"] mod search_setting;
use super::name_value_cache;
use crate::native_content_runtime::{ContentError, ContentResolverClient, NativeContentResolver};

#[derive(Clone)]
pub struct NativeAppContextSettingsClient {
    resolver: ContentResolverClient,
    user_id: i32,
}

/// Original no-default Settings.Global.getInt catch boundary, retaining thrown objects.
#[derive(Debug)]
pub enum RequiredIntError {
    /// parseIntSetting threw the actual SettingNotFoundException after absent/invalid text.
    SettingNotFound(native_handler_runtime::CallbackFailure),
    /// The original resolver/provider failure; no exception class is inferred from its text.
    Provider(ContentError),
}
/// Settings.Global.getInt(ContentResolver, String, int) on the caller's original resolver.
///
/// # Safety
/// `resolver` borrows a live owner-issued resolver with matching retain/release callbacks.
/// `name` is the admitted non-null UTF-8 name and `output` is writable for one i32. The
/// call is synchronous; success alone writes output, while failure transfers one owned CF.
// API: M:android.provider.Settings.Global#getInt(android.content.ContentResolver,String,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_get_int(
    resolver: *const native_content_resolver_abi::Resolver,
    name: native_content_resolver_abi::Bytes,
    default: i32,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    let resolver = *resolver;
    // ContentResolver.getUserId reads this resolver's immutable actual Context user.
    // Retain its actual owner lease before using the shared Settings client; do not
    // substitute the caller/process user or read the allocator's private Rust layout.
    (resolver.retain)(resolver.data);
    let resolver = ContentResolverClient::from_owned(resolver);
    let user_id = match resolver.context_user_id() {
        Ok(user) => user,
        Err(error) => return error.into_callback_failure().into_owned_handle(),
    };
    let name = if name.len == 0 { &[] } else {
        std::slice::from_raw_parts(name.data, name.len)
    };
    let name = std::str::from_utf8_unchecked(name);
    let client = NativeAppContextSettingsClient { resolver, user_id };
    match client.global_int(name, default) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

impl std::fmt::Display for RequiredIntError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::SettingNotFound(error) => error.fmt(output),
            Self::Provider(error) => error.fmt(output) }
    }
}
impl std::error::Error for RequiredIntError {}

fn setting_not_found(name: &str) -> native_handler_runtime::CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    // Settings.SettingNotFoundException(String) delegates to AndroidException/Exception.
    // The known constructor is checked, non-Error and has the original uninitialized cause.
    let data = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8("android.provider.Settings$SettingNotFoundException", Some(name))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::Other)
            .with_parcel_exception_code(0), native_stack_trace_capture()) };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data,
            retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
            readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
                describe: Some(leaf::native_throwable_leaf_describe_utf8),
                print_stack: Some(leaf::native_throwable_leaf_print),
                leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                runtime_exception: false, java_error: false, thread_death: false,
                unknown_host: false, dead_system: false,
            } },
        }, failure: std::ptr::null_mut(),
    }) }
}

impl NativeAppContextSettingsClient {
    /// Global.getLong: original getString first, then Long.parseLong's actual
    /// NumberFormatException-only default. Constructor/unknown errors escape.
    #[cfg(target_os = "android")]
    pub fn global_long(&self, name: &str, fallback: i64) -> Result<i64, ContentError> {
        let Some(value) = self.global_string(name)? else { return Ok(fallback); };
        let units: Vec<u16> = value.to_utf16_vec();
        match native_long_client::parse_radix(Some(&units), 10) {
            Ok(value) => Ok(value),
            Err(native_long_client::ParseLongError::Allocation) =>
                Err(ContentError::Original(native_throwable_sdk::out_of_memory_failure())),
            Err(native_long_client::ParseLongError::NumberFormat(message)) => {
                let original = native_throwable_sdk::number_format_message(Some(&message));
                let caught = native_throwable_sdk::borrowed_readout(&original)
                    .and_then(|readout| unsafe { readout.root() })
                    .and_then(|root| unsafe { root.description.as_ref() })
                    .and_then(native_throwable_text_abi::Description::catch_membership)
                    == Some(native_throwable_sdk::CatchMembership::NumberFormat);
                if caught { Ok(fallback) } else { Err(ContentError::Original(original)) }
            }
        }
    }
    /// Global.getFloat(cr,name,def): same actual getString/cache first, then
    /// the original CoreOj Float parser's NumberFormat default.
    pub fn global_float(&self, name: &str, fallback: f32) -> Result<f32, ContentError> {
        Ok(self.global_string(name)?.and_then(|text| native_float_client::parse(&text).ok())
            .unwrap_or(fallback))
    }
    /// The reached Secure names are not moved to Global or LockSettings. They use
    /// the same original Secure CONTENT_URI field, not a service-local URI cache.
    #[cfg(target_os = "android")]
    pub fn secure_uri_for_unmoved_name(name: &[u16]) -> std::sync::Arc<crate::native_uri::Uri> {
        static CONTENT_URI: std::sync::Mutex<Option<std::sync::Arc<crate::native_uri::Uri>>> =
            std::sync::Mutex::new(None);
        let base = CONTENT_URI.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| std::sync::Arc::new(crate::native_uri::Uri::parse(
                &"content://settings/secure".to_utf16_vec())))
            .clone();
        std::sync::Arc::new(base.with_appended_path(Some(name)))
    }
    /// Same original Settings.System.CONTENT_URI public field. SettingsCache
    /// reads its String spelling only after constructing ROTATION_SETTING_URI.
    #[cfg(target_os = "android")]
    pub fn system_content_uri() -> std::sync::Arc<crate::native_uri::Uri> {
        static CONTENT_URI: std::sync::Mutex<Option<std::sync::Arc<crate::native_uri::Uri>>> =
            std::sync::Mutex::new(None);
        CONTENT_URI.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| std::sync::Arc::new(crate::native_uri::Uri::parse(
                &"content://settings/system".to_utf16_vec())))
            .clone()
    }
    #[cfg(target_os = "android")]
    fn user_setup_complete_uri() -> std::sync::Arc<crate::native_uri::Uri> {
        Self::secure_uri_for_unmoved_name(&"user_setup_complete".to_utf16_vec())
    }
    /// Original Settings.Secure.getUriFor(SHOW_IME_WITH_HARD_KEYBOARD).
    /// This key is not in MOVED_TO_GLOBAL/MOVED_TO_LOCK_SETTINGS; appendPath's
    /// encoding is unchanged for its original ASCII setting name.
    pub fn show_ime_with_hard_keyboard_uri()
        -> Result<crate::native_content_runtime::ContentUri, ContentError> {
        crate::native_content_runtime::ContentUri::parse(
            "content://settings/secure/show_ime_with_hard_keyboard")
    }
    /// Binds the actual application's Context resolver and ContextImpl user.
    pub fn new(resolver: NativeContentResolver, user_id: i32) -> Result<Self, ContentError> {
        let client = unsafe {
            native_content_resolver_sdk::ContentResolverClient::from_owned(resolver.into_c_reference())
        };
        Self::from_resolver_client(client, user_id)
    }

    /// Binds a cross-image Context resolver without copying its provider state.
    pub fn from_resolver_client(resolver: native_content_resolver_sdk::ContentResolverClient, user_id: i32)
        -> Result<Self, ContentError> {
        if user_id < 0 { return Err(ContentError::InvalidUser(user_id)); }
        Ok(Self { resolver: ContentResolverClient::from_sdk(resolver), user_id })
    }

    pub fn global_string(&self, name: &str) -> Result<Option<String>, ContentError> {
        name_value_cache::read_app(&self.resolver, name_value_cache::GLOBAL, self.user_id, name)
    }

    pub fn secure_string(&self, name: &str) -> Result<Option<String>, ContentError> {
        name_value_cache::read_app(&self.resolver, name_value_cache::SECURE, self.user_id, name)
    }

    /// Config.getStrings after its original Context permission check. Returned keys
    /// have the namespace prefix removed; all cache state stays in the shared owner.
    pub fn config_strings(&self, namespace: &str, names: &[&str])
        -> Result<std::collections::BTreeMap<String, Option<String>>, ContentError> {
        let prefix = format!("{namespace}/");
        let names = names.iter().map(|name| format!("{prefix}{name}")).collect::<Vec<_>>();
        let values = name_value_cache::read_prefix(&self.resolver, self.user_id, &prefix, &names)?;
        Ok(values.into_iter().map(|(name, value)| (name[prefix.len()..].to_owned(), value)).collect())
    }

    pub fn global_int(&self, name: &str, default: i32) -> Result<i32, ContentError> {
        Ok(self.global_string(name)?.and_then(|value|
            native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()))
            .unwrap_or(default))
    }

    /// Settings.Global.getInt without a default: same getString/cache/attribution first,
    /// then Integer.parseInt's UTF-16 result; only missing or invalid values create SNFE.
    pub fn global_int_required(&self, name: &str) -> Result<i32, RequiredIntError> {
        let value = self.global_string(name).map_err(RequiredIntError::Provider)?;
        match value.and_then(|value| native_decimal_parse::i32_from_utf16(
            &value.to_utf16_vec())) {
            Some(value) => Ok(value),
            None => Err(RequiredIntError::SettingNotFound(setting_not_found(name))),
        }
    }

    pub fn secure_int(&self, name: &str, default: i32) -> Result<i32, ContentError> {
        self.secure_int_for_user(name, default, self.user_id)
    }

    /// Original getIntForUser uses this resolver and the explicit requested user,
    /// including USER_CURRENT. The provider, not this client, resolves that sentinel.
    pub fn secure_int_for_user(&self, name: &str, default: i32, user: i32)
        -> Result<i32, ContentError> {
        Ok(name_value_cache::read_app(&self.resolver, name_value_cache::SECURE, user, name)?.and_then(|value|
            native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()))
            .unwrap_or(default))
    }

}

/// Original Settings.Global.getLong using this actual resolver's Context user.
/// # Safety
/// resolver/name are live synchronous loans and output is exclusive writable i64 storage.
// API: M:android.provider.Settings.Global#getLong(android.content.ContentResolver,String,long)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_get_long(
    resolver: *const native_content_resolver_abi::Resolver,
    name: native_content_resolver_abi::Bytes, fallback: i64, output: *mut i64)
    -> *mut std::ffi::c_void {
    let reference = *resolver;
    (reference.retain)(reference.data);
    let resolver = ContentResolverClient::from_owned(reference);
    let user_id = match resolver.context_user_id() {
        Ok(user) => user, Err(error) => return error.into_callback_failure().into_owned_handle(),
    };
    let name = std::str::from_utf8_unchecked(if name.len == 0 { &[] }
        else { std::slice::from_raw_parts(name.data, name.len) });
    match (NativeAppContextSettingsClient { resolver, user_id }).global_long(name, fallback) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

/// Original Settings.Global.getFloat on this supplied resolver and its Context user.
/// # Safety
/// Issuer resolver/name/output are live synchronous loans.
// API: M:android.provider.Settings.Global#getFloat(android.content.ContentResolver,String,float)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_get_float(
    resolver: *const native_content_resolver_abi::Resolver,
    name: native_content_resolver_abi::Bytes, fallback: f32, output: *mut f32)
    -> *mut std::ffi::c_void {
    let reference = *resolver;
    (reference.retain)(reference.data);
    let resolver = ContentResolverClient::from_owned(reference);
    let user_id = match resolver.context_user_id() {
        Ok(user) => user, Err(error) => return error.into_callback_failure().into_owned_handle(),
    };
    let name = std::str::from_utf8_unchecked(if name.len == 0 { &[] }
        else { std::slice::from_raw_parts(name.data, name.len) });
    match (NativeAppContextSettingsClient { resolver, user_id }).global_float(name, fallback) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

/// Settings.Secure.getInt(cr, name, def) using this resolver's immutable Context user.
/// # Safety
/// Arguments borrow the same live SDK resolver and readable non-null UTF-8 name;
/// success alone writes output and a failure transfers one original owned CF.
// API: M:android.provider.Settings.Secure#getInt(android.content.ContentResolver,String,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_secure_get_int(
    resolver: *const native_content_resolver_abi::Resolver,
    name: native_content_resolver_abi::Bytes, default: i32, output: *mut i32,
) -> *mut std::ffi::c_void {
    let resolver = *resolver;
    (resolver.retain)(resolver.data);
    let resolver = ContentResolverClient::from_owned(resolver);
    let user_id = match resolver.context_user_id() {
        Ok(user) => user, Err(error) => return error.into_callback_failure().into_owned_handle(),
    };
    let bytes = if name.len == 0 { &[] } else { std::slice::from_raw_parts(name.data, name.len) };
    let client = NativeAppContextSettingsClient { resolver, user_id };
    match client.secure_int(std::str::from_utf8_unchecked(bytes), default) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}
/// Selected Settings.System.getInt on the original supplied Context resolver.
/// Its reached rotation name is not moved to Secure/Global; provider ownership,
/// numeric parsing, fallback and failures stay in the same NameValueCache.
/// # Safety
/// All resolver/name/output loans are valid through this synchronous call.
// API: M:android.provider.Settings.System#getInt(android.content.ContentResolver,String,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_system_get_int(
    resolver: *const native_content_resolver_abi::Resolver,
    name: native_content_resolver_abi::Bytes, default: i32, output: *mut i32,
) -> *mut std::ffi::c_void {
    let reference = *resolver;
    (reference.retain)(reference.data);
    let resolver = ContentResolverClient::from_owned(reference);
    let user = match resolver.context_user_id() {
        Ok(user) => user, Err(cause) => return cause.into_callback_failure().into_owned_handle(),
    };
    system_int_for_user(&resolver, name, default, user, output)
}

/// Original explicit-user System.getIntForUser, using the same NameValueCache and parse policy.
/// # Safety
/// The resolver/name and writable result slot are live through this call.
// API: M:android.provider.Settings.System#getIntForUser(android.content.ContentResolver,String,int,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_system_get_int_for_user(
    resolver: *const native_content_resolver_abi::Resolver, name: native_content_resolver_abi::Bytes,
    default: i32, user: i32, output: *mut i32,
) -> *mut std::ffi::c_void {
    let reference = *resolver;
    (reference.retain)(reference.data);
    let resolver = ContentResolverClient::from_owned(reference);
    system_int_for_user(&resolver, name, default, user, output)
}

#[cfg(target_os = "android")]
unsafe fn system_int_for_user(resolver: &ContentResolverClient, name: native_content_resolver_abi::Bytes,
    default: i32, user: i32, output: *mut i32) -> *mut std::ffi::c_void {
    let name = std::str::from_utf8_unchecked(if name.len == 0 { &[] }
        else { std::slice::from_raw_parts(name.data, name.len) });
    match name_value_cache::read_app(resolver, name_value_cache::SYSTEM, user, name) {
        Ok(text) => {
            output.write(text.and_then(|text| native_decimal_parse::i32_from_utf16(
                &text.to_utf16_vec())).unwrap_or(default));
            std::ptr::null_mut()
        },
        Err(cause) => cause.into_callback_failure().into_owned_handle(),
    }
}
/// Original System.CONTENT_URI field, retaining its one immutable Uri object.
/// # Safety
/// output receives one owner-issued complete Uri lease.
// API: F:android.provider.Settings.System#CONTENT_URI
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_system_content_uri(output: *mut native_uri_abi::UriReference) {
    output.write(crate::native_uri::sdk_reference(NativeAppContextSettingsClient::system_content_uri()));
}
/// Original System.getUriFor(ACCELEROMETER_ROTATION), an unmoved setting.
/// # Safety
/// output receives one owner-issued original appended Uri.
// API: M:android.provider.Settings.System#getUriFor(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_system_rotation_uri(output: *mut native_uri_abi::UriReference) {
    let base = NativeAppContextSettingsClient::system_content_uri();
    output.write(crate::native_uri::sdk_reference(std::sync::Arc::new(base.with_appended_path(
        Some(&"accelerometer_rotation".to_utf16_vec())))));
}
/// Original System.getUriFor(HAPTIC_FEEDBACK_ENABLED), on the same CONTENT_URI.
/// # Safety
/// output transfers one original owner-issued Uri retention.
// API: M:android.provider.Settings.System#getUriFor(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_system_haptic_feedback_uri(output: *mut native_uri_abi::UriReference) {
    let base = NativeAppContextSettingsClient::system_content_uri();
    output.write(crate::native_uri::sdk_reference(std::sync::Arc::new(base.with_appended_path(
        Some(&"haptic_feedback_enabled".to_utf16_vec())))));
}

/// Original explicit-user Secure.getIntForUser on the same supplied resolver/cache.
/// The reached Shell names are not moved to Global or LockSettings.
/// # Safety
/// Resolver/name/output are live synchronous loans; failure transfers the original CF.
// API: M:android.provider.Settings.Secure#getIntForUser(android.content.ContentResolver,String,int,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_secure_get_int_for_user(
    resolver: *const native_content_resolver_abi::Resolver,
    name: native_content_resolver_abi::Bytes, default: i32, user: i32, output: *mut i32,
) -> *mut std::ffi::c_void {
    let resolver = *resolver;
    (resolver.retain)(resolver.data);
    let resolver = ContentResolverClient::from_owned(resolver);
    let bytes = if name.len == 0 { &[] } else { std::slice::from_raw_parts(name.data, name.len) };
    // This overload does not evaluate cr.getUserId. Its explicit user, including
    // USER_CURRENT, is passed unchanged to the original NameValueCache/provider.
    match name_value_cache::read_app(&resolver, name_value_cache::SECURE, user,
        std::str::from_utf8_unchecked(bytes)) {
        Ok(value) => {
            let value = value.and_then(|text| native_decimal_parse::i32_from_utf16(
                &text.to_utf16_vec())).unwrap_or(default);
            output.write(value);
            std::ptr::null_mut()
        }
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

/// Secure.getUriFor for the reached original, unmoved Shell preference names.
/// # Safety
/// name is a readable non-null UTF-16 name and output receives its original Uri lease.
// API: M:android.provider.Settings.Secure#getUriFor(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_secure_uri_for(name: *const u16, length: usize,
    output: *mut native_uri_abi::UriReference) {
    let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
    output.write(crate::native_uri::sdk_reference(
        NativeAppContextSettingsClient::secure_uri_for_unmoved_name(name)));
}

/// The reached Secure.getUriFor key, issued by its existing shared Settings/Uri owners.
/// # Safety
/// `output` is writable for one owned original Uri reference.
// API: M:android.provider.Settings.Secure#getUriFor(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_secure_user_setup_complete_uri(
    output: *mut native_uri_abi::UriReference,
) {
    output.write(crate::native_uri::sdk_reference(NativeAppContextSettingsClient::user_setup_complete_uri()));
}
