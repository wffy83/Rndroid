// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached Settings.System float operations, using the same resolver and original System holder.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

use super::*;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_content_runtime::{ContentObserverRegistration, ContentObserverServiceEndpoint,
    ContentObserverTransport, ContentUri};
use std::ffi::c_void;
const ADJUSTMENT: &str = "screen_auto_brightness_adj";
const BRIGHTNESS_MODE: &str = "screen_brightness_mode";
const BRIGHTNESS_MODE_URI: &str = "content://settings/system/screen_brightness_mode";
const ADJUSTMENT_URI: &str = "content://settings/system/screen_auto_brightness_adj";
#[repr(C)]
#[derive(Clone)]
pub struct NativeDisplaySettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
    reference: SharedReference,
    get: unsafe extern "C" fn(*const c_void, *mut f32) -> *mut c_void,
    put: unsafe extern "C" fn(*const c_void, f32, *mut bool) -> *mut c_void,
}
fn outcome(result: Result<(), ContentError>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_callback_failure().into_owned_handle() }
}
fn result(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
impl NativeDisplaySettingsClient {
    /// Original Settings.System.getFloatForUser on the same resolver/System holder. Only
    /// null/Float's NumberFormatException choose the caller's default; provider errors keep
    /// the original Throwable and caller-selected user (including USER_CURRENT).
    pub fn system_float_for_user(&self, name: &str, default: f32, user: i32)
        -> Result<f32, CallbackFailure> {
        self.client.read_name_value_typed(CALL_GET_SYSTEM, name, user)
            .map_err(ContentError::into_callback_failure)
            .map(|value| value.and_then(|value| native_float_client::parse(&value).ok()).unwrap_or(default))
    }
    pub(super) fn new(client: Arc<NativeSystemServerSettingsClient>) -> Self {
        unsafe extern "C" fn retain(context: *const c_void) { Arc::increment_strong_count(context.cast::<NativeSystemServerSettingsClient>()); }
        unsafe extern "C" fn release(context: *const c_void) { Arc::decrement_strong_count(context.cast::<NativeSystemServerSettingsClient>()); }
        unsafe extern "C" fn get(context: *const c_void, output: *mut f32) -> *mut c_void {
            outcome((*context.cast::<NativeSystemServerSettingsClient>()).read_name_value_typed(
                CALL_GET_SYSTEM, ADJUSTMENT, -2).map(|value| {
                    *output = value.and_then(|value| native_float_client::parse(&value).ok()).unwrap_or(0.0);
                }))
        }
        unsafe extern "C" fn put(context: *const c_void, adjustment: f32, output: *mut bool) -> *mut c_void {
            let client = &*context.cast::<NativeSystemServerSettingsClient>();
            outcome((|| {
                let provider = client.provider_typed(CALL_GET_SYSTEM)?;
                let call = ContentCall { authority: SETTINGS_AUTHORITY.to_owned(),
                    method: "PUT_system".to_owned(), argument: Some(ADJUSTMENT.to_owned()),
                    extras: Some(ContentArguments(BTreeMap::from([
                        (ARG_USER.to_owned(), ContentValue::Integer(-2)),
                        (ARG_VALUE.to_owned(), ContentValue::String(native_float_client::to_string(adjustment))),
                    ]))) };
                // Original putStringForUser does not clear Binder identity or query on failure.
                *output = match provider.call(client.resolver.attribution(), &call) {
                    Ok(_) => true,
                    Err(error) if error.is_provider_remote_exception() => {
                        NativeSystemServerSettingsClient::log_failed_write("system", ADJUSTMENT, error)?;
                        false
                    },
                    Err(error) => return Err(error),
                };
                Ok(())
            })())
        }
        Self { client: client.clone(), reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(client).cast(), retain, release,
        )) }, get, put }
    }
    pub fn auto_brightness_adjustment(&self) -> Result<f32, CallbackFailure> {
        let mut value = 0.0;
        result(unsafe { (self.get)(self.reference.as_ptr(), &mut value) })?;
        Ok(value)
    }
    pub fn put_auto_brightness_adjustment(&self, value: f32) -> Result<bool, CallbackFailure> {
        let mut written = false;
        result(unsafe { (self.put)(self.reference.as_ptr(), value, &mut written) })?;
        Ok(written)
    }

    /// Settings.System.putIntForUser, retaining this resolver's original provider holder,
    /// attribution, caller identity and RemoteException-only false return.
    pub fn put_system_int_for_user(&self, name: &str, value: i32, user: i32) -> Result<bool, CallbackFailure> {
        let provider = self.client.provider_typed(CALL_GET_SYSTEM).map_err(ContentError::into_callback_failure)?;
        let call = ContentCall { authority: SETTINGS_AUTHORITY.to_owned(),
            method: "PUT_system".to_owned(), argument: Some(name.to_owned()),
            extras: Some(ContentArguments(BTreeMap::from([
                (ARG_USER.to_owned(), ContentValue::Integer(i64::from(user))),
                (ARG_VALUE.to_owned(), ContentValue::String(value.to_string())),
            ]))) };
        match provider.call(self.client.resolver.attribution(), &call) {
            Ok(_) => Ok(true),
            Err(original) if original.is_provider_remote_exception() => {
                NativeSystemServerSettingsClient::log_failed_write("system", name, original)
                    .map_err(ContentError::into_callback_failure)?;
                Ok(false)
            },
            Err(original) => Err(original.into_callback_failure()),
        }
    }

    /// Settings.System.getIntForUser(..., SCREEN_BRIGHTNESS_MODE, MANUAL, USER_CURRENT).
    pub fn screen_brightness_mode(&self) -> Result<i32, String> {
        self.client.read_name_value_typed(CALL_GET_SYSTEM, BRIGHTNESS_MODE, -2)
            .map_err(|error| error.to_string())
            .map(|value| value.and_then(|value| value.parse::<i32>().ok()).unwrap_or(0))
    }

    /// One original SettingsObserver Binder is registered for both brightness URIs.  The
    /// resolver registrations are combined so dropping the owner unregisters the shared observer
    /// identity only after both server entries are released.
    pub fn register_brightness_observers(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let adjustment = ContentUri::parse(ADJUSTMENT_URI).map_err(|error| error.to_string())?;
        let mode = ContentUri::parse(BRIGHTNESS_MODE_URI).map_err(|error| error.to_string())?;
        let first = self.client.resolver.register_content_observer(
            service.clone(), &adjustment, false, observer.clone(), -1, target_sdk)
            .map_err(|error| format!("registering screen auto brightness observer: {error}"))?
            .ok_or_else(|| "ContentService ignored screen auto brightness observer".to_owned())?;
        let second = self.client.resolver.register_content_observer(
            service, &mode, false, observer, -1, target_sdk)
            .map_err(|error| format!("registering screen brightness mode observer: {error}"))?
            .ok_or_else(|| "ContentService ignored screen brightness mode observer".to_owned())?;
        Ok(ContentObserverRegistration::merge(first, second))
    }
}
