// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `BroadcastSkipPolicy` owned by ActivityManager.
//!
//! The policy is evaluated immediately before each delivery. Package, Permission, AppOps,
//! UsageStats/DeviceIdle and the D04 permission-review UI retain their original authorities and
//! expose only the facts consumed here. No source is replaced by a permissive fallback.

#![allow(missing_docs)]

use super::association::ActivityManagerAssociationAuthority;
use super::broadcast::{
    BroadcastCaller, BroadcastCompatSource, BroadcastDeliveryPolicySource, BroadcastPackageSource,
    BroadcastPolicyContext, BroadcastPolicyFailure,
    BroadcastReceiverTarget, BroadcastRequest, BroadcastUserSource,
    FLAG_RECEIVER_EXCLUDE_BACKGROUND, FLAG_RECEIVER_INCLUDE_BACKGROUND,
    FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS, RECEIVER_FLAG_SINGLE_USER, SYSTEM_UID,
};
use super::intent_firewall::IntentFirewallAuthority;
use super::permission::ActivityManagerPermissionAuthority;
use super::process::{ProcessListAuthority, SCHED_GROUP_BACKGROUND};
use super::uid_observer::UidStateAuthority;
use std::sync::{Arc, Mutex, MutexGuard};

const PER_USER_RANGE: u32 = 100_000;
const FIRST_APPLICATION_UID: u32 = 10_000;
const ANDROID_M_API_LEVEL: i32 = 23;
const ANDROID_O_API_LEVEL: i32 = 26;
const STANDBY_BUCKET_RESTRICTED: i32 = 45;
const OP_RUN_IN_BACKGROUND: u32 = 63;
const MODE_ALLOWED: i32 = 0;
const MODE_IGNORED: i32 = 1;
const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const ACTION_SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";

#[derive(Clone, Copy)]
enum ReceiverPermissionQuery {
    Manifest,
    Registered(i32),
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub const APP_START_MODE_NORMAL: i32 = 0;
pub const APP_START_MODE_DELAYED: i32 = 1;
pub const APP_START_MODE_DELAYED_RIGID: i32 = 2;
pub const APP_START_MODE_DISABLED: i32 = 3;

/// Permission-owner state which is not part of AMS component-permission checking.
pub trait BroadcastPolicyPermissionSource: Send + Sync + 'static {
    /// Android's legacy runtime-permission review bit for the receiving UID.
    fn is_permissions_review_required(
        &self,
        receiving_uid: u32,
        target_sdk_version: i32,
    ) -> Result<bool, String>;

    /// Exact `BroadcastSkipPolicy.isSignaturePerm`: empty/unknown/privileged signature
    /// permissions do not exempt an implicit broadcast from background restrictions.
    fn are_signature_only_permissions(&self, permissions: &[String]) -> Result<bool, String>;
}

/// AppOps' process-local projection used by `BroadcastSkipPolicy`.
pub trait BroadcastPolicyAppOpsSource: Send + Sync + 'static {
    fn permission_to_op_code(&self, permission: &str) -> binder::Result<Option<u32>>;

    fn note_operation(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: &str,
    ) -> Result<i32, String>;

    fn check_operation(&self, code: u32, uid: u32, package_name: &str) -> Result<i32, String>;
}

/// The mutable non-AppOps inputs of `ActivityManagerService.appRestrictedInBackgroundLOSP`.
pub trait BroadcastBackgroundRestrictionSource: Send + Sync + 'static {
    fn is_on_battery(&self) -> bool;
    fn force_background_check_on_restricted_apps(&self) -> bool;
    fn app_standby_bucket(&self, package_name: &str, user_id: u32) -> Result<i32, String>;
    fn force_background_check(&self) -> bool;
    fn is_device_idle_allowlisted(&self, uid: u32, allow_except_idle_too: bool) -> bool;
    fn record_background_check_violation(&self, action: Option<&str>, package_name: &str);
}

/// D04's exact permission-review UI handoff. D03 always skips a review-gated delivery; this
/// callback only performs AOSP's explicit/foreground PendingIntent-and-activity side effect.
pub trait BroadcastPermissionReviewLauncher: Send + Sync + 'static {
    fn request_review(
        &self,
        request: &BroadcastRequest,
        caller: &BroadcastCaller,
        context: &BroadcastPolicyContext,
        receiving_package_name: &str,
        receiving_user_id: i32,
    ) -> Result<(), String>;
}

/// Mechanical Native translation of Android 14 `BroadcastSkipPolicy`.
pub struct BroadcastSkipPolicy {
    associations: ActivityManagerAssociationAuthority,
    compat: Arc<dyn BroadcastCompatSource>,
    firewall: Arc<IntentFirewallAuthority>,
    component_permissions: Arc<ActivityManagerPermissionAuthority>,
    permission_state: Arc<dyn BroadcastPolicyPermissionSource>,
    packages: Arc<dyn BroadcastPackageSource>,
    app_ops: Arc<dyn BroadcastPolicyAppOpsSource>,
    users: Arc<dyn BroadcastUserSource>,
    processes: ProcessListAuthority,
    uid_state: Arc<UidStateAuthority>,
    background_restrictions: Mutex<Option<Arc<dyn BroadcastBackgroundRestrictionSource>>>,
    permission_review: Mutex<Option<Arc<dyn BroadcastPermissionReviewLauncher>>>,
}

impl BroadcastSkipPolicy {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        associations: ActivityManagerAssociationAuthority,
        compat: Arc<dyn BroadcastCompatSource>,
        firewall: Arc<IntentFirewallAuthority>,
        component_permissions: Arc<ActivityManagerPermissionAuthority>,
        permission_state: Arc<dyn BroadcastPolicyPermissionSource>,
        packages: Arc<dyn BroadcastPackageSource>,
        app_ops: Arc<dyn BroadcastPolicyAppOpsSource>,
        users: Arc<dyn BroadcastUserSource>,
        processes: ProcessListAuthority,
        uid_state: Arc<UidStateAuthority>,
        background_restrictions: Arc<dyn BroadcastBackgroundRestrictionSource>,
        permission_review: Arc<dyn BroadcastPermissionReviewLauncher>,
    ) -> Self {
        Self::with_later_owners(
            associations,
            compat,
            firewall,
            component_permissions,
            permission_state,
            packages,
            app_ops,
            users,
            processes,
            uid_state,
            Some(background_restrictions),
            Some(permission_review),
        )
    }

    /// Constructs AMS at its normal early SystemServer point, before the D04 permission-review
    /// activity and D06 UsageStats/DeviceIdle/Battery owners are started. Calls which actually
    /// require an unattached owner fail closed; no permissive placeholder policy is installed.
    #[allow(clippy::too_many_arguments)]
    pub fn new_before_later_owners(
        associations: ActivityManagerAssociationAuthority,
        compat: Arc<dyn BroadcastCompatSource>,
        firewall: Arc<IntentFirewallAuthority>,
        component_permissions: Arc<ActivityManagerPermissionAuthority>,
        permission_state: Arc<dyn BroadcastPolicyPermissionSource>,
        packages: Arc<dyn BroadcastPackageSource>,
        app_ops: Arc<dyn BroadcastPolicyAppOpsSource>,
        users: Arc<dyn BroadcastUserSource>,
        processes: ProcessListAuthority,
        uid_state: Arc<UidStateAuthority>,
    ) -> Self {
        Self::with_later_owners(
            associations,
            compat,
            firewall,
            component_permissions,
            permission_state,
            packages,
            app_ops,
            users,
            processes,
            uid_state,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_later_owners(
        associations: ActivityManagerAssociationAuthority,
        compat: Arc<dyn BroadcastCompatSource>,
        firewall: Arc<IntentFirewallAuthority>,
        component_permissions: Arc<ActivityManagerPermissionAuthority>,
        permission_state: Arc<dyn BroadcastPolicyPermissionSource>,
        packages: Arc<dyn BroadcastPackageSource>,
        app_ops: Arc<dyn BroadcastPolicyAppOpsSource>,
        users: Arc<dyn BroadcastUserSource>,
        processes: ProcessListAuthority,
        uid_state: Arc<UidStateAuthority>,
        background_restrictions: Option<Arc<dyn BroadcastBackgroundRestrictionSource>>,
        permission_review: Option<Arc<dyn BroadcastPermissionReviewLauncher>>,
    ) -> Self {
        Self {
            associations,
            compat,
            firewall,
            component_permissions,
            permission_state,
            packages,
            app_ops,
            users,
            processes,
            uid_state,
            background_restrictions: Mutex::new(background_restrictions),
            permission_review: Mutex::new(permission_review),
        }
    }

    /// Attaches the D06 background-restriction authorities at their real SystemServer phase.
    pub fn attach_background_restrictions(
        &self,
        source: Arc<dyn BroadcastBackgroundRestrictionSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.background_restrictions);
        if slot.is_some() {
            return Err("Broadcast background-restriction owner is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches D04's permission-review activity handoff at its real SystemServer phase.
    pub fn attach_permission_review(
        &self,
        source: Arc<dyn BroadcastPermissionReviewLauncher>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.permission_review);
        if slot.is_some() {
            return Err("Broadcast permission-review owner is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn check_manifest(
        &self,
        request: &BroadcastRequest,
        caller: &BroadcastCaller,
        context: &BroadcastPolicyContext,
        receiver: &super::broadcast::ResolvedBroadcastReceiver,
    ) -> Result<(), BroadcastPolicyFailure> {
        let target_uid = receiver.process.package_uid;
        let target_package = receiver.component.package_name();
        let target_user_id = receiver.process.user_id;
        let target_sdk = receiver.process.target_sdk_version;
        let component = receiver.component.flatten_to_string();

        if target_sdk < request.options.minimum_target_sdk
            || target_sdk > request.options.maximum_target_sdk
        {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Target SDK mismatch: receiver {component} targets {target_sdk} but delivery restricted to [{}, {}]",
                request.options.minimum_target_sdk, request.options.maximum_target_sdk
            )));
        }
        self.check_compat_change(request, target_uid)?;
        self.check_association_and_firewall(request, context, target_package, target_uid)?;

        if !self.check_component_permission_signed(
            receiver.permission.as_deref(),
            context.calling_pid,
            context.calling_uid,
            Some(target_uid),
            receiver.exported,
        )? {
            return Err(BroadcastPolicyFailure::Skip(if receiver.exported {
                format!(
                    "Permission Denial: broadcasting to {component} requires {:?}",
                    receiver.permission
                )
            } else {
                format!("Permission Denial: {component} is not exported from uid {target_uid}")
            }));
        }
        if let Some(permission) = receiver.permission.as_deref() {
            if let Some(code) = self.app_ops.permission_to_op_code(permission)
                .map_err(|status| BroadcastPolicyFailure::Exception(Arc::new(status)))? {
                let calling_uid = self.valid_calling_uid(context)?;
                let calling_package = self.valid_calling_package(context)?;
                if !self.note_allowed(
                    code,
                    calling_uid,
                    calling_package,
                    context.calling_feature_id.as_deref(),
                    &format!("Broadcast delivered to {}", receiver.component.class_name()),
                )? {
                    return Err(BroadcastPolicyFailure::Skip(format!(
                        "Appop Denial: broadcasting to {component} requires appop {code}"
                    )));
                }
            }
        }

        if receiver.receiver_flags & RECEIVER_FLAG_SINGLE_USER != 0
            && !self.check_component_permission(
                Some(INTERACT_ACROSS_USERS),
                -1,
                target_uid,
                None,
                true,
            )?
        {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Permission Denial: Receiver {component} requests FLAG_SINGLE_USER but uid {target_uid} does not hold {INTERACT_ACROSS_USERS}"
            )));
        }
        if receiver.instant_app && !Self::calling_uid_matches(context, target_uid) {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Instant App Denial: manifest receiver {component} does not support cross-UID delivery"
            )));
        }
        if caller.instant_app
            && !receiver.visible_to_instant_app
            && !Self::calling_uid_matches(context, target_uid)
        {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Instant App Denial: receiver {component} is not visible to instant apps"
            )));
        }
        if self
            .processes
            .snapshot(&receiver.process.key)
            .map_or(false, |process| process.error_state.crashing)
        {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Skipping delivery to {component}: process crashing"
            )));
        }
        // API 34 deliberately catches every exception from this one Package
        // query and skips the receiver. Other policy calls do not share that catch.
        let available = match self
            .packages
            .is_package_available(target_package, target_user_id)
        {
            Ok(available) => available,
            Err(_) => {
                return Err(BroadcastPolicyFailure::Skip(format!("Exception getting recipient info for {target_package}")));
            }
        };
        if !available {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Skipping delivery to {target_package} / {target_uid}: package no longer available"
            )));
        }
        self.check_permissions_review(
            request,
            caller,
            context,
            target_package,
            target_user_id as i32,
            target_uid,
            target_sdk,
        )?;

        let app_start_mode = self.app_start_mode(target_uid, target_package, target_sdk)?;
        if app_start_mode == APP_START_MODE_DISABLED {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Background execution disabled: receiving {:?} to {component}",
                request.intent.action
            )));
        }
        if app_start_mode != APP_START_MODE_NORMAL && self.disallow_background_start(request)? {
            if let Some(background_restrictions) =
                lock_unpoisoned(&self.background_restrictions).clone()
            {
                background_restrictions.record_background_check_violation(
                    request.intent.action.as_deref(),
                    target_package,
                );
            }
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Background execution not allowed: receiving {:?} to {component}",
                request.intent.action
            )));
        }
        if request.intent.action.as_deref() != Some(ACTION_SHUTDOWN)
            && !self.users.is_user_running(target_user_id)?
        {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Skipping delivery to {target_package} / {target_uid}: user is not running"
            )));
        }

        self.check_excluded_permissions(
            request,
            ReceiverPermissionQuery::Manifest,
            target_uid,
            target_package,
        )?;
        self.check_excluded_package(request, target_package)?;
        if target_uid != SYSTEM_UID {
            self.check_required_permissions(
                request,
                ReceiverPermissionQuery::Manifest,
                target_uid,
                target_package,
                &receiver.attribution_tags,
                &format!("Broadcast delivered to {}", receiver.component.class_name()),
            )?;
        }
        self.check_explicit_app_op(
            request,
            target_uid,
            target_package,
            &receiver.attribution_tags,
            &format!("Broadcast delivered to {}", receiver.component.class_name()),
        ).map_err(BroadcastPolicyFailure::Skip)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_registered(
        &self,
        request: &BroadcastRequest,
        caller: &BroadcastCaller,
        context: &BroadcastPolicyContext,
        receiver: &binder::SpIBinder,
        process_key: &super::process::ProcessKey,
        pid: i32,
        uid: u32,
        user_id: i32,
        package_name: &str,
        feature_id: Option<&str>,
        receiver_id: Option<&str>,
        required_permission: Option<&str>,
        instant_app: bool,
        visible_to_instant_app: bool,
        exported: bool,
    ) -> Result<(), BroadcastPolicyFailure> {
        self.check_compat_change(request, uid)?;
        self.check_association_and_firewall(request, context, package_name, uid)?;
        if let Some(permission) = required_permission {
            if !self.check_component_permission_signed(
                Some(permission),
                context.calling_pid,
                context.calling_uid,
                None,
                true,
            )? {
                return Err(BroadcastPolicyFailure::Skip(format!(
                    "Permission Denial: broadcasting to registered receiver requires {permission}"
                )));
            }
            if let Some(code) = self.app_ops.permission_to_op_code(permission)
                .map_err(|status| BroadcastPolicyFailure::Exception(Arc::new(status)))? {
                let calling_uid = self.valid_calling_uid(context)?;
                let calling_package = self.valid_calling_package(context)?;
                if !self.note_allowed(
                    code,
                    calling_uid,
                    calling_package,
                    context.calling_feature_id.as_deref(),
                    "Broadcast sent to protected receiver",
                )? {
                    return Err(BroadcastPolicyFailure::Skip(format!(
                        "Appop Denial: protected registered receiver requires appop {code}"
                    )));
                }
            }
        }

        let live = self.processes.snapshot(process_key);
        if live.as_ref().map_or(true, |process| {
            process.pid != pid
                || !process.attached
                || process.application_thread.is_none()
                || process.error_state.crashing
        }) {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Skipping delivery to registered receiver {receiver:?}: process gone or crashing"
            )));
        }
        if request.intent.flags & FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS == 0
            && instant_app
            && !Self::calling_uid_matches(context, uid)
        {
            return Err(BroadcastPolicyFailure::Skip("Instant App Denial: sender did not specify FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS"
                    .to_owned()));
        }
        if !visible_to_instant_app && caller.instant_app && !Self::calling_uid_matches(context, uid)
        {
            return Err(BroadcastPolicyFailure::Skip("Instant App Denial: registered receiver is not visible to instant apps".to_owned()));
        }

        let attribution_tags = feature_id
            .map(str::to_owned)
            .into_iter()
            .collect::<Vec<_>>();
        self.check_required_permissions(
            request,
            ReceiverPermissionQuery::Registered(pid),
            uid,
            package_name,
            &attribution_tags,
            &format!(
                "Broadcast delivered to registered receiver {}",
                receiver_id.unwrap_or("")
            ),
        )?;
        if request.required_permissions.is_empty()
            && !self.check_component_permission(None, pid, uid, None, true)?
        {
            return Err(BroadcastPolicyFailure::Skip("Permission Denial: registered receiver security check failed".to_owned()));
        }
        self.check_excluded_permissions(
            request,
            ReceiverPermissionQuery::Registered(pid),
            uid,
            package_name,
        )?;
        self.check_excluded_package(request, package_name)?;
        self.check_explicit_app_op(
            request,
            uid,
            package_name,
            &attribution_tags,
            &format!(
                "Broadcast delivered to registered receiver {}",
                receiver_id.unwrap_or("")
            ),
        )?;

        let exported_check_uid = if request.sticky {
            context
                .original_sticky_calling_uid
                .and_then(|uid| i32::try_from(uid).ok())
                .unwrap_or(-1)
        } else {
            context.calling_uid
        };
        if !exported
            && !self.check_component_permission_signed(
                None,
                context.calling_pid,
                exported_check_uid,
                Some(uid),
                false,
            )?
        {
            return Err(BroadcastPolicyFailure::Skip(format!(
                "Exported Denial: uid {} cannot send to non-exported registered receiver uid {uid}",
                exported_check_uid
            )));
        }
        let target_sdk = live
            .as_ref()
            .map(|process| process.target_sdk_version)
            .unwrap_or(ANDROID_M_API_LEVEL);
        self.check_permissions_review(
            request,
            caller,
            context,
            package_name,
            user_id,
            uid,
            target_sdk,
        ).map_err(BroadcastPolicyFailure::Skip)
    }

    fn check_compat_change(&self, request: &BroadcastRequest, uid: u32) -> Result<(), String> {
        if let Some((change_id, required_enabled)) = request.options.required_compat_change {
            let actual_enabled = self
                .compat
                .is_change_enabled_for_uid(change_id, uid)
                .map_err(|message| format!("compat change {change_id} evaluation failed: {message}"))?;
            if actual_enabled != required_enabled {
                return Err(format!(
                    "compat change {change_id} is {actual_enabled} for receiver UID {uid}, required {required_enabled}"
                ));
            }
        }
        Ok(())
    }

    fn check_association_and_firewall(
        &self,
        request: &BroadcastRequest,
        context: &BroadcastPolicyContext,
        target_package: &str,
        target_uid: u32,
    ) -> Result<(), BroadcastPolicyFailure> {
        if !self.associations.is_allowed_signed(
            context.calling_package.as_deref(),
            context.calling_uid,
            target_package,
            target_uid,
        ) {
            return Err(format!(
                "Association not allowed: {:?} ({}) to {target_package} ({target_uid})",
                context.calling_package, context.calling_uid
            ).into());
        }
        // IntentFirewall receives BroadcastRecord.resolvedType, which can differ from the raw
        // MIME type retained by the caller's Intent object.
        let mut resolved_intent;
        let firewall_intent = if let Some(resolved_type) = request.resolved_type.as_deref() {
            resolved_intent = request.intent.clone();
            resolved_intent.mime_type = Some(resolved_type.to_owned());
            &resolved_intent
        } else {
            &request.intent
        };
        if !self.firewall.check_broadcast(
            firewall_intent,
            context.calling_uid,
            context.calling_pid,
            target_uid,
        ).map_err(|e|BroadcastPolicyFailure::Exception(Arc::new(
            native_framework::native_binder_failure_sdk::callback_failure_to_status(e))))? {
            return Err(format!(
                "Firewall blocked broadcast from {:?} ({}) to {target_package} ({target_uid})",
                context.calling_package, context.calling_uid
            ).into());
        }
        Ok(())
    }

    fn check_component_permission(
        &self,
        permission: Option<&str>,
        pid: i32,
        uid: u32,
        owning_uid: Option<u32>,
        exported: bool,
    ) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        self.check_component_permission_signed(permission, pid, uid, owning_uid, exported)
    }

    fn check_component_permission_signed(
        &self,
        permission: Option<&str>,
        pid: i32,
        uid: i32,
        owning_uid: Option<u32>,
        exported: bool,
    ) -> Result<bool, String> {
        let owning_uid = owning_uid
            .map(i32::try_from)
            .transpose()
            .map_err(|_| "component owning UID exceeds the signed range".to_owned())?
            .unwrap_or(-1);
        self.component_permissions
            .check_component_permission(permission, pid, uid, owning_uid, exported)
    }

    fn valid_calling_uid(&self, context: &BroadcastPolicyContext) -> Result<u32, String> {
        u32::try_from(context.calling_uid).map_err(|_| {
            format!(
                "broadcast sender UID {} is invalid for AppOps",
                context.calling_uid
            )
        })
    }

    fn valid_calling_package<'a>(
        &self,
        context: &'a BroadcastPolicyContext,
    ) -> Result<&'a str, String> {
        context
            .calling_package
            .as_deref()
            .ok_or_else(|| "broadcast sender package is null for AppOps".to_owned())
    }

    fn calling_uid_matches(context: &BroadcastPolicyContext, target_uid: u32) -> bool {
        i32::try_from(target_uid)
            .map(|target_uid| target_uid == context.calling_uid)
            .unwrap_or(false)
    }

    fn check_receiver_permission(
        &self,
        permission: &str,
        query: ReceiverPermissionQuery,
        uid: u32,
        package_name: &str,
    ) -> Result<bool, String> {
        match query {
            ReceiverPermissionQuery::Registered(pid) => {
                self.check_component_permission(Some(permission), pid, uid, None, true)
            }
            ReceiverPermissionQuery::Manifest => {
                // UserHandle.getUserId(ApplicationInfo.uid); no caller identity clear.
                let user_id = (uid / PER_USER_RANGE) as i32;
                match self.packages.check_permission(permission, package_name, user_id) {
                    Ok(result) => Ok(result == 0),
                    // Java catches RemoteException only. Security and service-specific
                    // failures are not permission-denied facts.
                    Err(error)
                        if error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED =>
                    {
                        Ok(false)
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
        }
    }

    fn check_required_permissions(
        &self,
        request: &BroadcastRequest,
        query: ReceiverPermissionQuery,
        receiver_uid: u32,
        receiver_package: &str,
        attribution_tags: &[String],
        message: &str,
    ) -> Result<(), BroadcastPolicyFailure> {
        for permission in &request.required_permissions {
            if !self.check_receiver_permission(
                permission,
                query,
                receiver_uid,
                receiver_package,
            )? {
                return Err(BroadcastPolicyFailure::Skip(format!(
                    "Permission Denial: receiver {receiver_package} requires {permission}"
                )));
            }
            let Some(code) = self.app_ops.permission_to_op_code(permission)
                .map_err(|status| BroadcastPolicyFailure::Exception(Arc::new(status)))? else {
                continue;
            };
            if request.app_op.and_then(|value| u32::try_from(value).ok()) == Some(code) {
                continue;
            }
            if !self.note_for_attribution_tags(
                code,
                receiver_uid,
                receiver_package,
                attribution_tags,
                message,
            )? {
                return Err(BroadcastPolicyFailure::Skip(format!(
                    "Appop Denial: receiver {receiver_package} requires appop {code}"
                )));
            }
        }
        Ok(())
    }

    fn check_excluded_permissions(
        &self,
        request: &BroadcastRequest,
        query: ReceiverPermissionQuery,
        receiver_uid: u32,
        receiver_package: &str,
    ) -> Result<(), BroadcastPolicyFailure> {
        for permission in &request.excluded_permissions {
            let granted = self.check_receiver_permission(
                permission,
                query,
                receiver_uid,
                receiver_package,
            )?;
            // Both AOSP receiver branches map the permission before testing
            // granted. In particular a denied permission does not suppress the
            // Framework mapping's Health lookup or its possible failure.
            let app_op = self.app_ops.permission_to_op_code(permission)
                .map_err(|status| BroadcastPolicyFailure::Exception(Arc::new(status)))?;
            if !granted {
                continue;
            }
            if let Some(code) = app_op {
                if self
                    .app_ops
                    .check_operation(code, receiver_uid, receiver_package)?
                    == MODE_ALLOWED
                {
                    return Err(BroadcastPolicyFailure::Skip(format!(
                        "Skipping delivery to {receiver_package} due to excluded permission {permission} and appop {code}"
                    )));
                }
            } else {
                return Err(BroadcastPolicyFailure::Skip(format!(
                    "Skipping delivery to {receiver_package} due to excluded permission {permission}"
                )));
            }
        }
        Ok(())
    }

    fn check_excluded_package(
        &self,
        request: &BroadcastRequest,
        receiver_package: &str,
    ) -> Result<(), String> {
        if request
            .excluded_packages
            .iter()
            .any(|package| package == receiver_package)
        {
            Err(format!(
                "Skipping delivery to excluded package {receiver_package}"
            ))
        } else {
            Ok(())
        }
    }

    fn check_explicit_app_op(
        &self,
        request: &BroadcastRequest,
        receiver_uid: u32,
        receiver_package: &str,
        attribution_tags: &[String],
        message: &str,
    ) -> Result<(), String> {
        let Some(code) = request.app_op else {
            return Ok(());
        };
        let code = u32::try_from(code).map_err(|_| format!("invalid AppOp {code}"))?;
        if self.note_for_attribution_tags(
            code,
            receiver_uid,
            receiver_package,
            attribution_tags,
            message,
        )? {
            Ok(())
        } else {
            Err(format!(
                "Appop Denial: receiver {receiver_package} requires appop {code}"
            ))
        }
    }

    fn note_for_attribution_tags(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        attribution_tags: &[String],
        message: &str,
    ) -> Result<bool, String> {
        if attribution_tags.is_empty() {
            return self.note_allowed(code, uid, package_name, None, message);
        }
        for tag in attribution_tags {
            if !self.note_allowed(code, uid, package_name, Some(tag), message)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn note_allowed(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: &str,
    ) -> Result<bool, String> {
        Ok(self
            .app_ops
            .note_operation(code, uid, package_name, attribution_tag, message)?
            == MODE_ALLOWED)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_permissions_review(
        &self,
        request: &BroadcastRequest,
        caller: &BroadcastCaller,
        context: &BroadcastPolicyContext,
        package_name: &str,
        user_id: i32,
        uid: u32,
        target_sdk: i32,
    ) -> Result<(), String> {
        // BroadcastFilter.owningUserId is the signed registration user, including
        // USER_ALL. Permission owns the target-SDK/review decision; a registration
        // for all users must not be rejected before that query's normal false return.
        if !self
            .permission_state
            .is_permissions_review_required(uid, target_sdk)?
        {
            return Ok(());
        }
        let caller_foreground = caller.process.as_ref().map_or(true, |process| {
            self.processes.snapshot(process).map_or(false, |process| {
                process.set_sched_group != SCHED_GROUP_BACKGROUND
            })
        });
        if caller_foreground && request.intent.component.is_some() {
            match lock_unpoisoned(&self.permission_review).clone() {
                Some(permission_review) => {
                    if let Err(error) = permission_review.request_review(
                        request,
                        caller,
                        context,
                        package_name,
                        user_id,
                    ) {
                        log::warn!(
                            "failed to launch permission review for u{} {}: {}",
                            user_id,
                            package_name,
                            error
                        );
                    }
                }
                None => log::warn!(
                    "permission review remains required for u{} {}, but D04 is not attached",
                    user_id,
                    package_name
                ),
            }
        }
        Err(format!(
            "Skipping delivery to {package_name}: permission review required"
        ))
    }

    fn app_start_mode(&self, uid: u32, package_name: &str, target_sdk: i32) -> Result<i32, String> {
        let uid_i32 = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        if self.uid_state.is_pending_top_uid(uid_i32) {
            return Ok(APP_START_MODE_NORMAL);
        }
        if self
            .packages
            .is_package_instant_app(package_name, uid / PER_USER_RANGE)?
        {
            return Ok(APP_START_MODE_DISABLED);
        }
        if target_sdk >= ANDROID_O_API_LEVEL {
            return Ok(APP_START_MODE_DELAYED_RIGID);
        }
        let background_restrictions = lock_unpoisoned(&self.background_restrictions)
            .clone()
            .ok_or_else(|| {
                "D06 broadcast background-restriction owner is not attached".to_owned()
            })?;
        if background_restrictions.is_on_battery()
            && background_restrictions.force_background_check_on_restricted_apps()
            && background_restrictions.app_standby_bucket(package_name, uid / PER_USER_RANGE)?
                >= STANDBY_BUCKET_RESTRICTED
        {
            return Ok(APP_START_MODE_DELAYED);
        }
        let mode =
            self.app_ops
                .note_operation(OP_RUN_IN_BACKGROUND, uid, package_name, None, "")?;
        match mode {
            MODE_ALLOWED => {
                let core_uid = uid % PER_USER_RANGE < FIRST_APPLICATION_UID;
                if background_restrictions.force_background_check()
                    && !core_uid
                    && !background_restrictions.is_device_idle_allowlisted(uid, true)
                {
                    Ok(APP_START_MODE_DELAYED)
                } else {
                    Ok(APP_START_MODE_NORMAL)
                }
            }
            MODE_IGNORED => Ok(APP_START_MODE_DELAYED),
            _ => Ok(APP_START_MODE_DELAYED_RIGID),
        }
    }

    fn disallow_background_start(&self, request: &BroadcastRequest) -> Result<bool, String> {
        if request.intent.flags & FLAG_RECEIVER_EXCLUDE_BACKGROUND != 0 {
            return Ok(true);
        }
        if request.intent.component.is_some()
            || request.intent.package_name.is_some()
            || request.intent.flags & FLAG_RECEIVER_INCLUDE_BACKGROUND != 0
        {
            return Ok(false);
        }
        Ok(!self
            .permission_state
            .are_signature_only_permissions(&request.required_permissions)?)
    }
}

impl BroadcastDeliveryPolicySource for BroadcastSkipPolicy {
    fn check_delivery(
        &self,
        request: &BroadcastRequest,
        caller: &BroadcastCaller,
        context: &BroadcastPolicyContext,
        target: &BroadcastReceiverTarget,
    ) -> Result<(), BroadcastPolicyFailure> {
        match target {
            BroadcastReceiverTarget::Manifest(receiver) => {
                self.check_manifest(request, caller, context, receiver)
            }
            BroadcastReceiverTarget::Registered {
                receiver,
                process,
                pid,
                uid,
                user_id,
                package_name,
                feature_id,
                receiver_id,
                required_permission,
                instant_app,
                visible_to_instant_app,
                exported,
                ..
            } => self.check_registered(
                request,
                caller,
                context,
                receiver,
                process,
                *pid,
                *uid,
                *user_id,
                package_name,
                feature_id.as_deref(),
                receiver_id.as_deref(),
                required_permission.as_deref(),
                *instant_app,
                *visible_to_instant_app,
                *exported,
            ),
        }
    }
}
