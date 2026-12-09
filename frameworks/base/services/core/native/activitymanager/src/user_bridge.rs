// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-local UserManagerService bridge into ActivityManager's real owners.
//!
//! User is constructed from its prepared registry before AMS can finish construction.  This
//! bridge is therefore created early and attached exactly once after UserController,
//! BroadcastQueue and the lifecycle coordinator exist.  It owns no state machine, thread, queue,
//! or fallback authority.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
use super::background_start::BackgroundStartPrivileges;
use super::broadcast::{
    BroadcastDelivery, BroadcastDeliveryGroupPolicy, BroadcastLocalResultReceiver,
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
    FLAG_RECEIVER_FOREGROUND, FLAG_RECEIVER_INCLUDE_BACKGROUND, FLAG_RECEIVER_NO_ABORT,
    FLAG_RECEIVER_OFFLOAD, FLAG_RECEIVER_REGISTERED_ONLY,
    FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT, FLAG_RECEIVER_BOOT_UPGRADE, USER_ALL,
};
use super::lifecycle::ActivityManagerLifecycleAuthority;
use super::user_controller::{
    UserControllerAuthority, UserControllerLifecycleEffects, UserControllerStopStageCompletion,
};
use crate::native_activity_manager_user_broadcast_payload::{
    encode_user_lifecycle_broadcast_extras, ACTION_LOCKED_BOOT_COMPLETED,
    ACTION_PROFILE_INACCESSIBLE, ACTION_SHUTDOWN, ACTION_USER_STARTED, ACTION_USER_STARTING,
    ACTION_USER_STOPPED, ACTION_USER_STOPPING, ACTION_USER_UNLOCKED,
    ACTION_USER_BACKGROUND, ACTION_USER_FOREGROUND, ACTION_USER_SWITCHED,
};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_user_broadcast_payload::{
    decode_user_broadcast_extras, encode_airplane_mode_changed_extras,
    encode_user_broadcast_extras, UserBroadcastExtras,
    ACTION_AIRPLANE_MODE_CHANGED, ACTION_MANAGED_PROFILE_REMOVED, ACTION_PROFILE_ADDED,
    ACTION_PROFILE_REMOVED, ACTION_USER_ADDED, ACTION_USER_INFO_CHANGED, ACTION_USER_REMOVED,
    ACTION_USER_RESTRICTIONS_CHANGED,
};
use crate::native_user_client::{
    UserActivityManagerEffects, UserBroadcastEffects, UserLifecycleRecord,
    UserRemovedBroadcastCompletion, UserStopCallback, UserStopResult,
};
use std::sync::{Arc, Mutex, MutexGuard};

const MANAGE_USERS: &str = "android.permission.MANAGE_USERS";
const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const USER_TYPE_PROFILE_MANAGED: &str = "android.os.usertype.profile.MANAGED";
const RECEIVE_BOOT_COMPLETED: &str = "android.permission.RECEIVE_BOOT_COMPLETED";
const REASON_LOCKED_BOOT_COMPLETED: i32 = 202;
const REASON_PRE_BOOT_COMPLETED: i32 = 201;
const REASON_BOOT_COMPLETED: i32 = 200;
const FLAG_DEBUG_TRIAGED_MISSING: u32 = 0x0000_0100;
const DEFAULT_BOOT_ALLOWLIST_DURATION_MILLIS: i64 = 10_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone)]
struct UserActivityManagerEndpoints {
    users: Arc<UserControllerAuthority>,
    broadcasts: BroadcastQueueAuthority,
    lifecycle: ActivityManagerLifecycleAuthority,
}

/// DPM-owned filtered manifest route for the legacy managed-profile removal broadcast.
///
/// The implementation lives in DevicePolicy, because its cross-profile package/permission and
/// device-policy-management role filtering is DPM state.  User retains ownership of the action
/// and extras bytes supplied here.
pub trait UserManagedProfileManifestEffects: Send + Sync + 'static {
    fn broadcast_managed_profile_removed_to_manifest_receivers(
        &self,
        parent_user_id: i32,
        removed_user_id: i32,
        owner_payload: &[u8],
    ) -> Result<(), String>;
}

/// Original AMS persistent-process and ContentProvider effects reached by UserController.
/// This holds no copy of either owner's state; the AMS component owner attaches one route.
pub trait UserControllerPersistentEffects: Send + Sync + 'static {
    fn start_persistent_apps(&self, match_flags: u32) -> Result<(), CallbackFailure>;
    fn install_encryption_unaware_providers(&self, user_id: i32)
        -> Result<(), CallbackFailure>;
}

/// PackageManager's live queryBroadcastReceiversAsUser(MATCH_SYSTEM_ONLY) projection.
pub trait UserControllerPreBootPackageSource: Send + Sync + 'static {
    fn query_pre_boot_receivers(&self, user_id: u32)
        -> Result<Vec<ComponentName>, CallbackFailure>;
}

/// PreBootBroadcaster's existing android.ui Handler calls into NotificationManager here.
/// The owner must construct the real notification and cancel the same tag/id/user identity.
pub trait PreBootProgressEffects: Send + Sync + 'static {
    fn show(&self, user_id: i32, max: usize, index: usize) -> Result<(), CallbackFailure>;
    fn hide(&self, user_id: i32) -> Result<(), CallbackFailure>;
}

/// Early cycle-breaking handle supplied to UserManagerService and attached to AMS once.
pub struct NativeUserActivityManagerBridge {
    endpoints: Mutex<Option<UserActivityManagerEndpoints>>,
    device_policy: Mutex<Option<Arc<dyn UserManagedProfileManifestEffects>>>,
    persistent_effects: Mutex<Option<Arc<dyn UserControllerPersistentEffects>>>,
    pre_boot_package: Mutex<Option<Arc<dyn UserControllerPreBootPackageSource>>>,
    pre_boot_progress: Mutex<Option<Arc<dyn PreBootProgressEffects>>>,
}

impl NativeUserActivityManagerBridge {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            endpoints: Mutex::new(None),
            device_policy: Mutex::new(None),
            persistent_effects: Mutex::new(None),
            pre_boot_package: Mutex::new(None),
            pre_boot_progress: Mutex::new(None),
        })
    }

    pub fn attach_activity_manager(
        self: &Arc<Self>,
        users: Arc<UserControllerAuthority>,
        broadcasts: BroadcastQueueAuthority,
        lifecycle: ActivityManagerLifecycleAuthority,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.endpoints);
        if slot.is_some() {
            return Err("User ActivityManager bridge is already attached".to_owned());
        }
        let lifecycle_effects: Arc<dyn UserControllerLifecycleEffects> = self.clone();
        users.attach_lifecycle_effects(Arc::downgrade(&lifecycle_effects))?;
        *slot = Some(UserActivityManagerEndpoints {
            users,
            broadcasts,
            lifecycle,
        });
        Ok(())
    }

    pub fn attach_device_policy(
        &self,
        device_policy: Arc<dyn UserManagedProfileManifestEffects>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.device_policy);
        if slot.is_some() {
            return Err("User managed-profile DevicePolicy route is already attached".to_owned());
        }
        *slot = Some(device_policy);
        Ok(())
    }

    /// Attach the same AMS process/provider owners after they have been constructed.
    pub fn attach_persistent_effects(
        &self,
        effects: Arc<dyn UserControllerPersistentEffects>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.persistent_effects);
        if slot.is_some() {
            return Err("UserController persistent effects are already attached".to_owned());
        }
        *slot = Some(effects);
        Ok(())
    }

    pub fn attach_pre_boot_package(&self, package: Arc<dyn UserControllerPreBootPackageSource>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.pre_boot_package);
        if slot.is_some() { return Err("UserController PRE_BOOT Package source is already attached".to_owned()); }
        *slot = Some(package);
        Ok(())
    }

    pub fn attach_pre_boot_progress(&self, progress: Arc<dyn PreBootProgressEffects>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.pre_boot_progress);
        if slot.is_some() { return Err("UserController PRE_BOOT Notification effect is already attached".to_owned()); }
        *slot = Some(progress);
        Ok(())
    }

    fn pre_boot_package(&self) -> Result<Arc<dyn UserControllerPreBootPackageSource>, CallbackFailure> {
        lock_unpoisoned(&self.pre_boot_package).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
                "UserController PRE_BOOT Package source is not attached")))
    }

    fn pre_boot_progress(&self) -> Result<Arc<dyn PreBootProgressEffects>, CallbackFailure> {
        lock_unpoisoned(&self.pre_boot_progress).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
                "UserController PRE_BOOT Notification effect is not attached")))
    }

    fn persistent_effects(&self) -> Result<Arc<dyn UserControllerPersistentEffects>, CallbackFailure> {
        lock_unpoisoned(&self.persistent_effects).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
                "UserController persistent/provider effects are not attached")))
    }

    fn endpoints(&self) -> Result<UserActivityManagerEndpoints, String> {
        lock_unpoisoned(&self.endpoints)
            .clone()
            .ok_or_else(|| "ActivityManager owners are not attached to User".to_owned())
    }

    fn send(
        &self,
        action: &str,
        subject_user_id: i32,
        target_user_id: i32,
        flags: u32,
        required_permissions: Vec<String>,
        delivery_group_policy: BroadcastDeliveryGroupPolicy,
    ) -> Result<(), String> {
        let payload = encode_user_broadcast_extras(action, subject_user_id)?;
        let extras = decode_user_broadcast_extras(action, &payload)?;
        self.endpoints()?
            .broadcasts
            .send_broadcast_from_system_server(user_broadcast_request(
                action,
                payload,
                extras,
                target_user_id,
                flags,
                required_permissions,
                false,
                delivery_group_policy,
            ))
            .map(|_| ())
            .map_err(|error| format!("User broadcast {action:?} enqueue failed: {error}"))
    }

    fn send_profile(
        &self,
        action: &str,
        parent_user_id: i32,
        profile_user_id: i32,
    ) -> Result<(), String> {
        self.send(
            action,
            profile_user_id,
            parent_user_id,
            FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND,
            Vec::new(),
            BroadcastDeliveryGroupPolicy::All,
        )
    }
}

impl UserActivityManagerEffects for NativeUserActivityManagerBridge {
    fn current_and_target_user_ids(&self) -> Result<(i32, i32), String> {
        Ok(self.endpoints()?.users.current_and_target_user_ids())
    }

    fn stop_user(
        &self,
        user_id: i32,
        force: bool,
        callback: Arc<dyn UserStopCallback>,
    ) -> Result<UserStopResult, String> {
        self.endpoints()?.users.stop_user(user_id, force, callback)
    }

    fn start_pre_created_user(&self, user_id: i32) -> Result<(), String> {
        self.endpoints()?.users.start_pre_created_user(user_id)
    }

    fn running_user_ids(&self) -> Result<Vec<i32>, String> {
        self.endpoints()?
            .users
            .started_user_ids()
            .into_iter()
            .map(|user_id| {
                i32::try_from(user_id)
                    .map_err(|_| format!("running Android user {user_id} exceeds signed range"))
            })
            .collect()
    }

    fn current_user_id(&self) -> Result<i32, String> {
        i32::try_from(self.endpoints()?.users.current_user_id())
            .map_err(|_| "ActivityManager current user exceeds the signed range".to_owned())
    }

    fn stop_user_without_callback(
        &self,
        user_id: i32,
        force: bool,
    ) -> Result<UserStopResult, String> {
        self.endpoints()?
            .users
            .stop_user_without_callback(user_id, force)
    }

    fn on_user_removed(&self, user_id: i32) -> Result<(), String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("cannot remove negative Android user {user_id}"))?;
        self.endpoints()?
            .lifecycle
            .on_user_removed(user_id)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

impl UserBroadcastEffects for NativeUserActivityManagerBridge {
    fn broadcast_user_added(&self, user: &UserLifecycleRecord) -> Result<(), String> {
        self.send(
            ACTION_USER_ADDED,
            user.id,
            USER_ALL,
            FLAG_RECEIVER_INCLUDE_BACKGROUND | FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT,
            vec![MANAGE_USERS.to_owned()],
            BroadcastDeliveryGroupPolicy::All,
        )?;
        if user.is_profile() {
            self.send_profile(ACTION_PROFILE_ADDED, user.profile_group_id, user.id)?;
        }
        Ok(())
    }

    fn broadcast_profile_removed(
        &self,
        parent_id: i32,
        profile_id: i32,
        user_type: &str,
    ) -> Result<(), String> {
        if user_type == USER_TYPE_PROFILE_MANAGED {
            let payload = encode_user_broadcast_extras(ACTION_MANAGED_PROFILE_REMOVED, profile_id)?;
            let device_policy = lock_unpoisoned(&self.device_policy)
                .clone()
                .ok_or_else(|| {
                    "DevicePolicy managed-profile manifest route is not attached".to_owned()
                })?;
            device_policy.broadcast_managed_profile_removed_to_manifest_receivers(
                parent_id, profile_id, &payload,
            )?;
            self.send_profile(ACTION_MANAGED_PROFILE_REMOVED, parent_id, profile_id)?;
        }
        self.send_profile(ACTION_PROFILE_REMOVED, parent_id, profile_id)
    }

    fn broadcast_user_info_changed(&self, user_id: i32) -> Result<(), String> {
        self.send(
            ACTION_USER_INFO_CHANGED,
            user_id,
            USER_ALL,
            FLAG_RECEIVER_REGISTERED_ONLY,
            Vec::new(),
            BroadcastDeliveryGroupPolicy::All,
        )
    }

    fn broadcast_profile_added(&self, parent_id: i32, profile_id: i32) -> Result<(), String> {
        self.send_profile(ACTION_PROFILE_ADDED, parent_id, profile_id)
    }

    fn broadcast_user_removed(
        &self,
        user_id: i32,
        completion: Arc<dyn UserRemovedBroadcastCompletion>,
    ) -> Result<(), String> {
        let endpoints = self.endpoints()?;
        let payload = encode_user_broadcast_extras(ACTION_USER_REMOVED, user_id)?;
        let extras = decode_user_broadcast_extras(ACTION_USER_REMOVED, &payload)?;
        let callback: Arc<dyn BroadcastLocalResultReceiver> =
            Arc::new(UserRemovedResultReceiver { completion });
        endpoints
            .broadcasts
            .send_broadcast_from_system_server_with_callback(
                user_broadcast_request(
                    ACTION_USER_REMOVED,
                    payload,
                    extras,
                    USER_ALL,
                    FLAG_RECEIVER_INCLUDE_BACKGROUND,
                    vec![MANAGE_USERS.to_owned()],
                    // API-34's default modern queue uses an unordered result-to record: target
                    // processes may run in parallel, while the result callback remains a barrier
                    // after every delivery is terminal.
                    false,
                    BroadcastDeliveryGroupPolicy::All,
                ),
                callback,
            )
            .map(|_| ())
            .map_err(|error| format!("USER_REMOVED enqueue failed: {error}"))
    }

    fn broadcast_user_restrictions_changed(&self, user_id: i32) -> Result<(), String> {
        self.send(
            ACTION_USER_RESTRICTIONS_CHANGED,
            user_id,
            user_id,
            FLAG_RECEIVER_REGISTERED_ONLY,
            Vec::new(),
            BroadcastDeliveryGroupPolicy::MostRecent,
        )
    }

    fn broadcast_airplane_mode_changed(&self, enabled: bool) -> Result<(), String> {
        self.endpoints()?
            .broadcasts
            .send_broadcast_from_system_server(user_broadcast_request(
                ACTION_AIRPLANE_MODE_CHANGED,
                encode_airplane_mode_changed_extras(enabled)?,
                None,
                USER_ALL,
                0,
                Vec::new(),
                false,
                BroadcastDeliveryGroupPolicy::All,
            ))
            .map(|_| ())
            .map_err(|error| format!("AIRPLANE_MODE_CHANGED enqueue failed: {error}"))
    }
}

// Keep an actual broadcast exception/its root; native validation or publication failures
// stay Native errors, never a fabricated Android RuntimeException based on their text.
fn user_broadcast_native_failure(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn user_broadcast_failure(error: super::broadcast::BroadcastError) -> CallbackFailure {
    match error {
        super::broadcast::BroadcastError::Original(status) => {
            match native_framework::native_binder_death::proxy::uncaught_exception(&status) {
                // This is the existing Binder producer's owned Throwable, not a Status guess.
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => CallbackFailure::new(status),
            }
        }
        native => CallbackFailure::new(native),
    }
}

impl UserControllerLifecycleEffects for NativeUserActivityManagerBridge {
    fn broadcast_user_switch(&self, action: &str, profile_user_id: i32, target_user_id: i32,
        calling_uid: u32, calling_pid: i32) -> Result<(), CallbackFailure> {
        if !matches!(action, ACTION_USER_BACKGROUND | ACTION_USER_FOREGROUND | ACTION_USER_SWITCHED) {
            return Err(user_broadcast_native_failure(format!(
                "invalid UserController switch action {action}")));
        }
        let payload = encode_user_lifecycle_broadcast_extras(action, profile_user_id)
            .map_err(user_broadcast_native_failure)?;
        let mut request = user_broadcast_request(action, payload, None, target_user_id,
            FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND,
            if action == ACTION_USER_SWITCHED { vec![MANAGE_USERS.to_owned()] }
                else { Vec::new() }, false, BroadcastDeliveryGroupPolicy::All);
        request.intent.extra_user_handle = Some(profile_user_id);
        request.intent.extra_user = Some(Some(profile_user_id));
        self.endpoints().map_err(user_broadcast_native_failure)?
            .broadcasts.send_broadcast_from_user_controller(request,
                (calling_pid, calling_uid), None).map(|_| ()).map_err(user_broadcast_failure)
    }
    fn broadcast_user_started(&self, user_id: i32, calling_uid: u32, calling_pid: i32)
        -> Result<(), CallbackFailure> {
        let payload = encode_user_lifecycle_broadcast_extras(ACTION_USER_STARTED, user_id)
            .map_err(user_broadcast_native_failure)?;
        log_user_broadcast(user_id, ACTION_USER_STARTED);
        let mut request = user_broadcast_request(ACTION_USER_STARTED, payload, None, user_id,
            FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND, Vec::new(), false,
            BroadcastDeliveryGroupPolicy::All);
        request.intent.extra_user_handle = Some(user_id);
        self.endpoints().map_err(user_broadcast_native_failure)?.broadcasts.send_broadcast_from_user_controller(
            request,
            (calling_pid, calling_uid), None,
        ).map(|_| ()).map_err(user_broadcast_failure)
    }

    fn broadcast_user_starting(&self, user_id: i32, calling_uid: u32, calling_pid: i32)
        -> Result<(), CallbackFailure> {
        let payload = encode_user_lifecycle_broadcast_extras(ACTION_USER_STARTING, user_id)
            .map_err(user_broadcast_native_failure)?;
        log_user_broadcast(user_id, ACTION_USER_STARTING);
        self.endpoints().map_err(user_broadcast_native_failure)?.broadcasts.send_broadcast_from_user_controller(
            user_broadcast_request(ACTION_USER_STARTING, payload, None, USER_ALL,
                FLAG_RECEIVER_REGISTERED_ONLY, vec![INTERACT_ACROSS_USERS.to_owned()], true,
                BroadcastDeliveryGroupPolicy::All),
            (calling_pid, calling_uid), Some(Arc::new(UserStartingResultReceiver)),
        ).map(|_| ()).map_err(user_broadcast_failure)
    }

    fn broadcast_locked_boot_completed(&self, user_id: i32,
        result_to: Arc<dyn BroadcastLocalResultReceiver>) -> Result<(), CallbackFailure> {
        let payload = encode_user_lifecycle_broadcast_extras(ACTION_LOCKED_BOOT_COMPLETED, user_id)
            .map_err(user_broadcast_native_failure)?;
        let duration = ActivityManagerInternal::get()
            .map_or(DEFAULT_BOOT_ALLOWLIST_DURATION_MILLIS,
                |service| service.boot_time_temp_allowlist_duration());
        let mut request = user_broadcast_request(ACTION_LOCKED_BOOT_COMPLETED, payload, None,
            user_id, FLAG_RECEIVER_NO_ABORT | FLAG_RECEIVER_OFFLOAD
                | FLAG_RECEIVER_INCLUDE_BACKGROUND,
            vec![RECEIVE_BOOT_COMPLETED.to_owned()], true,
            BroadcastDeliveryGroupPolicy::All);
        request.intent.extra_user_handle = Some(user_id);
        request.options = BroadcastOptions::temporary_app_allowlist(duration, 0,
            REASON_LOCKED_BOOT_COMPLETED, Some(""));
        let caller = BinderTransactionContext::capture();
        self.endpoints().map_err(user_broadcast_native_failure)?
            .broadcasts.send_broadcast_from_user_controller(request,
            (caller.calling_pid(), caller.calling_uid()), Some(result_to))
            .map(|_| ()).map_err(user_broadcast_failure)
    }

    fn broadcast_user_unlocked(&self, user_id: i32) -> Result<(), CallbackFailure> {
        let payload = encode_user_lifecycle_broadcast_extras(ACTION_USER_UNLOCKED, user_id)
            .map_err(user_broadcast_native_failure)?;
        let mut request = user_broadcast_request(ACTION_USER_UNLOCKED, payload, None, user_id,
            FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND,
            Vec::new(), false, BroadcastDeliveryGroupPolicy::All);
        request.intent.extra_user_handle = Some(user_id);
        let caller = BinderTransactionContext::capture();
        self.endpoints().map_err(user_broadcast_native_failure)?
            .broadcasts.send_broadcast_from_user_controller(request,
            (caller.calling_pid(), caller.calling_uid()), None)
            .map(|_| ()).map_err(user_broadcast_failure)
    }

    fn query_pre_boot_receivers(&self, user_id: u32)
        -> Result<Vec<ComponentName>, CallbackFailure> {
        // The Package query performs its own updateFlagsForResolve against UMS.
        // UserController's running-state check remains in PreBootBroadcaster.sendNext.
        self.pre_boot_package()?.query_pre_boot_receivers(user_id)
    }

    fn pre_boot_progress_show(&self, user_id: i32, max: usize, index: usize)
        -> Result<(), CallbackFailure> {
        self.pre_boot_progress()?.show(user_id, max, index)
    }

    fn pre_boot_progress_hide(&self, user_id: i32) -> Result<(), CallbackFailure> {
        self.pre_boot_progress()?.hide(user_id)
    }

    fn broadcast_pre_boot_receiver(&self, user_id: i32, component: ComponentName,
        result_to: Arc<dyn BroadcastLocalResultReceiver>) -> Result<(), CallbackFailure> {
        let duration = ActivityManagerInternal::get()
            .map_or(DEFAULT_BOOT_ALLOWLIST_DURATION_MILLIS,
                |service| service.boot_time_temp_allowlist_duration());
        let mut request = user_broadcast_request("android.intent.action.PRE_BOOT_COMPLETED",
            Vec::new(), None, user_id,
            FLAG_RECEIVER_BOOT_UPGRADE | FLAG_DEBUG_TRIAGED_MISSING,
            Vec::new(), true, BroadcastDeliveryGroupPolicy::All);
        request.intent.component = Some(component);
        request.options = BroadcastOptions::temporary_app_allowlist(duration, 0,
            REASON_PRE_BOOT_COMPLETED, Some(""));
        let caller = BinderTransactionContext::capture();
        self.endpoints().map_err(|error| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotConnected, error)))?.broadcasts
            .send_ordered_pre_boot_broadcast(request,
                (caller.calling_pid(), caller.calling_uid()), result_to)
            .map(|_| ()).map_err(|error| match error {
                super::broadcast::BroadcastError::Original(status) => {
                    match native_framework::native_binder_death::proxy::uncaught_exception(&status) {
                        Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                        None => CallbackFailure::new(status),
                    }
                }
                error => CallbackFailure::new(error),
            })
    }

    fn broadcast_boot_completed(&self, user_id: i32, calling_uid: u32, calling_pid: i32,
        result_to: Arc<dyn BroadcastLocalResultReceiver>) -> Result<(), CallbackFailure> {
        let duration = ActivityManagerInternal::get()
            .map_or(DEFAULT_BOOT_ALLOWLIST_DURATION_MILLIS,
                |service| service.boot_time_temp_allowlist_duration());
        let mut request = user_broadcast_request("android.intent.action.BOOT_COMPLETED",
            Vec::new(), None, user_id,
            FLAG_RECEIVER_NO_ABORT | FLAG_RECEIVER_INCLUDE_BACKGROUND | FLAG_RECEIVER_OFFLOAD,
            vec![RECEIVE_BOOT_COMPLETED.to_owned()], true,
            BroadcastDeliveryGroupPolicy::All);
        request.intent.extra_user_handle = Some(user_id);
        request.options = BroadcastOptions::temporary_app_allowlist(duration, 0,
            REASON_BOOT_COMPLETED, Some(""));
        self.endpoints().map_err(|error| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotConnected, error)))?.broadcasts
            .send_broadcast_from_user_controller(request,
                (calling_pid, calling_uid), Some(result_to))
            .map(|_| ()).map_err(user_broadcast_failure)
    }

    fn start_persistent_apps(&self, match_flags: u32) -> Result<(), CallbackFailure> {
        self.persistent_effects()?.start_persistent_apps(match_flags)
    }

    fn install_encryption_unaware_providers(&self, user_id: i32)
        -> Result<(), CallbackFailure> {
        self.persistent_effects()?.install_encryption_unaware_providers(user_id)
    }

    fn clear_broadcast_queue_for_user(&self, user_id: u32) -> Result<(), String> {
        self.endpoints()?
            .broadcasts
            .clear_broadcast_queue_for_user(user_id)
            .map(|_| ())
    }

    fn broadcast_user_stopping(
        &self,
        user_id: u32,
        completion: Arc<dyn UserControllerStopStageCompletion>,
    ) -> Result<(), String> {
        let user_id = signed_user_id(user_id)?;
        let payload = encode_user_lifecycle_broadcast_extras(ACTION_USER_STOPPING, user_id)?;
        // Complete the Intent payload before Injector's EventLog side effect.
        log_user_broadcast(user_id, ACTION_USER_STOPPING);
        self.send_stop_stage(
            ACTION_USER_STOPPING,
            payload,
            USER_ALL,
            FLAG_RECEIVER_REGISTERED_ONLY,
            vec![INTERACT_ACROSS_USERS.to_owned()],
            completion,
        )
    }

    fn broadcast_user_shutdown(
        &self,
        user_id: u32,
        completion: Arc<dyn UserControllerStopStageCompletion>,
    ) -> Result<(), String> {
        let user_id = signed_user_id(user_id)?;
        let payload = encode_user_lifecycle_broadcast_extras(ACTION_SHUTDOWN, user_id)?;
        log_user_broadcast(user_id, ACTION_SHUTDOWN);
        self.send_stop_stage(
            ACTION_SHUTDOWN,
            payload,
            user_id,
            0,
            Vec::new(),
            completion,
        )
    }

    fn finish_user_stopped(&self, user: &UserLifecycleRecord) -> Result<(), String> {
        let endpoints = self.endpoints()?;
        endpoints
            .lifecycle
            .force_stop_package(None, None, user.id, true, false, false, "finish user")
            .map_err(|error| error.to_string())?;
        if user.pre_created {
            return Ok(());
        }

        let stopped_payload = encode_user_lifecycle_broadcast_extras(ACTION_USER_STOPPED, user.id)?;
        let mut stopped_request = user_broadcast_request(
                ACTION_USER_STOPPED,
                stopped_payload,
                None,
                USER_ALL,
                FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND,
                Vec::new(),
                false,
                BroadcastDeliveryGroupPolicy::All,
            );
        stopped_request.intent.extra_user_handle = Some(user.id);
        endpoints.broadcasts.send_broadcast_from_system_server(stopped_request)
            .map_err(|error| format!("USER_STOPPED enqueue failed: {error}"))?;

        if user.is_profile() && user.profile_group_id >= 0 {
            let profile_payload =
                encode_user_lifecycle_broadcast_extras(ACTION_PROFILE_INACCESSIBLE, user.id)?;
            endpoints
                .broadcasts
                .send_broadcast_from_system_server(user_broadcast_request(
                    ACTION_PROFILE_INACCESSIBLE,
                    profile_payload,
                    None,
                    user.profile_group_id,
                    FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND,
                    Vec::new(),
                    false,
                    BroadcastDeliveryGroupPolicy::All,
                ))
                .map_err(|error| format!("PROFILE_INACCESSIBLE enqueue failed: {error}"))?;
        }
        Ok(())
    }
}

impl NativeUserActivityManagerBridge {
    fn send_stop_stage(
        &self,
        action: &str,
        payload: Vec<u8>,
        target_user_id: i32,
        flags: u32,
        required_permissions: Vec<String>,
        completion: Arc<dyn UserControllerStopStageCompletion>,
    ) -> Result<(), String> {
        let endpoints = self.endpoints()?;
        let callback: Arc<dyn BroadcastLocalResultReceiver> =
            Arc::new(UserControllerStageResultReceiver { completion });
        let transaction = BinderTransactionContext::capture();
        endpoints
            .broadcasts
            .send_broadcast_from_user_controller(
                user_broadcast_request(
                    action,
                    payload,
                    None,
                    target_user_id,
                    flags,
                    required_permissions,
                    true,
                    BroadcastDeliveryGroupPolicy::All,
                ),
                (transaction.calling_pid(), transaction.calling_uid()),
                Some(callback),
            )
            .map(|_| ())
            .map_err(|error| format!("UserController broadcast {action:?} enqueue failed: {error}"))
    }
}

#[cfg(target_os = "android")]
fn log_user_broadcast(user_id: i32, action: &str) {
    extern "C" {
        fn native_activity_manager_log_user_broadcast(user_id: i32, action: *const u8, len: usize);
    }
    // EventLog's write result is ignored by UserController.Injector, including logd failure.
    unsafe { native_activity_manager_log_user_broadcast(user_id, action.as_ptr(), action.len()); }
}

// Original anonymous IIntentReceiver.Stub has an empty body. It still participates in the
// queue's result-target bookkeeping; this is not a replacement for a user-start completion.
struct UserStartingResultReceiver;
impl BroadcastLocalResultReceiver for UserStartingResultReceiver {
    fn perform_receive(&self, _delivery: BroadcastDelivery) -> Result<(), CallbackFailure> { Ok(()) }
}

struct UserControllerStageResultReceiver {
    completion: Arc<dyn UserControllerStopStageCompletion>,
}

impl BroadcastLocalResultReceiver for UserControllerStageResultReceiver {
    fn perform_receive(&self, _delivery: BroadcastDelivery) -> Result<(), CallbackFailure> {
        self.completion.complete();
        Ok(())
    }
}

struct UserRemovedResultReceiver {
    completion: Arc<dyn UserRemovedBroadcastCompletion>,
}

impl BroadcastLocalResultReceiver for UserRemovedResultReceiver {
    fn perform_receive(&self, _delivery: BroadcastDelivery) -> Result<(), CallbackFailure> {
        self.completion.broadcast_finished();
        Ok(())
    }
}

fn signed_user_id(user_id: u32) -> Result<i32, String> {
    i32::try_from(user_id)
        .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))
}

#[allow(clippy::too_many_arguments)]
fn user_broadcast_request(
    action: &str,
    payload: Vec<u8>,
    extras: Option<UserBroadcastExtras>,
    user_id: i32,
    flags: u32,
    required_permissions: Vec<String>,
    ordered: bool,
    delivery_group_policy: BroadcastDeliveryGroupPolicy,
) -> BroadcastRequest {
    BroadcastRequest {
        intent: Intent {
            action: Some(action.to_owned()),
            flags,
            // These are two distinct extras in the original UserManagerService Intent. The
            // owner payload's flags, not the action string or legacy integer, select each one.
            extra_user_handle: extras.and_then(|value|
                value.has_legacy_user_handle_extra.then_some(value.user_id)),
            extra_user: extras.and_then(|value|
                value.has_user_extra.then_some(Some(value.user_id))),
            ..Intent::default()
        },
        payload: BroadcastPayload(payload),
        payload_filter: None,
        resolved_type: None,
        required_permissions,
        excluded_permissions: Vec::new(),
        excluded_packages: Vec::new(),
        app_op: None,
        options: BroadcastOptions {
            delivery_group_policy,
            ..BroadcastOptions::default()
        },
        result_to: None,
        initial_result: BroadcastResult::default(),
        ordered,
        sticky: false,
        user_id,
        timeout_exempt: false,
        share_identity: false,
        background_start_privileges: BackgroundStartPrivileges::None,
    }
}
