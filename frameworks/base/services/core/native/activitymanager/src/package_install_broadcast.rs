// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's narrow consumer for Package's post-commit install broadcasts.
//!
//! Package owns the immutable envelope, user projection, AppsFilter allow-list and payload
//! codecs. This adapter only sequences those projections onto AMS's existing main Handler,
//! BroadcastQueue and exact application-thread generations. It never registers a no-kill
//! observer or keeps Package/User facts of its own.

use super::attach_policy::ActivityManagerConstantsAuthority;
use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastAllowList, BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority,
    BroadcastRequest, BroadcastResult,
};
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_intent::{Intent, IntentData};
use crate::native_package_service::install_broadcast_consumer::{
    PackageInstallBootCompletedDelivery, PackageInstallBroadcast,
    PackageInstallBroadcastAction, PackageInstallBroadcastEffects,
    PackageInstallBroadcastEnvelope, PackageInstallBroadcastOptions,
    PackageInstallBroadcastRecipient, PackageInstallBroadcastStep, PackageInstallBroadcastTargets,
    PackageInstallPackageCallbacks, PackageInstallPackageObserverNotification,
    PackageInstallUserBroadcastProjection,
};
use crate::native_package_service::system_data_loader_removal_consumer::PackageSystemDataLoaderRemovalPackageCallbacks;
use std::sync::{Arc, Mutex, MutexGuard};

const PACKAGE_REPLACED_COMMAND: i32 = 3;
const FLAG_INCLUDE_STOPPED_PACKAGES: u32 = 0x0000_0020;
const RECEIVE_BOOT_COMPLETED: &str = "android.permission.RECEIVE_BOOT_COMPLETED";
const REASON_LOCKED_BOOT_COMPLETED: i32 = 202;
const TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED: i32 = 0;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// AMS's retained adapter for Package's API-34 install post-commit sequence.
///
/// Package exposes its one concrete callback endpoint through two frozen trait views: the
/// install view owns PackageList notifications, while the removal view owns the
/// `notifyPackagesReplacedReceived` fallback and pending no-kill acknowledgement. Integration
/// attaches each view exactly once before Package publication. AMS does not compare trait-object
/// addresses or create a second callback/observer registry.
#[derive(Clone)]
pub struct ActivityManagerPackageInstallBroadcastEffects {
    handler: HandlerExecutor,
    broadcasts: BroadcastQueueAuthority,
    users: Arc<UserControllerAuthority>,
    constants: Arc<ActivityManagerConstantsAuthority>,
    package_callbacks: Arc<Mutex<Option<Arc<dyn PackageInstallPackageCallbacks>>>>,
    replaced_callbacks: Arc<Mutex<Option<Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>>>>,
}

impl ActivityManagerPackageInstallBroadcastEffects {
    /// Attaches the adapter to AMS's existing main Handler and live authorities.
    pub(crate) fn new(
        handler: &Handler,
        broadcasts: BroadcastQueueAuthority,
        users: Arc<UserControllerAuthority>,
        constants: Arc<ActivityManagerConstantsAuthority>,
    ) -> Self {
        Self {
            handler: HandlerExecutor::new(handler),
            broadcasts,
            users,
            constants,
            package_callbacks: Arc::new(Mutex::new(None)),
            replaced_callbacks: Arc::new(Mutex::new(None)),
        }
    }

    /// Attaches the second frozen view of Package's same callback endpoint exactly once.
    ///
    /// This view is required because `PackageInstallPackageCallbacks` deliberately contains only
    /// PackageList callbacks, while API-34 ProcessList's no-process fallback belongs to Package's
    /// `notifyPackagesReplacedReceived` endpoint. A missing view blocks all install dispatch.
    pub fn attach_package_replaced_callbacks(
        &self,
        callbacks: Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.replaced_callbacks);
        if slot.is_some() {
            return Err(
                "AMS Package install replaced callbacks were attached more than once".to_owned(),
            );
        }
        *slot = Some(callbacks);
        Ok(())
    }

    fn attach_package_callbacks(
        &self,
        callbacks: Arc<dyn PackageInstallPackageCallbacks>,
    ) -> Result<(), String> {
        if lock_unpoisoned(&self.replaced_callbacks).is_none() {
            return Err(
                "AMS Package install replaced/no-kill callbacks must attach before Package readiness"
                    .to_owned(),
            );
        }
        let mut slot = lock_unpoisoned(&self.package_callbacks);
        if slot.is_some() {
            return Err("AMS Package install callbacks were attached more than once".to_owned());
        }
        *slot = Some(callbacks);
        Ok(())
    }

    fn callbacks(
        &self,
    ) -> Result<
        (
            Arc<dyn PackageInstallPackageCallbacks>,
            Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>,
        ),
        String,
    > {
        let package_callbacks = lock_unpoisoned(&self.package_callbacks)
            .clone()
            .ok_or_else(|| "AMS Package install callbacks are not attached".to_owned())?;
        let replaced_callbacks = lock_unpoisoned(&self.replaced_callbacks)
            .clone()
            .ok_or_else(|| {
                "AMS Package install replaced/no-kill callbacks are not attached".to_owned()
            })?;
        Ok((package_callbacks, replaced_callbacks))
    }

    fn dispatch_broadcast(
        &self,
        broadcast: &PackageInstallBroadcast,
        replaced_callbacks: &dyn PackageSystemDataLoaderRemovalPackageCallbacks,
    ) -> Result<(), String> {
        let projections = match broadcast.targets() {
            PackageInstallBroadcastTargets::AllRunningUsers => {
                // Read the one live UserController only when this FIFO step executes. Do not
                // retain a user snapshot across steps or consult it for Package-selected users.
                let running_users = self.users.started_user_ids();
                project_users(broadcast, &running_users)?
            }
            PackageInstallBroadcastTargets::Explicit(_) => project_users(broadcast, &[])?,
        };
        for projection in projections {
            let user_id = i32::try_from(projection.user_id()).map_err(|_| {
                format!(
                    "Package install broadcast user {} exceeds Android int",
                    projection.user_id()
                )
            })?;

            // `broadcastIntentLocked` performs this ProcessList side effect before it enqueues
            // ACTION_PACKAGE_REPLACED. BroadcastQueue retains and revalidates each exact
            // pid/start-sequence/application-thread generation before issuing the oneway call.
            if projection.action() == PackageInstallBroadcastAction::PackageReplaced {
                let package_name = projection.package_data_name().ok_or_else(|| {
                    "PACKAGE_REPLACED omitted its Package-owned data name".to_owned()
                })?;
                let packages = vec![package_name.to_owned()];
                let result = self.broadcasts.dispatch_package_broadcast(
                    PACKAGE_REPLACED_COMMAND,
                    &packages,
                    user_id,
                );
                if !result.found_process {
                    replaced_callbacks.notify_packages_replaced_received(&packages)?;
                }
            }

            let allow_list = projection
                .queue_allow_list()
                .map(allow_list_from_projection)
                .transpose()?;
            let request = broadcast_request(
                &projection,
                user_id,
                self.constants.boot_time_temp_allowlist_duration_millis(),
            );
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
        }
        Ok(())
    }

    fn dispatch_boot_completed(
        &self,
        delivery: &PackageInstallBootCompletedDelivery,
    ) -> Result<(), String> {
        for user_id in delivery.user_ids() {
            if !self.users.is_user_running(*user_id) {
                continue;
            }
            let user_id_i32 = i32::try_from(*user_id)
                .map_err(|_| format!("boot-completed user {user_id} exceeds Android int"))?;
            self.broadcasts
                .send_broadcast_from_system_server_with_allow_list(
                    boot_completed_request(
                        "android.intent.action.LOCKED_BOOT_COMPLETED",
                        delivery,
                        user_id_i32,
                        self.constants.boot_time_temp_allowlist_duration_millis(),
                    ),
                    None,
                )
                .map_err(|error| {
                    format!(
                        "LOCKED_BOOT_COMPLETED enqueue for package {:?} user {} failed: {}",
                        delivery.package_name(),
                        user_id,
                        error
                    )
                })?;
            if self.users.is_user_unlocking_or_unlocked(*user_id)? {
                self.broadcasts
                    .send_broadcast_from_system_server_with_allow_list(
                        boot_completed_request(
                            "android.intent.action.BOOT_COMPLETED",
                            delivery,
                            user_id_i32,
                            self.constants.boot_time_temp_allowlist_duration_millis(),
                        ),
                        None,
                    )
                    .map_err(|error| {
                        format!(
                            "BOOT_COMPLETED enqueue for package {:?} user {} failed: {}",
                            delivery.package_name(),
                            user_id,
                            error
                        )
                    })?;
            }
        }
        Ok(())
    }
}

impl PackageInstallBroadcastEffects for ActivityManagerPackageInstallBroadcastEffects {
    fn attach_package_install_callbacks(
        &self,
        callbacks: Arc<dyn PackageInstallPackageCallbacks>,
    ) -> Result<(), String> {
        self.attach_package_callbacks(callbacks)
    }

    fn send_package_install_broadcasts(
        &self,
        envelope: &PackageInstallBroadcastEnvelope,
    ) -> Result<(), String> {
        let (package_callbacks, replaced_callbacks) = self.callbacks()?;
        validate_steps(envelope.steps())?;

        let effects = self.clone();
        let envelope = envelope.clone();
        let _identity = BinderCallingIdentity::clear();
        self.handler
            .execute(move || {
                for step in envelope.steps() {
                    let result = match step {
                        // Package registered the no-kill observer before constructing this
                        // envelope. The marker is ordering proof only; AMS must not register it.
                        PackageInstallBroadcastStep::NoKillObserverArmed(_) => Ok(()),
                        PackageInstallBroadcastStep::Broadcast(broadcast) => {
                            effects.dispatch_broadcast(broadcast, replaced_callbacks.as_ref())
                        }
                        PackageInstallBroadcastStep::BootCompleted(delivery) => {
                            effects.dispatch_boot_completed(delivery)
                        }
                        PackageInstallBroadcastStep::NotifyPackageList(notification) => {
                            notify_package_list(package_callbacks.as_ref(), notification)
                        }
                    };
                    if let Err(error) = result {
                        // Do not advance to PackageList notification after a rejected earlier
                        // step. The durable Package commit remains authoritative and the failure
                        // is surfaced as a post-commit diagnostic, matching the asynchronous
                        // PackageHandler boundary.
                        log::error!(
                            "ActivityManager: Package install post-commit step failed: {error}"
                        );
                        return;
                    }
                }
            })
            .map_err(|error| {
                format!("ActivityManager Handler rejected Package install broadcasts: {error}")
            })
    }
}

fn boot_completed_request(
    action: &str,
    delivery: &PackageInstallBootCompletedDelivery,
    user_id: i32,
    temporary_allowlist_duration_millis: i64,
) -> BroadcastRequest {
    BroadcastRequest {
        intent: Intent {
            action: Some(action.to_owned()),
            package_name: Some(delivery.package_name().to_owned()),
            flags: if delivery.include_stopped() {
                FLAG_INCLUDE_STOPPED_PACKAGES
            } else {
                0
            },
            ..Intent::default()
        },
        payload: BroadcastPayload(Vec::new()),
        payload_filter: None,
        resolved_type: None,
        required_permissions: vec![RECEIVE_BOOT_COMPLETED.to_owned()],
        excluded_permissions: Vec::new(),
        excluded_packages: Vec::new(),
        app_op: None,
        options: BroadcastOptions::temporary_app_allowlist(
            temporary_allowlist_duration_millis,
            TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
            REASON_LOCKED_BOOT_COMPLETED,
            Some(""),
        ),
        result_to: None,
        initial_result: BroadcastResult::default(),
        ordered: false,
        sticky: false,
        user_id,
        timeout_exempt: false,
        share_identity: false,
        background_start_privileges: BackgroundStartPrivileges::None,
    }
}

fn project_users(
    broadcast: &PackageInstallBroadcast,
    live_started_users: &[u32],
) -> Result<Vec<PackageInstallUserBroadcastProjection>, String> {
    let mut projections = Vec::new();
    match broadcast.targets() {
        PackageInstallBroadcastTargets::AllRunningUsers => {
            for user_id in live_started_users {
                projections.push(
                    broadcast
                        .project_for_user(*user_id, PackageInstallBroadcastRecipient::Normal)?,
                );
            }
        }
        PackageInstallBroadcastTargets::Explicit(targets) => {
            for user_id in targets.users() {
                projections.push(
                    broadcast
                        .project_for_user(*user_id, PackageInstallBroadcastRecipient::Normal)?,
                );
            }
            for user_id in targets.instant_users() {
                projections.push(
                    broadcast
                        .project_for_user(*user_id, PackageInstallBroadcastRecipient::Instant)?,
                );
            }
        }
    }
    Ok(projections)
}

fn broadcast_request(
    projection: &PackageInstallUserBroadcastProjection,
    user_id: i32,
    temporary_allowlist_duration_millis: i64,
) -> BroadcastRequest {
    let mut intent = Intent {
        action: Some(projection.action().intent_action().to_owned()),
        extra_uid: projection.extra_uid(),
        extra_user_handle: Some(projection.user_id() as i32),
        extra_replacing: projection.extra_replacing(),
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
        PackageInstallBroadcastOptions::None => BroadcastOptions::default(),
        PackageInstallBroadcastOptions::TemporaryAllowlist(request) =>
            BroadcastOptions::temporary_app_allowlist(
                temporary_allowlist_duration_millis,
                request.allowlist_type(),
                request.reason_code(),
                Some(request.reason_tag()),
            ),
    };
    BroadcastRequest {
        intent,
        // Keep Package's one-user transport opaque. The Package codec alone performed UID/user
        // projection; AMS neither decodes nor recreates the base extras.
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

fn notify_package_list(
    callbacks: &dyn PackageInstallPackageCallbacks,
    notification: &PackageInstallPackageObserverNotification,
) -> Result<(), String> {
    match notification {
        PackageInstallPackageObserverNotification::Added {
            package_name,
            app_id,
        } => callbacks.notify_package_added(package_name, *app_id),
        PackageInstallPackageObserverNotification::Changed {
            package_name,
            app_id,
        } => callbacks.notify_package_changed(package_name, *app_id),
    }
}

fn validate_steps(steps: &[PackageInstallBroadcastStep]) -> Result<(), String> {
    let mut notification_count = 0usize;
    let mut no_kill_count = 0usize;
    for (index, step) in steps.iter().enumerate() {
        match step {
            PackageInstallBroadcastStep::NoKillObserverArmed(_) => {
                no_kill_count += 1;
                if index != 0 || no_kill_count != 1 {
                    return Err(
                        "Package install envelope misplaced or repeated its no-kill marker"
                            .to_owned(),
                    );
                }
            }
            PackageInstallBroadcastStep::Broadcast(broadcast) => {
                if notification_count != 0 {
                    return Err(
                        "Package install envelope placed a broadcast after PackageList notification"
                            .to_owned(),
                    );
                }
                if broadcast.ordered() || broadcast.sticky() {
                    return Err(format!(
                        "Package install envelope requested ordered={} sticky={} for {}",
                        broadcast.ordered(),
                        broadcast.sticky(),
                        broadcast.action().intent_action()
                    ));
                }
            }
            PackageInstallBroadcastStep::BootCompleted(delivery) => {
                if notification_count != 0
                    || delivery.package_name().is_empty()
                    || delivery.user_ids().is_empty()
                {
                    return Err(
                        "Package install envelope has an invalid boot-completed step".to_owned(),
                    );
                }
            }
            PackageInstallBroadcastStep::NotifyPackageList(_) => {
                notification_count += 1;
                if notification_count != 1 || index + 1 != steps.len() {
                    return Err(
                        "Package install envelope PackageList notification is not its sole final step"
                            .to_owned(),
                    );
                }
            }
        }
    }
    if notification_count != 1 {
        return Err(
            "Package install envelope omitted its final PackageList notification".to_owned(),
        );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_package_service::install_broadcast_consumer::{
        PackageInstallBroadcastBehavior, PackageInstallBroadcastConfigurationRecipients,
        PackageInstallBroadcastInstallerFacts, PackageInstallBroadcastKind,
        PackageInstallBroadcastLeaf, PackageInstallBroadcastUserTargets,
        PackageInstallBroadcastVisibility, PackageInstallPostCommitBroadcastEvent,
        PackageInstallPostCommitBroadcastInput, PackageInstallPostCommitReadiness,
    };
    use std::collections::BTreeMap;

    fn update_envelope() -> PackageInstallBroadcastEnvelope {
        PackageInstallPostCommitBroadcastEvent::new(PackageInstallPostCommitBroadcastInput {
            readiness: PackageInstallPostCommitReadiness::new(true, true, true, true).unwrap(),
            leaf: PackageInstallBroadcastLeaf {
                session_id: 41,
                package_name: "com.example.updated".to_owned(),
                app_id: 10_042,
                broadcast_app_id: 10_042,
                kind: PackageInstallBroadcastKind::Update,
            },
            installer: PackageInstallBroadcastInstallerFacts {
                installer_package: None,
                previous_installer_package: None,
                data_loader_type: 2,
            },
            users: PackageInstallBroadcastUserTargets {
                first_users: Vec::new(),
                first_instant_users: Vec::new(),
                update_users: vec![10],
                update_instant_users: vec![11],
                static_shared_library_users: Vec::new(),
            },
            visibility: PackageInstallBroadcastVisibility {
                first_user_broadcast_allow_list: None,
                update_user_broadcast_allow_list: Some(BTreeMap::from([(10, vec![10_043])])),
                replacement_broadcast_allow_list: Some(BTreeMap::from([(10, vec![10_044])])),
            },
            behavior: PackageInstallBroadcastBehavior {
                static_shared_library: false,
                launched_for_restore: false,
                install_system: false,
                virtual_preload: false,
                all_new_users: false,
                data_removed: false,
                kill_app: true,
                no_kill_observer_dispatch: None,
            },
            configuration_recipients: PackageInstallBroadcastConfigurationRecipients::default(),
        })
        .unwrap()
        .broadcast_envelope()
        .unwrap()
    }

    fn system_restore_envelope() -> PackageInstallBroadcastEnvelope {
        PackageInstallPostCommitBroadcastEvent::new(PackageInstallPostCommitBroadcastInput {
            readiness: PackageInstallPostCommitReadiness::new(true, true, true, true).unwrap(),
            leaf: PackageInstallBroadcastLeaf {
                session_id: 42,
                package_name: "com.example.restored".to_owned(),
                app_id: 10_042,
                broadcast_app_id: 10_042,
                kind: PackageInstallBroadcastKind::SystemPackageRestore,
            },
            installer: PackageInstallBroadcastInstallerFacts {
                installer_package: None,
                previous_installer_package: None,
                data_loader_type: 0,
            },
            users: PackageInstallBroadcastUserTargets::default(),
            visibility: PackageInstallBroadcastVisibility {
                first_user_broadcast_allow_list: None,
                update_user_broadcast_allow_list: None,
                replacement_broadcast_allow_list: Some(BTreeMap::from([(42, vec![10_043])])),
            },
            behavior: PackageInstallBroadcastBehavior {
                static_shared_library: false,
                launched_for_restore: false,
                install_system: true,
                virtual_preload: false,
                all_new_users: false,
                data_removed: false,
                kill_app: true,
                no_kill_observer_dispatch: None,
            },
            configuration_recipients: PackageInstallBroadcastConfigurationRecipients::default(),
        })
        .unwrap()
        .broadcast_envelope()
        .unwrap()
    }

    fn broadcast_with_action(
        envelope: &PackageInstallBroadcastEnvelope,
        action: PackageInstallBroadcastAction,
    ) -> &PackageInstallBroadcast {
        envelope
            .steps()
            .iter()
            .find_map(|step| match step {
                PackageInstallBroadcastStep::Broadcast(broadcast)
                    if broadcast.action() == action =>
                {
                    Some(broadcast)
                }
                _ => None,
            })
            .expect("missing requested broadcast")
    }

    #[test]
    fn explicit_projection_preserves_normal_allow_list_and_instant_permission() {
        let envelope = update_envelope();
        validate_steps(envelope.steps()).unwrap();
        let replaced =
            broadcast_with_action(&envelope, PackageInstallBroadcastAction::PackageReplaced);
        let projections = project_users(replaced, &[99]).unwrap();

        assert_eq!(projections.len(), 2);
        assert_eq!(projections[0].user_id(), 10);
        assert_eq!(projections[0].queue_allow_list(), Some(&[10_044][..]));
        assert_eq!(projections[0].required_permission(), None);
        assert_eq!(projections[1].user_id(), 11);
        assert_eq!(projections[1].queue_allow_list(), None);
        assert_eq!(
            projections[1].required_permission(),
            Some("android.permission.ACCESS_INSTANT_APPS")
        );
    }

    #[test]
    fn all_running_projection_uses_only_supplied_live_snapshot() {
        let envelope = system_restore_envelope();
        let added = broadcast_with_action(&envelope, PackageInstallBroadcastAction::PackageAdded);
        let projections = project_users(added, &[42, 7]).unwrap();

        assert_eq!(
            projections
                .iter()
                .map(PackageInstallUserBroadcastProjection::user_id)
                .collect::<Vec<_>>(),
            vec![42, 7]
        );
        assert_eq!(projections[0].queue_allow_list(), Some(&[10_043][..]));
        assert_eq!(projections[1].queue_allow_list(), None);
    }

    #[test]
    fn request_keeps_opaque_payload_and_my_replaced_options() {
        let envelope = update_envelope();
        let replaced =
            broadcast_with_action(&envelope, PackageInstallBroadcastAction::MyPackageReplaced);
        let projection = project_users(replaced, &[]).unwrap().remove(1);
        let request = broadcast_request(&projection, 11, 12_345);

        assert_eq!(request.payload.0, projection.payload().bytes());
        assert_eq!(request.user_id, 11);
        assert_eq!(
            request.required_permissions,
            ["android.permission.ACCESS_INSTANT_APPS"]
        );
        for duration in [i64::MIN, -1, 0] {
            let inactive = broadcast_request(&projection, 11, duration);
            assert_eq!(inactive.options, BroadcastOptions::default());
            assert_eq!(inactive.payload.0, projection.payload().bytes());
        }
        assert_eq!(
            broadcast_request(&projection, 11, i64::MAX)
                .options.temporary_allowlist_duration_millis,
            i64::MAX
        );
        assert_eq!(request.options.temporary_allowlist_duration_millis, 12_345);
        assert_eq!(request.options.temporary_allowlist_type, 0);
        assert_eq!(request.options.temporary_allowlist_reason_code, 311);
        assert_eq!(
            request.options.temporary_allowlist_reason.as_deref(),
            Some("")
        );
    }
}
