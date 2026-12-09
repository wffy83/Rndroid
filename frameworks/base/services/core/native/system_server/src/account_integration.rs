// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-preserving bridges for AccountManagerService's currently exercised boot path.

#[cfg(native_services_image)]
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_system_sdk as native_system;

use crate::native_account_service::{
    AccountAppOpsLifecycleObserver, AccountAppOpsLifecycleSource, AccountLifecycleRegistration,
    AccountPermissionChangeObserver, AccountPermissionChangeSource,
    NativeAccountAuthenticatorCacheReceiver, NativeAccountPackageMonitorReceiver,
    NativeAccountPackageRemovedReceiver, NativeAccountSystemServerComposition,
    NativeAccountUserLifecycleProjection, NativeAccountUserRemovedReceiver, ACCOUNT_SERVICE_NAME,
};
use crate::native_account_state::{
    Account, AccountAttachmentError, AccountAuthenticatorServiceSource, AccountCaller,
    AccountBroadcastAuthority, AccountBroadcastEffect,
    AccountEnvironment, AccountError, AccountPackage, AccountStorageAuthority, AccountsPaths,
    AuthenticatorIntent, AuthenticatorServiceInfo, ResolvedAuthenticatorActivity,
    AccountAuthenticatorCandidate, CacheError, RegisteredServicesEnvironment,
};
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeApplicationContext,
    NativeBroadcastReceiver, NativeContextPackageManager, NativeContextUserManager,
    NativeSystemActivityThread, SendBroadcastRequest, SendBroadcastOptions, BroadcastSendError,
};
use crate::native_appops_service::{
    AppOpsAccountModeObserver, AppOpsAccountModeRegistration, NativeAppOpsAccountProjection,
};
use crate::native_package_service::install_broadcast_consumer::{
    PackageInstallDecodedBroadcastExtras, PackageInstallUserBroadcastPayloadCodec,
};
use crate::native_package_service::system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalDecodedBroadcastExtras,
    PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec,
};
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_permission_manager::manager_service::{
    NativePermissionChangeSource, PermissionChangeObserver, PermissionChangeRegistration,
};
use native_framework::AndroidUserStorageEnvironment;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser};
use crate::native_user_broadcast_payload::decode_user_broadcast_extras;
use crate::native_user_client::UserSnapshotAuthority;
use std::sync::Arc;

/// AccountManagerService's original System Context broadcasts through the already
/// constructed ActivityThread/AMS route. This adapter owns no Account state or receiver map.
pub struct AccountBroadcastBridge(pub Arc<NativeSystemActivityThread>);

fn account_broadcast_failure(error: BroadcastSendError) -> AccountError {
    use native_framework::native_handler_runtime::CallbackFailure;
    let (status, remote) = match &error {
        BroadcastSendError::Exception(status) => (status, false),
        BroadcastSendError::RemoteFromSystemServer(status) => (status, true),
        BroadcastSendError::InvalidArgument(_) =>
            return AccountError::from_callback_failure(CallbackFailure::new(error)),
    };
    let Some(original) = native_framework::native_binder_death::failure::uncaught_exception(status)
        else { return AccountError::from_callback_failure(CallbackFailure::new(error)); };
    // SAFETY: the mature Status adapter acquired the same LocalException's independent
    // readout/cause lease before this temporary broadcast error carrier retires.
    let failure = unsafe { CallbackFailure::from_uncaught(original) };
    let failure = if remote {
        native_framework::native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
    } else { failure };
    AccountError::from_callback_failure(failure)
}

impl AccountBroadcastBridge {
    fn send(&self, user: u32, intent: native_framework::native_intent::Intent,
        options: SendBroadcastOptions) -> Result<(), AccountError> {
        // ContextImpl.sendBroadcastAsUser evaluates the actual resolver even for an
        // action-only Intent. There is no MIME/data here, so resolveTypeIfNeeded is null.
        self.0.application_context().content_resolver().map_err(|message|
            AccountError::from_callback_failure(native_framework::native_context_impl::context_boundary(message)))?;
        self.0.send_broadcast(SendBroadcastRequest {
            calling_package: "android".to_owned(), calling_feature_id: None,
            intent, owner_payload: Vec::new(), resolved_type: None,
            required_permissions: Vec::new(), excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, options,
            result_to: None, initial_result: Default::default(), ordered: false,
            sticky: false, user_id: user as i32, broadcast_allow_list: None,
            timeout_exempt: false, share_identity: false,
        }).map(|_| ()).map_err(account_broadcast_failure)
    }

    fn notify_package(&self, user: u32, package: String) -> Result<(), AccountError> {
        native_framework::native_log_output::info(native_framework::native_log_output::MAIN,
            "AccountManagerService", &format!("notifying package={package} for userId={user}, sending broadcast of android.accounts.action.VISIBLE_ACCOUNTS_CHANGED"));
        let mut intent = native_framework::native_intent::Intent::with_action(
            "android.accounts.action.VISIBLE_ACCOUNTS_CHANGED");
        intent.package_name = Some(package);
        intent.flags = 0x4000_0000; // FLAG_RECEIVER_REGISTERED_ONLY
        self.send(user, intent, SendBroadcastOptions::default())
    }
}

impl AccountBroadcastAuthority for AccountBroadcastBridge {
    fn attachment_gate(&self) -> Result<(), AccountAttachmentError> {
        // This capability already retains the original System Context dispatcher and
        // same AMS route; no late pseudo-ready marker or alternate broadcaster exists.
        Ok(())
    }

    fn emit(&self, effect: AccountBroadcastEffect) -> Result<(), AccountError> {
        match effect {
            AccountBroadcastEffect::VisibleAccountsChanged { user_id, package_name, .. } =>
                self.notify_package(user_id, package_name),
            AccountBroadcastEffect::AccountsChanged {
                user_id, account_type, packages, use_case,
            } => {
                for package in packages { self.notify_package(user_id, package)?; }
                // The global LOGIN broadcast is unconditional, including validation's
                // packages=[] finally. It is not a typed listener callback or an ACK.
                native_framework::native_log_output::info(native_framework::native_log_output::MAIN,
                    "AccountManagerService", &format!("the accountType= {account_type} changed with useCase={use_case} for userId={user_id}, sending broadcast of android.accounts.LOGIN_ACCOUNTS_CHANGED"));
                let mut intent = native_framework::native_intent::Intent::with_action(
                    "android.accounts.LOGIN_ACCOUNTS_CHANGED");
                intent.flags = 0x0400_0000 | 0x0100_0000;
                self.send(user_id, intent, SendBroadcastOptions {
                    delivery_group_policy: 1, // DELIVERY_GROUP_POLICY_MOST_RECENT
                    ..Default::default()
                })
            }
            AccountBroadcastEffect::AccountRemoved { user_id, account, packages, use_case } => {
                for package in packages {
                    native_framework::native_log_output::info(native_framework::native_log_output::MAIN,
                        "AccountManagerService", &format!("the account with type={} removed while useCase={use_case} for userId={user_id}, sending broadcast of android.accounts.action.ACCOUNT_REMOVED", account.account_type));
                    let mut intent = native_framework::native_intent::Intent::with_action(
                        "android.accounts.action.ACCOUNT_REMOVED");
                    intent.flags = 0x0100_0000; // FLAG_RECEIVER_INCLUDE_BACKGROUND
                    intent.package_name = Some(package);
                    intent.extra_account_name = Some(Some(account.name.clone()));
                    intent.extra_account_type = Some(Some(account.account_type.clone()));
                    self.send(user_id, intent, SendBroadcastOptions::default())?;
                }
                Ok(())
            }
        }
    }
}

pub struct AccountLifecycleSystemService {
    account: Arc<NativeAccountSystemServerComposition>,
    lifecycle: NativeAccountUserLifecycleProjection,
}

impl AccountLifecycleSystemService {
    pub fn new(account: Arc<NativeAccountSystemServerComposition>) -> Self {
        let lifecycle = account.system_service_lifecycle();
        Self { account, lifecycle }
    }
}

impl SystemService for AccountLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.accounts.AccountManagerService$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|failure| match failure {
            SystemServicePhaseFailure::Original(failure) => failure.to_string(),
            SystemServicePhaseFailure::Diagnostic(message) => message,
        })
    }

    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        let account = self
            .account
            .unpublished_binder()
            .map_err(|error| SystemServicePhaseFailure::Original(error.into_callback_failure()))?;
        binder::add_service(ACCOUNT_SERVICE_NAME, account.as_binder())
            .map_err(|status| SystemServicePhaseFailure::Original(
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::from(status))))?;
        self.account
            .publication_complete()
            .map_err(|error| SystemServicePhaseFailure::Original(error.into_callback_failure()))
    }

    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_unlocking_typed(user).map_err(|failure| match failure {
            SystemServicePhaseFailure::Original(failure) => failure.to_string(),
            SystemServicePhaseFailure::Diagnostic(message) => message,
        })
    }

    fn on_user_unlocking_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.lifecycle
            .on_user_unlocking(user.user_id())
            .map_err(|error| SystemServicePhaseFailure::Original(error.into_callback_failure()))
    }

    fn on_user_stopped(&self, user: &TargetUser) -> Result<(), String> {
        self.lifecycle.on_user_stopped(user.user_id());
        Ok(())
    }
}

fn outside_current_path(operation: &str) -> String {
    format!("Account operation {operation} is outside the attached D01-D03 matched boot path")
}

fn package_name(delivery: &BroadcastDelivery) -> Result<&str, String> {
    delivery
        .intent
        .data
        .scheme_specific_part
        .as_deref()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "Account package broadcast omitted its package URI".to_owned())
}

fn package_uid_and_replacing(delivery: &BroadcastDelivery) -> Result<(u32, bool), String> {
    let action = delivery.intent.action.as_deref().unwrap_or("");
    let (uid, replacing) = if delivery.owner_payload.starts_with(b"NPIU") {
        let decoded =
            PackageInstallUserBroadcastPayloadCodec::decode_bytes(&delivery.owner_payload)?;
        match decoded.extras() {
            PackageInstallDecodedBroadcastExtras::Install(extras) => {
                (extras.uid(), extras.replacing().unwrap_or(false))
            }
            PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => {
                (extras.uid(), extras.replacing())
            }
            PackageInstallDecodedBroadcastExtras::None => (-1, false),
        }
    } else if delivery.owner_payload.starts_with(b"NPRU") {
        let decoded = PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode_bytes(
            &delivery.owner_payload,
        )?;
        match decoded.extras() {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                (extras.uid(), extras.replacing().unwrap_or(false))
            }
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(extras) => {
                (extras.uid(), extras.replacing())
            }
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => (-1, false),
        }
    } else {
        return Err(format!(
            "Account {action} broadcast omitted its Package-owned extras schema"
        ));
    };
    let uid = u32::try_from(uid)
        .map_err(|_| format!("Account {action} broadcast omitted a valid package UID"))?;
    Ok((uid, replacing))
}

pub struct AccountPackageRemovedBroadcastReceiver {
    endpoint: NativeAccountPackageRemovedReceiver,
}

impl AccountPackageRemovedBroadcastReceiver {
    pub fn new(endpoint: NativeAccountPackageRemovedReceiver) -> Self {
        Self { endpoint }
    }
}

impl NativeBroadcastReceiver for AccountPackageRemovedBroadcastReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref().unwrap_or("");
        if action != "android.intent.action.PACKAGE_REMOVED" {
            return Err(format!(
                "Account PACKAGE_REMOVED receiver received {action:?}"
            ).into());
        }
        let (uid, replacing) = package_uid_and_replacing(delivery)?;
        self.endpoint
            .package_removed(package_name(delivery)?, uid, replacing).map_err(Into::into)
    }
}

pub struct AccountUserRemovedBroadcastReceiver {
    endpoint: NativeAccountUserRemovedReceiver,
}

impl AccountUserRemovedBroadcastReceiver {
    pub fn new(endpoint: NativeAccountUserRemovedReceiver) -> Self {
        Self { endpoint }
    }
}

impl NativeBroadcastReceiver for AccountUserRemovedBroadcastReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref().unwrap_or("");
        let extras = decode_user_broadcast_extras(action, &delivery.owner_payload)?
            .ok_or_else(|| "Account USER_REMOVED omitted User-owned extras".to_owned())?;
        let user_id = u32::try_from(extras.user_id)
            .map_err(|_| "Account USER_REMOVED supplied a negative user ID".to_owned())?;
        self.endpoint.user_removed(user_id);
        Ok(())
    }
}

pub struct AccountPackageMonitorBroadcastReceiver {
    endpoint: NativeAccountPackageMonitorReceiver,
}

impl AccountPackageMonitorBroadcastReceiver {
    pub fn new(endpoint: NativeAccountPackageMonitorReceiver) -> Self {
        Self { endpoint }
    }
}

impl NativeBroadcastReceiver for AccountPackageMonitorBroadcastReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some("android.intent.action.PACKAGE_ADDED") {
            return Ok(());
        }
        let (uid, replacing) = package_uid_and_replacing(delivery)?;
        self.endpoint
            .package_added(package_name(delivery)?, uid, replacing).map_err(Into::into)
    }
}

pub struct AccountAuthenticatorPackageBroadcastReceiver {
    endpoint: NativeAccountAuthenticatorCacheReceiver,
}

impl AccountAuthenticatorPackageBroadcastReceiver {
    pub fn new(endpoint: NativeAccountAuthenticatorCacheReceiver) -> Self {
        Self { endpoint }
    }
}

impl NativeBroadcastReceiver for AccountAuthenticatorPackageBroadcastReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let uid = delivery.intent.extra_uid.unwrap_or(-1);
        if uid == -1 { return Ok(()); }
        let replacing = delivery.intent.extra_replacing.unwrap_or(false);
        let replacing_removal = delivery.intent.action.as_deref()
            == Some("android.intent.action.PACKAGE_REMOVED")
            && replacing;
        let changed = [uid];
        self.endpoint.package_changed((uid / 100_000) as u32, replacing_removal,
            (uid > 0).then_some(changed.as_slice()))
            .map_err(|error| error.into_callback_failure().into())
    }
}

pub struct AccountAuthenticatorExternalBroadcastReceiver {
    endpoint: NativeAccountAuthenticatorCacheReceiver,
}

impl AccountAuthenticatorExternalBroadcastReceiver {
    pub fn new(endpoint: NativeAccountAuthenticatorCacheReceiver) -> Self {
        Self { endpoint }
    }
}

impl NativeBroadcastReceiver for AccountAuthenticatorExternalBroadcastReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let replacing_unavailable = delivery.intent.action.as_deref()
            == Some("android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE")
            && delivery.intent.extra_replacing.unwrap_or(false);
        let changed = delivery.intent.extra_changed_uid_list.as_ref()
            .and_then(|array| array.as_ref()).map(|array| array.as_slice());
        self.endpoint.external_applications_changed(replacing_unavailable, changed)
            .map_err(|error| error.into_callback_failure().into())
    }
}

pub struct AccountAuthenticatorUserRemovedBroadcastReceiver {
    endpoint: NativeAccountAuthenticatorCacheReceiver,
}

impl AccountAuthenticatorUserRemovedBroadcastReceiver {
    pub fn new(endpoint: NativeAccountAuthenticatorCacheReceiver) -> Self {
        Self { endpoint }
    }
}

impl NativeBroadcastReceiver for AccountAuthenticatorUserRemovedBroadcastReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref().unwrap_or("");
        let extras = decode_user_broadcast_extras(action, &delivery.owner_payload)?
            .ok_or_else(|| "Account authenticator USER_REMOVED omitted User extras".to_owned())?;
        let user_id = u32::try_from(extras.user_id).map_err(|_| {
            "Account authenticator USER_REMOVED supplied a negative user ID".to_owned()
        })?;
        self.endpoint.user_removed(user_id);
        Ok(())
    }
}

/// Current-path Account environment. Only facts reached by DPMS's system zero-account query are
/// attached; every other branch fails explicitly instead of manufacturing a default.
pub struct MatchedBootAccountEnvironment {
    context: NativeApplicationContext,
    users: UserSnapshotAuthority,
    appops: NativeAppOpsAccountProjection,
    running_users: Arc<UserControllerAuthority>,
    running_user_permissions: Arc<ActivityManagerPermissionAuthority>,
}

impl MatchedBootAccountEnvironment {
    pub fn new(
        context: NativeApplicationContext,
        users: UserSnapshotAuthority,
        appops: NativeAppOpsAccountProjection,
        running_users: Arc<UserControllerAuthority>,
        running_user_permissions: Arc<ActivityManagerPermissionAuthority>,
    ) -> Self {
        Self { context, users, appops, running_users, running_user_permissions }
    }

    fn user_manager(&self) -> Result<NativeContextUserManager, AccountError> {
        self.context.user_manager().map_err(account_status_failure)?
            .ok_or_else(|| AccountError::from_callback_failure(
                native_throwable_sdk::null_pointer_failure()))
    }

    fn package_manager(&self) -> Result<NativeContextPackageManager, AccountError> {
        self.context.package_manager().map_err(account_status_failure)?
            .ok_or_else(|| AccountError::from_callback_failure(
                native_throwable_sdk::null_pointer_failure()))
    }
}

impl AccountEnvironment for MatchedBootAccountEnvironment {
    fn now_epoch_millis(&self) -> i64 {
        native_system::current_time_millis()
    }

    fn elapsed_realtime_millis(&self) -> u64 {
        native_framework::native_handler_runtime::elapsed_realtime_millis()
    }

    fn debug_timestamp(&self) -> String {
        self.now_epoch_millis().to_string()
    }

    fn user_exists(&self, user_id: u32) -> Result<bool, AccountError> {
        self.users.is_user_existent(user_id).map_err(AccountError::Package)
    }

    fn all_user_ids(&self) -> Result<Vec<u32>, AccountError> {
        Ok(self.user_manager()?.users().map_err(account_status_failure)?
            .into_iter().map(|user| user.id as u32).collect())
    }

    fn alive_user_ids(&self) -> Result<Vec<u32>, AccountError> {
        // AccountManagerService.getAllAccountsForSystemProcess resolves mUserManager from its
        // original Context and calls getAliveUsers. Preserve that Context's service cache and
        // the real User Binder permission/name/filtering path even when the resulting list is
        // empty; the separate AMS running-user projection is not interchangeable.
        let manager = self.context.user_manager()
            .map_err(account_status_failure)?
            .ok_or_else(|| AccountError::from_callback_failure(
                native_throwable_sdk::null_pointer_failure()))?;
        manager.alive_user_ids()
            .map_err(account_status_failure)?
            .into_iter()
            .map(|user_id| u32::try_from(user_id).map_err(|_| {
                AccountError::InvalidArgument(format!(
                    "UserManager returned negative Android user ID {user_id}"
                ))
            }))
            .collect()
    }

    fn running_user_ids(&self) -> Result<Vec<u32>, AccountError> {
        // AccountManagerService.getRunningAccountsForSystem obtains these IDs through the local
        // IActivityManager.getRunningUserIds call. Keep its calling-identity permission gate
        // before taking UserController's started-user snapshot; alive users are not equivalent.
        const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
        let calling_pid = binder::ThreadState::get_calling_pid();
        let calling_uid = binder::ThreadState::get_calling_uid() as i32;
        let granted = self.running_user_permissions.check_permission(
            Some(INTERACT_ACROSS_USERS), calling_pid, calling_uid,
        ).map_err(AccountError::NotReady)?;
        if !granted {
            let message = format!(
                "Permission Denial: isUserRunning() from pid={calling_pid}, uid={calling_uid} requires {INTERACT_ACROSS_USERS}"
            );
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
            return Err(AccountError::Security(message));
        }
        Ok(self.running_users.started_user_ids())
    }

    fn user_can_have_profile(&self, _user_id: u32) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("user_can_have_profile")))
    }

    fn has_permission(&self, caller: AccountCaller, permission: &str) -> Result<bool, AccountError> {
        self.context.check_permission(Some(permission), caller.pid, caller.uid as i32)
            .map(|result| result == 0).map_err(account_status_failure)
    }

    fn check_package(&self, uid: u32, package_name: &str) -> Result<(), AccountError> {
        use native_framework::native_appops_framework_client::PackageCheckError;
        self.appops.check_package(uid, package_name).map_err(|error| match error {
            PackageCheckError::Denied(status) => AccountError::Framework(Arc::new(status)),
            // The selected AppOps producer retains its exact authority failure and lease;
            // it is not a denied mode, a diagnostic string or a replacement exception.
            PackageCheckError::Service(failure) => AccountError::from_callback_failure(failure),
        })
    }

    fn can_access_package(
        &self,
        _target_package: &str,
        _calling_uid: u32,
        _user_id: u32,
    ) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("can_access_package")))
    }

    fn package(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<AccountPackage>, AccountError> {
        self.package_manager()?.package_uid_for_user(Some(package_name), user_id as i32)
            .map(|uid| uid.map(|uid| AccountPackage {
                package_name: package_name.to_owned(), uid: uid as u32,
            })).map_err(account_status_failure)
    }

    fn package_target_sdk(&self, package_name: &str) -> Result<Option<i32>, AccountError> {
        self.package_manager()?.application_target_sdk_as_user(
            package_name, self.context.user_id() as i32).map_err(account_status_failure)
    }

    fn package_is_system(&self, package_name: &str) -> Result<bool, AccountError> {
        // The owner clears/restores identity around its original flags-zero PackageInfo loop.
        // Only its real NameNotFound outcome is false; query failures stay the same failure.
        self.package_manager()?.package_info(package_name)
            .map(|package| package.map(|package| package.systemApp).unwrap_or(false))
            .map_err(account_status_failure)
    }

    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, AccountError> {
        // Account's cancellation loop explicitly skips a genuine null getPackagesForUid
        // response. A failed query is not a null response and retains the original failure.
        self.package_manager()?.packages_for_uid(uid as i32)
            .map(|packages| packages.unwrap_or_default()).map_err(account_status_failure)
    }

    fn uid_is_privileged(&self, _uid: u32) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("uid_is_privileged")))
    }

    fn packages_exist_for_uid(&self, uid: u32) -> Result<bool, AccountError> {
        self.package_manager()?.packages_for_uid(uid as i32)
            .map(|packages| packages.is_some()).map_err(account_status_failure)
    }

    fn installed_or_updating_uids(&self, user_id: u32) -> Result<Vec<u32>, AccountError> {
        Ok(self.package_manager()?.installed_packages_as_user(0x2000, user_id as i32)
            .map_err(account_status_failure)?.into_iter()
            .filter(|package| package.hasApplicationInfo && package.applicationInstalled)
            .map(|package| package.applicationUid as u32).collect())
    }

    fn has_auth_signature_capability(
        &self,
        _source_uid: u32,
        _target_uid: u32,
    ) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("has_auth_signature_capability")))
    }

    fn package_has_permission_and_appop(
        &self,
        _user_id: u32,
        _package_name: &str,
        _permission: &str,
    ) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("package_has_permission_and_appop")))
    }

    fn package_has_permission(
        &self,
        _user_id: u32,
        package_name: &str,
        permission: &str,
    ) -> Result<bool, AccountError> {
        // Permission-change cancellation uses mPackageManager.checkPermission on this
        // Context's user, not the separate explicit-user IPackageManager permission loop.
        self.package_manager()?.check_permission(Some(permission), Some(package_name))
            .map(|result| result == 0).map_err(account_status_failure)
    }

    fn note_caller_permission_and_appop(
        &self,
        _caller: AccountCaller,
        _op_package_name: &str,
        _permissions: &[&str],
    ) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("note_caller_permission_and_appop")))
    }

    fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, AccountError> {
        self.user_manager()?.has_user_restriction_for_user(restriction, user_id as i32)
            .map_err(account_status_failure)
    }

    fn account_type_disabled(&self, _user_id: u32, _account_type: &str) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("account_type_disabled")))
    }

    fn is_restricted_user(&self, user_id: u32) -> Result<bool, AccountError> {
        self.user_manager()?.is_restricted_profile(user_id as i32)
            .map_err(account_status_failure)
    }

    fn profile_parent_id(&self, _user_id: u32) -> Result<Option<u32>, AccountError> {
        Err(AccountError::NotReady(outside_current_path("profile_parent_id")))
    }

    fn shared_account_package_allowlisted(&self, _package_name: &str) -> Result<bool, AccountError> {
        Err(AccountError::NotReady(outside_current_path("shared_account_package_allowlisted")))
    }

    fn account_removed_receivers(
        &self,
        _user_id: u32,
        _account: &Account,
    ) -> Result<Vec<String>, AccountError> {
        Err(AccountError::NotReady(outside_current_path("account_removed_receivers")))
    }

    fn resolve_authenticator_activity(
        &self,
        _user_id: u32,
        _intent: &AuthenticatorIntent,
    ) -> Result<Option<ResolvedAuthenticatorActivity>, AccountError> {
        Err(AccountError::NotReady(outside_current_path("resolve_authenticator_activity")))
    }
}

pub struct AccountDatabasePathsBridge {
    environment: AndroidUserStorageEnvironment,
}

impl AccountDatabasePathsBridge {
    pub fn new() -> Result<Self, String> {
        Ok(Self { environment: AndroidUserStorageEnvironment::from_process_environment()? })
    }
    pub fn data_directory(&self) -> &std::path::Path { self.environment.data_directory() }
}

impl AccountStorageAuthority for AccountDatabasePathsBridge {
    fn attachment_gate(&self) -> Result<(), AccountAttachmentError> {
        Ok(())
    }

    fn accounts_paths(&self, user_id: u32) -> Result<AccountsPaths, String> {
        // Original Account Injector resolves Environment paths. User existence and CE unlock
        // remain Account/User operation checks; a vold generation is not a path prerequisite.
        Ok(AccountsPaths::under_data(self.environment.data_directory(), user_id))
    }
}

pub struct AccountAuthenticatorPackageBridge {
    packages: PackageSnapshotAuthority,
    context: NativeApplicationContext,
}

impl AccountAuthenticatorPackageBridge {
    pub fn new(packages: PackageSnapshotAuthority, context: NativeApplicationContext) -> Self {
        Self { packages, context }
    }
}

impl AccountAuthenticatorServiceSource for AccountAuthenticatorPackageBridge {
    fn resolved_authenticator_services(
        &self,
        user_id: u32,
        bind_instant_service_allowed: bool,
    ) -> Result<Vec<AuthenticatorServiceInfo>, AccountError> {
        let projection = self
            .packages
            .account_authenticator_services(user_id, bind_instant_service_allowed)
            .map_err(AccountError::Package)?;
        let mut services = Vec::new();
        for resolved in projection.candidates() {
            let candidate = AccountAuthenticatorCandidate {
                package_name: resolved.package_name().to_owned(),
                class_name: resolved.class_name().to_owned(), uid: resolved.uid(),
                direct_boot_aware: resolved.direct_boot_aware(),
                metadata_resource_id: resolved.metadata_resource_id(),
            };
            // Resources and XML are requested only at Account's original metadata-read point.
            // The resolved ApplicationInfo is the SAME immutable Package generation; no new
            // query/revalidation gate or Host-owned parser substitutes for the owner.
            let resources = || {
                let manager = self.context.package_manager()
                    .map_err(account_status_failure)?
                    .ok_or_else(|| AccountError::from_callback_failure(
                        native_throwable_sdk::null_pointer_failure()))?;
                manager.resources_for_resolved_application(resolved.application_resources())
                    .map_err(AccountError::from_callback_failure)
            };
            if let Some(service) = crate::native_account_state::parse_authenticator_service(
                &candidate, &resources)? {
                services.push(service);
            }
        }
        Ok(services)
    }
}

fn account_status_failure(status: binder::Status) -> AccountError {
    AccountError::from_callback_failure(
        native_framework::native_binder_death::failure::status_to_callback_failure(status))
}

/// Per-cache environment over the original Context's UserManager/PackageManager. This adapter
/// owns no service-selection maps, persistence or shared state; those remain in Framework.
pub struct SystemServerRegisteredServicesEnvironment {
    context: NativeApplicationContext,
}
impl SystemServerRegisteredServicesEnvironment {
    pub fn new(context: NativeApplicationContext) -> Self { Self { context } }
    fn user_manager(&self) -> Result<
        native_framework::native_activity_thread_runtime::NativeContextUserManager, CacheError> {
        self.context.user_manager().map_err(cache_status_failure)?
            .ok_or_else(cache_null_pointer)
    }
    fn package_manager(&self) -> Result<
        native_framework::native_activity_thread_runtime::NativeContextPackageManager, CacheError> {
        self.context.package_manager().map_err(cache_status_failure)?
            .ok_or_else(cache_null_pointer)
    }
}
fn cache_status_failure(status: binder::Status) -> CacheError {
    CacheError::Original(
        native_framework::native_binder_death::failure::status_to_callback_failure(status))
}
fn cache_null_pointer() -> CacheError {
    CacheError::Original(native_throwable_sdk::null_pointer_failure())
}
impl RegisteredServicesEnvironment for SystemServerRegisteredServicesEnvironment {
    fn user_exists(&self, user: i32) -> Result<bool, CacheError> {
        self.user_manager()?.user_info(user).map(|record| record.is_some())
            .map_err(cache_status_failure)
    }
    fn alive_user_ids(&self) -> Result<Vec<i32>, CacheError> {
        self.user_manager()?.alive_user_ids().map_err(cache_status_failure)
    }
    fn in_system_image(&self, uid: i32) -> Result<bool, CacheError> {
        if let Some(packages) = self.package_manager()?.packages_for_uid(uid)
            .map_err(cache_status_failure)? {
            for package in packages {
                // Context user and flags=0 are intentional, not UID's user or earlier query
                // metadata. Original NameNotFound aborts this scan immediately with false.
                let Some(info) = self.package_manager()?.package_info(&package)
                    .map_err(cache_status_failure)? else { return Ok(false); };
                if info.systemApp { return Ok(true); }
            }
        }
        Ok(false)
    }
}

struct PermissionObserverBridge(Arc<dyn AccountPermissionChangeObserver>);

impl PermissionChangeObserver for PermissionObserverBridge {
    fn permissions_changed(&self, uid: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0.permissions_changed(uid).map_err(AccountError::into_callback_failure)
    }
}

struct AccountPermissionRegistration {
    _registration: PermissionChangeRegistration,
}
impl AccountLifecycleRegistration for AccountPermissionRegistration {}

pub struct AccountPermissionChangeSourceBridge {
    source: NativePermissionChangeSource,
}

impl AccountPermissionChangeSourceBridge {
    pub fn new(source: NativePermissionChangeSource) -> Self {
        Self { source }
    }
}

impl AccountPermissionChangeSource for AccountPermissionChangeSourceBridge {
    fn register_account_observer(
        &self,
        observer: Arc<dyn AccountPermissionChangeObserver>,
    ) -> Result<Box<dyn AccountLifecycleRegistration>, String> {
        self.source
            .register(Arc::new(PermissionObserverBridge(observer)))
            .map(|registration| {
                Box::new(AccountPermissionRegistration {
                    _registration: registration,
                }) as Box<dyn AccountLifecycleRegistration>
            })
    }
}

struct AppOpsObserverBridge {
    observer: Arc<dyn AccountAppOpsLifecycleObserver>,
    appops: NativeAppOpsAccountProjection,
    users: Arc<dyn AccountCurrentUserSource>,
    context: NativeApplicationContext,
}

impl AppOpsAccountModeObserver for AppOpsObserverBridge {
    fn get_accounts_mode_changed(&self, package_name: Option<&str>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let Some(package_name) = package_name else {
            return Ok(());
        };
        let user_id = self.users.current_user_id();
        let manager = self.context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(uid) = manager.package_uid_for_user(Some(package_name), user_id as i32)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? else {
            return Ok(());
        };
        if self.appops.check_get_accounts_mode(uid as u32, package_name)? == 0 {
            self.observer.get_accounts_mode_allowed(package_name, uid as u32)
                .map_err(AccountError::into_callback_failure)?;
        }
        Ok(())
    }
}

struct AccountAppOpsRegistration {
    _registration: AppOpsAccountModeRegistration,
}
impl AccountLifecycleRegistration for AccountAppOpsRegistration {}

pub struct AccountAppOpsLifecycleSourceBridge {
    appops: NativeAppOpsAccountProjection,
    users: Arc<dyn AccountCurrentUserSource>,
    context: NativeApplicationContext,
}

pub trait AccountCurrentUserSource: Send + Sync {
    fn current_user_id(&self) -> u32;
}

impl<F> AccountCurrentUserSource for F
where
    F: Fn() -> u32 + Send + Sync,
{
    fn current_user_id(&self) -> u32 {
        self()
    }
}

impl AccountAppOpsLifecycleSourceBridge {
    pub fn new(
        appops: NativeAppOpsAccountProjection,
        users: Arc<dyn AccountCurrentUserSource>,
        context: NativeApplicationContext,
    ) -> Self {
        Self {
            appops,
            users,
            context,
        }
    }
}

impl AccountAppOpsLifecycleSource for AccountAppOpsLifecycleSourceBridge {
    fn register_get_accounts_observer(
        &self,
        observer: Arc<dyn AccountAppOpsLifecycleObserver>,
    ) -> Result<Box<dyn AccountLifecycleRegistration>, String> {
        self.appops
            .register_get_accounts_observer(Arc::new(AppOpsObserverBridge {
                observer,
                appops: self.appops.clone(),
                users: self.users.clone(),
                context: self.context.clone(),
            }))
            .map(|registration| {
                Box::new(AccountAppOpsRegistration {
                    _registration: registration,
                }) as Box<dyn AccountLifecycleRegistration>
            })
    }
}
