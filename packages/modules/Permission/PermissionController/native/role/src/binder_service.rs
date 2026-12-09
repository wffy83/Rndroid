// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Binder facade for PermissionController's RoleControllerService endpoint.

use crate::service::{
    RoleControllerCallbackDelivery, RoleControllerResultCallback, RoleControllerService,
    RoleControllerServiceError,
};
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_binder_process::BinderTransactionContext;
use native_role_controller_aidl::aidl::com::android::permissioncontroller::role::nativerolecontroller::INativeRoleController::{
    BnNativeRoleController, INativeRoleController,
};
use native_role_controller_aidl::aidl::com::android::permissioncontroller::role::nativerolecontroller::INativeRoleControllerCallback::INativeRoleControllerCallback;

struct BinderResultCallback {
    callback: Strong<dyn INativeRoleControllerCallback>,
}

impl RoleControllerResultCallback for BinderResultCallback {
    fn send_result(self: Box<Self>, successful: bool) -> RoleControllerCallbackDelivery {
        match self.callback.r#onResult(successful) {
            Ok(()) => RoleControllerCallbackDelivery::Submitted,
            Err(error) => {
                RoleControllerCallbackDelivery::RecipientDeadOrRejected(error.to_string())
            }
        }
    }
}

/// Binder object bound by the Native PermissionController Role component host.
pub struct NativeRoleControllerService {
    service: RoleControllerService,
}

impl NativeRoleControllerService {
    pub fn new(service: RoleControllerService) -> Self {
        Self { service }
    }

    pub fn into_binder(self) -> Strong<dyn INativeRoleController> {
        BnNativeRoleController::new_binder(self, BinderFeatures::default())
    }
}

impl Interface for NativeRoleControllerService {}

impl INativeRoleController for NativeRoleControllerService {
    fn r#grantDefaultRoles(
        &self,
        callback: &Strong<dyn INativeRoleControllerCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service
            .grant_default_roles(transaction.calling_uid(), callback_box(callback))
            .map_err(service_status)
    }

    fn r#onAddRoleHolder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: &Strong<dyn INativeRoleControllerCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service
            .add_role_holder(
                transaction.calling_uid(),
                role_name,
                package_name,
                flags,
                callback_box(callback),
            )
            .map_err(service_status)
    }

    fn r#onRemoveRoleHolder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: &Strong<dyn INativeRoleControllerCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service
            .remove_role_holder(
                transaction.calling_uid(),
                role_name,
                package_name,
                flags,
                callback_box(callback),
            )
            .map_err(service_status)
    }

    fn r#onClearRoleHolders(
        &self,
        role_name: &str,
        flags: i32,
        callback: &Strong<dyn INativeRoleControllerCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service
            .clear_role_holders(
                transaction.calling_uid(),
                role_name,
                flags,
                callback_box(callback),
            )
            .map_err(service_status)
    }

    fn r#isApplicationQualifiedForRole(
        &self,
        role_name: &str,
        package_name: &str,
        callback: &Strong<dyn INativeRoleControllerCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service
            .is_application_qualified_for_role(
                transaction.calling_uid(),
                transaction.calling_pid(),
                role_name,
                package_name,
                callback_box(callback),
            )
            .map_err(service_status)
    }

    fn r#isApplicationVisibleForRole(
        &self,
        role_name: &str,
        package_name: &str,
        callback: &Strong<dyn INativeRoleControllerCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service
            .is_application_visible_for_role(
                transaction.calling_uid(),
                transaction.calling_pid(),
                role_name,
                package_name,
                callback_box(callback),
            )
            .map_err(service_status)
    }

    fn r#isRoleVisible(
        &self,
        role_name: &str,
        callback: &Strong<dyn INativeRoleControllerCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service
            .is_role_visible(
                transaction.calling_uid(),
                transaction.calling_pid(),
                role_name,
                callback_box(callback),
            )
            .map_err(service_status)
    }
}

fn callback_box(
    callback: &Strong<dyn INativeRoleControllerCallback>,
) -> Box<dyn RoleControllerResultCallback> {
    Box::new(BinderResultCallback {
        callback: callback.clone(),
    })
}

fn service_status(error: RoleControllerServiceError) -> Status {
    match error {
        RoleControllerServiceError::Security(message) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        RoleControllerServiceError::InvalidArgument(message) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
        }
        RoleControllerServiceError::PermissionCheck(message)
        | RoleControllerServiceError::Shutdown(message) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
        }
    }
}
