// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Settings.Global SDK projection over the original Framework NameValueCache.
//! The Context resolver supplies the same attribution and user. Provider holders, generation
//! trackers, cache/query logic and their failure catches remain in the shared Framework owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_content_resolver_abi as abi;
use native_content_error::{ContentError, import_content_error};
use native_content_resolver_sdk::ContentResolverClient;
#[path="app_search_sdk.rs"] mod app_search_sdk;
pub use app_search_sdk::global_string;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
#[path = "app_sdk_global_uri.rs"]
mod global_uri;
pub use global_uri::global_uri_for;

extern "C" {
    fn native_settings_global_log_echo_uri(tag_path: bool, output: *mut native_uri_abi::UriReference);
    fn native_settings_global_put_string_for_user(resolver: *const abi::Resolver,
        resolver_user: i32, user: i32, name: abi::Bytes, value: abi::Bytes,
        value_present: bool, output: *mut c_void,
        result: unsafe extern "C" fn(*mut c_void, bool), error: abi::ErrorReceiver);
    fn native_settings_global_get_int(resolver: *const abi::Resolver, name: abi::Bytes,
        default: i32, output: *mut i32) -> *mut c_void;
    fn native_settings_secure_get_int(resolver: *const abi::Resolver, name: abi::Bytes,
        default: i32, output: *mut i32) -> *mut c_void;
    fn native_settings_secure_user_setup_complete_uri(output: *mut native_uri_abi::UriReference);
    fn native_settings_secure_get_int_for_user(resolver: *const abi::Resolver,
        name: abi::Bytes, default: i32, user: i32, output: *mut i32) -> *mut c_void;
    fn native_settings_secure_put_int_for_user(resolver: *const abi::Resolver,
        name: abi::Bytes, value: i32, user: i32, output: *mut bool) -> *mut c_void;
    fn native_settings_secure_uri_for(name: *const u16, length: usize,
        output: *mut native_uri_abi::UriReference);
    fn native_settings_name_value_read_app(resolver: *const abi::Resolver, table: u32,
        user: i32, process_user: i32, name: abi::Bytes, output: *mut c_void,
        result: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize), error: abi::ErrorReceiver);
}
/// Original Global.getUriFor on the two class-declared echo-tracker names.
/// appendPath preserves '/' as an encoded part of that one path segment.
pub fn global_log_echo_uri(tag_path: bool) -> native_uri_client::Uri {
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_global_log_echo_uri(tag_path, output.as_mut_ptr()); }
    native_uri_client::Uri::from_reference(&unsafe { output.assume_init() })
}

/// Original Global.putStringForUser with the actual resolver user and separately
/// resolved target user. Only the shared owner's RemoteException catch yields false.
pub fn global_put_string_for_user(resolver: &ContentResolverClient, resolver_user: i32,
    user: i32, name: &str, value: Option<&str>) -> Result<bool, ContentError> {
    // API: M:android.provider.Settings.Global#putStringForUser(android.content.ContentResolver,String,String,int)
    unsafe extern "C" fn received(output: *mut c_void, value: bool) {
        *output.cast::<Option<Result<bool, ContentError>>>() = Some(Ok(value));
    }
    // API: M:android.provider.Settings.Global#putStringForUser(android.content.ContentResolver,String,String,int)
    unsafe extern "C" fn failed(output: *mut c_void, error: *const abi::Error) {
        *output.cast::<Option<Result<bool, ContentError>>>() =
            Some(Err(import_content_error(error)));
    }
    let reference = resolver.as_c_reference();
    let bytes = value.unwrap_or("").as_bytes();
    let mut output: Option<Result<bool, ContentError>> = None;
    unsafe { native_settings_global_put_string_for_user(&reference, resolver_user, user,
        abi::Bytes { data: name.as_ptr(), len: name.len() },
        abi::Bytes { data: bytes.as_ptr(), len: bytes.len() }, value.is_some(),
        (&mut output as *mut Option<Result<bool, ContentError>>).cast(), received, failed); }
    output.expect("Settings original synchronous putStringForUser")
}

/// Settings.Global.getInt(cr, name, def), using cr's own Context user in Framework.
/// Only absent/invalid integer text selects `default`; provider failures retain their
/// original object. The admitted names use the existing non-null UTF-8 SDK projection.
pub fn global_int(resolver: &ContentResolverClient, name: &str, default: i32)
    -> Result<i32, CallbackFailure> {
    let resolver = resolver.as_c_reference();
    let mut value = std::mem::MaybeUninit::<i32>::uninit();
    let failure = unsafe { native_settings_global_get_int(&resolver,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, default, value.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { value.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Original Global.getLong and its NumberFormat-only fallback in the shared owner.
pub fn global_long(resolver: &ContentResolverClient, name: &str, fallback: i64)
    -> Result<i64, CallbackFailure> {
    extern "C" { fn native_settings_global_get_long(resolver: *const abi::Resolver,
        name: abi::Bytes, fallback: i64, output: *mut i64) -> *mut c_void; }
    let resolver = resolver.as_c_reference();
    let mut value = std::mem::MaybeUninit::uninit();
    let failure = unsafe { native_settings_global_get_long(&resolver,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, fallback, value.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { value.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Same original Global.getFloat owner and actual Context resolver/user.
pub fn global_float(resolver: &ContentResolverClient, name: &str, fallback: f32)
    -> Result<f32, CallbackFailure> {
    extern "C" { fn native_settings_global_get_float(resolver: *const abi::Resolver,
        name: abi::Bytes, fallback: f32, output: *mut f32) -> *mut c_void; }
    let resolver = resolver.as_c_reference();
    let mut value = std::mem::MaybeUninit::uninit();
    let failure = unsafe { native_settings_global_get_float(&resolver,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, fallback, value.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { value.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Global.getUriFor on this actual transition-scale name, from the shared class field.
pub fn transition_animation_scale_uri() -> native_uri_client::Uri {
    extern "C" { fn native_settings_global_transition_scale_uri(output: *mut native_uri_abi::UriReference); }
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_global_transition_scale_uri(output.as_mut_ptr()); }
    native_uri_client::Uri::from_reference(&unsafe { output.assume_init() })
}

/// Settings.Secure.getInt(cr, name, def). Only absent/malformed integer text selects
/// the default; the shared NameValueCache and the original provider failure stay in Frame.
pub fn secure_int(resolver: &ContentResolverClient, name: &str, default: i32)
    -> Result<i32, CallbackFailure> {
    let resolver = resolver.as_c_reference();
    let mut value = std::mem::MaybeUninit::<i32>::uninit();
    let failure = unsafe { native_settings_secure_get_int(&resolver,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, default, value.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { value.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original selected System.getInt, using the same resolver/user/holder and
/// CoreOj integer fallback. No APP integer parser or independent Settings cache.
pub fn system_int(resolver: &ContentResolverClient, name: &str, default: i32)
    -> Result<i32, CallbackFailure> {
    extern "C" { fn native_settings_system_get_int(resolver: *const abi::Resolver,
        name: abi::Bytes, default: i32, output: *mut i32) -> *mut c_void; }
    let reference = resolver.as_c_reference();
    let mut output = std::mem::MaybeUninit::uninit();
    let cause = unsafe { native_settings_system_get_int(&reference,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, default, output.as_mut_ptr()) };
    if cause.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}

/// Original explicit-user System.getIntForUser through the shared Settings owner.
pub fn system_int_for_user(resolver: &ContentResolverClient, name: &str, default: i32, user: i32)
    -> Result<i32, CallbackFailure> {
    extern "C" {
        fn native_settings_system_get_int_for_user(resolver: *const abi::Resolver,
            name: abi::Bytes, default: i32, user: i32, output: *mut i32) -> *mut c_void;
    }
    let reference = resolver.as_c_reference();
    let mut output = std::mem::MaybeUninit::uninit();
    let cause = unsafe { native_settings_system_get_int_for_user(&reference,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, default, user, output.as_mut_ptr()) };
    if cause.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
/// The same original Settings.System.CONTENT_URI field.
pub fn system_content_uri() -> native_uri_client::Uri {
    extern "C" { fn native_settings_system_content_uri(output: *mut native_uri_abi::UriReference); }
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_system_content_uri(output.as_mut_ptr()); }
    native_uri_client::Uri::from_reference(&unsafe { output.assume_init() })
}
/// Original System.getUriFor(ACCELEROMETER_ROTATION), not an APP URI literal.
pub fn rotation_setting_uri() -> native_uri_client::Uri {
    extern "C" { fn native_settings_system_rotation_uri(output: *mut native_uri_abi::UriReference); }
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_system_rotation_uri(output.as_mut_ptr()); }
    native_uri_client::Uri::from_reference(&unsafe { output.assume_init() })
}
/// Same Settings.System.getUriFor(HAPTIC_FEEDBACK_ENABLED), not an APP URI.
pub fn haptic_feedback_setting_uri() -> native_uri_client::Uri {
    extern "C" { fn native_settings_system_haptic_feedback_uri(output: *mut native_uri_abi::UriReference); }
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_system_haptic_feedback_uri(output.as_mut_ptr()); }
    native_uri_client::Uri::from_reference(&unsafe { output.assume_init() })
}

/// Original Secure.getUriFor(USER_SETUP_COMPLETE), without APP-side URI construction.
pub fn user_setup_complete_uri() -> native_uri_client::Uri {
    let mut uri = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_secure_user_setup_complete_uri(uri.as_mut_ptr()); }
    let reference = unsafe { uri.assume_init() };
    native_uri_client::Uri::from_reference(&reference)
}

/// Original Secure.getIntForUser on this actual Context resolver. The explicit user
/// is not substituted by the process user, and only missing/malformed text uses default.
pub fn secure_int_for_user(resolver: &ContentResolverClient, name: &str, default: i32, user: i32)
    -> Result<i32, CallbackFailure> {
    let resolver = resolver.as_c_reference();
    let mut output = std::mem::MaybeUninit::uninit();
    let failure = unsafe { native_settings_secure_get_int_for_user(&resolver,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, default, user, output.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Original Secure.getStringForUser for the reached, unmoved preference names.
/// Nullable/empty text and provider failure remain separate original results.
pub fn secure_string_for_user(resolver: &ContentResolverClient, name: &str, user: i32)
    -> Result<Option<String>, CallbackFailure> {
    read_app(resolver, 1, user, name).map_err(ContentError::into_callback_failure)
}

/// Original System.getStringForUser through the shared System NameValueCache.
pub fn system_string_for_user(resolver: &ContentResolverClient, name: &str, user: i32)
    -> Result<Option<String>, CallbackFailure> {
    read_app(resolver, 2, user, name).map_err(ContentError::into_callback_failure)
}

/// Original Settings.System.putString(cr, name, value) through the shared System provider holder.
pub fn system_put_string(resolver: &ContentResolverClient, name: &str, value: Option<&str>)
    -> Result<bool, CallbackFailure> {
    extern "C" {
        fn native_settings_system_put_string(
            resolver: *const abi::Resolver,
            name: abi::Bytes,
            value: abi::Bytes,
            value_present: bool,
            output: *mut bool,
        ) -> *mut c_void;
    }
    let resolver = resolver.as_c_reference();
    let value_bytes = value.unwrap_or("").as_bytes();
    let mut output = std::mem::MaybeUninit::uninit();
    let failure = unsafe {
        native_settings_system_put_string(
            &resolver,
            abi::Bytes { data: name.as_ptr(), len: name.len() },
            abi::Bytes { data: value_bytes.as_ptr(), len: value_bytes.len() },
            value.is_some(),
            output.as_mut_ptr(),
        )
    };
    if failure.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Original Secure.putIntForUser through the one existing Secure provider holder.
pub fn secure_put_int_for_user(resolver: &ContentResolverClient, name: &str, value: i32, user: i32)
    -> Result<bool, CallbackFailure> {
    let resolver = resolver.as_c_reference();
    let mut output = std::mem::MaybeUninit::uninit();
    let failure = unsafe { native_settings_secure_put_int_for_user(&resolver,
        abi::Bytes { data: name.as_ptr(), len: name.len() }, value, user, output.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Original Secure.getUriFor at the five reached observer registrations. The shared
/// Settings/Uri owner appends this non-null unmoved key; APP does not build or reparse it.
pub fn secure_uri_for(name: &str) -> native_uri_client::Uri {
    let units = name.to_utf16_vec();
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_secure_uri_for(units.as_ptr(), units.len(), output.as_mut_ptr()); }
    native_uri_client::Uri::from_reference(&unsafe { output.assume_init() })
}

/// The actual application Context resolver and user for its original Global string read.
#[derive(Clone)]
pub struct NativeAppContextSettingsClient {
    resolver: ContentResolverClient,
    user_id: i32,
}
impl NativeAppContextSettingsClient {
    /// Binds the original opaque Context resolver, without copying its provider state.
    pub fn from_resolver_client(resolver: ContentResolverClient, user_id: i32)
        -> Result<Self, ContentError> {
        if user_id < 0 { return Err(ContentError::InvalidUser(user_id)); }
        Ok(Self { resolver, user_id })
    }

    /// Original Settings.Global.getString through the one shared NameValueCache.
    pub fn global_string(&self, name: &str) -> Result<Option<String>, ContentError> {
        read_app(&self.resolver, 0, self.user_id, name)
    }

    /// Original Settings.Secure.getString through the one shared NameValueCache.
    pub fn secure_string(&self, name: &str) -> Result<Option<String>, ContentError> {
        read_app(&self.resolver, 1, self.user_id, name)
    }

    /// Original Settings.System.getString through the one shared NameValueCache.
    pub fn system_string(&self, name: &str) -> Result<Option<String>, ContentError> {
        read_app(&self.resolver, 2, self.user_id, name)
    }

    /// Original Settings.System.putString through the shared System provider holder.
    pub fn system_put_string(&self, name: &str, value: Option<&str>) -> Result<bool, CallbackFailure> {
        system_put_string(&self.resolver, name, value)
    }

    /// Original Settings.Global.putInt(cr, name, value) for this Context's user.
    pub fn global_put_int(&self, name: &str, value: i32) -> Result<bool, CallbackFailure> {
        global_put_string_for_user(&self.resolver, self.user_id, self.user_id, name,
            Some(&value.to_string())).map_err(ContentError::into_callback_failure)
    }

    /// Original Settings.Secure.putInt(cr, name, value) for this Context's user.
    pub fn secure_put_int(&self, name: &str, value: i32) -> Result<bool, CallbackFailure> {
        secure_put_int_for_user(&self.resolver, name, value, self.user_id)
    }

    /// Original Settings.Global.getInt through the one shared NameValueCache.
    pub fn global_int(&self, name: &str, default: i32) -> Result<i32, ContentError> {
        Ok(self.global_string(name)?.and_then(|v| v.parse::<i32>().ok()).unwrap_or(default))
    }

    /// Original Settings.Secure.getInt through the one shared NameValueCache.
    pub fn secure_int(&self, name: &str, default: i32) -> Result<i32, ContentError> {
        Ok(self.secure_string(name)?.and_then(|v| v.parse::<i32>().ok()).unwrap_or(default))
    }
}

/// Existing scalar read projection also used by the same Framework owner's table wrappers.
/// Table selection is unchanged; acquisition, cache state and query recovery execute there.
pub fn read_app(resolver: &ContentResolverClient, table: u32, user: i32, name: &str)
    -> Result<Option<String>, ContentError> {
    let reference = resolver.as_c_reference();
    let process_user = native_process_uid::my_uid() / 100_000;
    let mut output: Option<Result<Option<String>, ContentError>> = None;
    unsafe { native_settings_name_value_read_app(&reference, table, user, process_user,
        abi::Bytes { data: name.as_ptr(), len: name.len() },
        (&mut output as *mut Option<Result<Option<String>, ContentError>>).cast(),
        receive_value, receive_read_error); }
    output.expect("Settings shared cache must complete read")
}

unsafe extern "C" fn receive_value(output: *mut c_void, present: bool, bytes: *const u8, len: usize) {
    let value = if present {
        let bytes = if len == 0 { &[] } else { std::slice::from_raw_parts(bytes, len) };
        Some(std::str::from_utf8_unchecked(bytes).to_owned())
    } else { None };
    *output.cast::<Option<Result<Option<String>, ContentError>>>() = Some(Ok(value));
}
unsafe extern "C" fn receive_read_error(output: *mut c_void, error: *const abi::Error) {
    *output.cast::<Option<Result<Option<String>, ContentError>>>() = Some(Err(import_content_error(error)));
}
