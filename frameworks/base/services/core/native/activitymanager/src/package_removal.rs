// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's half of Package's API-34 removal effects.
//!
//! Package owns the freezer, immutable removal envelope, extras codec, AppsFilter projection and
//! observer registry. AMS clears Binder identity, preserves its existing Handler FIFO, consumes
//! only the action fields needed by `broadcastIntentLocked`, and routes every delivery through the
//! retained User/Process/ActiveServices/Broadcast authorities.

use super::attach_policy::ActivityManagerConstantsAuthority;
use crate::native_activity_manager_runtime::app_exit_info::AppExitInfoAuthority;
use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastAllowList, BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority,
    BroadcastRequest, BroadcastResult,
};
use crate::native_activity_manager_runtime::lifecycle::ActivityManagerLifecycleAuthority;
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_intent::{Intent, IntentData};
use crate::native_package_service::system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalBroadcast,
    PackageSystemDataLoaderRemovalBroadcastAction as RemovalAction,
    PackageSystemDataLoaderRemovalBroadcastEnvelope,
    PackageSystemDataLoaderRemovalBroadcastOptions as RemovalOptions,
    PackageSystemDataLoaderRemovalBroadcastRecipient as RemovalRecipient,
    PackageSystemDataLoaderRemovalBroadcastStep,
    PackageSystemDataLoaderRemovalBroadcastTargets as RemovalTargets,
    PackageSystemDataLoaderRemovalDecodedBroadcastExtras as DecodedExtras,
    PackageSystemDataLoaderRemovalDecodedUserBroadcastPayload as DecodedUserPayload,
    PackageSystemDataLoaderRemovalEvent, PackageSystemDataLoaderRemovalPackageCallbacks,
    PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec,
    PackageSystemDataLoaderRemovalUserBroadcastProjection as UserBroadcastProjection,
};
use crate::native_package_service::uninstall_activity_manager_consumer::{
    PackageUninstallActivityManagerEffects, PackageUninstallBroadcastEnvelope,
    PackageUninstallBroadcastStep, PackageUninstallKillRequest, PackageUninstallPackageCallbacks,
};
use std::sync::{Arc, Mutex, MutexGuard};

const USER_ALL: i32 = -1;
const REASON_OTHER: i32 = 13;
const DELETE_PACKAGE_REASON: &str = "deletePackageX";
const PACKAGE_REMOVED_COMMAND: i32 = 0;
const PACKAGE_REMOVED_DONT_KILL_COMMAND: i32 = 2;
const PACKAGE_REPLACED_COMMAND: i32 = 3;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Permission's process-local consumer of API-34 `ACTION_UID_REMOVED`.
///
/// The Java owner receives this transition through its registered broadcast receiver. Native AMS
/// retains the same queue boundary by posting this narrow callback to its main Handler only after
/// the matching per-user broadcast was accepted by BroadcastQueue. Permission state remains in
/// Permission; AMS neither caches it nor calls back while holding an AMS authority lock.
pub trait ActivityManagerPermissionUidLifecycle: Send + Sync + 'static {
    /// Removes Permission's process-local one-time-session state for the exact per-user UID.
    fn on_uid_removed(&self, uid: u32) -> Result<(), String>;
}

/// AppOps' process-local consumer of API-34 `ACTION_UID_REMOVED`.
///
/// Unlike an ordinary registered receiver, ActivityManagerService invokes AppOps synchronously
/// while preparing this protected broadcast. The state remains owned by AppOps; this bridge only
/// preserves the action-selected `uidRemoved` versus replacement `resetAllModes` call.
pub trait ActivityManagerAppOpsUidLifecycle: Send + Sync + 'static {
    /// Removes every AppOps record for a UID which no longer exists.
    fn uid_removed(&self, uid: u32) -> Result<(), String>;

    /// Resets the restored package's modes when an updated system package keeps its UID.
    fn reset_all_modes(&self, user_id: u32, package_name: &str) -> Result<(), String>;
}

/// The retained AMS endpoint consumed by Package's system-DataLoader removal composition.
#[derive(Clone)]
pub struct ActivityManagerPackageRemovalEffects {
    handler: HandlerExecutor,
    lifecycle: ActivityManagerLifecycleAuthority,
    broadcasts: BroadcastQueueAuthority,
    users: Arc<UserControllerAuthority>,
    constants: Arc<ActivityManagerConstantsAuthority>,
    app_exit_info: AppExitInfoAuthority,
    package_callbacks: Arc<Mutex<Option<Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>>>>,
    uninstall_callbacks: Arc<Mutex<Option<Arc<dyn PackageUninstallPackageCallbacks>>>>,
    permission_uid_lifecycle: Arc<Mutex<Option<Arc<dyn ActivityManagerPermissionUidLifecycle>>>>,
    app_ops_uid_lifecycle: Arc<Mutex<Option<Arc<dyn ActivityManagerAppOpsUidLifecycle>>>>,
}

impl ActivityManagerPackageRemovalEffects {
    /// Attaches the removal edge to AMS's existing authorities and main Handler.
    pub(crate) fn new(
        handler: &Handler,
        lifecycle: ActivityManagerLifecycleAuthority,
        broadcasts: BroadcastQueueAuthority,
        users: Arc<UserControllerAuthority>,
        constants: Arc<ActivityManagerConstantsAuthority>,
        app_exit_info: AppExitInfoAuthority,
    ) -> Self {
        Self {
            handler: HandlerExecutor::new(handler),
            lifecycle,
            broadcasts,
            users,
            constants,
            app_exit_info,
            package_callbacks: Arc::new(Mutex::new(None)),
            uninstall_callbacks: Arc::new(Mutex::new(None)),
            permission_uid_lifecycle: Arc::new(Mutex::new(None)),
            app_ops_uid_lifecycle: Arc::new(Mutex::new(None)),
        }
    }

    /// Attaches Package's real observer/fallback endpoint once.
    pub fn attach_package_removal_callbacks(
        &self,
        callbacks: Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.package_callbacks);
        if slot.is_some() {
            return Err("AMS Package-removal callbacks were attached more than once".to_owned());
        }
        *slot = Some(callbacks);
        Ok(())
    }

    fn attach_uninstall_callbacks(
        &self,
        callbacks: Arc<dyn PackageUninstallPackageCallbacks>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.uninstall_callbacks);
        if slot.is_some() {
            return Err("AMS Package uninstall callbacks were attached more than once".to_owned());
        }
        *slot = Some(callbacks);
        Ok(())
    }

    fn ensure_uninstall_ready(&self) -> Result<(), String> {
        let uninstall_callbacks = lock_unpoisoned(&self.uninstall_callbacks)
            .clone()
            .ok_or_else(|| "AMS Package uninstall callbacks are not attached".to_owned())?;
        uninstall_callbacks.ensure_ready()?;
        if lock_unpoisoned(&self.package_callbacks).is_none() {
            return Err(
                "AMS Package removal observer/fallback callbacks are not attached".to_owned(),
            );
        }
        if lock_unpoisoned(&self.permission_uid_lifecycle).is_none() {
            return Err("AMS Permission UID lifecycle is not attached".to_owned());
        }
        if lock_unpoisoned(&self.app_ops_uid_lifecycle).is_none() {
            return Err("AMS AppOps UID lifecycle is not attached".to_owned());
        }
        Ok(())
    }

    fn enqueue_uninstall_kill(&self, request: &PackageUninstallKillRequest) -> Result<(), String> {
        request.validate()?;
        if request.application_exit_reason != REASON_OTHER {
            return Err(format!(
                "AMS Package uninstall for {:?} carried exit reason {}, expected {}",
                request.package_name, request.application_exit_reason, REASON_OTHER
            ));
        }
        if request.reason != DELETE_PACKAGE_REASON {
            return Err(format!(
                "AMS Package uninstall for {:?} carried reason {:?}, expected {:?}",
                request.package_name, request.reason, DELETE_PACKAGE_REASON
            ));
        }
        let package_name = request.package_name.clone();
        let app_id = request.app_id;
        let user_id = request.user_id;
        let reason = request.reason.clone();
        let lifecycle = self.lifecycle.clone();
        let _identity = BinderCallingIdentity::clear();
        self.handler
            .execute(move || {
                if let Err(error) = lifecycle.force_stop_package(
                    Some(&package_name),
                    Some(app_id),
                    user_id,
                    true,
                    false,
                    false,
                    &reason,
                ) {
                    log::error!(
                        "ActivityManager: queued Package uninstall force-stop for {:?} failed: {}",
                        package_name,
                        error
                    );
                }
            })
            .map_err(|error| {
                format!(
                    "ActivityManager Handler rejected Package uninstall force-stop for {:?}: {}",
                    request.package_name, error
                )
            })
    }

    fn dispatch_uninstall_envelope(
        &self,
        envelope: &PackageUninstallBroadcastEnvelope,
        callbacks: &dyn PackageUninstallPackageCallbacks,
        replaced_callbacks: &dyn PackageSystemDataLoaderRemovalPackageCallbacks,
    ) -> Result<(), String> {
        validate_removed_steps(envelope.package_removed_steps())?;
        validate_broadcasts(envelope.system_package_updated_broadcasts())?;
        for step in envelope.package_removed_steps() {
            match step {
                PackageUninstallBroadcastStep::Broadcast(broadcast) => self.dispatch_broadcast(
                    broadcast,
                    replaced_callbacks,
                    envelope.remove_uid(),
                    Some(callbacks),
                )?,
                PackageUninstallBroadcastStep::NotifyPackageRemoved(notification) => callbacks
                    .notify_package_removed(notification.package_name(), notification.uid())?,
            }
        }
        for broadcast in envelope.system_package_updated_broadcasts() {
            self.dispatch_broadcast(broadcast, replaced_callbacks, false, Some(callbacks))?;
        }
        Ok(())
    }

    /// Attaches Permission's one process-local UID-removal consumer exactly once.
    pub fn attach_permission_uid_lifecycle(
        &self,
        lifecycle: Arc<dyn ActivityManagerPermissionUidLifecycle>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.permission_uid_lifecycle);
        if slot.is_some() {
            return Err("AMS Permission UID lifecycle was attached more than once".to_owned());
        }
        *slot = Some(lifecycle);
        Ok(())
    }

    /// Attaches AppOps' one process-local UID-removal consumer exactly once.
    pub fn attach_app_ops_uid_lifecycle(
        &self,
        lifecycle: Arc<dyn ActivityManagerAppOpsUidLifecycle>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.app_ops_uid_lifecycle);
        if slot.is_some() {
            return Err("AMS AppOps UID lifecycle was attached more than once".to_owned());
        }
        *slot = Some(lifecycle);
        Ok(())
    }

    /// Mirrors `PackageManagerService.killApplication` followed by AMS's
    /// `KILL_APPLICATION_MSG` for the all-user system-DataLoader deletion.
    pub fn begin_package_removal(
        &self,
        event: &PackageSystemDataLoaderRemovalEvent,
        reason: &str,
        application_exit_reason: i32,
    ) -> Result<(), String> {
        if event.package_name().is_empty() {
            return Err("AMS refused Package removal with an empty package name".to_owned());
        }
        if !event.kill_app() {
            return Err(format!(
                "AMS refused non-killing Package removal for {:?}",
                event.package_name()
            ));
        }
        if !event.removed_for_all_users() {
            return Err(format!(
                "AMS system-DataLoader removal for {:?} did not carry USER_ALL scope",
                event.package_name()
            ));
        }
        if application_exit_reason != REASON_OTHER {
            return Err(format!(
                "AMS system-DataLoader removal for {:?} carried exit reason {}, expected {}",
                event.package_name(),
                application_exit_reason,
                REASON_OTHER
            ));
        }
        if reason != DELETE_PACKAGE_REASON {
            return Err(format!(
                "AMS system-DataLoader removal for {:?} carried reason {:?}, expected {:?}",
                event.package_name(),
                reason,
                DELETE_PACKAGE_REASON
            ));
        }

        let package_name = event.package_name().to_owned();
        let app_id = event.app_id();
        let reason = reason.to_owned();
        let lifecycle = self.lifecycle.clone();
        let _identity = BinderCallingIdentity::clear();
        self.handler
            .execute(move || {
                if let Err(error) = lifecycle.force_stop_package(
                    Some(&package_name),
                    Some(app_id),
                    USER_ALL,
                    true,
                    false,
                    false,
                    &reason,
                ) {
                    log::error!(
                        "ActivityManager: queued Package removal force-stop for {:?} failed: {}",
                        package_name,
                        error
                    );
                }
            })
            .map_err(|error| {
                format!(
                    "ActivityManager Handler rejected Package removal force-stop for {:?}: {}",
                    event.package_name(),
                    error
                )
            })
    }

    /// Enqueues normal removal steps in their Package-owned order after the install lock release.
    pub fn send_package_removed_broadcasts(
        &self,
        envelope: &PackageSystemDataLoaderRemovalBroadcastEnvelope,
    ) -> Result<(), String> {
        let callbacks = self.package_callbacks()?;
        validate_removed_steps(envelope.package_removed_steps())?;
        let removes_uid = envelope.package_removed_steps().iter().any(|step| {
            matches!(
                step,
                PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(broadcast)
                    if broadcast.action() == RemovalAction::UidRemoved
            )
        });
        let effects = self.clone();
        let envelope = envelope.clone();
        let uninstall_callbacks = lock_unpoisoned(&self.uninstall_callbacks).clone();
        let _identity = BinderCallingIdentity::clear();
        self.handler
            .execute(move || {
                for step in envelope.package_removed_steps() {
                    let result = match step {
                        PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(broadcast) => {
                            effects.dispatch_broadcast(
                                broadcast,
                                callbacks.as_ref(),
                                removes_uid,
                                uninstall_callbacks.as_deref(),
                            )
                        }
                        PackageSystemDataLoaderRemovalBroadcastStep::NotifyPackageRemoved(
                            notification,
                        ) => callbacks.notify_package_removed(
                            notification.package_name(),
                            notification.uid(),
                        ),
                    };
                    if let Err(error) = result {
                        log::error!("ActivityManager: Package removal step failed: {error}");
                    }
                }
            })
            .map_err(|error| {
                format!("ActivityManager Handler rejected removal broadcasts: {error}")
            })
    }

    /// Enqueues restored-system-package broadcasts in Package-owned order. `AllRunningUsers`
    /// reads UserController only when this Handler task executes.
    pub fn send_system_package_updated_broadcasts(
        &self,
        envelope: &PackageSystemDataLoaderRemovalBroadcastEnvelope,
    ) -> Result<(), String> {
        let callbacks = self.package_callbacks()?;
        validate_broadcasts(envelope.system_package_updated_broadcasts())?;
        let effects = self.clone();
        let envelope = envelope.clone();
        let uninstall_callbacks = lock_unpoisoned(&self.uninstall_callbacks).clone();
        let _identity = BinderCallingIdentity::clear();
        self.handler
            .execute(move || {
                for broadcast in envelope.system_package_updated_broadcasts() {
                    if let Err(error) = effects.dispatch_broadcast(
                        broadcast,
                        callbacks.as_ref(),
                        false,
                        uninstall_callbacks.as_deref(),
                    ) {
                        log::error!(
                            "ActivityManager: system-package update broadcast failed: {error}"
                        );
                    }
                }
            })
            .map_err(|error| {
                format!("ActivityManager Handler rejected system-package broadcasts: {error}")
            })
    }

    fn package_callbacks(
        &self,
    ) -> Result<Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>, String> {
        lock_unpoisoned(&self.package_callbacks)
            .clone()
            .ok_or_else(|| {
                "AMS Package-removal observer/fallback callbacks are not attached".to_owned()
            })
    }

    fn dispatch_broadcast(
        &self,
        broadcast: &PackageSystemDataLoaderRemovalBroadcast,
        callbacks: &dyn PackageSystemDataLoaderRemovalPackageCallbacks,
        removes_uid: bool,
        uninstall_callbacks: Option<&dyn PackageUninstallPackageCallbacks>,
    ) -> Result<(), String> {
        let deliveries = match broadcast.targets() {
            RemovalTargets::AllRunningUsers => {
                vec![(self.users.started_user_ids(), RemovalRecipient::Normal)]
            }
            RemovalTargets::Explicit(targets) => {
                let mut deliveries = Vec::new();
                if !targets.users().is_empty() {
                    deliveries.push((targets.users().to_vec(), RemovalRecipient::Normal));
                }
                if !targets.instant_users().is_empty() {
                    deliveries.push((targets.instant_users().to_vec(), RemovalRecipient::Instant));
                }
                deliveries
            }
        };
        for (users, recipient) in deliveries {
            for user_id in users {
                let projection = broadcast.project_for_user(user_id, recipient)?;
                let decoded = PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode(
                    projection.payload(),
                )?;
                let user_id = i32::try_from(projection.user_id()).map_err(|_| {
                    format!(
                        "Package broadcast user {} exceeds Android int",
                        projection.user_id()
                    )
                })?;
                if decoded.user_id() != user_id {
                    return Err(format!(
                        "Package one-user projection selected user {user_id} but encoded user {}",
                        decoded.user_id()
                    ));
                }
                self.apply_package_action_effects(
                    &projection,
                    &decoded,
                    user_id,
                    callbacks,
                    uninstall_callbacks,
                )?;
                self.apply_app_ops_uid_lifecycle(&projection, &decoded, user_id)?;
                let permission_uid_lifecycle =
                    self.permission_uid_lifecycle(&projection, &decoded, user_id)?;
                let app_exit_info_removal =
                    app_exit_info_removal(&projection, &decoded, user_id, removes_uid)?;
                let allow_list = projection
                    .queue_allow_list()
                    .map(allow_list_from_projection)
                    .transpose()?;
                let request = self.broadcast_request(&projection, &decoded, user_id);
                self.broadcasts
                    .send_broadcast_from_system_server_with_allow_list(request, allow_list)
                    .map_err(|error| {
                        format!(
                            "{} enqueue for user {} failed: {}",
                            projection.action().intent_action(),
                            user_id,
                            error
                        )
                    })?;
                self.enqueue_permission_uid_lifecycle(permission_uid_lifecycle)?;
                self.enqueue_app_exit_info_removal(app_exit_info_removal);
            }
        }
        Ok(())
    }

    fn apply_app_ops_uid_lifecycle(
        &self,
        projection: &UserBroadcastProjection,
        decoded: &DecodedUserPayload,
        user_id: i32,
    ) -> Result<(), String> {
        if projection.action() != RemovalAction::UidRemoved {
            return Ok(());
        }
        let DecodedExtras::Removal(extras) = decoded.extras() else {
            return Err("UID_REMOVED did not carry removal extras".to_owned());
        };
        let uid = checked_uid_for_user(extras.uid(), user_id)?;
        let lifecycle = lock_unpoisoned(&self.app_ops_uid_lifecycle)
            .clone()
            .ok_or_else(|| "AMS AppOps UID lifecycle is not attached".to_owned())?;
        if extras.replacing().unwrap_or(false) {
            let package_name = extras
                .package_name()
                .ok_or_else(|| "replacement UID_REMOVED omitted EXTRA_PACKAGE_NAME".to_owned())?;
            lifecycle.reset_all_modes(
                u32::try_from(user_id)
                    .map_err(|_| format!("UID_REMOVED targeted negative user {user_id}"))?,
                package_name,
            )
        } else {
            lifecycle.uid_removed(uid)
        }
    }

    fn permission_uid_lifecycle(
        &self,
        projection: &UserBroadcastProjection,
        decoded: &DecodedUserPayload,
        user_id: i32,
    ) -> Result<Option<(u32, Arc<dyn ActivityManagerPermissionUidLifecycle>)>, String> {
        if projection.action() != RemovalAction::UidRemoved {
            return Ok(None);
        }
        let DecodedExtras::Removal(extras) = decoded.extras() else {
            return Err("UID_REMOVED did not carry removal extras".to_owned());
        };
        let uid = checked_uid_for_user(extras.uid(), user_id)?;
        let lifecycle = lock_unpoisoned(&self.permission_uid_lifecycle)
            .clone()
            .ok_or_else(|| "AMS Permission UID lifecycle is not attached".to_owned())?;
        Ok(Some((uid, lifecycle)))
    }

    fn enqueue_permission_uid_lifecycle(
        &self,
        lifecycle: Option<(u32, Arc<dyn ActivityManagerPermissionUidLifecycle>)>,
    ) -> Result<(), String> {
        let Some((uid, lifecycle)) = lifecycle else {
            return Ok(());
        };
        self.handler
            .execute(move || {
                let _identity = BinderCallingIdentity::clear();
                if let Err(error) = lifecycle.on_uid_removed(uid) {
                    // PermissionManager's Java broadcast receiver has no return channel to
                    // Package removal. Preserve that one-way failure boundary on AMS main.
                    log::error!(
                        "ActivityManager: Permission UID_REMOVED callback for {uid} failed: {error}"
                    );
                }
            })
            .map_err(|error| {
                format!(
                    "ActivityManager Handler rejected Permission UID_REMOVED for {uid}: {error}"
                )
            })
    }

    fn enqueue_app_exit_info_removal(&self, removal: Option<AppExitInfoRemoval>) {
        let Some(removal) = removal else {
            return;
        };
        if let Err(error) = self.app_exit_info.remove_package(
            &removal.package_name,
            removal.uid,
            removal.remove_uid,
            removal.user_id,
        ) {
            // AppExitInfoTracker is a registered receiver on ActivityManager:kill in API 34. Its
            // failure cannot reject Package's already-enqueued broadcast or durable removal.
            log::error!(
                "ActivityManager: AppExitInfo PACKAGE_REMOVED cleanup for {:?} failed: {}",
                removal.package_name,
                error
            );
        }
    }

    fn apply_package_action_effects(
        &self,
        projection: &UserBroadcastProjection,
        decoded: &DecodedUserPayload,
        user_id: i32,
        callbacks: &dyn PackageSystemDataLoaderRemovalPackageCallbacks,
        uninstall_callbacks: Option<&dyn PackageUninstallPackageCallbacks>,
    ) -> Result<(), String> {
        let (command, package_name) = match projection.action() {
            RemovalAction::PackageRemoved => {
                let DecodedExtras::Removal(extras) = decoded.extras() else {
                    return Err("PACKAGE_REMOVED did not carry removal extras".to_owned());
                };
                let package_name = projection.package_data_name().ok_or_else(|| {
                    "PACKAGE_REMOVED did not carry its Package data name".to_owned()
                })?;
                if !extras.dont_kill_app() {
                    self.lifecycle
                        .force_stop_package(
                            Some(package_name),
                            Some(android_app_id(extras.uid())?),
                            user_id,
                            true,
                            false,
                            extras.replacing().is_none(),
                            "pkg removed",
                        )
                        .map_err(|error| error.to_string())?;
                    if let Some(callbacks) = uninstall_callbacks {
                        callbacks.on_package_process_killed_for_uninstall(package_name)?;
                    }
                }
                (
                    if extras.dont_kill_app() {
                        PACKAGE_REMOVED_DONT_KILL_COMMAND
                    } else {
                        PACKAGE_REMOVED_COMMAND
                    },
                    package_name,
                )
            }
            RemovalAction::PackageReplaced => {
                if !matches!(decoded.extras(), DecodedExtras::SystemPackageRestored(_)) {
                    return Err("PACKAGE_REPLACED did not carry restored-package extras".to_owned());
                }
                (
                    PACKAGE_REPLACED_COMMAND,
                    projection.package_data_name().ok_or_else(|| {
                        "PACKAGE_REPLACED did not carry its Package data name".to_owned()
                    })?,
                )
            }
            _ => return Ok(()),
        };
        let packages = vec![package_name.to_owned()];
        let result = self
            .broadcasts
            .dispatch_package_broadcast(command, &packages, user_id);
        if !result.found_process {
            callbacks.notify_packages_replaced_received(&packages)?;
        }
        Ok(())
    }

    fn broadcast_request(
        &self,
        projection: &UserBroadcastProjection,
        decoded: &DecodedUserPayload,
        user_id: i32,
    ) -> BroadcastRequest {
        let mut intent = Intent {
            action: Some(projection.action().intent_action().to_owned()),
            extra_uid: projection.extra_uid(),
            extra_user_handle: Some(projection.user_id() as i32),
            extra_replacing: projection.extra_replacing(),
            extra_removed_for_all_users: match decoded.extras() {
                DecodedExtras::Removal(extras) => Some(extras.removed_for_all_users()),
                _ => None,
            },
            package_name: projection.target_package().map(str::to_owned),
            flags: projection.receiver_flags(),
            ..Intent::default()
        };
        if let Some(package_name) = projection.package_data_name() {
            intent.data_uri = Some(format!("package:{package_name}"));
            intent.data = IntentData {
                scheme: Some("package".to_owned()),
                scheme_specific_part: Some(package_name.to_owned()),
                has_uri: true,
                ..IntentData::default()
            };
        }
        let options = match projection.options() {
            RemovalOptions::None => BroadcastOptions::default(),
            RemovalOptions::TemporaryAllowlist(request) =>
                BroadcastOptions::temporary_app_allowlist(
                    self.constants.boot_time_temp_allowlist_duration_millis(),
                    request.allowlist_type(),
                    request.reason_code(),
                    Some(request.reason_tag()),
                ),
        };
        BroadcastRequest {
            intent,
            payload: BroadcastPayload(projection.payload().bytes().to_vec()),
            payload_filter: None,
            resolved_type: None,
            required_permissions: projection
                .required_permission()
                .map(|permission| vec![permission.to_owned()])
                .unwrap_or_default(),
            excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(),
            app_op: None,
            options,
            result_to: None,
            initial_result: BroadcastResult::default(),
            ordered: projection.ordered(),
            sticky: projection.sticky(),
            user_id,
            timeout_exempt: false,
            share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        }
    }
}

impl PackageUninstallActivityManagerEffects for ActivityManagerPackageRemovalEffects {
    fn attach_package_uninstall_callbacks(
        &self,
        callbacks: Arc<dyn PackageUninstallPackageCallbacks>,
    ) -> Result<(), String> {
        self.attach_uninstall_callbacks(callbacks)
    }

    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_uninstall_ready()
    }

    fn kill_package_for_uninstall(
        &self,
        request: &PackageUninstallKillRequest,
    ) -> Result<(), String> {
        self.ensure_uninstall_ready()?;
        self.enqueue_uninstall_kill(request)
    }

    fn send_package_removed_broadcasts(
        &self,
        envelope: PackageUninstallBroadcastEnvelope,
    ) -> Result<(), String> {
        self.ensure_uninstall_ready()?;
        validate_removed_steps(envelope.package_removed_steps())?;
        validate_broadcasts(envelope.system_package_updated_broadcasts())?;
        let callbacks = lock_unpoisoned(&self.uninstall_callbacks)
            .clone()
            .ok_or_else(|| "AMS Package uninstall callbacks are not attached".to_owned())?;
        let replaced_callbacks = self.package_callbacks()?;
        let effects = self.clone();
        let _identity = BinderCallingIdentity::clear();
        self.handler
            .execute(move || {
                if let Err(error) = effects.dispatch_uninstall_envelope(
                    &envelope,
                    callbacks.as_ref(),
                    replaced_callbacks.as_ref(),
                ) {
                    // Package has already published the removal. Preserve PackageHandler's
                    // one-way post-commit failure boundary and do not advance later ordered steps.
                    log::error!(
                        "ActivityManager: Package uninstall post-commit step failed: {error}"
                    );
                }
            })
            .map_err(|error| {
                format!("ActivityManager Handler rejected Package uninstall broadcasts: {error}")
            })
    }
}

fn validate_removed_steps(
    steps: &[PackageSystemDataLoaderRemovalBroadcastStep],
) -> Result<(), String> {
    for step in steps {
        if let PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(broadcast) = step {
            validate_broadcast(broadcast)?;
        }
    }
    Ok(())
}

fn validate_broadcasts(
    broadcasts: &[PackageSystemDataLoaderRemovalBroadcast],
) -> Result<(), String> {
    for broadcast in broadcasts {
        validate_broadcast(broadcast)?;
    }
    Ok(())
}

fn validate_broadcast(broadcast: &PackageSystemDataLoaderRemovalBroadcast) -> Result<(), String> {
    if broadcast.ordered() || broadcast.sticky() {
        return Err(format!(
            "Package removal envelope requested ordered={} sticky={} for {}",
            broadcast.ordered(),
            broadcast.sticky(),
            broadcast.action().intent_action()
        ));
    }
    Ok(())
}

fn allow_list_from_projection(app_ids: &[u32]) -> Result<BroadcastAllowList, String> {
    app_ids
        .iter()
        .map(|app_id| {
            i32::try_from(*app_id)
                .map_err(|_| format!("visibility allow-list appId {app_id} exceeds int"))
        })
        .collect()
}

fn android_app_id(uid: i32) -> Result<u32, String> {
    const PER_USER_RANGE: u32 = 100_000;
    let uid = u32::try_from(uid).map_err(|_| format!("Package broadcast UID {uid} is negative"))?;
    Ok(uid % PER_USER_RANGE)
}

struct AppExitInfoRemoval {
    package_name: String,
    uid: u32,
    remove_uid: bool,
    user_id: i32,
}

fn app_exit_info_removal(
    projection: &UserBroadcastProjection,
    decoded: &DecodedUserPayload,
    user_id: i32,
    removes_uid: bool,
) -> Result<Option<AppExitInfoRemoval>, String> {
    if projection.action() != RemovalAction::PackageRemoved || projection.target_package().is_some()
    {
        return Ok(None);
    }
    let DecodedExtras::Removal(extras) = decoded.extras() else {
        return Err("PACKAGE_REMOVED did not carry removal extras".to_owned());
    };
    if extras.replacing().unwrap_or(false) {
        return Ok(None);
    }
    let package_name = projection
        .package_data_name()
        .ok_or_else(|| "PACKAGE_REMOVED did not carry its Package data name".to_owned())?;
    let uid = checked_uid_for_user(extras.uid(), user_id)?;
    Ok(Some(AppExitInfoRemoval {
        package_name: package_name.to_owned(),
        uid,
        remove_uid: removes_uid,
        user_id: if extras.removed_for_all_users() {
            USER_ALL
        } else {
            user_id
        },
    }))
}

fn checked_uid_for_user(uid: i32, user_id: i32) -> Result<u32, String> {
    let uid = u32::try_from(uid).map_err(|_| format!("UID_REMOVED carried negative UID {uid}"))?;
    let user_id = u32::try_from(user_id)
        .map_err(|_| format!("UID_REMOVED targeted negative user {user_id}"))?;
    if uid / 100_000 != user_id {
        return Err(format!(
            "UID_REMOVED UID {uid} does not belong to projected user {user_id}"
        ));
    }
    Ok(uid)
}
