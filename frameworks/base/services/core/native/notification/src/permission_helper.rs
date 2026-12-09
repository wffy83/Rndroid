// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/PermissionHelper.java
// Copyright (C) 2021 The Android Open Source Project

//! Notification PermissionHelper's live queries required by channel creation and DND policy.
//! Context/Package/Permission retain their original authorities; there is no grant cache here.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_package_client::NativePackageClient;
use native_framework::native_permission_framework_client::PermissionManagerClient;
use native_framework::native_handler_runtime::CallbackFailure;

const POST_NOTIFICATIONS: &str = "android.permission.POST_NOTIFICATIONS";

/// Query portion of the original NMS-owned PermissionHelper. Construct with NMS's original
/// Context and retained Package Binder; this does not look up replacement services per call.
pub struct PermissionHelper {
    context: NativeApplicationContext,
    packages: Option<NativePackageClient>,
    permissions: Option<PermissionManagerClient>,
}

impl PermissionHelper {
    /// Retains the Context and Binder clients supplied by the original NMS constructor.
    pub fn new(context: NativeApplicationContext, packages: Option<NativePackageClient>,
        permissions: Option<PermissionManagerClient>) -> Self {
        Self { context, packages, permissions }
    }

    /// Original hasPermission: do not call with a notification/preferences lock held.
    /// Context.checkPermission uses pid=-1; it is not a direct Permission UID-store query.
    pub fn has_permission(&self, uid: i32) -> binder::Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        Ok(self.context.check_permission(Some(POST_NOTIFICATIONS), -1, uid)? == 0)
    }

    /// Original hasRequestedPermission: user is explicit, not inferred from NMS's Context.
    /// Missing package/null request array and RemoteException yield false. Security and other
    /// service exceptions propagate; the identity guard restores the caller in every case.
    pub fn has_requested_permission(&self, permission: &str, package: &str, user: i32)
        -> binder::Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        let packages = self.packages.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("AppGlobals.getPackageManager()")))?;
        match packages.package_permissions_uncached(package, user) {
            Ok(info) => Ok(info.and_then(|info| info.requestedPermissions)
                .map_or(false, |requests| requests.iter()
                    .any(|name| name.as_deref() == Some(permission)))),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                log_caught_failure(failure(error), "PermissionHelper", "Could not reach system server", 3, false)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// Original fixed-importance decision used by PreferencesHelper's boot update.
    pub fn is_permission_fixed(&self, package: &str, user: i32) -> binder::Result<bool> {
        self.has_permission_flags(package, user, (1 << 4) | (1 << 2))
    }

    /// Original user-choice query, also used by notification permission migration/backup.
    pub fn is_permission_user_set(&self, package: &str, user: i32) -> binder::Result<bool> {
        self.has_permission_flags(package, user, (1 << 0) | (1 << 1))
    }

    /// Original protection for grants made by the default policy or Role owner.
    pub fn is_permission_granted_by_default_or_role(&self, package: &str, user: i32)
        -> binder::Result<bool> {
        self.has_permission_flags(package, user, (1 << 5) | (1 << 15))
    }

    /// Original migration overload's fixed check precedes the grant overload's identity scope.
    pub fn migrate_notification_permission(&self, package: &str, user: i32, granted: bool)
        -> Result<(), CallbackFailure> {
        if !self.is_permission_fixed(package, user).map_err(failure)? {
            self.set_notification_permission(package, user, granted, true)?;
        }
        Ok(())
    }

    fn set_notification_permission(&self, package: &str, user: i32, granted: bool, user_set: bool)
        -> Result<(), CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        let result = (|| -> binder::Result<()> {
            if !self.has_requested_permission(POST_NOTIFICATIONS, package, user)?
                || self.is_permission_fixed(package, user)?
                || (self.is_permission_granted_by_default_or_role(package, user)? && !user_set) {
                return Ok(());
            }
            let packages = self.packages.as_ref().ok_or_else(|| null("AppGlobals.getPackageManager()"))?;
            let uid = packages.package_uid_zero_flags(package, user)?;
            let currently_granted = self.has_permission(uid)?;
            let permissions = self.permissions.as_ref().ok_or_else(|| null("AppGlobals.getPermissionManager()"))?;
            if granted && !currently_granted {
                let _ = permissions.service().grantRuntimePermission(package, POST_NOTIFICATIONS, user)?;
            } else if !granted && currently_granted {
                let _ = permissions.service().revokeRuntimePermission(package, POST_NOTIFICATIONS,
                    user, Some("PermissionHelper"))?;
            }
            let mask = 3 | if user_set || !granted { 1 << 5 } else { 0 };
            let _ = permissions.service().updatePermissionFlags(package, POST_NOTIFICATIONS,
                user, mask, i32::from(user_set), true)?;
            Ok(())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                log_caught_failure(failure(error), "PermissionHelper", "Could not reach system server", 6, false),
            Err(error) => Err(failure(error)),
        }
    }

    /// Original pull-time snapshot. Package listings are live uncached Binder calls and the
    /// user-choice flags are queried only for each requesting (UID, package) pair.
    pub fn notification_permission_values(&self, user: i32)
        -> Result<Vec<((i32, String), (bool, bool))>, CallbackFailure> {
        let packages = self.packages.as_ref().ok_or_else(|| failure(null("AppGlobals.getPackageManager()")))?;
        let installed = match packages.installed_package_permissions_as_user(0x1000, user) {
            Ok(value) => value,
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                log_caught_failure(failure(error), "PermissionHelper", "Could not reach system server", 3, false)?;
                Vec::new()
            }
            Err(error) => return Err(failure(error)),
        };
        let mut requested = Vec::new();
        for package in installed {
            if package.requestedPermissions.as_ref().map_or(false, |values|
                values.iter().any(|name| name.as_deref() == Some(POST_NOTIFICATIONS))) {
                let pair = (package.applicationUid, package.packageName);
                if !requested.contains(&pair) { requested.push(pair); }
            }
        }
        let granted = match packages.packages_holding_permissions(&[POST_NOTIFICATIONS.to_owned()], 0, user) {
            Ok(values) => values.into_iter().map(|row| (row.applicationUid, row.packageName)).collect::<Vec<_>>(),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                log_caught_failure(failure(error), "PermissionHelper", "Could not reach system server", 6, false)?;
                Vec::new()
            }
            Err(error) => return Err(failure(error)),
        };
        let mut values = Vec::new();
        for pair in requested {
            let user_set = self.is_permission_user_set(&pair.1, user).map_err(failure)?;
            values.push((pair.clone(), (granted.contains(&pair), user_set)));
        }
        Ok(values)
    }

    // Fold only the identical query mechanics, keeping every call's identity scope and
    // RemoteException catch. No snapshot or flags value is retained between queries.
    fn has_permission_flags(&self, package: &str, user: i32, mask: i32) -> binder::Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        let permissions = self.permissions.as_ref().ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AppGlobals.getPermissionManager()")))?;
        match permissions.service().getPermissionFlags(package, POST_NOTIFICATIONS, user) {
            Ok(flags) => Ok(flags & mask != 0),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                log_caught_failure(failure(error), "PermissionHelper", "Could not reach system server", 6, false)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

fn null(message: &str) -> binder::Status {
    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(message))
}
fn failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}

/// Logs only a producer-proven caught Exception; Error and unknown carriers escape owned.
/// The temporary readout lease is destroyed once, after the original printer has returned.
pub fn log_caught_failure(error: CallbackFailure, tag: &str, message: &str,
    priority: i32, allow_runtime: bool) -> Result<(), CallbackFailure> {
    let Some(original) = error.uncaught() else { return Err(error); };
    struct Lease(*mut std::ffi::c_void, unsafe extern "C" fn(*mut std::ffi::c_void));
    impl Drop for Lease { fn drop(&mut self) { unsafe { (self.1)(self.0) }; } }
    let _lease = Lease(original.error.payload, original.error.destroy.expect("caught original release"));
    let readout = original.readout;
    let known_remote = unsafe { readout.root() }.and_then(|root|
        unsafe { root.description.as_ref() }).and_then(|description| description.class_name())
        .map_or(false, |name| matches!(name, "android.os.RemoteException" | "android.os.TransactionTooLargeException"
            | "android.os.DeadObjectException" | "android.os.DeadSystemException"));
    if readout.context.is_null() || readout.operations.print_stack.is_none()
        || readout.operations.java_error || original.thread_death
        || !(known_remote || (allow_runtime && readout.operations.runtime_exception)) {
        return Err(error);
    }
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, priority,
        &tag.to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}
