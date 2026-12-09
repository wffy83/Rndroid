// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless AppBindingUtils.findService; component facts remain in the Package authority.

#[cfg(not(native_services_image))]
extern crate self as native_app_binding_utils;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_package_client::{NativePackageClient, ServiceComponent};

/// Original flags=0 query, cardinality-before-permission validation and RemoteException handling.
pub fn find_service(packages: &NativePackageClient, package: &str, user: i32,
    action: &str, permission: &str, class_for_logging: &str)
    -> binder::Result<Option<ServiceComponent>> {
    let package_utf16: Vec<u16> = package.to_utf16_vec();
    let mut services = match packages.app_binding_service_components(action, &package_utf16, user) {
        Ok(services) => services,
        Err(error) if error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED => {
            // Java catches RemoteException only, not SecurityException/IllegalStateException.
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    if services.len() > 1 {
        log::error!(target: "AppBindingUtils",
            "More than one {class_for_logging}'s found in package {package}.  They'll all be ignored.");
        return Ok(None);
    }
    let Some(service) = services.pop() else { return Ok(None); };
    if service.permission.as_deref() != Some(permission) {
        log::error!(target: "AppBindingUtils", "{class_for_logging} {}/{} must be protected with {permission}.",
            service.packageName, service.className);
        return Ok(None);
    }
    Ok(Some(service))
}
