// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceIdentifiersPolicyService bootstrap owner. No new process or thread.
use binder::{BinderFeatures, ExceptionCode, Interface, Status};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_identifiers_policy_aidl::aidl::android::os::IDeviceIdentifiersPolicyService::{
    BnDeviceIdentifiersPolicyService, IDeviceIdentifiersPolicyService};
use crate::native_system_service::SystemService;

/// Original Context constructor; Binder is created and published only from onStart.
pub struct DeviceIdentifiersPolicyService { context: NativeApplicationContext }
impl DeviceIdentifiersPolicyService {
    /// Retains the original system Context without performing permission or Binder lookups.
    pub fn new(context: NativeApplicationContext) -> Self { Self { context } }
}
impl SystemService for DeviceIdentifiersPolicyService {
    fn name(&self) -> &'static str { "com.android.server.os.DeviceIdentifiersPolicyService" }
    fn on_start(&self) -> Result<(), String> {
        let service = BnDeviceIdentifiersPolicyService::new_binder(
            DeviceIdentifiersPolicy { context: self.context.clone() }, BinderFeatures::default());
        native_framework::native_framework_service_manager::add_service("device_identifiers", service.as_binder())
            .map_err(|error| error.to_string())
    }
}
struct DeviceIdentifiersPolicy { context: NativeApplicationContext }
impl Interface for DeviceIdentifiersPolicy {}
impl IDeviceIdentifiersPolicyService for DeviceIdentifiersPolicy {
    fn getSerial(&self) -> binder::Result<String> {
        let _transaction = BinderTransactionContext::capture();
        if !native_framework::native_telephony_permissions::check_read_device_identifiers_without_package(
            &self.context, "getSerial")? { return Ok("unknown".to_owned()); }
        let serial = native_framework::native_system_properties::get("ro.serialno").map_err(|error|
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(error.to_string())))?;
        Ok(if serial.is_empty() { "unknown".to_owned() } else { serial })
    }
    fn getSerialForPackage(&self, _package: Option<&str>, _feature: Option<&str>) -> binder::Result<String> {
        Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some("DeviceIdentifiersPolicy.getSerialForPackage is unfinished; not reached by AMS boot")))
    }
}
