// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native API-34 DeviceIdleController / PowerExemption owner.
//!
//! The owner keeps AOSP's permanent and temporary power allowlists, `deviceidle.xml`, expiry
//! ordering, deep/light idle state machines, and local-service semantics. Integration supplies the
//! existing system_server AppSchedulingModuleThread Handler and AlarmManager owner; this crate
//! creates no process, daemon, thread, executor, or timer authority.

#[cfg(not(native_services_image))]
extern crate self as native_device_idle;

mod errors;
mod any_motion;
pub use any_motion::{AnyMotionDeviceIdleCallback, NativeAnyMotionDetector};
mod injector;
pub use injector::{DeviceIdleResourceIds, NativeDeviceIdleInjector};
mod constants;
mod phase500;
pub use phase500::{DeviceIdleScreenObserver, DeviceIdleSystemServicesConstruction};
mod binder_transport;
#[cfg(not(native_services_image))]
mod local_service;
#[cfg(native_services_image)]
#[path = "local_service_typed.rs"]
mod local_service;

#[cfg(native_services_image)]
pub(crate) use local_service::{DeviceIdleInternal, PowerAllowlistInternal};
#[cfg(native_services_image)]
pub(crate) use published_array::PublishedAppIdArray;

#[cfg(native_services_image)]
pub(crate) trait TempAllowlistChangeListener: Send + Sync + 'static {
    fn on_app_added(&self, uid: i32) -> Result<(), native_handler_runtime::CallbackFailure>;
    fn on_app_removed(&self, uid: i32) -> Result<(), native_handler_runtime::CallbackFailure>;
}

#[cfg(native_services_image)]
pub(crate) type TempAllowlistListener = std::sync::Arc<dyn TempAllowlistChangeListener>;
#[cfg(not(native_services_image))]
use crate::native_device_idle_internal_client::TempAllowlistListenerHandle as TempAllowlistListener;

/// PowerAllowlistInternal uses the original callback allocation as its ArraySet identity.
fn same_temp_listener(left: &TempAllowlistListener, right: &TempAllowlistListener) -> bool {
    #[cfg(native_services_image)]
    { std::sync::Arc::ptr_eq(left, right) }
    #[cfg(not(native_services_image))]
    { left.same_listener(right) }
}
pub use errors::{BatteryStatsCallError, DeviceIdleError};
#[cfg(not(native_services_image))]
pub use binder_transport::new_binder as new_device_idle_binder;
/// Original IDeviceIdleController interface, shared by the SS owner and its Injector caller.
pub use binder_transport::DeviceIdleBinder;

mod model;
mod published_array;
mod persistence;
mod runtime;
mod system_server;
mod verification_allowlist;

pub use model::{
    AllowlistSnapshot,
    DirectTemporaryAllowlistRequest,
    HandlerEvent,
    HandlerEventKind,
    IdleMode,
    TemporaryAllowlistRequest,
    REASON_UNKNOWN,
    TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
    TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_NOT_ALLOWED,
};
#[cfg(not(native_services_image))]
pub use model::{
    AlarmDelivery,
    AlarmKind,
    AlarmRequest,
    AnyMotionResult,
    ConstraintMinimumState,
    DeepState,
    DeviceIdleConstants,
    IdleSnapshot,
    LightState,
    TemporaryAllowlistOutcome,
    WakeLockKind,
    REASON_DENIED,
    REASON_DOMAIN_VERIFICATION_V1,
    REASON_DOMAIN_VERIFICATION_V2,
    REASON_PUSH_MESSAGING_OVER_QUOTA,
    SYSTEM_UID,
    TEMPORARY_ALLOW_LIST_TYPE_APP_FREEZING_DELAYED,
    TEMPORARY_ALLOW_LIST_TYPE_NONE,
    USER_SYSTEM,
};
pub use system_server::{
    BinderCaller,
    DeviceIdleActivityManagerEffects,
    DeviceIdleAppStandbyEffects,
    DeviceIdleBatteryStatsEffects,
    DeviceIdleBroadcastEffects,
    DeviceIdleClock,
    DeviceIdleDiagnostics,
    DeviceIdleHandlerEffects,
    DeviceIdleNetworkPolicyEffects,
    DeviceIdlePackageEffects,
    DeviceIdlePowerEffects,
    DeviceIdleSystemConfigEffects,
    NativeDeviceIdleBinderService,
    NativeDeviceIdleLocalService,
};
#[cfg(not(native_services_image))]
pub use system_server::{
    compose_native_device_idle,
    DeviceIdleAlarmEffects,
    DeviceIdleBinderIdentityEffects,
    DeviceIdleCallbackEffects,
    DeviceIdlePermissionEffects,
    DeviceIdleSensorLocationEffects,
    DeviceIdleWakeLockEffects,
    LocationMonitoring,
    NativeDeviceIdleCallbacks,
    NativeDeviceIdleConfiguration,
    NativeDeviceIdleDependencies,
    NativeDeviceIdlePhase500Dependencies,
    NativeDeviceIdleOwner,
    UnpublishedNativeDeviceIdleOwner,
    CHANGE_DEVICE_IDLE_TEMP_WHITELIST_PERMISSION,
    DEVICE_POWER_PERMISSION,
};
pub use verification_allowlist::{
    compose_native_device_idle_verification_allowlist,
    NativeDeviceIdleVerificationAllowlistCallbacks,
    NativeDeviceIdleVerificationAllowlistConfiguration,
    NativeDeviceIdleVerificationAllowlistDependencies,
    NativeDeviceIdleVerificationAllowlistLocalService,
    NativeDeviceIdleVerificationAllowlistOwner,
};
#[cfg(not(native_services_image))]
pub use verification_allowlist::{
    UnpublishedNativeDeviceIdleVerificationAllowlistOwner,
};

/// API-34 `Context.DEVICE_IDLE_CONTROLLER` Binder service name.
pub const DEVICE_IDLE_SERVICE_NAME: &str = "deviceidle";
