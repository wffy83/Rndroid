// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilitySecurityPolicy's caller, user and package decisions.
use crate::{
    appwidget_service::AppWidgetServiceImpl,
    native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority,
    native_device_policy_service::NativeDevicePolicySystemServerComposition,
    native_package_service::PackageManagerLocalServiceLease,
    native_user_service::NativeUserAuthority,
};
use native_framework::{
    native_binder_death::failure::status_to_callback_failure,
    native_binder_process::{calling_pid, calling_uid, BinderCallingIdentity},
    native_context_impl::{NativeApplicationContext, NativeAppOpsConstructionError, NativeContextAppOpsManager},
    native_handler_runtime::CallbackFailure,
    native_intent::ComponentName,
    native_package_client::ServiceResolveInfo,
};
use std::sync::{Arc, OnceLock};

const PER_USER_RANGE: i32 = 100_000;
const SYSTEM_UID: i32 = 1000;
const SHELL_UID: i32 = 2000;
const USER_CURRENT: i32 = -2;
const USER_CURRENT_OR_SELF: i32 = -3;
const MATCH_ANY_USER: i64 = 0x0040_0000;
type Result<T> = std::result::Result<T, CallbackFailure>;

#[derive(Clone, Copy)]
pub(super) struct Caller { pub(super) uid: i32, pid: i32 }

impl Caller {
    pub(super) fn capture() -> Self {
        Self { uid: calling_uid() as i32, pid: calling_pid() }
    }

    pub(super) fn user(self) -> i32 { self.uid / PER_USER_RANGE }

    pub(super) fn is_shell(self) -> bool { self.uid == SHELL_UID }
    pub(super) fn is_system(self) -> bool { self.uid == SYSTEM_UID }
    pub(super) fn is_system_app_id(self) -> bool { self.uid % PER_USER_RANGE == SYSTEM_UID }
    pub(super) fn in_system_server(self) -> bool { self.pid == std::process::id() as i32 }

    pub(super) fn uid_for_user(self, user: i32) -> i32 {
        user.wrapping_mul(PER_USER_RANGE).wrapping_add(self.uid % PER_USER_RANGE)
    }

    pub(super) fn interacts_across_users(self, requested_user: i32) -> bool {
        self.in_system_server() || self.is_shell()
            || matches!(requested_user, USER_CURRENT | USER_CURRENT_OR_SELF)
    }
}

pub(super) struct AccessibilitySecurityPolicy {
    users: Arc<NativeUserAuthority>,
    packages: PackageManagerLocalServiceLease,
    permissions: Arc<ActivityManagerPermissionAuthority>,
    app_widgets: OnceLock<Arc<AppWidgetServiceImpl>>,
    device_policy: OnceLock<Arc<NativeDevicePolicySystemServerComposition>>,
}

impl AccessibilitySecurityPolicy {
    pub(super) fn new(users: Arc<NativeUserAuthority>, packages: PackageManagerLocalServiceLease,
        permissions: Arc<ActivityManagerPermissionAuthority>) -> Self {
        Self { users, packages, permissions, app_widgets: OnceLock::new(), device_policy: OnceLock::new() }
    }

    pub(super) fn on_system_ready(&self) {
        if let Some(widgets) = AppWidgetServiceImpl::local_service() {
            let _ = self.app_widgets.set(widgets);
        }
    }

    pub(super) fn attach_device_policy(&self, owner: Arc<NativeDevicePolicySystemServerComposition>) {
        assert!(self.device_policy.set(owner).is_ok(), "Accessibility DevicePolicy already attached");
    }

    pub(super) fn can_enable_service(&self, context: &NativeApplicationContext, user: i32,
        candidate: &ServiceResolveInfo) -> Result<bool> {
        const FLAG_SYSTEM: i32 = 1;
        const OP_ACCESS_RESTRICTED_SETTINGS: i32 = 119;
        const CONFIG_ENHANCED_CONFIRMATION_MODE: u32 = 0x0111_0163;
        let _identity = BinderCallingIdentity::clear();
        let service = &candidate.service;
        if let Some(policy) = self.device_policy.get() {
            let permitted = policy.permitted_accessibility_packages(context, user)?;
            if let Some(packages) = permitted {
                if candidate.applicationFlags & FLAG_SYSTEM == 0 && !packages.contains(&service.packageName) {
                    return Ok(false);
                }
            }
        }
        let mode = app_ops(context)?.note_op_no_throw(OP_ACCESS_RESTRICTED_SETTINGS, service.uid,
            Some(&service.packageName), None, None).map_err(status_to_callback_failure)?;
        let enabled = context.context_boolean_classified(CONFIG_ENHANCED_CONFIRMATION_MODE)
            .map_err(super::lifecycle::resource_failure)?;
        Ok(!enabled || mode == 0)
    }

    pub(super) fn user_unlocking_or_unlocked(&self, user: i32) -> Result<bool> {
        self.users.is_user_unlocking_or_unlocked(user as u32).map_err(CallbackFailure::new)
    }

    pub(super) fn has_service_user_access(&self, caller: Caller, current: i32) -> Result<bool> {
        if matches!(caller.uid, 0 | SYSTEM_UID | SHELL_UID)
            || self.user_profile_parent(caller.user()) == current {
            return Ok(true);
        }
        Ok(self.has_permission("android.permission.INTERACT_ACROSS_USERS", caller.pid, caller.uid)?
            || self.has_permission("android.permission.INTERACT_ACROSS_USERS_FULL", caller.pid, caller.uid)?)
    }

    pub(super) fn check_service_access(&self, context: &NativeApplicationContext, caller: Caller,
        candidate: &ServiceResolveInfo, tag: Option<&str>) -> Result<bool> {
        const OP_ACCESS_ACCESSIBILITY: i32 = 88;
        const MODE_ERRORED: i32 = 2;
        let _identity = BinderCallingIdentity::clear();
        let service = &candidate.service;
        let mode = app_ops(context)?.note_op_no_throw(OP_ACCESS_ACCESSIBILITY, service.uid,
            Some(&service.packageName), tag, None).map_err(status_to_callback_failure)?;
        if mode == MODE_ERRORED && !caller.in_system_server() {
            let message = format!("{} from uid {} not allowed to perform ACCESS_ACCESSIBILITY", service.packageName, service.uid);
            return Err(native_throwable_sdk::security_message(Some(&message.encode_utf16().collect::<Vec<_>>())));
        }
        Ok(mode == 0)
    }

    pub(super) fn can_register_service(&self, context: &NativeApplicationContext,
        component: &ComponentName, candidate: &ServiceResolveInfo) -> Result<bool> {
        const BIND_ACCESSIBILITY_SERVICE: &str = "android.permission.BIND_ACCESSIBILITY_SERVICE";
        const FLAG_EXTERNAL_SERVICE: i32 = 0x0004;
        const OP_BIND_ACCESSIBILITY_SERVICE: i32 = 73;
        const MODE_ALLOWED: i32 = 0;
        let service = &candidate.service;
        let reason = if service.permission.as_deref() != Some(BIND_ACCESSIBILITY_SERVICE) {
            "missing android.permission.BIND_ACCESSIBILITY_SERVICE"
        } else if service.flags & FLAG_EXTERNAL_SERVICE != 0 {
            "external service"
        } else {
            if app_ops(context)?.note_op_no_throw(OP_BIND_ACCESSIBILITY_SERVICE, service.uid,
                Some(component.package_name()), None, None).map_err(status_to_callback_failure)? == MODE_ALLOWED {
                return Ok(true);
            }
            "disallowed by AppOps"
        };
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
            "AccessibilitySecurityPolicy", &format!("Skipping accessibility service {}: {reason}",
                component.flatten_to_short_string()));
        Ok(false)
    }

    pub(super) fn enforce_calling_permission(&self, caller: Caller, permission: &str, operation: &str)
        -> Result<()> {
        if caller.in_system_server() || self.has_permission(permission, caller.pid, caller.uid)? {
            return Ok(());
        }
        let message = format!("You do not have {permission} required to call {operation} from pid={}, uid={}",
            caller.pid, caller.uid);
        Err(native_throwable_sdk::security_message(Some(&message.encode_utf16().collect::<Vec<_>>())))
    }

    pub(super) fn shell_has_debugging_restriction(&self, owner_user: i32) -> bool {
        self.users.has_user_restriction_local("no_debugging_features", owner_user)
    }

    pub(super) fn valid_reported_packages(&self, uid: i32, package: Option<Vec<u16>>) -> Vec<Option<Vec<u16>>> {
        if uid % PER_USER_RANGE == SYSTEM_UID { return Vec::new(); }
        let mut packages = vec![package];
        if let Some(widgets) = self.app_widgets.get() {
            packages.extend(widgets.hosted_widget_packages(uid).into_iter().map(Some));
        }
        packages
    }

    pub(super) fn user_profile_parent(&self, user: i32) -> i32 {
        let _identity = BinderCallingIdentity::clear();
        self.users.get_profile_parent_id(user)
    }

    pub(super) fn can_see_installed_service(&self, caller: Caller, package: &str, user: i32)
        -> Result<bool> {
        self.packages.filter_app_access(package, caller.uid, user)
            .map(|filtered| !filtered).map_err(status_to_callback_failure)
    }

    pub(super) fn packages_for_client(&self, caller: Caller) -> Result<Vec<Vec<u16>>> {
        self.packages.reported_uid_packages(caller.uid, caller.uid)
            .map(|packages| packages.into_iter().map(|package| package.encode_utf16().collect()).collect())
            .map_err(status_to_callback_failure)
    }

    pub(super) fn resolve_calling_user_locked(&self, caller: Caller, requested: i32, current: i32)
        -> Result<i32> {
        let current_requested = matches!(requested, USER_CURRENT | USER_CURRENT_OR_SELF);
        if matches!(caller.uid, 0 | SYSTEM_UID | SHELL_UID) {
            return Ok(if current_requested { current } else { self.profile_parent(requested, current) });
        }
        let calling_user = caller.user();
        if calling_user == requested { return Ok(self.profile_parent(requested, current)); }
        if self.profile_parent(calling_user, current) == current && current_requested {
            return Ok(current);
        }
        if !self.has_permission("android.permission.INTERACT_ACROSS_USERS", caller.pid, caller.uid)?
            && !self.has_permission("android.permission.INTERACT_ACROSS_USERS_FULL", caller.pid, caller.uid)? {
            let message = format!("Call from user {calling_user} as user {requested} without permission \
                INTERACT_ACROSS_USERS or INTERACT_ACROSS_USERS_FULL not allowed.");
            return Err(native_throwable_sdk::security_message(Some(&message.encode_utf16().collect::<Vec<_>>())));
        }
        Ok(if current_requested { current } else { self.profile_parent(requested, current) })
    }

    pub(super) fn resolve_valid_reported_package_locked(&self, package: Option<Vec<u16>>,
        caller: Caller, resolved_user: i32) -> Result<Option<Vec<u16>>> {
        let Some(package) = package else { return Ok(None); };
        if caller.uid % PER_USER_RANGE == SYSTEM_UID { return Ok(Some(package)); }
        let resolved_uid = caller.uid_for_user(resolved_user);
        let valid_package = {
            let _identity = BinderCallingIdentity::clear();
            self.packages.is_same_app(&package, MATCH_ANY_USER, resolved_uid, resolved_user)
                .map_err(status_to_callback_failure)?
        };
        if valid_package || self.app_widgets.get().is_some_and(|widgets|
            widgets.hosts_widget_package(resolved_uid, &package))
            || self.has_permission("android.permission.ACT_AS_PACKAGE_FOR_ACCESSIBILITY",
                caller.pid, resolved_uid)? {
            return Ok(Some(package));
        }
        self.packages.first_package_for_reported_uid(resolved_uid, caller.uid)
            .map(|name| name.map(|name| name.encode_utf16().collect()))
            .map_err(status_to_callback_failure)
    }

    fn profile_parent(&self, user: i32, current: i32) -> i32 {
        if user == current { return user; }
        let _identity = BinderCallingIdentity::clear();
        self.users.get_profile_parent_id(user)
    }

    fn has_permission(&self, permission: &str, pid: i32, uid: i32) -> Result<bool> {
        self.permissions.check_permission(Some(permission), pid, uid).map_err(|message|
            native_throwable_sdk::illegal_state_message(Some(&message.encode_utf16().collect::<Vec<_>>())))
    }
}

fn app_ops(context: &NativeApplicationContext) -> Result<NativeContextAppOpsManager> {
    context.appops_manager().map_err(|error| match error {
        NativeAppOpsConstructionError::Framework(status) => status_to_callback_failure(status),
        other => CallbackFailure::new(other),
    })?.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
