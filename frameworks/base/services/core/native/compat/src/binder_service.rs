// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::{
    CompatAuthority, CompatError, CompatOverrideRemoval, CompatPackageOverride, PackageOverride,
    LOG_COMPAT_CHANGE, OVERRIDE_COMPAT_CHANGE_CONFIG,
    OVERRIDE_COMPAT_CHANGE_CONFIG_ON_RELEASE_BUILD,
};
use binder::{BinderFeatures, ExceptionCode, Interface, Status, StatusCode, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use native_platform_compat_aidl::aidl::com::android::server::compat::nativecompat::CompatOverrideParcel::CompatOverrideParcel;
use native_platform_compat_aidl::aidl::com::android::server::compat::nativecompat::CompatOverrideRemovalParcel::CompatOverrideRemovalParcel;
use native_platform_compat_aidl::aidl::com::android::server::compat::nativecompat::INativePlatformCompat::{
    BnNativePlatformCompat, INativePlatformCompat,
};
use std::ffi::CStr;
use std::fs::File;
use std::io::Write;
use std::sync::Arc;

pub struct NativePlatformCompatBinderService {
    authority: Arc<CompatAuthority>,
}

impl NativePlatformCompatBinderService {
    pub fn new(authority: Arc<CompatAuthority>) -> Self {
        Self { authority }
    }

    pub fn into_binder(self) -> Strong<dyn INativePlatformCompat> {
        use native_framework::native_compat_changes_client::{Complete, DESCRIPTOR, LocalCompat, Query, StatusRef};
        use std::ffi::c_void;
        // Local invocation owns the same authority, not another Binder or another state table.
        let local = Box::new(Self::new(self.authority.clone()));
        let binder = BnNativePlatformCompat::new_binder(self, BinderFeatures::default());
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<NativePlatformCompatBinderService>()));
        }
        unsafe extern "C" fn query(context: *mut c_void, query: *const Query,
            complete: Complete, output: *mut c_void) {
            let service = &*context.cast::<NativePlatformCompatBinderService>();
            let query = &*query;
            let result = if query.by_uid { service.isChangeEnabledByUid(query.change_id, query.uid) }
                else {
                    let package = if query.package.is_null() { None } else {
                        Some(std::slice::from_raw_parts(query.package, query.package_len))
                    };
                    service.isChangeEnabledByPackageName(query.change_id, package, query.user_id)
                };
            match result { Ok(value) => complete(output, value, StatusRef::OK),
                Err(error) => complete(output, false, StatusRef::borrow(&error)) }
        }
        static TABLE: LocalCompat = LocalCompat { query };
        assert!(unsafe { native_framework::native_framework_binder_client::attach_interface(&binder.as_binder(), DESCRIPTOR,
            Box::into_raw(local).cast(), (&TABLE as *const LocalCompat).cast(), release) });
        binder
    }

    fn transaction(&self) -> BinderTransactionContext {
        BinderTransactionContext::capture()
    }

    fn enforce_debug_override_permission(
        &self,
        transaction: BinderTransactionContext,
    ) -> Result<bool, CompatError> {
        self.authority.enforce_permission(
            OVERRIDE_COMPAT_CHANGE_CONFIG,
            transaction.calling_pid(),
            transaction.calling_uid(),
        )?;
        self.authority.has_permission(
            OVERRIDE_COMPAT_CHANGE_CONFIG_ON_RELEASE_BUILD,
            transaction.calling_pid(),
            transaction.calling_uid(),
        )
    }
}

impl Interface for NativePlatformCompatBinderService {
    fn dump(&self, file: &File, _args: &[&CStr]) -> std::result::Result<(), StatusCode> {
        let transaction = self.transaction();
        let denial = self
            .authority
            .check_dump_access(transaction.calling_pid(), transaction.calling_uid())
            .map_err(compat_dump_status)?;
        let mut output = file;
        if let Some(denial) = denial {
            writeln!(output, "{denial}").map_err(|_| StatusCode::FAILED_TRANSACTION)?;
            return Ok(());
        }
        for line in self.authority.dump_config_lines() {
            writeln!(output, "{line}").map_err(|_| StatusCode::FAILED_TRANSACTION)?;
        }
        Ok(())
    }
}

impl INativePlatformCompat for NativePlatformCompatBinderService {
    fn r#reportChangeByPackageName(
        &self,
        change_id: i64,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        self.authority
            .enforce_permission(
                LOG_COMPAT_CHANGE,
                transaction.calling_pid(),
                transaction.calling_uid(),
            )
            .map_err(compat_status)?;
        self.authority
            .report_change_by_package_name(change_id, package_name, user_id)
            .map_err(compat_status)
    }

    fn r#reportChangeByUid(&self, change_id: i64, uid: i32) -> binder::Result<()> {
        let transaction = self.transaction();
        self.authority
            .enforce_permission(
                LOG_COMPAT_CHANGE,
                transaction.calling_pid(),
                transaction.calling_uid(),
            )
            .map_err(compat_status)?;
        self.authority.report_change_by_uid(change_id, uid);
        Ok(())
    }

    fn r#isChangeEnabledByPackageName(
        &self,
        change_id: i64,
        package_name: Option<&[u16]>,
        user_id: i32,
    ) -> binder::Result<bool> {
        let transaction = self.transaction();
        self.authority
            .enforce_query_permissions(transaction.calling_pid(), transaction.calling_uid())
            .map_err(compat_status)?;
        self.authority
            .is_change_enabled_by_package_name_nullable(change_id, package_name, user_id)
            .map_err(compat_status)
    }

    fn r#isChangeEnabledByUid(&self, change_id: i64, uid: i32) -> binder::Result<bool> {
        let transaction = self.transaction();
        self.authority
            .is_change_enabled_by_uid_for_caller(change_id, uid, transaction.calling_pid(), transaction.calling_uid())
            .map_err(compat_status)
    }

    fn r#setOverrides(
        &self,
        package_name: &str,
        enabled_change_ids: &[i64],
        disabled_change_ids: &[i64],
        kill_package: bool,
    ) -> binder::Result<()> {
        let has_release_permission = self
            .enforce_debug_override_permission(self.transaction())
            .map_err(compat_status)?;
        self.authority
            .set_overrides(
                package_name,
                enabled_change_ids.iter().copied(),
                disabled_change_ids.iter().copied(),
                has_release_permission,
                kill_package,
            )
            .map_err(compat_status)
    }

    fn r#clearOverride(
        &self,
        change_id: i64,
        package_name: &str,
        kill_package: bool,
    ) -> binder::Result<bool> {
        let has_release_permission = self
            .enforce_debug_override_permission(self.transaction())
            .map_err(compat_status)?;
        self.authority
            .clear_override(
                change_id,
                package_name,
                has_release_permission,
                kill_package,
            )
            .map_err(compat_status)
    }

    fn r#clearOverrides(&self, package_name: &str, kill_package: bool) -> binder::Result<()> {
        let has_release_permission = self
            .enforce_debug_override_permission(self.transaction())
            .map_err(compat_status)?;
        self.authority
            .clear_overrides(package_name, has_release_permission, kill_package)
            .map_err(compat_status)
    }

    fn r#setTargetSdkChanges(
        &self,
        package_name: &str,
        target_sdk_version: i32,
        enabled: bool,
    ) -> binder::Result<i32> {
        let has_release_permission = self
            .enforce_debug_override_permission(self.transaction())
            .map_err(compat_status)?;
        self.authority
            .set_target_sdk_changes(
                package_name,
                target_sdk_version,
                enabled,
                has_release_permission,
            )
            .map_err(compat_status)
    }

    fn r#putAllOverridesOnReleaseBuilds(
        &self,
        overrides: &[CompatOverrideParcel],
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        self.authority
            .enforce_permission(
                OVERRIDE_COMPAT_CHANGE_CONFIG_ON_RELEASE_BUILD,
                transaction.calling_pid(),
                transaction.calling_uid(),
            )
            .map_err(compat_status)?;
        let overrides = overrides
            .iter()
            .map(|entry| {
                Ok(CompatPackageOverride {
                    package_name: entry.r#packageName.clone(),
                    change_id: entry.r#changeId,
                    package_override: PackageOverride::new(
                        entry.r#minVersionCode,
                        entry.r#maxVersionCode,
                        entry.r#enabled,
                    )?,
                })
            })
            .collect::<Result<Vec<_>, CompatError>>()
            .map_err(compat_status)?;
        self.authority
            .put_release_overrides(overrides)
            .map_err(compat_status)
    }

    fn r#removeAllOverridesOnReleaseBuilds(
        &self,
        removals: &[CompatOverrideRemovalParcel],
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        self.authority
            .enforce_permission(
                OVERRIDE_COMPAT_CHANGE_CONFIG_ON_RELEASE_BUILD,
                transaction.calling_pid(),
                transaction.calling_uid(),
            )
            .map_err(compat_status)?;
        self.authority
            .remove_release_overrides(removals.iter().map(|entry| CompatOverrideRemoval {
                package_name: entry.r#packageName.clone(),
                change_id: entry.r#changeId,
            }))
            .map_err(compat_status)
    }
}

fn compat_status(error: CompatError) -> Status {
    let message = error.to_string();
    match error {
        CompatError::Binder(error) => *error,
        CompatError::Cache(error) => {
            // Retain the same original Throwable/capture; opaque failures stay opaque.
            native_framework::native_binder_failure_sdk::callback_failure_with_status(
                error.into_failure(), Status::from(StatusCode::UNKNOWN_ERROR))
        },
        CompatError::Security(_) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        CompatError::InvalidArgument(_) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
        }
        CompatError::NotReady(_) | CompatError::Package(_) | CompatError::Failed(_) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
        }
    }
}

fn compat_dump_status(error: CompatError) -> StatusCode {
    match error {
        CompatError::Binder(error) => match error.exception_code() {
            ExceptionCode::SECURITY => StatusCode::PERMISSION_DENIED,
            ExceptionCode::ILLEGAL_ARGUMENT => StatusCode::BAD_VALUE,
            _ => StatusCode::FAILED_TRANSACTION,
        },
        CompatError::Security(_) => StatusCode::PERMISSION_DENIED,
        CompatError::InvalidArgument(_) => StatusCode::BAD_VALUE,
        CompatError::NotReady(_) | CompatError::Package(_) | CompatError::Failed(_) | CompatError::Cache(_) => {
            StatusCode::FAILED_TRANSACTION
        }
    }
}
