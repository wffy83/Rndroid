// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS ContentProviderHelper's live Package/User/Permission/UGM access composition.
//! No provider or grant state is copied into this adapter.

use crate::native_activity_manager_runtime::association::ActivityManagerAssociationAuthority;
use crate::native_activity_manager_runtime::content_provider::{
    ContentProviderAccessInfo, ContentProviderAccessSource, ContentProviderPackageFacts,
};
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::process::ProcessSnapshot;
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use crate::native_package_service::activity_manager_consumer::ActivityManagerPackageConsumer;
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_uri_grants::{UriGrantCallingIdentity, UriGrantPermissionSource, UriGrantUserSource};
use crate::uri_grants_service::UriGrantsManagerService;
use crate::native_usage_stats_internal_client::UsageStatsInternal;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

const PER_USER_RANGE: u32 = 100_000;

impl UriGrantPermissionSource for ActivityManagerPermissionAuthority {
    fn check_uid_permission(&self, permission: &str, uid: u32) -> Result<bool, String> {
        self.check_permission(Some(permission), -1, i32::try_from(uid).map_err(|error| error.to_string())?)
    }

    fn check_dynamic_provider_permission(&self, _uri: &native_framework::native_content_runtime::ContentUri,
        _provider_user: i32, _client_uid: u32, _mode: u32) -> Result<bool, String> {
        Err("ContentProvider.checkUriPermission transport is not paired for forceUriPermissions".into())
    }

    fn enforce_force_persistable(&self, caller: UriGrantCallingIdentity) -> Result<(), String> {
        require_uri_permission(self, caller, "android.permission.FORCE_PERSISTABLE_URI_PERMISSIONS")
    }

    fn enforce_get_granted(&self, caller: UriGrantCallingIdentity) -> Result<(), String> {
        require_uri_permission(self, caller, "android.permission.GET_APP_GRANTED_URI_PERMISSIONS")
    }

    fn enforce_clear_granted(&self, caller: UriGrantCallingIdentity) -> Result<(), String> {
        require_uri_permission(self, caller, "android.permission.CLEAR_APP_GRANTED_URI_PERMISSIONS")
    }
}

fn require_uri_permission(permissions: &ActivityManagerPermissionAuthority,
    caller: UriGrantCallingIdentity, permission: &str) -> Result<(), String> {
    let uid = i32::try_from(caller.uid).map_err(|error| error.to_string())?;
    if permissions.check_permission(Some(permission), caller.pid, uid)? { Ok(()) }
    else { Err(format!("UID {uid} requires {permission}")) }
}
const ACCESS_EXTERNALLY: &str = "android.permission.ACCESS_CONTENT_PROVIDERS_EXTERNALLY";
const REMOVE_TASKS: &str = "android.permission.REMOVE_TASKS";
const APP_COMPONENT_USED: i32 = 31;

impl UriGrantUserSource for UserControllerAuthority {
    fn handle_incoming_user(&self, caller: UriGrantCallingIdentity, user: i32, operation: &str)
        -> Result<i32, String> {
        self.handle_incoming_user_for_activity_manager(caller.pid, caller.uid, user,
            false, true, Some(operation), None).map_err(|error| error.to_string())
    }

    fn is_isolated(&self, uid: u32) -> Result<bool, String> {
        Ok(native_framework::native_process_uid::is_isolated_uid(uid as i32))
    }
}

pub struct SystemServerProviderAccess {
    packages: PackageSnapshotAuthority,
    package_consumer: Arc<ActivityManagerPackageConsumer>,
    users: Arc<UserControllerAuthority>,
    permissions: Arc<ActivityManagerPermissionAuthority>,
    associations: ActivityManagerAssociationAuthority,
    grants: Arc<UriGrantsManagerService>,
}

impl SystemServerProviderAccess {
    pub fn new(packages: PackageSnapshotAuthority,
        package_consumer: Arc<ActivityManagerPackageConsumer>,
        users: Arc<UserControllerAuthority>,
        permissions: Arc<ActivityManagerPermissionAuthority>,
        associations: ActivityManagerAssociationAuthority,
        grants: Arc<UriGrantsManagerService>) -> Self {
        Self { packages, package_consumer, users, permissions, associations, grants }
    }

    fn permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String> {
        self.permissions.check_permission(Some(permission), pid,
            i32::try_from(uid).map_err(|_| format!("Android UID {uid} exceeds signed range"))?)
    }
}

impl ContentProviderAccessSource for SystemServerProviderAccess {
    fn verify_calling_package(&self, uid: u32, package_name: &str) -> Result<bool, String> {
        Ok(self.packages.permission_package_uid(package_name, uid / PER_USER_RANGE)? == Some(uid))
    }

    fn reject_isolated(&self, uid: u32) -> Result<(), String> {
        if (90_000..=99_999).contains(&(uid % PER_USER_RANGE)) {
            Err(format!("Isolated UID {uid} cannot getContentProvider"))
        } else { Ok(()) }
    }

    fn sdk_sandbox_may_access(&self, uid: u32,
        _provider: &ContentProviderPackageFacts) -> Result<bool, String> {
        if (20_000..=29_999).contains(&(uid % PER_USER_RANGE)) {
            Err("SdkSandboxManagerLocal is not attached for provider access".to_owned())
        } else { Ok(true) }
    }

    fn is_instant_app(&self, uid: u32) -> Result<bool, String> {
        self.packages.permission_checker_instant_app_for_uid(uid)
    }

    fn is_user_unlocked(&self, user_id: i32) -> Result<bool, String> {
        let user_id = u32::try_from(user_id).map_err(|_| "negative provider user ID".to_owned())?;
        self.users.is_user_unlocking_or_unlocked(user_id)
    }

    fn enforce_external_provider_access(&self, pid: i32, uid: u32) -> Result<(), String> {
        if self.permission(ACCESS_EXTERNALLY, pid, uid)? { Ok(()) }
        else { Err("Do not have permission in call getContentProviderExternal()".to_owned()) }
    }

    fn enforce_provider_anr_access(&self, pid: i32, uid: u32) -> Result<(), String> {
        if self.permission(REMOVE_TASKS, pid, uid)? { Ok(()) }
        else { Err("Do not have permission in call appNotRespondingViaProvider()".to_owned()) }
    }

    fn unsafe_convert_incoming_user(&self, requested_user_id: i32) -> Result<i32, String> {
        Ok(if requested_user_id == -2 || requested_user_id == -3 {
            i32::try_from(self.users.current_user_id())
                .map_err(|_| "current user ID exceeds signed range".to_owned())?
        } else { requested_user_id })
    }

    fn handle_incoming_user(&self, pid: i32, uid: u32, requested_user_id: i32,
        authority: &str) -> Result<i32, String> {
        self.users.handle_incoming_user_for_content_provider(pid, uid, requested_user_id, authority)
    }

    fn is_user_running(&self, user_id: i32) -> Result<bool, String> {
        let user_id = u32::try_from(user_id).map_err(|_| "negative provider user ID".to_owned())?;
        Ok(self.users.is_user_running(user_id))
    }

    fn check_component_permission(&self, permission: Option<&str>, calling_pid: i32,
        calling_uid: u32, owning_uid: u32, exported: bool) -> Result<bool, String> {
        self.permissions.check_component_permission(permission, calling_pid,
            i32::try_from(calling_uid).map_err(|_| "calling UID exceeds signed range".to_owned())?,
            i32::try_from(owning_uid).map_err(|_| "provider UID exceeds signed range".to_owned())?,
            exported)
    }

    fn check_authority_grant(&self, calling_uid: u32,
        provider: &ContentProviderPackageFacts, user_id: i32,
        check_cross_user: bool) -> Result<bool, String> {
        Ok(self.grants.check_authority_grants(calling_uid, &provider.authorities,
            user_id, check_cross_user))
    }

    fn check_observer_authority_grant(&self, calling_uid: u32,
        provider: &ContentProviderAccessInfo, user_id: i32,
        check_cross_user: bool) -> Result<bool, CallbackFailure> {
        // SAME UGM owner and original ProviderInfo authority list. No acquisition,
        // Binder identity clear, URI parsing or private grant table is involved.
        let authority = provider.authority.as_deref()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let mut authorities = authority.split(';').map(str::to_owned).collect::<Vec<_>>();
        // String.split(";") drops trailing empty entries (but a non-split empty String
        // remains one entry); preserve interior entries and declaration order.
        if authority.contains(';') {
            while authorities.last().map_or(false, String::is_empty) { authorities.pop(); }
        }
        Ok(self.grants.check_authority_grants(calling_uid, &authorities,
            user_id, check_cross_user))
    }

    fn report_provider_component_used(&self, provider: &ContentProviderPackageFacts,
        calling_package: Option<&str>) -> Result<(), CallbackFailure> {
        if calling_package != Some(provider.package_name.as_str()) {
            let usage = UsageStatsInternal::get()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, "UsageStatsManagerInternal is not published")))?;
            usage.report_package_event(&provider.package_name, provider.user_id, APP_COMPONENT_USED)?;
        }
        Ok(())
    }

    fn ensure_provider_launch_allowed(&self, provider: &ContentProviderPackageFacts,
        _calling_package: Option<&str>) -> Result<(), CallbackFailure> {
        // Package owns the stopped bit and its persistence; AMS does not cache it.
        self.package_consumer.set_package_stopped_state_for_ams(
            &provider.package_name, false, provider.user_id)
            .map_err(|error| error.into_callback_failure())
    }

    fn association_allowed(&self, calling_uid: u32,
        calling_process: Option<&ProcessSnapshot>,
        provider: &ContentProviderPackageFacts) -> Result<bool, String> {
        if let Some(process) = calling_process {
            if process.package_names.is_empty() {
                return Err("calling ProcessRecord has no package association".to_owned());
            }
            Ok(process.package_names.iter().all(|package| self.associations.is_allowed(
                package, process.key.uid, &provider.package_name, provider.uid)))
        } else {
            Ok(self.associations.is_allowed_signed(None,
                i32::try_from(calling_uid).map_err(|_| "calling UID exceeds signed range".to_owned())?,
                &provider.package_name, provider.uid))
        }
    }
}
