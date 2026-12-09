// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canonical Framework Binder stubs for PermissionCheckerManager and PermissionManager.
//! The non-generic allocators share the same canonical class as Framework FromIBinder;
//! their only state is the actual system-server implementation, never permission authority.
use binder::{BinderFeatures, Interface, Strong};
use std::sync::Arc;
use crate::native_attribution_source_client::StateObject;
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState
    as WireAttributionSourceState;
use super::checker_binder::{BnPermissionChecker, IPermissionChecker};
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::{
    INativePermissionManager::{BnNativePermissionManager, INativePermissionManager},
    INativeOnPermissionsChangeListener::INativeOnPermissionsChangeListener,
    NativePermissionDefinition::NativePermissionDefinition,
    NativePermissionGroup::NativePermissionGroup,
    NativeSplitPermission::NativeSplitPermission,
};

/// Issues the original service through this Framework's canonical Stub class.
pub fn create_permission_checker_binder(service: Arc<dyn IPermissionChecker>) -> Strong<dyn IPermissionChecker> {
    BnPermissionChecker::new_binder(PermissionCheckerStub(service), BinderFeatures::default())
}
struct PermissionCheckerStub(Arc<dyn IPermissionChecker>);
impl Interface for PermissionCheckerStub {}
impl IPermissionChecker for PermissionCheckerStub {
    fn check_permission(
        &self,
        permission: &str,
        attribution_source: &StateObject,
        message: Option<&str>,
        for_data_delivery: bool,
        start_data_delivery: bool,
        from_datasource: bool,
        attributed_op: i32,
    ) -> binder::Result<i32> {
        self.0.check_permission(permission, attribution_source, message, for_data_delivery, start_data_delivery, from_datasource, attributed_op)
    }
    fn finish_data_delivery(
        &self,
        op: i32,
        attribution_source: &StateObject,
        from_datasource: bool,
    ) -> binder::Result<()> {
        self.0.finish_data_delivery(op, attribution_source, from_datasource)
    }
    fn check_op(
        &self,
        op: i32,
        attribution_source: &StateObject,
        message: Option<&str>,
        for_data_delivery: bool,
        start_data_delivery: bool,
    ) -> binder::Result<i32> {
        self.0.check_op(op, attribution_source, message, for_data_delivery, start_data_delivery)
    }
}

/// Issues the original service through this Framework's canonical Stub class.
pub fn create_permission_manager_binder(service: Arc<dyn INativePermissionManager>) -> Strong<dyn INativePermissionManager> {
    BnNativePermissionManager::new_binder(PermissionManagerStub(service), BinderFeatures::default())
}
struct PermissionManagerStub(Arc<dyn INativePermissionManager>);
impl Interface for PermissionManagerStub {}
impl INativePermissionManager for PermissionManagerStub {
    fn r#getPermissionGroup(&self, group_name: &str)
        -> binder::Result<Option<NativePermissionGroup>>
    {
        self.0.r#getPermissionGroup(group_name)
    }
    fn r#getPermissionGroups(&self) -> binder::Result<Vec<NativePermissionGroup>> {
        self.0.r#getPermissionGroups()
    }
    fn r#getPermissionDefinition(
        &self,
        permission_name: &str,
        operation_package_name: &str,
    ) -> binder::Result<Option<NativePermissionDefinition>> {
        self.0.r#getPermissionDefinition(permission_name, operation_package_name)
    }
    fn r#queryPermissionDefinitions(
        &self,
        group_name: Option<&str>,
    ) -> binder::Result<Vec<NativePermissionDefinition>> {
        self.0.r#queryPermissionDefinitions(group_name)
    }
    fn r#checkPackagePermission(
        &self,
        package_name: Option<&str>,
        permission_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32> {
        self.0.r#checkPackagePermission(package_name, permission_name, user_id)
    }
    fn r#checkUidPermission(&self, uid: i32, permission_name: &str) -> binder::Result<i32> {
        self.0.r#checkUidPermission(uid, permission_name)
    }
    fn r#getGidsForUid(&self, uid: i32) -> binder::Result<Vec<i32>> {
        self.0.r#getGidsForUid(uid)
    }
    fn r#getAppOpPermissionPackages(&self, permission_name: &str) -> binder::Result<Vec<String>> {
        self.0.r#getAppOpPermissionPackages(permission_name)
    }
    fn r#getSplitPermissions(&self) -> binder::Result<Vec<NativeSplitPermission>> {
        self.0.r#getSplitPermissions()
    }
    fn r#addDynamicPermission(
        &self,
        permission_name: &str,
        protection_level: i32,
        flags: i32,
        group_name: Option<&str>,
        non_localized_label: &str,
        non_localized_description: Option<&str>,
        async_write: bool,
    ) -> binder::Result<bool> {
        self.0.r#addDynamicPermission(permission_name, protection_level, flags, group_name, non_localized_label, non_localized_description, async_write)
    }
    fn r#removeDynamicPermission(&self, permission_name: &str) -> binder::Result<()> {
        self.0.r#removeDynamicPermission(permission_name)
    }
    fn r#getPermissionFlags(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<i32> {
        self.0.r#getPermissionFlags(package_name, permission_name, user_id)
    }
    fn r#updatePermissionFlags(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
        flag_mask: i32,
        flag_values: i32,
        check_adjust_policy_permission: bool,
    ) -> binder::Result<bool> {
        self.0.r#updatePermissionFlags(package_name, permission_name, user_id, flag_mask, flag_values, check_adjust_policy_permission)
    }
    fn r#grantRuntimePermission(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<bool> {
        self.0.r#grantRuntimePermission(package_name, permission_name, user_id)
    }
    fn r#updatePermissionFlagsForAllApps(
        &self,
        user_id: i32,
        flag_mask: i32,
        flag_values: i32,
    ) -> binder::Result<bool> {
        self.0.r#updatePermissionFlagsForAllApps(user_id, flag_mask, flag_values)
    }
    fn r#revokeRuntimePermission(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
        reason: Option<&str>,
    ) -> binder::Result<bool> {
        self.0.r#revokeRuntimePermission(package_name, permission_name, user_id, reason)
    }
    fn r#shouldShowRequestPermissionRationale(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<bool> {
        self.0.r#shouldShowRequestPermissionRationale(package_name, permission_name, user_id)
    }
    fn r#isPermissionRevokedByPolicy(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<bool> {
        self.0.r#isPermissionRevokedByPolicy(package_name, permission_name, user_id)
    }
    fn r#getAllowlistedRestrictedPermissions(
        &self,
        package_name: &str,
        allowlist_flags: i32,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        self.0.r#getAllowlistedRestrictedPermissions(package_name, allowlist_flags, user_id)
    }
    fn r#setAllowlistedRestrictedPermission(
        &self,
        package_name: &str,
        permission_name: &str,
        allowlist_flags: i32,
        user_id: i32,
        allowlisted: bool,
    ) -> binder::Result<bool> {
        self.0.r#setAllowlistedRestrictedPermission(package_name, permission_name, allowlist_flags, user_id, allowlisted)
    }
    fn r#getAutoRevokeExemptionRequestedPackages(
        &self,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        self.0.r#getAutoRevokeExemptionRequestedPackages(user_id)
    }
    fn r#getAutoRevokeExemptionGrantedPackages(&self, user_id: i32) -> binder::Result<Vec<String>> {
        self.0.r#getAutoRevokeExemptionGrantedPackages(user_id)
    }
    fn r#setAutoRevokeExempted(
        &self,
        package_name: &str,
        user_id: i32,
        exempted: bool,
    ) -> binder::Result<bool> {
        self.0.r#setAutoRevokeExempted(package_name, user_id, exempted)
    }
    fn r#isAutoRevokeExempted(&self, package_name: &str, user_id: i32) -> binder::Result<bool> {
        self.0.r#isAutoRevokeExempted(package_name, user_id)
    }
    fn r#startOneTimePermissionSession(
        &self,
        package_name: &str,
        user_id: i32,
        timeout_millis: i64,
        killed_delay_millis: i64,
    ) -> binder::Result<()> {
        self.0.r#startOneTimePermissionSession(package_name, user_id, timeout_millis, killed_delay_millis)
    }
    fn r#stopOneTimePermissionSession(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<()> {
        self.0.r#stopOneTimePermissionSession(package_name, user_id)
    }
    fn r#registerAttributionSource(
        &self,
        attribution_source: &WireAttributionSourceState,
    ) -> binder::Result<()> {
        self.0.r#registerAttributionSource(attribution_source)
    }
    fn r#isRegisteredAttributionSource(
        &self,
        attribution_source: &WireAttributionSourceState,
    ) -> binder::Result<bool> {
        self.0.r#isRegisteredAttributionSource(attribution_source)
    }
    fn r#addOnPermissionsChangeListener(
        &self,
        listener: &Strong<dyn INativeOnPermissionsChangeListener>,
    ) -> binder::Result<()> {
        self.0.r#addOnPermissionsChangeListener(listener)
    }
    fn r#removeOnPermissionsChangeListener(
        &self,
        listener: &Strong<dyn INativeOnPermissionsChangeListener>,
    ) -> binder::Result<()> {
        self.0.r#removeOnPermissionsChangeListener(listener)
    }
}

