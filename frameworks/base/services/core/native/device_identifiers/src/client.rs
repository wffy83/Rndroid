// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS's original ServiceManager/asInterface/getSerial call; no serial or Binder cache here.

#[cfg(not(native_services_image))]
extern crate self as native_device_identifiers_policy_client;

use binder::{FromIBinder, ExceptionCode, Status};
use native_device_identifiers_policy_aidl::aidl::android::os::IDeviceIdentifiersPolicyService::IDeviceIdentifiersPolicyService;

/// Looks up the original service for each call, retaining its real permission/error result.
pub fn get_serial() -> binder::Result<String> {
    let service = native_framework::native_framework_service_manager::get_service("device_identifiers")
        .map_err(|error| Status::from_ndk_fields(error.exception_code, error.transaction_error,
            error.service_specific_error, Some(&error.message), None))?
        .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("IDeviceIdentifiersPolicyService is null")))?;
    let service: binder::Strong<dyn IDeviceIdentifiersPolicyService> = FromIBinder::try_from(service)?;
    service.getSerial()
}
