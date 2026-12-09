// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Exact bindApplication capability for the Native PermissionController image.

use super::native_image::{
    validate_remote_binder_descriptor, FfiLifecycleHostDispatchV2, FfiLifecycleRequestV2,
    FfiLifecycleResponseV2,
};
use binder::unstable_api::AIBinder;
use binder::{binder_impl::IBinderInternal, SpIBinder};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativePermissionControllerBinders::NativePermissionControllerBinders as WirePermissionControllerBinders;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard};

pub(crate) const PERMISSION_CONTROLLER_PACKAGE: &str = "com.android.permissioncontroller";
const VERSION: i32 = 1;
const ANDROID_USER_RANGE: u32 = 100_000;
const AID_APP_START: u32 = 10_000;

const PACKAGE_DESCRIPTOR: &str =
    "com.android.server.pm.nativepackage.INativePackagePermissionController";
const PERMISSION_DESCRIPTOR: &str =
    "com.android.server.pm.nativepermission.INativePermissionControllerBackend";
const PERMISSION_MANAGER_DESCRIPTOR: &str =
    "com.android.server.pm.nativepermission.INativePermissionManager";
const APP_OPS_DESCRIPTOR: &str =
    "com.android.server.appop.nativeappops.INativeAppOpsPermissionController";
const ROLE_DESCRIPTOR: &str = "com.android.role.nativerole.INativeRole";

const HOST_PACKAGE: u32 = 1;
const HOST_PERMISSION_BACKEND: u32 = 2;
const HOST_PERMISSION_MANAGER: u32 = 3;
const HOST_APP_OPS: u32 = 4;
const HOST_ROLE: u32 = 5;
const HOST_OK: i32 = 0;
const HOST_ERROR: i32 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PermissionControllerBinders {
    process_generation: u64,
    package_generation: u64,
    package_name: String,
    uid: u32,
    user_id: u32,
    package_service: SpIBinder,
    permission_service: SpIBinder,
    permission_manager: SpIBinder,
    app_ops_service: SpIBinder,
    role_service: SpIBinder,
}

impl PermissionControllerBinders {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_wire(
        wire: &WirePermissionControllerBinders,
        expected_process_generation: u64,
        package_name: &str,
        process_name: &str,
        uid: u32,
        user_id: u32,
        package_generation: u64,
        is_system_app: bool,
        persistent: bool,
        isolated: bool,
        sdk_sandbox: bool,
        restricted_backup_mode: bool,
    ) -> Result<Option<Self>, String> {
        if wire.version == 0 {
            if wire.processGeneration != 0
                || wire.packageGeneration != 0
                || !wire.packageName.is_empty()
                || wire.uid != 0
                || wire.userId != 0
                || wire.packageService.is_some()
                || wire.permissionService.is_some()
                || wire.permissionManager.is_some()
                || wire.appOpsService.is_some()
                || wire.roleService.is_some()
            {
                return Err(
                    "absent PermissionController capability carried non-empty fields".to_owned(),
                );
            }
            if package_name == PERMISSION_CONTROLLER_PACKAGE {
                return Err("PermissionController bind is missing its private Binders".to_owned());
            }
            return Ok(None);
        }
        if wire.version != VERSION {
            return Err(format!(
                "unsupported PermissionController Binder capability version {}",
                wire.version
            ));
        }
        if package_name != PERMISSION_CONTROLLER_PACKAGE
            || process_name != PERMISSION_CONTROLLER_PACKAGE
            || wire.packageName != package_name
            || !is_system_app
            || persistent
            || isolated
            || sdk_sandbox
            || restricted_backup_mode
            || uid % ANDROID_USER_RANGE < AID_APP_START
        {
            return Err(
                "PermissionController capability was directed outside its ordinary app process"
                    .to_owned(),
            );
        }
        let process_generation = u64::try_from(wire.processGeneration)
            .map_err(|_| "negative PermissionController process generation".to_owned())?;
        let carrier_package_generation = u64::try_from(wire.packageGeneration)
            .map_err(|_| "negative PermissionController Package generation".to_owned())?;
        let carrier_uid = u32::try_from(wire.uid)
            .map_err(|_| "negative PermissionController carrier UID".to_owned())?;
        let carrier_user_id = u32::try_from(wire.userId)
            .map_err(|_| "negative PermissionController carrier user".to_owned())?;
        if process_generation == 0
            || process_generation != expected_process_generation
            || carrier_package_generation == 0
            || carrier_package_generation != package_generation
            || carrier_uid != uid
            || carrier_user_id != user_id
        {
            return Err(
                "PermissionController capability does not match bind process/package identity"
                    .to_owned(),
            );
        }
        Ok(Some(Self {
            process_generation,
            package_generation: carrier_package_generation,
            package_name: wire.packageName.clone(),
            uid: carrier_uid,
            user_id: carrier_user_id,
            package_service: wire
                .packageService
                .clone()
                .ok_or_else(|| "PermissionController Package Binder is missing".to_owned())?,
            permission_service: wire
                .permissionService
                .clone()
                .ok_or_else(|| "PermissionController Permission Binder is missing".to_owned())?,
            permission_manager: wire.permissionManager.clone().ok_or_else(|| {
                "PermissionController PermissionManager Binder is missing".to_owned()
            })?,
            app_ops_service: wire
                .appOpsService
                .clone()
                .ok_or_else(|| "PermissionController AppOps Binder is missing".to_owned())?,
            role_service: wire
                .roleService
                .clone()
                .ok_or_else(|| "PermissionController Role Binder is missing".to_owned())?,
        }))
    }

    pub(crate) fn validate_descriptors(&self) -> Result<(), String> {
        let binders = [
            &self.package_service,
            &self.permission_service,
            &self.permission_manager,
            &self.app_ops_service,
            &self.role_service,
        ];
        for (index, binder) in binders.iter().enumerate() {
            if binders[..index].iter().any(|previous| *previous == *binder) {
                return Err(
                    "PermissionController capability reused one Binder for multiple owners"
                        .to_owned(),
                );
            }
        }
        validate_remote_binder_descriptor(&self.package_service, PACKAGE_DESCRIPTOR)?;
        validate_remote_binder_descriptor(&self.permission_service, PERMISSION_DESCRIPTOR)?;
        validate_remote_binder_descriptor(&self.permission_manager, PERMISSION_MANAGER_DESCRIPTOR)?;
        validate_remote_binder_descriptor(&self.app_ops_service, APP_OPS_DESCRIPTOR)?;
        validate_remote_binder_descriptor(&self.role_service, ROLE_DESCRIPTOR)
    }

    pub(crate) fn matches_bind(
        &self,
        process_generation: u64,
        package_generation: u64,
        package_name: &str,
        uid: u32,
        user_id: u32,
    ) -> bool {
        self.process_generation == process_generation
            && self.package_generation == package_generation
            && self.package_name == package_name
            && self.uid == uid
            && self.user_id == user_id
    }
}

struct CapabilitySlots {
    package_service: Option<SpIBinder>,
    permission_service: Option<SpIBinder>,
    permission_manager: Option<SpIBinder>,
    app_ops_service: Option<SpIBinder>,
    role_service: Option<SpIBinder>,
}

pub(crate) struct PermissionControllerApplicationHostCapability {
    slots: Mutex<CapabilitySlots>,
}

impl PermissionControllerApplicationHostCapability {
    pub(crate) fn new(binders: PermissionControllerBinders) -> Self {
        Self {
            slots: Mutex::new(CapabilitySlots {
                package_service: Some(binders.package_service),
                permission_service: Some(binders.permission_service),
                permission_manager: Some(binders.permission_manager),
                app_ops_service: Some(binders.app_ops_service),
                role_service: Some(binders.role_service),
            }),
        }
    }

    pub(crate) fn ffi_parts(&self) -> (*const c_void, Option<FfiLifecycleHostDispatchV2>) {
        (
            (self as *const Self).cast(),
            Some(permission_controller_application_host_dispatch),
        )
    }

    pub(crate) fn ensure_consumed(&self) -> Result<(), String> {
        let slots = lock_unpoisoned(&self.slots);
        if slots.package_service.is_none()
            && slots.permission_service.is_none()
            && slots.permission_manager.is_none()
            && slots.app_ops_service.is_none()
            && slots.role_service.is_none()
        {
            Ok(())
        } else {
            Err(
                "PermissionController image did not consume its complete constructor capability"
                    .to_owned(),
            )
        }
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

unsafe extern "C" fn permission_controller_application_host_dispatch(
    host_context: *const c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(capability) = host_context
            .cast::<PermissionControllerApplicationHostCapability>()
            .as_ref()
        else {
            return HOST_ERROR;
        };
        let Some(request) = request.as_ref() else {
            return HOST_ERROR;
        };
        let Some(response) = response.as_mut() else {
            return HOST_ERROR;
        };
        if request.struct_size != std::mem::size_of::<FfiLifecycleRequestV2>() as u32
            || request.payload_size != 0
            || !request.payload.is_null()
            || !request.host_context.is_null()
            || request.host_dispatch.is_some()
            || response.struct_size != std::mem::size_of::<FfiLifecycleResponseV2>() as u32
            || response.reserved != 0
            || response.payload_size != 0
            || response.error_size != 0
            || !response.binder.is_null()
        {
            return HOST_ERROR;
        }
        let mut slots = lock_unpoisoned(&capability.slots);
        let binder = match request.operation {
            HOST_PACKAGE => slots.package_service.take(),
            HOST_PERMISSION_BACKEND => slots.permission_service.take(),
            HOST_PERMISSION_MANAGER => slots.permission_manager.take(),
            HOST_APP_OPS => slots.app_ops_service.take(),
            HOST_ROLE => slots.role_service.take(),
            _ => return HOST_ERROR,
        };
        let Some(binder) = binder else {
            return HOST_ERROR;
        };
        if !binder.is_binder_alive() {
            return HOST_ERROR;
        }
        let raw = binder.as_raw();
        aibinder_inc_strong(raw);
        response.binder = raw.cast();
        HOST_OK
    }))
    .unwrap_or(HOST_ERROR)
}

extern "C" {
    #[link_name = "AIBinder_incStrong"]
    fn aibinder_inc_strong(binder: *mut AIBinder);
}
