// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps-owned Binder backend for the Native PermissionController.
//!
//! Calls stay synchronous on the Binder thread. Accepted mode mutations must enqueue AppOps'
//! ActivityManager owner delayed write before the cloned state is published; this module creates no thread.

use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsPermissionController::{
    BnNativeAppOpsPermissionController, INativeAppOpsPermissionController,
};
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::OneTimeAppOpMutation::OneTimeAppOpMutation as AidlAppOpMutation;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::RoleAppOpState::RoleAppOpState as AidlRoleAppOpState;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::RuntimePermissionBackupAppOpMutation::RuntimePermissionBackupAppOpMutation as AidlRuntimePermissionBackupAppOpMutation;
use crate::native_appops_runtime::{
    AppOpsManagementEnvironment, AppOpsModeOwner, AppOpsOwnerError, AppOpsRestrictionError,
};
use crate::native_appops_state::{AppOpsMutationError, AppOpsStateError, UidModeMutation, PER_USER_RANGE};
use crate::native_permission_client::RolePermissionPackageSource;
use std::sync::Arc;

/// AppOps Binder facade used only by the Native PermissionController process.
pub struct NativeAppOpsPermissionControllerService {
    owner: AppOpsModeOwner,
    role_packages: Arc<dyn RolePermissionPackageSource>,
    management: Arc<dyn AppOpsManagementEnvironment>,
    allowed_controller_app_id: u32,
}

impl NativeAppOpsPermissionControllerService {
    /// Creates an unpublished AppOps owner service.
    pub fn new(
        owner: AppOpsModeOwner,
        role_packages: Arc<dyn RolePermissionPackageSource>,
        management: Arc<dyn AppOpsManagementEnvironment>,
        allowed_controller_app_id: u32,
    ) -> Result<Self, String> {
        if allowed_controller_app_id >= PER_USER_RANGE {
            return Err(format!(
                "PermissionController appId {allowed_controller_app_id} is outside Android range"
            ));
        }
        Ok(Self {
            owner,
            role_packages,
            management,
            allowed_controller_app_id,
        })
    }

    /// Wraps the owner facade without publishing a Binder service name.
    pub fn into_binder(self) -> Strong<dyn INativeAppOpsPermissionController> {
        BnNativeAppOpsPermissionController::new_binder(self, BinderFeatures::default())
    }

    fn enforce_controller(&self, transaction: &BinderTransactionContext) -> binder::Result<()> {
        let calling_uid = transaction.calling_uid();
        if calling_uid % PER_USER_RANGE == self.allowed_controller_app_id {
            Ok(())
        } else {
            Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "UID {calling_uid} is not the configured Native PermissionController"
                )),
            ))
        }
    }

    fn role_package_matches(&self, uid: u32, package_name: &str) -> binder::Result<bool> {
        let user_id = uid / PER_USER_RANGE;
        let Some(package) = self
            .role_packages
            .role_permission_package_snapshot(user_id, package_name)
            .map_err(|error| {
                illegal_state(format!("Package owner rejected AppOps Role snapshot: {error}"))
            })?
        else {
            return Ok(false);
        };
        let expected_uid = user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(package.app_id()))
            .ok_or_else(|| illegal_state("Package owner returned an overflowing Android UID"))?;
        if expected_uid != uid {
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "package {package_name:?} belongs to UID {expected_uid}, not {uid}"
                )),
            ));
        }
        Ok(true)
    }

    /// Revalidates the only Package fact AppOps needs for the backup endpoint. The injected
    /// Package source remains authoritative and no package result is retained after this call.
    fn revalidate_runtime_permission_backup_package(
        &self,
        uid: u32,
        package_name: &str,
    ) -> binder::Result<()> {
        let user_id = uid / PER_USER_RANGE;
        let package = self
            .role_packages
            .role_permission_package_snapshot(user_id, package_name)
            .map_err(|error| {
                illegal_state(format!(
                    "Package owner rejected runtime-permission backup AppOps snapshot: {error}"
                ))
            })?
            .ok_or_else(|| {
                illegal_state(format!(
                    "Package owner no longer has runtime-permission backup package {package_name:?} for user {user_id}"
                ))
            })?;
        let expected_uid = user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(package.app_id()))
            .ok_or_else(|| illegal_state("Package owner returned an overflowing Android UID"))?;
        if expected_uid != uid {
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "runtime-permission backup package {package_name:?} belongs to UID {expected_uid}, not {uid}"
                )),
            ));
        }
        Ok(())
    }

    fn role_state(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
    ) -> binder::Result<AidlRoleAppOpState> {
        Ok(AidlRoleAppOpState {
            r#opName: self
                .owner
                .public_name(code)
                .map_err(owner_status)?
                .to_owned(),
            r#rawMode: self
                .owner
                .raw_mode(uid, package_name, code)
                .map_err(owner_status)?,
            r#defaultMode: self.owner.default_mode(code).map_err(owner_status)?,
        })
    }

    fn role_code(&self, op_name: &str) -> binder::Result<u32> {
        self.owner
            .code_for_name(op_name)
            .ok_or_else(|| illegal_argument(format!("unknown API-34 app-op {op_name:?}")))
    }
}

impl Interface for NativeAppOpsPermissionControllerService {}

impl INativeAppOpsPermissionController for NativeAppOpsPermissionControllerService {
    fn r#applyOneTimeAppOpBatch(
        &self,
        uid: i32,
        package_name: &str,
        mutations: &[AidlAppOpMutation],
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.enforce_controller(&transaction)?;
        let uid = parse_uid(uid)?;
        let mutations = mutations
            .iter()
            .map(|mutation| UidModeMutation {
                op_name: mutation.r#opName.clone(),
                expected_mode: mutation.r#expectedMode,
                mode: mutation.r#mode,
            })
            .collect::<Vec<_>>();
        self.owner
            .apply_uid_mode_batch(uid, package_name, &mutations)
            .map_err(owner_status)?;
        Ok(())
    }

    fn r#applyRuntimePermissionBackupAppOpBatch(
        &self,
        uid: i32,
        package_name: &str,
        mutations: &[AidlRuntimePermissionBackupAppOpMutation],
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.enforce_controller(&transaction)?;
        let uid = parse_uid(uid)?;
        self.revalidate_runtime_permission_backup_package(uid, package_name)?;
        let mutations = mutations
            .iter()
            .map(|mutation| UidModeMutation {
                op_name: mutation.r#opName.clone(),
                expected_mode: mutation.r#expectedRawMode,
                mode: mutation.mode,
            })
            .collect::<Vec<_>>();
        self.owner
            .apply_runtime_permission_backup_uid_mode_batch(
                uid,
                package_name,
                &mutations,
                self.management.as_ref(),
                || {
                    self.revalidate_runtime_permission_backup_package(uid, package_name)
                        .map_err(|error| {
                            format!(
                                "Package/User changed during runtime-permission AppOps restore: {error:?}"
                            )
                        })
                },
            )
            .map_err(owner_status)?;
        Ok(())
    }

    fn r#getRoleAppOp(
        &self,
        uid: i32,
        package_name: &str,
        op_name: &str,
    ) -> binder::Result<Option<AidlRoleAppOpState>> {
        let transaction = BinderTransactionContext::capture();
        self.enforce_controller(&transaction)?;
        let uid = parse_uid(uid)?;
        let code = self.role_code(op_name)?;
        if !self.role_package_matches(uid, package_name)? {
            return Ok(None);
        }
        self.role_state(uid, package_name, code).map(Some)
    }

    fn r#setRoleUidMode(
        &self,
        uid: i32,
        package_name: &str,
        op_name: &str,
        mode: i32,
    ) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.enforce_controller(&transaction)?;
        let uid = parse_uid(uid)?;
        let code = self.role_code(op_name)?;
        if !self.role_package_matches(uid, package_name)? {
            return Ok(false);
        }
        if self
            .owner
            .raw_mode(uid, package_name, code)
            .map_err(owner_status)?
            == mode
        {
            return Ok(false);
        }
        self.owner
            .set_uid_mode(uid, code, mode)
            .map_err(owner_status)?;
        Ok(true)
    }

    fn r#setRolePackageMode(
        &self,
        uid: i32,
        package_name: &str,
        op_name: &str,
        mode: i32,
    ) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.enforce_controller(&transaction)?;
        let uid = parse_uid(uid)?;
        let code = self.role_code(op_name)?;
        if !self.role_package_matches(uid, package_name)? {
            return Ok(false);
        }
        if self
            .owner
            .raw_mode(uid, package_name, code)
            .map_err(owner_status)?
            == mode
        {
            return Ok(false);
        }
        self.owner
            .set_package_mode_for_uid(uid, package_name, code, mode)
            .map_err(owner_status)?;
        // RoleController's helper reports a change from the pre-call raw mode, even when an
        // existing UID override prevents this package-layer write from changing effective state.
        Ok(true)
    }
}

fn parse_uid(uid: i32) -> binder::Result<u32> {
    u32::try_from(uid).map_err(|_| illegal_argument("negative Android UID"))
}

fn owner_status(error: AppOpsOwnerError) -> Status {
    let message = error.to_string();
    match error {
        AppOpsOwnerError::Mutation(
            AppOpsMutationError::UnknownPermissionOp(_)
            | AppOpsMutationError::DuplicateOp(_)
            | AppOpsMutationError::State(AppOpsStateError::UnknownOpCode(_))
            | AppOpsMutationError::State(AppOpsStateError::InvalidUid(_))
            | AppOpsMutationError::State(AppOpsStateError::InvalidUserId(_))
            | AppOpsMutationError::State(AppOpsStateError::InvalidMode(_)),
        )
        | AppOpsOwnerError::State(AppOpsStateError::UnknownOpCode(_))
        | AppOpsOwnerError::State(AppOpsStateError::InvalidUid(_))
        | AppOpsOwnerError::State(AppOpsStateError::InvalidUserId(_))
        | AppOpsOwnerError::State(AppOpsStateError::InvalidMode(_))
        | AppOpsOwnerError::Restriction(AppOpsRestrictionError::State(
            AppOpsStateError::UnknownOpCode(_)
            | AppOpsStateError::InvalidUid(_)
            | AppOpsStateError::InvalidUserId(_)
            | AppOpsStateError::InvalidMode(_),
        )) => illegal_argument(message),
        AppOpsOwnerError::Mutation(AppOpsMutationError::StaleMode { .. })
        | AppOpsOwnerError::Queue(_)
        | AppOpsOwnerError::Environment(_) => illegal_state(message),
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_appops_runtime::{
        AppOpsActivityManagerQueue, AppOpsIncomingUserError, AppOpsManagementEnvironment,
        AppOpsModeAuthority, AppOpsResetChange, AppOpsResetEnvironment,
    };
    use crate::native_appops_state::{
        AppOpCatalog, AppOpsFiles, AppOpsState, MODE_ALLOWED, MODE_DEFAULT, MODE_IGNORED,
    };
    use crate::native_permission_client::RolePermissionPackageSnapshot;
    use std::sync::Arc;

    struct FakeRolePackages;

    struct FakeManagement;

    impl AppOpsResetEnvironment for FakeManagement {
        fn packages_for_uid(&self, _uid: u32) -> Result<Vec<String>, String> {
            Ok(vec!["com.example".to_owned()])
        }

        fn package_uid(&self, _user_id: u32, _package_name: &str) -> Result<Option<u32>, String> {
            Ok(Some(10_123))
        }

        fn is_uid_op_granted_by_role(&self, _uid: u32, _code: u32) -> Result<bool, String> {
            Ok(false)
        }

        fn is_package_op_granted_by_role(
            &self,
            _package_name: &str,
            _uid: u32,
            _code: u32,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn should_defer_reset_to_device_policy(&self, _code: u32) -> Result<bool, String> {
            Ok(false)
        }

        fn defer_reset_to_device_policy(
            &self,
            _code: u32,
            _requested_package_name: Option<&str>,
            _requested_user_id: i32,
        ) -> Result<(), String> {
            Ok(())
        }

        fn notify_mode_changed_sync(&self, _change: &AppOpsResetChange) -> Result<(), String> {
            Ok(())
        }
    }

    impl AppOpsManagementEnvironment for FakeManagement {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn handle_reset_all_modes_incoming_user(
            &self,
            requested_user_id: i32,
        ) -> Result<i32, AppOpsIncomingUserError> {
            Ok(requested_user_id)
        }

        fn package_uid_including_uninstalled(
            &self,
            _user_id: i32,
            _package_name: &str,
        ) -> Result<Option<u32>, String> {
            Ok(Some(10_123))
        }

        fn update_permission_revoked_compat(
            &self,
            _uid: u32,
            _switch_code: u32,
            _mode: i32,
        ) -> Result<(), String> {
            Ok(())
        }

        fn notify_mode_changed(
            &self,
            _code: u32,
            _uid: u32,
            _package_name: Option<&str>,
            _mode: i32,
            _previous_mode: i32,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    impl RolePermissionPackageSource for FakeRolePackages {
        fn role_permission_package_snapshot(
            &self,
            user_id: u32,
            package_name: &str,
        ) -> Result<Option<RolePermissionPackageSnapshot>, String> {
            Ok((user_id == 0 && package_name == "com.example").then(|| {
                RolePermissionPackageSnapshot::new(
                    10_123,
                    34,
                    false,
                    ["android.permission.CAMERA".to_owned()],
                )
            }))
        }
    }

    fn fixture() -> (
        NativeAppOpsPermissionControllerService,
        AppOpsModeOwner,
        AppOpsActivityManagerQueue,
    ) {
        let catalog = AppOpCatalog::api34(MODE_DEFAULT).unwrap();
        let authority = AppOpsModeAuthority::new(
            AppOpsState::default(),
            AppOpsFiles::new("/data/local/tmp/native-appops-unpublished.xml"),
            catalog,
        );
        let main = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let owner = AppOpsModeOwner::new(authority, main.handle());
        let calling_app_id = ThreadState::get_calling_uid() % PER_USER_RANGE;
        (
            NativeAppOpsPermissionControllerService::new(
                owner.clone(),
                Arc::new(FakeRolePackages),
                Arc::new(FakeManagement),
                calling_app_id,
            )
            .unwrap(),
            owner,
            main,
        )
    }

    fn mutation(expected_mode: i32, mode: i32) -> AidlAppOpMutation {
        AidlAppOpMutation {
            r#opName: "android:camera".to_owned(),
            r#expectedMode: expected_mode,
            mode,
        }
    }

    #[test]
    fn optimistic_batch_schedules_before_state_publication() {
        let (service, owner, main) = fixture();
        assert_eq!(owner.raw_mode(10_123, "com.example", 26).unwrap(), MODE_ALLOWED);

        service
            .r#applyOneTimeAppOpBatch(
                10_123,
                "com.example",
                &[mutation(MODE_ALLOWED, MODE_IGNORED)],
            )
            .unwrap();
        assert!(main.handle().is_write_scheduled());
        assert_eq!(
            owner.raw_mode(10_123, "com.example", 26).unwrap(),
            MODE_IGNORED
        );
    }

    #[test]
    fn stale_or_closed_queue_rejection_never_partially_changes_state() {
        let (service, owner, main) = fixture();
        assert_eq!(
            service
                .r#applyOneTimeAppOpBatch(
                    10_123,
                    "com.example",
                    &[mutation(MODE_IGNORED, MODE_ALLOWED)],
                )
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_STATE
        );
        assert_eq!(
            owner.raw_mode(10_123, "com.example", 26).unwrap(),
            MODE_ALLOWED
        );

        main.quit(false);
        assert_eq!(
            service
                .r#applyOneTimeAppOpBatch(
                    10_123,
                    "com.example",
                    &[mutation(MODE_ALLOWED, MODE_IGNORED)],
                )
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_STATE
        );
        assert_eq!(
            owner.raw_mode(10_123, "com.example", 26).unwrap(),
            MODE_ALLOWED
        );
    }

    #[test]
    fn role_snapshot_and_sequential_uid_package_modes_match_raw_helper_semantics() {
        let (service, owner, _main) = fixture();
        let snapshot = service
            .r#getRoleAppOp(10_123, "com.example", "android:camera")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.r#opName, "android:camera");
        assert_eq!(snapshot.r#rawMode, MODE_ALLOWED);
        assert_eq!(snapshot.r#defaultMode, MODE_ALLOWED);

        assert!(service
            .r#setRoleUidMode(10_123, "com.example", "android:camera", MODE_IGNORED)
            .unwrap());
        assert!(!service
            .r#setRoleUidMode(10_123, "com.example", "android:camera", MODE_IGNORED)
            .unwrap());
        assert_eq!(
            owner.raw_mode(10_123, "com.example", 26).unwrap(),
            MODE_IGNORED
        );

        // Java returns true after calling setMode because the raw UID override differs, even
        // though the package layer already has the requested default mode.
        assert!(service
            .r#setRolePackageMode(10_123, "com.example", "android:camera", MODE_ALLOWED)
            .unwrap());
        assert_eq!(
            service
                .r#getRoleAppOp(10_123, "com.example", "missing")
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );
        assert_eq!(
            service
                .r#getRoleAppOp(10_124, "com.example", "android:camera")
                .unwrap_err()
                .exception_code(),
            ExceptionCode::SECURITY
        );
    }

    #[test]
    fn rejects_invalid_uid_and_unconfigured_binder_caller() {
        let (service, owner, _main) = fixture();
        assert_eq!(
            service
                .r#applyOneTimeAppOpBatch(-1, "com.example", &[])
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );

        let disallowed = (ThreadState::get_calling_uid() % PER_USER_RANGE + 1) % PER_USER_RANGE;
        let rejected = NativeAppOpsPermissionControllerService::new(
            owner,
            Arc::new(FakeRolePackages),
            Arc::new(FakeManagement),
            disallowed,
        )
        .unwrap();
        assert_eq!(
            rejected
                .r#applyOneTimeAppOpBatch(10_123, "com.example", &[])
                .unwrap_err()
                .exception_code(),
            ExceptionCode::SECURITY
        );
    }
}
