// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FingerprintService constructor, selected Binder methods and onStart.
//! The same concrete providers are registered and queried; no Framework sensor
//! state, HAL proxy or enrollment list is copied into this service wrapper.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::fingerprint_provider::{aidl::{hal::FingerprintHal, provider::FingerprintProvider},
    gesture_availability::GestureAvailabilityDispatcher,
    registry::{self, FingerprintServiceRegistry}, service_provider::ServiceProvider};
use binder::{BinderFeatures, Interface, Strong, Weak};
use crate::native_biometric_context_provider::BiometricContextProvider;
use crate::native_biometric_sensors::{Providers, registry::ProviderSupplier,
    lockout_reset_dispatcher::LockoutResetDispatcher, state_callback::BiometricStateCallback};
use native_framework::{native_biometric_interfaces::{CallFailure,
    authenticators_callback::{BnFingerprintAuthenticatorsRegisteredCallback,
        IFingerprintAuthenticatorsRegisteredCallback, Sensors},
    biometric_service, fingerprint_service::{BnFingerprintService, IFingerprintService},
    invalidation_callback::IInvalidationCallback, state_listener::IBiometricStateListener,
    lockout_reset_callback::IBiometricServiceLockoutResetCallback},
    native_binder_failure_sdk::status_to_callback_failure,
    native_context_impl::{NativeApplicationContext, NativeContextPermissionEnforcer,
        NativeContextAppOpsManager, NativeAppOpsConstructionError},
    native_content_settings_client::NativeAppContextSettingsClient,
    native_handler_runtime::{CallbackFailure, Handler, Looper},
    native_lock_pattern_utils_constructor::LockPatternUtils,
    native_log_output as log, native_throwable_sdk};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Weak as ArcWeak};

const TAG: &str = "FingerprintService";
const INTERNAL: &str = "android.permission.USE_BIOMETRIC_INTERNAL";
const HAL_DESCRIPTOR: &str = "android.hardware.biometrics.fingerprint.IFingerprint";
type StateCallback = BiometricStateCallback<native_framework::native_biometric_interfaces::properties::FingerprintSensorProperties,
    dyn ServiceProvider>;

/// Same original SystemService allocation. The lifecycle record owns mServiceWrapper;
/// inward metadata is weak so service/registry/callback do not form a strong ring.
pub struct FingerprintService {
    context: Arc<NativeApplicationContext>,
    _app_ops: Option<NativeContextAppOpsManager>,
    gesture: Arc<GestureAvailabilityDispatcher>,
    reset_dispatcher: Arc<LockoutResetDispatcher>,
    _lock_pattern_utils: LockPatternUtils,
    state: Arc<StateCallback>,
    bio_context: Arc<BiometricContextProvider>,
    _handler: Handler,
    registry: OnceCell<Arc<FingerprintServiceRegistry>>,
    wrapper: OnceCell<Weak<dyn IFingerprintService>>,
    weak_self: ArcWeak<Self>,
}

impl FingerprintService {
    /// Original public constructor argument BiometricContext.getInstance precedes
    /// delegated construction. default_stub_context is ActivityThread's actual
    /// system Context, preserving the generated Stub's PermissionEnforcer source.
    #[allow(clippy::new_ret_no_self)] // Same owner and issued Stub; no registry/Stub/enclosing-owner strong ring.
    pub fn new(context: Arc<NativeApplicationContext>,
        default_stub_context: &NativeApplicationContext) -> Result<FingerprintServiceLifecycle, CallbackFailure> {
        let bio_context = BiometricContextProvider::default_provider(Arc::clone(&context))?;
        let enforcer = default_stub_context.permission_enforcer().map_err(status_to_callback_failure)?;
        let app_ops = context.appops_manager().map_err(|error| match error {
            NativeAppOpsConstructionError::Framework(status) => status_to_callback_failure(status),
            NativeAppOpsConstructionError::Pending(_) => CallbackFailure::new(error),
        })?;
        let gesture = Arc::new(GestureAvailabilityDispatcher::new());
        let reset_dispatcher = LockoutResetDispatcher::new(Arc::clone(&context));
        let lock_pattern_utils = LockPatternUtils::new(&context.manager_outer_reference())?;
        let state = StateCallback::new(context.user_manager().map_err(status_to_callback_failure)?.map(Arc::new));
        let handler = Looper::main_handler().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner = Arc::new_cyclic(|weak| Self { context, _app_ops: app_ops, gesture,
            reset_dispatcher, _lock_pattern_utils: lock_pattern_utils, state, bio_context,
            _handler: handler, registry: OnceCell::new(), wrapper: OnceCell::new(), weak_self: weak.clone() });
        let wrapper = BnFingerprintService::new_binder(ServiceWrapper {
            owner: Arc::clone(&owner), enforcer,
        }, BinderFeatures::default());
        owner.wrapper.set(Strong::downgrade(&wrapper)).unwrap_or_else(|_| unreachable!("constructor sets wrapper once"));
        let registry = registry::new(Some(&wrapper), Some(Arc::new(|| {
            native_framework::native_framework_service_manager::get_service("biometric")
                .map_err(CallbackFailure::new)?.map(biometric_service::from_binder).transpose()
                .map_err(status_to_callback_failure)
        })));
        owner.registry.set(registry).unwrap_or_else(|_| unreachable!("constructor sets registry once"));
        let callback = BnFingerprintAuthenticatorsRegisteredCallback::new_binder(
            RegisteredCallback { owner: Arc::downgrade(&owner) }, BinderFeatures::default());
        owner.registry()?.add_all_registered_callback(Some(callback))?;
        Ok(FingerprintServiceLifecycle { owner, wrapper })
    }

    fn registry(&self) -> Result<&Arc<FingerprintServiceRegistry>, CallbackFailure> {
        self.registry.get().ok_or_else(|| boundary("FingerprintService registry constructor is incomplete"))
    }
    fn register_authenticators(&self, hidl_sensors: Sensors) -> Result<(), CallbackFailure> {
        // The Stub invocation retains itself now. Acquire that same root before
        // the runnable escapes; never try to resurrect it on the registration thread.
        let owner = self.weak_self.upgrade().ok_or_else(|| boundary("FingerprintService issuer retired"))?;
        let wrapper = self.wrapper.get().ok_or_else(|| boundary("FingerprintService wrapper is absent"))?
            .upgrade().map_err(|status| status_to_callback_failure(binder::Status::from(status)))?;
        let supplier: ProviderSupplier<dyn ServiceProvider> = Arc::new(move || {
            let result = owner.providers(hidl_sensors.clone());
            // This captured original Stub remains live through every invocation,
            // registration callback and the supplier's foreign release.
            let _same_wrapper = &wrapper;
            result.map(Some)
        });
        self.registry()?.register_all(supplier)
    }
    fn providers(&self, hidl_sensors: Sensors) -> Result<Providers<dyn ServiceProvider>, CallbackFailure> {
        let hidl_sensors = hidl_sensors.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut providers: Vec<Option<Arc<dyn ServiceProvider>>> = Vec::new();
        // This product declares AIDL/virtual, not a HIDL HAL; runtime resources
        // are still queried by AuthService. A nonempty HIDL list cannot be silently
        // ignored or represented by an empty Native provider.
        if !hidl_sensors.is_empty() {
            return Err(boundary("FingerprintService HIDL provider construction is not yet paired"));
        }
        let instances = native_framework::native_framework_service_manager::get_declared_instances(
            &units(HAL_DESCRIPTOR))?.unwrap_or_default();
        for instance in self.filter_instances(instances)? {
            let display_name = instance.as_deref().unwrap_or(&[110, 117, 108, 108]);
            let provider = self.aidl_provider(display_name)?;
            let mut message = units("Adding AIDL provider: ");
            message.extend_from_slice(display_name);
            log::info_nullable(3, Some(&units(TAG)), Some(&message))?;
            providers.push(provider.map(|provider| provider as Arc<dyn ServiceProvider>));
        }
        Ok(providers.into())
    }
    fn filter_instances(&self, mut instances: Vec<Option<Vec<u16>>>)
        -> Result<Vec<Option<Vec<u16>>>, CallbackFailure> {
        if instances.len() <= 1 { return Ok(instances); }
        let virtual_name = units("virtual");
        let virtual_at = instances.iter().position(|name| name.as_deref() == Some(virtual_name.as_slice()));
        // isVirtualEnabled is evaluated even when indexOf returned -1. Its Build
        // short circuit alone controls whether the original resolver is fetched.
        let enabled = native_framework::native_build_time_owner::is_debuggable()? && {
                let resolver = self.context.content_resolver().map_err(|error| boundary(&error))?;
                NativeAppContextSettingsClient::new(resolver, self.context.user_id() as i32)
                    .map_err(|error| error.into_callback_failure())?
                    .secure_int_for_user("biometric_virtual_enabled", 0, -2)
                    .map_err(|error| error.into_callback_failure())? == 1
            };
        if enabled {
            if let Some(index) = virtual_at { return Ok(vec![instances[index].clone()]); }
        }
        if let Some(index) = virtual_at { instances.remove(index); }
        Ok(instances)
    }
    fn aidl_provider(&self, instance: &[u16]) -> Result<Option<Arc<FingerprintProvider>>, CallbackFailure> {
        let mut fq_name = units(HAL_DESCRIPTOR);
        fq_name.push(u16::from(b'/'));
        fq_name.extend_from_slice(instance);
        // ServiceManager's existing C++ String16/String8 language boundary owns
        // encoding of its service-name lookup. The original name is retained for Log.
        let name = String::from_utf16_lossy(&fq_name);
        let binder = native_framework::native_framework_service_manager::wait_for_declared_service(&name)
            .map_err(CallbackFailure::new)?;
        let Some(binder) = binder else {
            let mut message = units("Unable to get declared service: ");
            message.extend_from_slice(&fq_name);
            log::error_nullable(3, Some(&units(TAG)), Some(&message))?;
            return Ok(None);
        };
        native_framework::native_framework_binder_client::allow_blocking(&binder);
        let hal = FingerprintHal::new(binder);
        let result = (|| FingerprintProvider::new(Arc::clone(&self.context), Some(Arc::clone(&self.state)),
            hal.sensor_props()?, String::from_utf16_lossy(instance), Arc::clone(&self.reset_dispatcher),
            Some(self.gesture.clone()), Some(Arc::clone(&self.bio_context))))();
        match result {
            Ok(provider) => Ok(Some(provider)),
            Err(error) if native_framework::native_binder_death::is_remote_callback_failure(&error) => {
                let mut message = units("Remote exception in getSensorProps: ");
                message.extend_from_slice(&fq_name);
                log::error_nullable(3, Some(&units(TAG)), Some(&message))?;
                Ok(None)
            },
            Err(error) => Err(error),
        }
    }
}

struct RegisteredCallback { owner: ArcWeak<FingerprintService> }
impl Interface for RegisteredCallback {}
impl IFingerprintAuthenticatorsRegisteredCallback for RegisteredCallback {
    fn on_all_authenticators_registered(&self, _: Sensors) -> Result<(), CallFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallFailure::local(
            boundary("FingerprintService registered callback issuer retired")))?;
        owner.state.start(Some(owner.registry().map_err(CallFailure::local)?.providers()))
            .map_err(CallFailure::local)
    }
}

struct ServiceWrapper { owner: Arc<FingerprintService>, enforcer: NativeContextPermissionEnforcer }
impl Interface for ServiceWrapper {}
impl ServiceWrapper {
    fn enforce_internal(&self) -> Result<(), CallFailure> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        self.enforcer.enforce_permission(INTERNAL, caller.calling_pid(), caller.calling_uid() as i32)
            .map_err(status_to_callback_failure).map_err(CallFailure::local)
    }
}
impl IFingerprintService for ServiceWrapper {
    fn get_sensor_properties_internal(&self, _: Option<&[u16]>) -> Result<Sensors, CallFailure> {
        if self.owner.context.check_calling_or_self_permission(INTERNAL)
            .map_err(status_to_callback_failure).map_err(CallFailure::local)? != 0 {
            self.owner.context.enforce_calling_or_self_permission("android.permission.TEST_BIOMETRIC",
                Some("Must have android.permission.TEST_BIOMETRIC permission."))
                .map_err(status_to_callback_failure).map_err(CallFailure::local)?;
        }
        Ok(Some(self.owner.registry().map_err(CallFailure::local)?.all_properties()))
    }
    fn has_enrolled_fingerprints(&self, sensor: i32, user: i32, package: Option<&[u16]>)
        -> Result<bool, CallFailure> {
        self.enforce_internal()?;
        let provider = self.owner.registry().map_err(CallFailure::local)?
            .provider_for_sensor(sensor).map_err(CallFailure::local)?;
        if let Some(provider) = provider { return provider.has_enrollments(sensor, user).map_err(CallFailure::local); }
        let mut message = units("Null provider for hasEnrolledFingerprints, caller: ");
        message.extend_from_slice(package.unwrap_or(&[110, 117, 108, 108]));
        log::warning_nullable(3, Some(&units(TAG)), Some(&message)).map_err(CallFailure::local)?;
        Ok(false)
    }
    fn get_authenticator_id(&self, sensor: i32, user: i32) -> Result<i64, CallFailure> {
        self.enforce_internal()?;
        if let Some(provider) = self.owner.registry().map_err(CallFailure::local)?
            .provider_for_sensor(sensor).map_err(CallFailure::local)? {
            return provider.authenticator_id(sensor, user).map_err(CallFailure::local);
        }
        log::warning_nullable(3, Some(&units(TAG)), Some(&units("Null provider for getAuthenticatorId")))
            .map_err(CallFailure::local)?;
        Ok(0)
    }
    fn invalidate_authenticator_id(&self, sensor: i32, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        self.enforce_internal()?;
        if let Some(provider) = self.owner.registry().map_err(CallFailure::local)?
            .provider_for_sensor(sensor).map_err(CallFailure::local)? {
            return provider.schedule_invalidate_authenticator_id(sensor, user, callback).map_err(CallFailure::local);
        }
        log::warning_nullable(3, Some(&units(TAG)), Some(&units("Null provider for invalidateAuthenticatorId")))
            .map(|_| ()).map_err(CallFailure::local)
    }
    fn register_authenticators(&self, sensors: Sensors) -> Result<(), CallFailure> {
        self.enforce_internal()?;
        self.owner.register_authenticators(sensors).map_err(CallFailure::local)
    }
    fn add_authenticators_registered_callback(&self,
        callback: Option<Strong<dyn IFingerprintAuthenticatorsRegisteredCallback>>) -> Result<(), CallFailure> {
        self.enforce_internal()?;
        self.owner.registry().map_err(CallFailure::local)?.add_all_registered_callback(callback).map_err(CallFailure::local)
    }
    fn register_biometric_state_listener(&self, listener: Option<Strong<dyn IBiometricStateListener>>)
        -> Result<(), CallFailure> {
        self.enforce_internal()?;
        self.owner.state.register_biometric_state_listener(listener).map_err(CallFailure::local)
    }
    fn add_lockout_reset_callback(&self,
        callback: Option<Strong<dyn IBiometricServiceLockoutResetCallback>>, package: Option<&[u16]>)
        -> Result<(), CallFailure> {
        self.enforce_internal()?;
        self.owner.reset_dispatcher.add_callback(callback, package).map_err(CallFailure::local)
    }
}

/// Original SystemService record retains its same service wrapper until retirement.
pub struct FingerprintServiceLifecycle { owner: Arc<FingerprintService>, wrapper: Strong<dyn IFingerprintService> }
impl SystemService for FingerprintServiceLifecycle {
    fn name(&self) -> &'static str { "com.android.server.biometrics.sensors.fingerprint.FingerprintService" }
    fn on_start(&self) -> Result<(), String> { self.start().map_err(|error| error.to_string()) }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
}
impl FingerprintServiceLifecycle {
    fn start(&self) -> Result<(), CallbackFailure> {
        let _same_owner = &self.owner;
        native_framework::native_framework_service_manager::add_service("fingerprint", self.wrapper.as_binder())
            .map_err(CallbackFailure::new)
    }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.to_owned()))
}
