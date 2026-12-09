// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/biometrics/AuthService.java
// Copyright (C) 2019 The Android Open Source Project

//! Original AuthService registration/publication and cleared-identity SID methods.
//! The nullable service reference is this owner's field, not a second manager cache.

#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{BinderFeatures, Interface, Strong};
use native_framework::{native_binder_failure_sdk::status_to_callback_failure,
    native_binder_process::BinderCallingIdentity,
    native_biometric_interfaces::{CallFailure,
        auth_service::{BnAuthService, IAuthService},
        biometric_service::{self, IBiometricService},
        fingerprint_service,
        invalidation_callback::IInvalidationCallback,
        properties::{FingerprintSensorProperties, SensorLocation}},
    native_content_settings_client::NativeAppContextSettingsClient,
    native_context_impl::{NativeApplicationContext, NativeContextPermissionEnforcer},
    native_framework_service_manager as service_manager,
    native_handler_runtime::CallbackFailure, native_throwable_sdk};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::sync::{Arc, Mutex};

const TAG: &str = "AuthService";
const INTERNAL: &str = "android.permission.USE_BIOMETRIC_INTERNAL";
const CONFIG_SENSORS: u32 = 0x01070024;
const UDFPS: u32 = 0x010700c2;
const POWERBUTTON: u32 = 0x01110188;
const MAX_FINGERPRINTS: u32 = 0x010e007e;

/// Original SystemService state. mBiometricService is assigned by onStart;
/// a legal null survives until the selected Binder method dereferences it.
pub struct AuthService {
    context: Arc<NativeApplicationContext>,
    biometric: Mutex<Option<Strong<dyn IBiometricService>>>,
}
impl AuthService {
    /// Same original context assignment followed by the one AuthServiceImpl Stub.
    #[allow(clippy::new_ret_no_self)] // Preserve the constructor's same owner and issued Stub in its lifecycle.
    pub fn new(context: Arc<NativeApplicationContext>, default_stub_context: &NativeApplicationContext)
        -> Result<AuthServiceLifecycle, CallbackFailure> {
        let owner = Arc::new(Self { context, biometric: Mutex::new(None) });
        let enforcer = default_stub_context.permission_enforcer().map_err(status_to_callback_failure)?;
        let wrapper = BnAuthService::new_binder(AuthServiceImpl { owner: Arc::clone(&owner),
            _permission_enforcer: enforcer },
            BinderFeatures::default());
        Ok(AuthServiceLifecycle { owner, wrapper })
    }
    fn start(&self, wrapper: &Strong<dyn IAuthService>) -> Result<(), CallbackFailure> {
        let biometric = service_manager::get_service("biometric")
            .map_err(CallbackFailure::new)?.map(biometric_service::from_binder)
            .transpose().map_err(status_to_callback_failure)?;
        let old = std::mem::replace(&mut *self.biometric.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), biometric);
        drop(old);
        let configs = if !self.hidl_disabled()? {
            let first = native_framework::native_system_properties::get_int(
                "ro.board.first_api_level", 0).map_err(CallbackFailure::new)?;
            let api = native_framework::native_system_properties::get_int(
                "ro.board.api_level", first).map_err(CallbackFailure::new)?;
            let mut strings = self.resources()?.string_array_classified(CONFIG_SENSORS)
                .map_err(resource_failure)?;
            if strings.is_empty() && api == 30 {
                crate::biometric_service::log(5, TAG, "Found R vendor partition without config_biometric_sensors")?;
                strings = self.r_compatible_configs()?;
            }
            let mut configs = Vec::new();
            for text in strings {
                configs.push(SensorConfig::parse(text.as_deref())?);
            }
            Some(configs)
        } else { None };
        self.register_authenticators(configs)?;
        native_framework::native_framework_service_manager::add_service("auth", wrapper.as_binder())
            .map_err(CallbackFailure::new)
    }
    fn hidl_disabled(&self) -> Result<bool, CallbackFailure> {
        if !native_framework::native_build_time_owner::is_eng_or_userdebug()? { return Ok(false); }
        let resolver = self.context.content_resolver().map_err(boundary)?;
        let settings = NativeAppContextSettingsClient::new(resolver,
            self.context.user_id() as i32)
            .map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)?;
        Ok(settings.secure_int_for_user(
            "com.android.server.biometrics.AuthService.hidlDisabled", 0, -2)
            .map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)? == 1)
    }
    fn resources(&self) -> Result<native_framework::native_system_resources_client::Resources,
        CallbackFailure> {
        self.context.context_resources().map_err(resource_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn r_compatible_configs(&self) -> Result<Vec<Option<String>>, CallbackFailure> {
        let package = self.context.package_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut modes = Vec::new();
        if package.has_system_feature(Some("android.hardware.fingerprint"), 0)
            .map_err(status_to_callback_failure)? { modes.push(2); }
        if package.has_system_feature(Some("android.hardware.biometrics.face"), 0)
            .map_err(status_to_callback_failure)? { modes.push(8); }
        let configs = modes.iter().enumerate().map(|(index, mode)|
            Some(format!("{index}:{mode}:4095"))).collect::<Vec<_>>();
        crate::biometric_service::log(3, TAG, &format!("Generated config_biometric_sensors: [{}]",
            configs.iter().map(|entry| entry.as_deref().unwrap_or("null"))
                .collect::<Vec<_>>().join(", ")))?;
        Ok(configs)
    }
    fn register_authenticators(&self, configs: Option<Vec<SensorConfig>>)
        -> Result<(), CallbackFailure> {
        let mut fingerprint = Vec::new();
        // Legacy HIDL Face/Iris property construction remains unpaired. A product's
        // AIDL feature declaration is not its HIDL configuration; if that branch is
        // requested, fail explicitly instead of manufacturing Props or registration.
        if let Some(configs) = configs {
            for config in configs {
                crate::biometric_service::log(3, TAG, &format!("Registering HIDL ID: {} Modality: {} Strength: {}",
                    config.id, config.modality, config.strength))?;
                match config.modality {
                    2 => fingerprint.push(Some(Arc::new(self.hidl_fingerprint_props(&config)?))),
                    4 | 8 => return Err(boundary(
                        "AuthService positive HIDL face/iris property constructor is unpaired".to_owned())),
                    mode => crate::biometric_service::log(6, TAG, &format!("Unknown modality: {mode}"))?,
                }
            }
        }
        let binder = service_manager::get_service("fingerprint").map_err(CallbackFailure::new)?;
        let service = binder.map(fingerprint_service::from_binder)
            .transpose().map_err(status_to_callback_failure)?;
        if let Some(service) = service {
            match service.register_authenticators(Some(fingerprint.into())) {
                Ok(()) => {},
                Err(error) if error.remote_exception => crate::native_biometric_sensors::log_remote(TAG,
                    "RemoteException when registering fingerprint authenticators", &error.original)?,
                Err(error) => return Err(error.original),
            }
        } else if !fingerprint.is_empty() {
            crate::biometric_service::log(6, TAG, "HIDL fingerprint configuration exists, but FingerprintService is null.")?;
        }
        // Keep both original unconditional lookups even when the HIDL lists are
        // empty. Only a genuine absent Binder takes the original no-call branch:
        // Face's core-diagnostic startup deferral must not force this query to None.
        // A present service remains explicitly unpaired, never a fake registration.
        for modality in ["face", "iris"] {
            if service_manager::get_service(modality).map_err(CallbackFailure::new)?.is_some() {
                return Err(boundary(format!("AuthService present {modality} service registration is unpaired")));
            }
        }
        Ok(())
    }
    fn hidl_fingerprint_props(&self, config: &SensorConfig)
        -> Result<FingerprintSensorProperties, CallbackFailure> {
        let udfps = self.resources()?.int_array(UDFPS).map_err(resource_failure)?;
        let powerbutton = self.resources()?.boolean(POWERBUTTON).map_err(resource_failure)?;
        let sensor_type = if !udfps.is_empty() { 3 } else if powerbutton { 4 } else { 1 };
        let maximum = self.resources()?.integer(MAX_FINGERPRINTS).map_err(resource_failure)?;
        let strength = match config.strength {
            0x0fff => 0, 0x00ff => 1, 0x000f => 2,
            strength => return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Unknown strength: {strength}").to_utf16_vec()))),
        };
        let exact_udfps = !udfps.is_empty() && udfps.len() == 3;
        let location = if exact_udfps { SensorLocation { display_id: Some(Vec::new()),
            x: udfps[0], y: udfps[1], radius: udfps[2] } }
        else { SensorLocation { display_id: Some(Vec::new()), x: 540, y: 1636, radius: 130 } };
        Ok(FingerprintSensorProperties { sensor_id: config.id, sensor_strength: strength,
            max_enrollments_per_user: maximum, component_info: Vec::new(),
            reset_lockout_requires_hardware_auth_token: false,
            reset_lockout_requires_challenge: false, sensor_type,
            hal_controls_illumination: exact_udfps, sensor_locations: Some(vec![Some(location)]) })
    }
}
struct SensorConfig { id: i32, modality: i32, strength: i32 }
impl SensorConfig {
    fn parse(text: Option<&str>) -> Result<Self, CallbackFailure> {
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // String.split(":") is a literal ASCII delimiter here; Java discards
        // trailing empties except its special empty-input singleton result.
        let mut parts = text.split(':').collect::<Vec<_>>();
        if !text.is_empty() { while parts.last() == Some(&"") { parts.pop(); } }
        let get = |index: usize| -> Result<i32, CallbackFailure> {
            let part = parts.get(index).ok_or_else(||
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("Index {index} out of bounds for length {}", parts.len())
                        .to_utf16_vec())))?;
            native_integer::parse_int(Some(&part.to_utf16_vec()))
        };
        Ok(Self { id: get(0)?, modality: get(1)?, strength: get(2)? })
    }
}
struct AuthServiceImpl {
    owner: Arc<AuthService>,
    // The original default Stub field is constructed even though these two
    // selected methods use AuthService's manual permission checks.
    _permission_enforcer: NativeContextPermissionEnforcer,
}
impl Interface for AuthServiceImpl {}
impl IAuthService for AuthServiceImpl {
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure> {
        let calling_user = native_framework::native_user_handle::get_user_id(
            native_framework::native_binder_process::calling_uid() as i32);
        if user != calling_user {
            self.owner.context.enforce_calling_or_self_permission(INTERNAL,
                Some("Must have android.permission.USE_BIOMETRIC_INTERNAL permission."))
                .map_err(status_to_callback_failure).map_err(CallFailure::local)?;
        }
        let _identity = BinderCallingIdentity::clear();
        let service = self.owner.biometric.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        service.ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?
            .get_authenticator_ids(user)
    }
    fn invalidate_authenticator_ids(&self, user: i32, sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        self.owner.context.enforce_calling_or_self_permission(INTERNAL,
            Some("Must have USE_BIOMETRIC_INTERNAL permission"))
            .map_err(status_to_callback_failure).map_err(CallFailure::local)?;
        let _identity = BinderCallingIdentity::clear();
        let service = self.owner.biometric.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        service.ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?
            .invalidate_authenticator_ids(user, sensor, callback)
    }
}
/// Original lifecycle retains the same constructed owner and issued Auth Stub.
pub struct AuthServiceLifecycle { owner: Arc<AuthService>, wrapper: Strong<dyn IAuthService> }
impl SystemService for AuthServiceLifecycle {
    fn name(&self) -> &'static str { "com.android.server.biometrics.AuthService" }
    fn on_start(&self) -> Result<(), String> { self.owner.start(&self.wrapper).map_err(|e| e.to_string()) }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.owner.start(&self.wrapper).map_err(SystemServicePhaseFailure::Original)
    }
}
fn resource_failure(error: native_framework::native_system_resources_client::ResourceReadError)
    -> CallbackFailure { error.into_callback_failure() }
fn boundary(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
