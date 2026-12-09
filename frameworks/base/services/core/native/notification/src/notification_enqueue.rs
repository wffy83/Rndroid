// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NMS enqueue inputs before StatusBarNotification/NotificationRecord construction.
//!
//! This module owns the `fixNotification` single ApplicationInfo lookup/overwrite slot, not a
//! second Package cache or a reconstructed Builder ApplicationInfo in ExtServices. The enclosing
//! NMS enqueue performs its original caller/permission/FGS/Job checks and `catch(Exception)`;
//! these three outcomes remain distinct until that original catch boundary.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPackageManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification::{BuilderApplicationInfo, NotificationFields, NotificationLease};
use native_framework::native_package_client::NativePackageClient;
use native_package_manager_internal_client::PackageManagerInternal;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeApplicationInfo::NativeApplicationInfo;

const MATCH_DEBUG_TRIAGED_MISSING: i64 = 0x1000_0000;
const USER_ALL: i32 = -1;
const USER_SYSTEM: i32 = 0;
const INVALID_UID: i32 = -1;
const PER_USER_RANGE: i32 = 100_000;
const SYSTEM_UID: i32 = 1000;
const PHONE_UID: i32 = 1001;
const ROOT_UID: i32 = 0;

fn original_null(name: &'static str) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        Some(name),
    ))
}

fn security(message: String) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::SECURITY,
        Some(&message),
    ))
}

fn caller_same_app(
    packages: Option<&PackageManagerInternal>,
    package: &str,
    uid: i32,
    user: i32,
) -> Result<bool, CallbackFailure> {
    if uid == ROOT_UID && package == "root" {
        return Ok(true);
    }
    let packages = packages.ok_or_else(|| original_null("PackageManagerInternal"))?;
    // `isCallerSameApp` catches only SecurityException from checkCallerIsSameApp; a failing
    // LocalService/Computer for another class still escapes at this exact query point.
    match packages.is_same_app(Some(package), uid, user) {
        Ok(same) => Ok(same),
        Err(error) if error.exception_code() == binder::ExceptionCode::SECURITY => Ok(false),
        Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(
            error,
        )),
    }
}

/// Both reached Framework NotificationManager Binder methods call the static ActivityManager
/// facade (including its same-user fast return) before notification UID resolution.  The
/// caller supplies the original method name; this must not use the Alarm/AMI shortcut.
pub(in crate::notification_manager_service) fn incoming_user_for_notification(
    calling_pid: i32,
    calling_uid: i32,
    incoming_user: i32,
    operation: &'static str,
    package: &str,
) -> Result<i32, CallbackFailure> {
    native_framework::native_activity_manager_framework_client::handle_incoming_user(
        calling_pid,
        calling_uid,
        incoming_user,
        true,
        false,
        Some(operation),
        Some(package),
    )
    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
}

/// `checkRestrictedCategories` queries the PackageManager even when this Notification has no
/// category. Only the original checked RemoteException allows proceeding to the category test;
/// other Package/Context failures retain their class and stop the enqueue at this point.
pub(in crate::notification_manager_service) fn check_restricted_categories(
    context: &NativeApplicationContext,
    packages: &NativePackageClient,
    fields: &NotificationFields,
) -> Result<(), CallbackFailure> {
    const FEATURE_AUTOMOTIVE: &str = "android.hardware.type.automotive";
    match packages.has_system_feature_remote(Some(FEATURE_AUTOMOTIVE), 0) {
        Ok(false) => return Ok(()),
        Ok(true) => {}
        Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {}
        Err(error) => {
            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                error,
            ))
        }
    }
    if let Some(category @ ("car_emergency" | "car_warning" | "car_information")) =
        fields.category.as_deref()
    {
        let message = format!("Notification category {category} restricted");
        context
            .enforce_calling_permission(
                "android.permission.SEND_CATEGORY_CAR_NOTIFICATIONS",
                Some(&message),
            )
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
    }
    Ok(())
}

/// `resolveNotificationUid` runs after Framework ActivityManager.handleIncomingUser and
/// before restricted-category, FGS and fixNotification work.  It uses the one PMI LocalService
/// snapshot per original isSameApp call, and the same Context PM for target UID. A missing
/// target package is INVALID_UID until the caller's subsequent invalid-package check.
pub(in crate::notification_manager_service) fn resolve_notification_uid(
    pm: &NativeContextPackageManager,
    package_internal: Option<&PackageManagerInternal>,
    preferences: &crate::notification_manager_service::preferences_helper::PreferencesHelper,
    calling_package: &str,
    target_package: &str,
    calling_uid: i32,
    incoming_user: i32,
) -> Result<i32, CallbackFailure> {
    let user = if incoming_user == USER_ALL {
        USER_SYSTEM
    } else {
        incoming_user
    };
    let same_target = caller_same_app(package_internal, target_package, calling_uid, user)?;
    if same_target && (calling_package == target_package
        || caller_same_app(package_internal, calling_package, calling_uid, user)?) {
        return Ok(calling_uid);
    }

    let target_uid = pm
        .package_uid_for_user(Some(target_package), user)
        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
        .unwrap_or(INVALID_UID);
    let app_id = calling_uid % PER_USER_RANGE;
    let caller_android = (app_id == SYSTEM_UID || app_id == PHONE_UID || calling_uid == ROOT_UID)
        && calling_package == "android";
    if caller_android
        || preferences.is_delegate_allowed(target_package, target_uid, calling_package, calling_uid)
    {
        return Ok(target_uid);
    }
    Err(security(format!(
        "Caller {calling_package}:{calling_uid} cannot post for pkg {target_package} in user {user}"
    )))
}

#[derive(Debug)]
pub(in crate::notification_manager_service) enum FixNotificationAppInfoError {
    /// PackageManager.getApplicationInfoAsUser threw checked NameNotFoundException.
    NameNotFound,
    /// Actual Framework PackageManager Binder/client failure, including original remote class.
    Query(binder::Status),
    /// Native Package projection did not carry ApplicationInfo resources for this original flag.
    MissingResourceProjection,
}

impl std::fmt::Display for FixNotificationAppInfoError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NameNotFound => out.write_str("ApplicationInfo not found"),
            Self::Query(status) => status.fmt(out),
            Self::MissingResourceProjection => out.write_str(
                "ApplicationInfo resource projection missing for MATCH_DEBUG_TRIAGED_MISSING",
            ),
        }
    }
}
impl std::error::Error for FixNotificationAppInfoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Query(status) => Some(status),
            _ => None,
        }
    }
}

/// The first two statements of NMS.fixNotification: one `getApplicationInfoAsUser(pkg,
/// MATCH_DEBUG_TRIAGED_MISSING, user)` result, then `Notification.addFieldsFromContext(ai,n)`.
/// Both the later NMS checks and the APP Assistant recoverBuilder consume this *same* ai value.
/// An absent `resources` field is an unpaired Native producer, not Java's NameNotFound/null.
pub(in crate::notification_manager_service) fn add_fields_from_context_at_fix_notification(
    pm: &NativeContextPackageManager,
    package: &str,
    user_id: i32,
    notification: &NotificationLease,
) -> Result<NativeApplicationInfo, FixNotificationAppInfoError> {
    let lookup_user = if user_id == USER_ALL {
        USER_SYSTEM
    } else {
        user_id
    };
    let info = pm
        .full_application_info_as_user(package, MATCH_DEBUG_TRIAGED_MISSING, lookup_user)
        .map_err(FixNotificationAppInfoError::Query)?
        .ok_or(FixNotificationAppInfoError::NameNotFound)?;
    notification.set_builder_application_info(&builder_info_from_package(&info)?);
    Ok(info)
}

/// Project the same selected Package ApplicationInfo for fixNotification or SBN's resource
/// Context construction. This performs no Package lookup and creates no second authority.
pub(in crate::notification_manager_service) fn builder_info_from_package(info: &NativeApplicationInfo)
    -> Result<BuilderApplicationInfo, FixNotificationAppInfoError> {
    let resources = info
        .resources
        .as_ref()
        .ok_or(FixNotificationAppInfoError::MissingResourceProjection)?;
    Ok(BuilderApplicationInfo {
        package_name: info.packageName.clone(),
        uid: info.uid,
        target_sdk: info.targetSdkVersion,
        debuggable: resources.debuggable,
        create_timestamp: info.createTimestamp,
        package_generation: resources.packageGeneration,
        data_dir: resources.dataDir.clone(),
        credential_protected_data_dir: resources.credentialProtectedDataDir.clone(),
        device_protected_data_dir: resources.deviceProtectedDataDir.clone(),
        default_to_device_protected_storage: resources.defaultToDeviceProtectedStorage,
        base_resource_path: resources.baseResourcePath.clone(),
        split_resource_paths: resources.splitResourcePaths.clone(),
        shared_library_files: resources.sharedLibraryFiles.clone(),
        overlay_paths: resources.overlayPaths.clone(),
        base_configuration_splits: resources.baseConfigurationSplits.clone(),
    })
}

/// The two `fixNotification` checks immediately after the FGS/UIJ and optional non-dismissable
/// flag work. `checkPermission` uses pid=-1 and the *resolved posting UID*, not Binder's caller;
/// both flag writes mutate the original NotificationLease shared with AMI and the later Record.
pub(in crate::notification_manager_service) fn fix_colorize_and_setup_permission(
    context: &NativeApplicationContext,
    notification_uid: i32,
    notification: &NotificationLease,
) -> Result<(), CallbackFailure> {
    const FLAG_CAN_COLORIZE: i32 = 0x0000_0800;
    let can_colorize = context
        .check_permission(
            Some("android.permission.USE_COLORIZED_NOTIFICATIONS"),
            -1,
            notification_uid,
        )
        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
    let flags = notification.flags();
    notification.set_flags(if can_colorize {
        flags | FLAG_CAN_COLORIZE
    } else {
        flags & !FLAG_CAN_COLORIZE
    });

    if notification
        .allow_during_setup_for_fixup()
        .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(
            error.into_binder_status(),
        ))?
    {
        let has_permission = context
            .check_permission(
                Some("android.permission.NOTIFICATION_DURING_SETUP"),
                -1,
                notification_uid,
            )
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
        if !has_permission {
            notification.remove_allow_during_setup_for_fixup();
        }
    }
    Ok(())
}

/// `EXTRA_SUBSTITUTE_APP_NAME` is tested only after full-screen/action/media correction. Keep
/// this a distinct callsite so its permission query cannot be moved before those operations.
pub(in crate::notification_manager_service) fn fix_substitute_app_name_permission(
    context: &NativeApplicationContext,
    notification_uid: i32,
    notification: &NotificationLease,
) -> Result<(), CallbackFailure> {
    if notification
        .has_substitute_app_name_for_fixup()
        .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(
            error.into_binder_status(),
        ))?
    {
        let has_permission = context
            .check_permission(
                Some("android.permission.SUBSTITUTE_NOTIFICATION_APP_NAME"),
                -1,
                notification_uid,
            )
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
        if !has_permission {
            notification.remove_substitute_app_name_for_fixup();
        }
    }
    Ok(())
}

/// `fixNotification` ends with `checkRemoteViews` in content, big, heads-up, then public
/// version order. The admitted PRE_BOOT Builder has explicit known-null values for all four;
/// an unpaired external RemoteViews producer cannot be interpreted as the same null branch.
#[allow(dead_code)] // Preserve the original check for its remaining fixNotification ingress.
pub(in crate::notification_manager_service) fn check_remote_views_at_fix_notification(
    notification: &NotificationLease,
) -> Result<(), CallbackFailure> {
    let fields = notification.snapshot();
    if !fields.remote_views_complete {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Notification RemoteViews presence is not represented",
        )));
    }
    let first_present = [
        (fields.content_view_present, "contentView"),
        (fields.big_content_view_present, "bigContentView"),
        (fields.heads_up_content_view_present, "headsUpContentView"),
        (fields.public_version_present, "publicVersion"),
    ]
    .into_iter()
    .find_map(|(present, field)| present.then_some(field));
    if let Some(field) = first_present {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("{field} requires original RemoteViews size/remove processing"),
        )));
    }
    Ok(())
}
