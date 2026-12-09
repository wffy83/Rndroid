// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceAdminServiceController's optional-service recovery branch.
//! A resolved service still needs PersistentConnection; it is never reported as bound here.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_intent;

use native_binder_process::BinderCallingIdentity;
use crate::native_device_policy_state::{DeviceAdminCommand, DeviceAdminServiceChange,
    DevicePolicyAdminLifecycleConsumer, DevicePolicyAdminServiceTarget, DevicePolicyError,
    DevicePolicyPersistableBundle};
use native_handler_runtime::Handler;
use native_intent::ComponentName;
use native_framework::native_package_client::NativePackageClient;
use std::sync::Mutex;

/// Original controller lock and BackgroundThread Handler, shared by every DPMS/engine request.
pub struct DeviceAdminServiceController {
    lock: Mutex<()>,
    _handler: Handler,
}

impl DeviceAdminServiceController {
    /// Construct at DPMS construction, without resolving Package or creating a connection.
    pub fn new(background: &Handler) -> Self {
        Self { lock: Mutex::new(()), _handler: background.create_handler(false, false) }
    }
}

impl DevicePolicyAdminLifecycleConsumer for DeviceAdminServiceController {
    fn change_device_admin_service(&self, change: DeviceAdminServiceChange,
        target: &DevicePolicyAdminServiceTarget, user: i32) -> Result<(), DevicePolicyError> {
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        if change == DeviceAdminServiceChange::Stop {
            // No connection can be installed by this implementation: positive resolution below
            // fails before mutation. Original disconnect on an absent map entry is a no-op.
            return Ok(());
        }
        let packages = NativePackageClient::connect()
            .map_err(|error| DevicePolicyError::Environment(error.to_string()))?
            .ok_or_else(|| DevicePolicyError::Environment("IPackageManager is null".to_owned()))?;
        let service = crate::native_app_binding_utils::find_service(&packages, &target.package_name, user,
            "android.app.action.DEVICE_ADMIN_SERVICE", "android.permission.BIND_DEVICE_ADMIN",
            "DeviceAdminService")
            .map_err(|error| DevicePolicyError::Environment(error.to_string()))?;
        if let Some(service) = service {
            return Err(DevicePolicyError::Environment(format!(
                "DeviceAdminService {}/{} u{user} requires unimplemented PersistentConnection",
                service.packageName, service.className)));
        }
        log::info!("DeviceAdminService: no eligible service for {} u{user}; no binding created",
            target.package_name);
        Ok(())
    }

    fn dispatch_admin_command(&self, _command: DeviceAdminCommand, _admin: &ComponentName,
        _user: i32, _target: Option<&ComponentName>, _extras: Option<&DevicePolicyPersistableBundle>)
        -> Result<(), DevicePolicyError> {
        Err(DevicePolicyError::Environment(
            "DevicePolicy admin command requires the live D03 delivery path".to_owned()))
    }

    fn dispatch_financing_state_changed(&self, _package: &str, _user: i32)
        -> Result<(), DevicePolicyError> {
        Err(DevicePolicyError::Environment(
            "DevicePolicy financing-state broadcast requires the live D03 delivery path".to_owned()))
    }
}
