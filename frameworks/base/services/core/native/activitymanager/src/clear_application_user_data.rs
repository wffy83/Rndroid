// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `ActivityManagerService.clearApplicationUserData` coordination.
//!
//! Package owns package identity, protection/instant-app facts, the PackageHandler operation and
//! destructive app-data transaction.  AMS owns caller/user authorization, force-stop, the two
//! completion broadcasts and the external observer.  Later-domain effects remain behind narrow
//! owner interfaces; an operation fails closed before force-stop when a required owner is absent.

use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastAllowList, BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority,
    BroadcastRequest, BroadcastResult, FLAG_RECEIVER_FOREGROUND, FLAG_RECEIVER_INCLUDE_BACKGROUND,
    FLAG_RECEIVER_REGISTERED_ONLY, FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT,
};
use crate::native_activity_manager_runtime::lifecycle::ActivityManagerLifecycleAuthority;
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::user_controller::{IncomingUserMode, UserControllerAuthority};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_intent::{Intent, IntentData};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

const PER_USER_RANGE: u32 = 100_000;
const FIRST_APPLICATION_UID: u32 = 10_000;
const FIRST_ISOLATED_APP_ID: u32 = 90_000;
const LAST_ISOLATED_APP_ID: u32 = 99_999;
const INVALID_UID: i32 = -1;

const CLEAR_APP_USER_DATA: &str = "android.permission.CLEAR_APP_USER_DATA";
const MANAGE_USERS: &str = "android.permission.MANAGE_USERS";
const ACCESS_INSTANT_APPS: &str = "android.permission.ACCESS_INSTANT_APPS";

/// API-34 package-scoped broadcast sent after AMS force-stops an installed package.
pub const ACTION_PACKAGE_RESTARTED: &str = "android.intent.action.PACKAGE_RESTARTED";
/// API-34 package-scoped broadcast sent after every clear-data owner reports success.
pub const ACTION_PACKAGE_DATA_CLEARED: &str = "android.intent.action.PACKAGE_DATA_CLEARED";

const PAYLOAD_MAGIC: &[u8; 4] = b"ACD1";
const PAYLOAD_RESTARTED: u8 = 1;
const PAYLOAD_DATA_CLEARED: u8 = 2;
const PAYLOAD_HAS_PACKAGE_NAME: u8 = 1;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One coherent Package snapshot result used only to authorize and begin this operation.
///
/// The visibility allow-list is deliberately absent: completion must query it afresh for each
/// broadcast after Package has finished its owner transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClearApplicationUserDataPackageFacts {
    /// Installed UID for the resolved user, or `None` when no installed package exists.
    pub installed_uid: Option<u32>,
    /// Whether the installed package instance is an instant app.
    pub installed_instant_app: bool,
    /// Whether Package retains instant-app metadata even without an installed UID.
    pub has_instant_app_metadata: bool,
    /// Whether DevicePolicy marks this package's user data as protected from clearing.
    pub data_protected: bool,
}

/// Folded process-local form of API-34 `IPackageDataObserver`.
pub trait ClearApplicationUserDataObserver: Send + Sync + 'static {
    /// Delivers API-34's oneway completion after owner effects and completion broadcasts settle.
    fn on_remove_completed(&self, package_name: &str, succeeded: bool) -> Result<(), String>;
}

/// Local observer installed into Package's asynchronous clear-data operation.
pub trait PackageClearDataCompletion: Send + Sync + 'static {
    /// Receives PackageHandler's terminal result exactly once after Package-owned cleanup.
    fn on_remove_completed(&self, package_name: &str, succeeded: bool) -> Result<(), String>;
}

/// Package-owned facts and transaction required by AMS clear-data.
pub trait ClearApplicationUserDataPackageSource: Send + Sync + 'static {
    /// Reads the installed/instant/protection facts from one current Package snapshot.
    fn resolve_clear_data_facts(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<ClearApplicationUserDataPackageFacts, String>;

    /// Posts Package's real PackageHandler operation. Implementations must retain `completion`
    /// until the owner transaction has succeeded or failed, PackageFreezer has closed, and all
    /// Package-owned Permission/AppData/Keystore/state effects are complete. It is invoked once.
    fn clear_application_user_data(
        &self,
        package_name: &str,
        user_id: u32,
        completion: Arc<dyn PackageClearDataCompletion>,
    ) -> Result<(), String>;

    /// Reads `PackageManagerInternal.getVisibilityAllowList` from the live Package authority.
    /// `None` is the force-queryable sentinel; a present vector contains sorted appIds.
    fn visibility_allow_list(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<Vec<u32>>, String>;
}

/// D04's exact ActivityTaskManager effects for clear-data.
pub trait ClearApplicationUserDataTaskEffects: Send + Sync + 'static {
    /// Removes recent tasks for the package/user immediately after AMS force-stop succeeds.
    fn remove_recent_tasks(&self, package_name: &str, user_id: u32) -> Result<(), String>;

    /// API-34 `ActivityTaskManagerInternal.onPackageDataCleared`, immediately before enqueueing
    /// the successful `ACTION_PACKAGE_DATA_CLEARED` broadcast.
    fn on_package_data_cleared(&self, package_name: &str, user_id: u32) -> Result<(), String>;
}

/// D05's exact URI-grant effect, needed only when `keepState` is false.
pub trait ClearApplicationUserDataStorageEffects: Send + Sync + 'static {
    /// Removes grants from and to the package, across all URI permissions, without treating this
    /// as an uninstall (`removeUriPermissionsForPackage(package, user, true, false)`).
    fn remove_uri_permissions(&self, package_name: &str, user_id: u32) -> Result<(), String>;
}

/// D06's Notification/JobScheduler/Alarm effects for an installed package.
pub trait ClearApplicationUserDataSchedulingEffects: Send + Sync + 'static {
    /// Clears notification state unless API-34 `keepState` suppresses state destruction.
    fn clear_notification_data(
        &self,
        package_name: &str,
        package_uid: u32,
        caller_owns_package: bool,
    ) -> Result<(), String>;

    /// Cancels JobScheduler work for the installed UID after Package accepts the operation.
    fn cancel_jobs_for_uid(&self, package_uid: u32) -> Result<(), String>;

    /// Removes alarms for the installed UID after Package accepts the operation.
    fn remove_alarms_for_uid(&self, package_uid: u32) -> Result<(), String>;
}

trait ClearDataUserSource: Send + Sync {
    fn resolve_user(&self, calling_pid: i32, calling_uid: u32, user_id: i32)
        -> Result<u32, String>;
}

impl ClearDataUserSource for UserControllerAuthority {
    fn resolve_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        user_id: i32,
    ) -> Result<u32, String> {
        u32::try_from(self.handle_incoming_user(
            calling_pid,
            calling_uid,
            user_id,
            false,
            IncomingUserMode::FullOnly,
            "clearApplicationUserData",
            "",
        )?)
        .map_err(|_| format!("clearApplicationUserData resolved special user {user_id}"))
    }
}

trait ClearDataPermissionSource: Send + Sync {
    fn has_permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String>;
}

impl ClearDataPermissionSource for ActivityManagerPermissionAuthority {
    fn has_permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        self.check_component_permission(Some(permission), pid, uid, -1, true)
    }
}

trait ClearDataForceStopSource: Send + Sync {
    fn force_stop(&self, package_name: &str, app_id: u32, user_id: u32) -> Result<(), String>;
}

impl ClearDataForceStopSource for ActivityManagerLifecycleAuthority {
    fn force_stop(&self, package_name: &str, app_id: u32, user_id: u32) -> Result<(), String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user {user_id} exceeds the signed range"))?;
        self.force_stop_package(
            Some(package_name),
            Some(app_id),
            user_id,
            true,
            false,
            false,
            "clear data",
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
    }
}

trait ClearDataBroadcastSource: Send + Sync {
    fn processes_ready(&self) -> bool;

    fn send(
        &self,
        request: BroadcastRequest,
        allow_list: Option<BroadcastAllowList>,
    ) -> Result<(), String>;
}

impl ClearDataBroadcastSource for BroadcastQueueAuthority {
    fn processes_ready(&self) -> bool {
        BroadcastQueueAuthority::processes_ready(self)
    }

    fn send(
        &self,
        request: BroadcastRequest,
        allow_list: Option<BroadcastAllowList>,
    ) -> Result<(), String> {
        self.send_broadcast_from_system_server_with_allow_list(request, allow_list)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

/// Error classification preserved by the AMS clear-application-data boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClearApplicationUserDataError {
    /// Caller identity, permission, user, instant-app, or protected-data authorization denial.
    Security(String),
    /// A mandatory later-domain owner was not attached before destructive work began.
    OwnerUnavailable(String),
    /// An attached Package, AMS, task, storage, scheduler, or broadcast owner failed.
    OwnerFailure(String),
}

impl fmt::Display for ClearApplicationUserDataError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message) => write!(formatter, "security denial: {message}"),
            Self::OwnerUnavailable(message) => write!(formatter, "owner unavailable: {message}"),
            Self::OwnerFailure(message) => write!(formatter, "owner failure: {message}"),
        }
    }
}

impl std::error::Error for ClearApplicationUserDataError {}

#[derive(Default)]
struct LaterOwnerSources {
    tasks: Option<Arc<dyn ClearApplicationUserDataTaskEffects>>,
    storage: Option<Arc<dyn ClearApplicationUserDataStorageEffects>>,
    scheduling: Option<Arc<dyn ClearApplicationUserDataSchedulingEffects>>,
}

/// AMS's one clear-data coordination point. It owns no Package, Storage, task or scheduler state.
#[derive(Clone)]
pub struct ActivityManagerClearApplicationUserData {
    package: Arc<dyn ClearApplicationUserDataPackageSource>,
    users: Arc<dyn ClearDataUserSource>,
    permissions: Arc<dyn ClearDataPermissionSource>,
    force_stop: Arc<dyn ClearDataForceStopSource>,
    broadcasts: Arc<dyn ClearDataBroadcastSource>,
    later_owners: Arc<Mutex<LaterOwnerSources>>,
}

impl ActivityManagerClearApplicationUserData {
    /// Binds AMS's caller checks and lifecycle effects to the existing owner authorities.
    pub fn new(
        package: Arc<dyn ClearApplicationUserDataPackageSource>,
        users: Arc<UserControllerAuthority>,
        permissions: Arc<ActivityManagerPermissionAuthority>,
        lifecycle: ActivityManagerLifecycleAuthority,
        broadcasts: BroadcastQueueAuthority,
    ) -> Self {
        Self {
            package,
            users,
            permissions,
            force_stop: Arc::new(lifecycle),
            broadcasts: Arc::new(broadcasts),
            later_owners: Arc::new(Mutex::new(LaterOwnerSources::default())),
        }
    }

    /// Attaches D04's task effects exactly once before any clear-data transaction is accepted.
    pub fn attach_task_effects(
        &self,
        effects: Arc<dyn ClearApplicationUserDataTaskEffects>,
    ) -> Result<(), String> {
        attach_once(
            &mut lock_unpoisoned(&self.later_owners).tasks,
            effects,
            "D04 task",
        )
    }

    /// Attaches D05's URI-grant cleanup exactly once for `keepState == false` operations.
    pub fn attach_storage_effects(
        &self,
        effects: Arc<dyn ClearApplicationUserDataStorageEffects>,
    ) -> Result<(), String> {
        attach_once(
            &mut lock_unpoisoned(&self.later_owners).storage,
            effects,
            "D05 storage",
        )
    }

    /// Attaches D06's notification, job, and alarm cleanup exactly once.
    pub fn attach_scheduling_effects(
        &self,
        effects: Arc<dyn ClearApplicationUserDataSchedulingEffects>,
    ) -> Result<(), String> {
        attach_once(
            &mut lock_unpoisoned(&self.later_owners).scheduling,
            effects,
            "D06 scheduling",
        )
    }

    /// Binder-facing owner entry for the eventual API-34 transaction adapter. This does not alter
    /// the frozen Native AMS AIDL surfaces. It captures the original caller before clearing
    /// identity for all owner calls.
    pub fn clear_application_user_data(
        &self,
        package_name: &str,
        keep_state: bool,
        observer: Option<Arc<dyn ClearApplicationUserDataObserver>>,
        user_id: i32,
    ) -> Result<bool, ClearApplicationUserDataError> {
        let transaction = BinderTransactionContext::capture();
        self.clear_for_caller(
            package_name,
            keep_state,
            observer,
            user_id,
            transaction.calling_pid(),
            transaction.calling_uid(),
        )
    }

    fn clear_for_caller(
        &self,
        package_name: &str,
        keep_state: bool,
        observer: Option<Arc<dyn ClearApplicationUserDataObserver>>,
        user_id: i32,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<bool, ClearApplicationUserDataError> {
        if is_isolated_uid(calling_uid) {
            return Err(ClearApplicationUserDataError::Security(format!(
                "isolated UID {calling_uid} may not clear application data"
            )));
        }
        if package_name.is_empty() {
            return Err(ClearApplicationUserDataError::OwnerFailure(
                "clearApplicationUserData received an empty package name".to_owned(),
            ));
        }
        let resolved_user_id = self
            .users
            .resolve_user(calling_pid, calling_uid, user_id)
            .map_err(ClearApplicationUserDataError::Security)?;

        let _identity = BinderCallingIdentity::clear();
        let facts = self
            .package
            .resolve_clear_data_facts(package_name, resolved_user_id)
            .map_err(ClearApplicationUserDataError::OwnerFailure)?;
        validate_package_facts(package_name, resolved_user_id, &facts)
            .map_err(ClearApplicationUserDataError::OwnerFailure)?;

        if facts.data_protected {
            let reveals_protection = self
                .permissions
                .has_permission(MANAGE_USERS, calling_pid, calling_uid)
                .map_err(ClearApplicationUserDataError::OwnerFailure)?;
            let message = if reveals_protection {
                format!("Cannot clear data for a protected package: {package_name}")
            } else {
                permission_denial(calling_pid, package_name)
            };
            return Err(ClearApplicationUserDataError::Security(message));
        }

        let caller_owns_package = facts.installed_uid == Some(calling_uid);
        if !caller_owns_package
            && !self
                .permissions
                .has_permission(CLEAR_APP_USER_DATA, calling_pid, calling_uid)
                .map_err(ClearApplicationUserDataError::OwnerFailure)?
        {
            return Err(ClearApplicationUserDataError::Security(permission_denial(
                calling_pid,
                package_name,
            )));
        }

        let is_instant_app = facts.installed_instant_app || facts.has_instant_app_metadata;
        let invalid_package = facts.installed_uid.is_none() && !facts.has_instant_app_metadata;
        let instant_hidden = is_instant_app
            && !self
                .permissions
                .has_permission(ACCESS_INSTANT_APPS, calling_pid, calling_uid)
                .map_err(ClearApplicationUserDataError::OwnerFailure)?;
        if invalid_package || instant_hidden {
            notify_observer(&observer, package_name, false);
            return Ok(false);
        }

        let (tasks, storage, scheduling) =
            self.required_later_owners(facts.installed_uid.is_some(), keep_state)?;
        if let Some(package_uid) = facts.installed_uid {
            self.force_stop
                .force_stop(package_name, package_uid % PER_USER_RANGE, resolved_user_id)
                .map_err(ClearApplicationUserDataError::OwnerFailure)?;
            tasks
                .remove_recent_tasks(package_name, resolved_user_id)
                .map_err(ClearApplicationUserDataError::OwnerFailure)?;
        }

        let completion = Arc::new(ClearDataCompletion {
            operation: ClearDataOperation {
                package_name: package_name.to_owned(),
                package_uid: facts.installed_uid,
                user_id: resolved_user_id,
                instant_app: is_instant_app,
                observer,
            },
            package: Arc::clone(&self.package),
            tasks: Arc::clone(&tasks),
            broadcasts: Arc::clone(&self.broadcasts),
            state: Mutex::new(CompletionState::default()),
        });
        let package_completion: Arc<dyn PackageClearDataCompletion> = completion.clone();
        if let Err(error) = self.package.clear_application_user_data(
            package_name,
            resolved_user_id,
            package_completion,
        ) {
            completion.owner_effects_finished(Ok(()));
            let _ = completion.on_remove_completed(package_name, false);
            return Err(ClearApplicationUserDataError::OwnerFailure(format!(
                "Package clear-data submission failed: {error}"
            )));
        }

        let effects_result = if let Some(package_uid) = facts.installed_uid {
            run_later_owner_effects(
                storage.as_deref(),
                scheduling
                    .as_deref()
                    .expect("installed Package lost its preflighted D06 effects"),
                package_name,
                package_uid,
                calling_uid == package_uid,
                keep_state,
            )
        } else {
            Ok(())
        };
        completion.owner_effects_finished(effects_result.clone());
        effects_result.map_err(ClearApplicationUserDataError::OwnerFailure)?;
        Ok(true)
    }

    fn required_later_owners(
        &self,
        installed_package: bool,
        keep_state: bool,
    ) -> Result<
        (
            Arc<dyn ClearApplicationUserDataTaskEffects>,
            Option<Arc<dyn ClearApplicationUserDataStorageEffects>>,
            Option<Arc<dyn ClearApplicationUserDataSchedulingEffects>>,
        ),
        ClearApplicationUserDataError,
    > {
        let owners = lock_unpoisoned(&self.later_owners);
        let tasks = owners.tasks.clone().ok_or_else(|| {
            ClearApplicationUserDataError::OwnerUnavailable(
                "D04 recent-task clear-data effects are not attached".to_owned(),
            )
        })?;
        let scheduling = if installed_package {
            Some(owners.scheduling.clone().ok_or_else(|| {
                ClearApplicationUserDataError::OwnerUnavailable(
                    "D06 notification/job/alarm clear-data effects are not attached".to_owned(),
                )
            })?)
        } else {
            None
        };
        let storage = if installed_package && !keep_state {
            Some(owners.storage.clone().ok_or_else(|| {
                ClearApplicationUserDataError::OwnerUnavailable(
                    "D05 URI-grant clear-data effects are not attached".to_owned(),
                )
            })?)
        } else {
            None
        };
        Ok((tasks, storage, scheduling))
    }
}

fn attach_once<T: ?Sized>(
    slot: &mut Option<Arc<T>>,
    source: Arc<T>,
    owner: &str,
) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!(
            "AMS clear-data {owner} source was attached more than once"
        ));
    }
    *slot = Some(source);
    Ok(())
}

fn run_later_owner_effects(
    storage: Option<&dyn ClearApplicationUserDataStorageEffects>,
    scheduling: &dyn ClearApplicationUserDataSchedulingEffects,
    package_name: &str,
    package_uid: u32,
    caller_owns_package: bool,
    keep_state: bool,
) -> Result<(), String> {
    if !keep_state {
        storage
            .ok_or_else(|| "D05 clear-data source disappeared".to_owned())?
            .remove_uri_permissions(package_name, package_uid / PER_USER_RANGE)?;
        scheduling.clear_notification_data(package_name, package_uid, caller_owns_package)?;
    }
    scheduling.cancel_jobs_for_uid(package_uid)?;
    scheduling.remove_alarms_for_uid(package_uid)
}

#[derive(Clone)]
struct ClearDataOperation {
    package_name: String,
    package_uid: Option<u32>,
    user_id: u32,
    instant_app: bool,
    observer: Option<Arc<dyn ClearApplicationUserDataObserver>>,
}

#[derive(Default)]
struct CompletionState {
    package_result: Option<(String, bool)>,
    owner_effects: Option<Result<(), String>>,
    completed: bool,
}

struct ClearDataCompletion {
    operation: ClearDataOperation,
    package: Arc<dyn ClearApplicationUserDataPackageSource>,
    tasks: Arc<dyn ClearApplicationUserDataTaskEffects>,
    broadcasts: Arc<dyn ClearDataBroadcastSource>,
    state: Mutex<CompletionState>,
}

impl ClearDataCompletion {
    fn owner_effects_finished(&self, result: Result<(), String>) {
        let ready = {
            let mut state = lock_unpoisoned(&self.state);
            if state.owner_effects.is_some() || state.completed {
                return;
            }
            state.owner_effects = Some(result);
            take_ready_completion(&mut state)
        };
        if let Some((package_name, package_succeeded, owner_effects)) = ready {
            self.finish(package_name, package_succeeded, owner_effects);
        }
    }

    fn finish(
        &self,
        callback_package_name: String,
        package_succeeded: bool,
        owner_effects: Result<(), String>,
    ) {
        let _identity = BinderCallingIdentity::clear();
        let package_matches = callback_package_name == self.operation.package_name;
        let mut succeeded = package_succeeded && package_matches && owner_effects.is_ok();

        if let Some(package_uid) = self.operation.package_uid {
            let package_uid = i32::try_from(package_uid)
                .expect("validated clear-data Package UID exceeds Android int");
            if self
                .send_completion_broadcast(ACTION_PACKAGE_RESTARTED, package_uid, false)
                .is_err()
            {
                succeeded = false;
            }
        }
        if succeeded {
            let uid = self
                .operation
                .package_uid
                .and_then(|uid| i32::try_from(uid).ok())
                .unwrap_or(INVALID_UID);
            if self
                .send_completion_broadcast(
                    ACTION_PACKAGE_DATA_CLEARED,
                    uid,
                    self.operation.instant_app,
                )
                .is_err()
            {
                succeeded = false;
            }
        }
        notify_observer(
            &self.operation.observer,
            &self.operation.package_name,
            succeeded,
        );
        if !package_matches {
            log::error!(
                "ActivityManager: Package clear-data callback changed package {:?} to {:?}",
                self.operation.package_name,
                callback_package_name
            );
        }
        if let Err(error) = owner_effects {
            log::error!("ActivityManager: clear-data owner effects failed: {error}");
        }
    }

    fn send_completion_broadcast(
        &self,
        action: &str,
        uid: i32,
        include_instant_package_name: bool,
    ) -> Result<(), String> {
        // This call is intentionally inside each send. Never retain a projection across the two
        // actions or across a Package snapshot replacement.
        let allow_list = self
            .package
            .visibility_allow_list(&self.operation.package_name, self.operation.user_id)?
            .map(validate_and_convert_allow_list)
            .transpose()?;
        let payload = encode_clear_data_broadcast_payload(
            action,
            uid,
            self.operation.user_id,
            include_instant_package_name.then_some(self.operation.package_name.as_str()),
        )?;
        let mut flags = 0;
        let required_permissions = if action == ACTION_PACKAGE_DATA_CLEARED {
            flags |= FLAG_RECEIVER_INCLUDE_BACKGROUND | FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT;
            if include_instant_package_name {
                vec![ACCESS_INSTANT_APPS.to_owned()]
            } else {
                Vec::new()
            }
        } else if action == ACTION_PACKAGE_RESTARTED {
            if !self.broadcasts.processes_ready() {
                flags |= FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND;
            }
            Vec::new()
        } else {
            return Err(format!(
                "unsupported clear-data completion action {action:?}"
            ));
        };
        let request = BroadcastRequest {
            intent: Intent {
                action: Some(action.to_owned()),
                extra_uid: Some(uid),
                extra_user_handle: Some(if action == ACTION_PACKAGE_RESTARTED {
                    uid / 100_000 // Original finishForceStopPackageLocked derives it from uid.
                } else { self.operation.user_id as i32 }),
                data_uri: Some(format!("package:{}", self.operation.package_name)),
                flags,
                data: IntentData {
                    scheme: Some("package".to_owned()),
                    scheme_specific_part: Some(self.operation.package_name.clone()),
                    has_uri: true,
                    ..IntentData::default()
                },
                ..Intent::default()
            },
            payload: BroadcastPayload(payload),
            payload_filter: None,
            resolved_type: None,
            required_permissions,
            excluded_permissions: Vec::new(),
            excluded_packages: vec![self.operation.package_name.clone()],
            app_op: None,
            options: BroadcastOptions::default(),
            result_to: None,
            initial_result: BroadcastResult::default(),
            ordered: false,
            sticky: false,
            user_id: i32::try_from(self.operation.user_id)
                .map_err(|_| "resolved Android user exceeds signed range".to_owned())?,
            timeout_exempt: false,
            share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        };
        if action == ACTION_PACKAGE_DATA_CLEARED {
            self.tasks
                .on_package_data_cleared(&self.operation.package_name, self.operation.user_id)?;
        }
        self.broadcasts.send(request, allow_list)
    }
}

impl PackageClearDataCompletion for ClearDataCompletion {
    fn on_remove_completed(&self, package_name: &str, succeeded: bool) -> Result<(), String> {
        let ready = {
            let mut state = lock_unpoisoned(&self.state);
            if state.completed || state.package_result.is_some() {
                return Err(format!(
                    "Package invoked clear-data completion more than once for {package_name:?}"
                ));
            }
            state.package_result = Some((package_name.to_owned(), succeeded));
            take_ready_completion(&mut state)
        };
        if let Some((package_name, package_succeeded, owner_effects)) = ready {
            self.finish(package_name, package_succeeded, owner_effects);
        }
        Ok(())
    }
}

fn take_ready_completion(
    state: &mut CompletionState,
) -> Option<(String, bool, Result<(), String>)> {
    if state.completed || state.package_result.is_none() || state.owner_effects.is_none() {
        return None;
    }
    state.completed = true;
    let (package_name, package_succeeded) = state
        .package_result
        .take()
        .expect("checked Package completion disappeared");
    let owner_effects = state
        .owner_effects
        .take()
        .expect("checked owner-effects completion disappeared");
    Some((package_name, package_succeeded, owner_effects))
}

fn validate_package_facts(
    package_name: &str,
    user_id: u32,
    facts: &ClearApplicationUserDataPackageFacts,
) -> Result<(), String> {
    if facts.installed_instant_app && facts.installed_uid.is_none() {
        return Err(format!(
            "Package {package_name:?} marked installed instant without an installed UID"
        ));
    }
    if let Some(uid) = facts.installed_uid {
        if uid / PER_USER_RANGE != user_id {
            return Err(format!(
                "Package {package_name:?} UID {uid} does not belong to resolved user {user_id}"
            ));
        }
        i32::try_from(uid)
            .map_err(|_| format!("Package {package_name:?} UID {uid} exceeds Android int"))?;
    }
    Ok(())
}

fn validate_and_convert_allow_list(app_ids: Vec<u32>) -> Result<BroadcastAllowList, String> {
    let mut previous = None;
    let mut result = Vec::with_capacity(app_ids.len());
    for app_id in app_ids {
        if !(FIRST_APPLICATION_UID..PER_USER_RANGE).contains(&app_id) {
            return Err(format!(
                "Package visibility projection contains invalid appId {app_id}"
            ));
        }
        if previous.map_or(false, |previous| previous >= app_id) {
            return Err("Package visibility projection is not strictly sorted".to_owned());
        }
        previous = Some(app_id);
        result.push(i32::try_from(app_id).expect("validated appId exceeds Android int"));
    }
    Ok(result)
}

fn is_isolated_uid(uid: u32) -> bool {
    (FIRST_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&(uid % PER_USER_RANGE))
}

fn permission_denial(pid: i32, package_name: &str) -> String {
    format!(
        "PID {pid} does not have permission {CLEAR_APP_USER_DATA} to clear data of package {package_name}"
    )
}

fn notify_observer(
    observer: &Option<Arc<dyn ClearApplicationUserDataObserver>>,
    package_name: &str,
    succeeded: bool,
) {
    if let Some(observer) = observer {
        if let Err(error) = observer.on_remove_completed(package_name, succeeded) {
            // IPackageDataObserver is oneway; receiver death does not alter clear-data outcome.
            log::info!("ActivityManager: clear-data observer no longer exists: {error}");
        }
    }
}

/// Narrow owner-specific extras codec consumed only by Native receivers of the two actions.
pub fn encode_clear_data_broadcast_payload(
    action: &str,
    uid: i32,
    user_id: u32,
    instant_package_name: Option<&str>,
) -> Result<Vec<u8>, String> {
    let kind = match action {
        ACTION_PACKAGE_RESTARTED => PAYLOAD_RESTARTED,
        ACTION_PACKAGE_DATA_CLEARED => PAYLOAD_DATA_CLEARED,
        _ => return Err(format!("unsupported clear-data payload action {action:?}")),
    };
    if kind == PAYLOAD_RESTARTED && instant_package_name.is_some() {
        return Err("PACKAGE_RESTARTED may not carry EXTRA_PACKAGE_NAME".to_owned());
    }
    let user_id = i32::try_from(user_id)
        .map_err(|_| format!("Android user {user_id} exceeds the signed range"))?;
    let name = instant_package_name.unwrap_or_default().as_bytes();
    let name_len = u32::try_from(name.len())
        .map_err(|_| "instant package name exceeds payload length".to_owned())?;
    let mut payload = Vec::with_capacity(18 + name.len());
    payload.extend_from_slice(PAYLOAD_MAGIC);
    payload.push(kind);
    payload.push(if instant_package_name.is_some() {
        PAYLOAD_HAS_PACKAGE_NAME
    } else {
        0
    });
    payload.extend_from_slice(&uid.to_le_bytes());
    payload.extend_from_slice(&user_id.to_le_bytes());
    payload.extend_from_slice(&name_len.to_le_bytes());
    payload.extend_from_slice(name);
    Ok(payload)
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Decoded owner-specific extras for a clear-data completion broadcast.
pub struct ClearDataBroadcastPayload {
    /// `Intent.EXTRA_UID`, including `INVALID_UID` when only instant-app metadata existed.
    pub uid: i32,
    /// Resolved concrete Android user carried by the broadcast.
    pub user_id: u32,
    /// `Intent.EXTRA_PACKAGE_NAME`, present only for an instant app's data-cleared broadcast.
    pub instant_package_name: Option<String>,
}

/// Decodes and validates the Native clear-data extras for the specified API-34 action.
pub fn decode_clear_data_broadcast_payload(
    action: &str,
    payload: &[u8],
) -> Result<ClearDataBroadcastPayload, String> {
    if payload.len() < 18 || &payload[..4] != PAYLOAD_MAGIC {
        return Err("invalid clear-data broadcast payload header".to_owned());
    }
    let expected_kind = match action {
        ACTION_PACKAGE_RESTARTED => PAYLOAD_RESTARTED,
        ACTION_PACKAGE_DATA_CLEARED => PAYLOAD_DATA_CLEARED,
        _ => return Err(format!("unsupported clear-data payload action {action:?}")),
    };
    if payload[4] != expected_kind || payload[5] & !PAYLOAD_HAS_PACKAGE_NAME != 0 {
        return Err("clear-data payload action/flags mismatch".to_owned());
    }
    let uid = i32::from_le_bytes(payload[6..10].try_into().expect("fixed UID width"));
    let user_id = i32::from_le_bytes(payload[10..14].try_into().expect("fixed user width"));
    let user_id = u32::try_from(user_id)
        .map_err(|_| "clear-data payload contains negative user".to_owned())?;
    let name_len = u32::from_le_bytes(payload[14..18].try_into().expect("fixed length width"));
    let name_len = usize::try_from(name_len)
        .map_err(|_| "clear-data payload name length exceeds address space".to_owned())?;
    if payload.len() != 18usize.saturating_add(name_len) {
        return Err("clear-data payload has invalid name length".to_owned());
    }
    let has_name = payload[5] & PAYLOAD_HAS_PACKAGE_NAME != 0;
    if has_name != (name_len != 0) || (expected_kind == PAYLOAD_RESTARTED && has_name) {
        return Err("clear-data payload has invalid EXTRA_PACKAGE_NAME shape".to_owned());
    }
    let instant_package_name = if has_name {
        Some(
            std::str::from_utf8(&payload[18..])
                .map_err(|_| "clear-data package name is not UTF-8".to_owned())?
                .to_owned(),
        )
    } else {
        None
    };
    Ok(ClearDataBroadcastPayload {
        uid,
        user_id,
        instant_package_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CompletionPackageSource {
        visibility_reads: AtomicUsize,
    }

    impl ClearApplicationUserDataPackageSource for CompletionPackageSource {
        fn resolve_clear_data_facts(
            &self,
            _package_name: &str,
            _user_id: u32,
        ) -> Result<ClearApplicationUserDataPackageFacts, String> {
            Err("unused test method".to_owned())
        }

        fn clear_application_user_data(
            &self,
            _package_name: &str,
            _user_id: u32,
            _completion: Arc<dyn PackageClearDataCompletion>,
        ) -> Result<(), String> {
            Err("unused test method".to_owned())
        }

        fn visibility_allow_list(
            &self,
            _package_name: &str,
            _user_id: u32,
        ) -> Result<Option<Vec<u32>>, String> {
            let read = self.visibility_reads.fetch_add(1, Ordering::SeqCst);
            Ok(Some(vec![10_001 + read as u32]))
        }
    }

    #[derive(Default)]
    struct CompletionBroadcastSource {
        sends: Mutex<Vec<(String, i32, Option<BroadcastAllowList>)>>,
    }

    impl ClearDataBroadcastSource for CompletionBroadcastSource {
        fn processes_ready(&self) -> bool {
            true
        }

        fn send(
            &self,
            request: BroadcastRequest,
            allow_list: Option<BroadcastAllowList>,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.sends).push((
                request.intent.action.unwrap_or_default(),
                request.user_id,
                allow_list,
            ));
            Ok(())
        }
    }

    #[derive(Default)]
    struct CompletionObserver {
        results: Mutex<Vec<(String, bool)>>,
    }

    #[derive(Default)]
    struct CompletionTaskEffects {
        cleared: Mutex<Vec<(String, u32)>>,
    }

    impl ClearApplicationUserDataTaskEffects for CompletionTaskEffects {
        fn remove_recent_tasks(&self, _package_name: &str, _user_id: u32) -> Result<(), String> {
            Err("unused test method".to_owned())
        }

        fn on_package_data_cleared(&self, package_name: &str, user_id: u32) -> Result<(), String> {
            lock_unpoisoned(&self.cleared).push((package_name.to_owned(), user_id));
            Ok(())
        }
    }

    impl ClearApplicationUserDataObserver for CompletionObserver {
        fn on_remove_completed(&self, package_name: &str, succeeded: bool) -> Result<(), String> {
            lock_unpoisoned(&self.results).push((package_name.to_owned(), succeeded));
            Ok(())
        }
    }

    #[test]
    fn payload_preserves_resolved_user_uid_and_instant_package_shape() {
        let payload = encode_clear_data_broadcast_payload(
            ACTION_PACKAGE_DATA_CLEARED,
            1_010_042,
            10,
            Some("com.example.instant"),
        )
        .unwrap();
        assert_eq!(
            decode_clear_data_broadcast_payload(ACTION_PACKAGE_DATA_CLEARED, &payload).unwrap(),
            ClearDataBroadcastPayload {
                uid: 1_010_042,
                user_id: 10,
                instant_package_name: Some("com.example.instant".to_owned()),
            }
        );
        assert!(decode_clear_data_broadcast_payload(ACTION_PACKAGE_RESTARTED, &payload).is_err());
    }

    #[test]
    fn package_uid_must_belong_to_resolved_user() {
        let facts = ClearApplicationUserDataPackageFacts {
            installed_uid: Some(10_042),
            installed_instant_app: false,
            has_instant_app_metadata: false,
            data_protected: false,
        };
        assert!(validate_package_facts("com.example", 10, &facts).is_err());
    }

    #[test]
    fn visibility_projection_must_be_sorted_application_app_ids() {
        assert_eq!(
            validate_and_convert_allow_list(vec![10_001, 10_004]).unwrap(),
            vec![10_001, 10_004]
        );
        assert!(validate_and_convert_allow_list(vec![10_004, 10_001]).is_err());
        assert!(validate_and_convert_allow_list(vec![1_000]).is_err());
    }

    #[test]
    fn completion_waits_for_both_package_and_external_owner_effects() {
        let mut state = CompletionState::default();
        state.package_result = Some(("com.example".to_owned(), true));
        assert!(take_ready_completion(&mut state).is_none());
        state.owner_effects = Some(Ok(()));
        assert_eq!(
            take_ready_completion(&mut state),
            Some(("com.example".to_owned(), true, Ok(())))
        );
        assert!(take_ready_completion(&mut state).is_none());
    }

    #[test]
    fn successful_completion_reads_live_visibility_for_each_broadcast_then_observes() {
        let package = Arc::new(CompletionPackageSource {
            visibility_reads: AtomicUsize::new(0),
        });
        let broadcasts = Arc::new(CompletionBroadcastSource::default());
        let observer = Arc::new(CompletionObserver::default());
        let tasks = Arc::new(CompletionTaskEffects::default());
        let completion = ClearDataCompletion {
            operation: ClearDataOperation {
                package_name: "com.example".to_owned(),
                package_uid: Some(1_010_042),
                user_id: 10,
                instant_app: false,
                observer: Some(observer.clone()),
            },
            package: package.clone(),
            tasks: tasks.clone(),
            broadcasts: broadcasts.clone(),
            state: Mutex::new(CompletionState::default()),
        };

        completion.on_remove_completed("com.example", true).unwrap();
        assert!(lock_unpoisoned(&observer.results).is_empty());
        completion.owner_effects_finished(Ok(()));

        assert_eq!(package.visibility_reads.load(Ordering::SeqCst), 2);
        assert_eq!(
            *lock_unpoisoned(&tasks.cleared),
            vec![("com.example".to_owned(), 10)]
        );
        assert_eq!(
            *lock_unpoisoned(&broadcasts.sends),
            vec![
                (ACTION_PACKAGE_RESTARTED.to_owned(), 10, Some(vec![10_001]),),
                (
                    ACTION_PACKAGE_DATA_CLEARED.to_owned(),
                    10,
                    Some(vec![10_002]),
                ),
            ]
        );
        assert_eq!(
            *lock_unpoisoned(&observer.results),
            vec![("com.example".to_owned(), true)]
        );
        assert!(completion.on_remove_completed("com.example", true).is_err());
    }

    #[test]
    fn owner_effect_failure_still_finishes_force_stop_but_reports_false() {
        let package = Arc::new(CompletionPackageSource {
            visibility_reads: AtomicUsize::new(0),
        });
        let broadcasts = Arc::new(CompletionBroadcastSource::default());
        let observer = Arc::new(CompletionObserver::default());
        let tasks = Arc::new(CompletionTaskEffects::default());
        let completion = ClearDataCompletion {
            operation: ClearDataOperation {
                package_name: "com.example".to_owned(),
                package_uid: Some(1_010_042),
                user_id: 10,
                instant_app: false,
                observer: Some(observer.clone()),
            },
            package: package.clone(),
            tasks: tasks.clone(),
            broadcasts: broadcasts.clone(),
            state: Mutex::new(CompletionState::default()),
        };

        completion.owner_effects_finished(Err("alarm owner failed".to_owned()));
        completion.on_remove_completed("com.example", true).unwrap();

        assert_eq!(package.visibility_reads.load(Ordering::SeqCst), 1);
        assert_eq!(lock_unpoisoned(&broadcasts.sends).len(), 1);
        assert!(lock_unpoisoned(&tasks.cleared).is_empty());
        assert_eq!(
            *lock_unpoisoned(&observer.results),
            vec![("com.example".to_owned(), false)]
        );
    }
}
