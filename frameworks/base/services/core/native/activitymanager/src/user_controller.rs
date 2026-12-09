// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's Android 14 running-user and incoming-user authority.
//!
//! Persistent user/profile facts remain in UserManagerService. ActivityManager owns the current
//! user, the started-user state machine, and the cross-user gate used at component boundaries.
//! This module keeps those facts under one AMS-local lock and calls the narrow User, Permission,
//! D04 Recents, and storage-key projections without copying their owner state.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::broadcast::{BroadcastLocalResultReceiver, BroadcastUserSource};
use super::pending_intent::PendingIntentUserSource;
use super::permission::ActivityManagerPermissionAuthority;
use super::services::ServiceUserSource;
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use crate::native_user_client::{
    UserLifecycleListener, UserLifecycleRecord, UserSnapshotAuthority, UserStopCallback,
    UserStopResult,
};
use native_framework::native_intent::ComponentName;
use crate::native_usage_stats_internal_client::UsageStatsInternal;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

#[path = "user_progress.rs"]
mod user_progress;
use native_framework::native_progress_reporter::{ProgressListener, ProgressReporter};

const PER_USER_RANGE: u32 = 100_000;
const ROOT_UID: u32 = 0;
const SYSTEM_UID: u32 = 1_000;
const SHELL_UID: u32 = 2_000;
const USER_SYSTEM: i32 = 0;
const USER_CURRENT: i32 = -2;
const USER_CURRENT_OR_SELF: i32 = -3;
const USER_NULL: i32 = -10_000;

const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
const INTERACT_ACROSS_PROFILES: &str = "android.permission.INTERACT_ACROSS_PROFILES";
const DISALLOW_DEBUGGING_FEATURES: &str = "no_debugging_features";
use native_framework::native_user_handle::format_uid as format_android_uid;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn boot_failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}

// Direct Handler.post/sendToTarget ignores a false return. It does not catch a Throwable
// raised by a different operation, and is not HandlerExecutor's rejection contract.
pub(crate) fn ignore_closed_handler(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(failure)) => Err(failure),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

fn signed_user_id(user_id: u32) -> Result<i32, CallbackFailure> {
    i32::try_from(user_id).map_err(|_| boot_failure(format!(
        "Android user ID {user_id} exceeds the signed range")))
}

fn headless_mode_failure(error: native_framework::native_user_manager::ModeError) -> CallbackFailure {
    use native_framework::native_user_manager::ModeError;
    let status = match error {
        ModeError::Framework(status) | ModeError::DeadSystem(status)
        | ModeError::RemoteFromSystemServer(status) => status,
    };
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IncomingUserMode {
    NonFull,
    NonFullInProfile,
    FullOnly,
    ProfilesOrNonFull,
}

/// Exact error category produced by the AMS incoming-user authority.
///
/// The type belongs to ActivityManager rather than an individual consumer: callers which need
/// Binder exception fidelity select the category directly instead of inspecting an error string.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActivityManagerIncomingUserError {
    /// The caller lacks the required cross-user authority or is shell-restricted for the user.
    Security(String),
    /// The caller or requested user is not valid for this incoming-user contract.
    IllegalArgument(String),
    /// A required User, Permission, Recents, or across-profile owner is not available.
    Unavailable(String),
}

impl fmt::Display for ActivityManagerIncomingUserError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::Unavailable(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ActivityManagerIncomingUserError {}

/// Zero-state AMS projection used only by AppOps' API-34 `resetAllModes` Binder path.
///
/// This is deliberately not an AppOps dependency and does not accept caller-supplied identity.
/// It captures the live Binder caller at the synchronous handoff, before a consumer clears that
/// identity, then applies the one fixed AOSP parameter tuple: `allowAll=true`,
/// `ALLOW_FULL_ONLY`, operation `resetAllModes`, and a null caller package.
#[derive(Clone)]
pub struct AppOpsResetAllModesIncomingUserProjection {
    users: UserControllerAuthority,
}

impl AppOpsResetAllModesIncomingUserProjection {
    /// Resolves the requested user using the actual current Binder transaction identity.
    pub fn handle_incoming_user(
        &self,
        requested_user_id: i32,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        let transaction = BinderTransactionContext::capture();
        self.users.handle_incoming_user_typed(
            transaction.calling_pid(),
            transaction.calling_uid(),
            requested_user_id,
            true,
            IncomingUserMode::FullOnly,
            "resetAllModes",
            None,
        )
    }

}

/// Zero-state AMS projection for the system-process SettingsProvider V2 dependency table.
///
/// It retains only the existing UserController authority.  Settings supplies the original
/// ContentProvider Binder PID/UID to `handle_incoming_user`; the raw Settings shell's
/// `current_user_id` callback remains synchronous on its Binder thread and captures that live
/// transaction identity.  This projection never clears identity, posts work, or copies user
/// state.
#[derive(Clone)]
pub struct SettingsProviderActivityManagerProjection {
    users: UserControllerAuthority,
}

impl SettingsProviderActivityManagerProjection {
    /// Applies the exact API-34 SettingsProvider `ActivityManager.handleIncomingUser` tuple.
    pub fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        self.users.handle_incoming_user_typed(
            calling_pid,
            calling_uid,
            requested_user_id,
            false,
            IncomingUserMode::FullOnly,
            "get/set setting for user",
            None,
        )
    }

    /// Mirrors the checked current-user query used by the raw `settings` Binder shell.
    ///
    /// A pending switch returns the target user, matching API-34 `getCurrentUser()` /
    /// `getCurrentUserIdChecked()`.  The permission check consumes the still-live original Binder
    /// transaction identity and does not manufacture a system-server caller.
    pub fn current_user_id(&self) -> Result<i32, ActivityManagerIncomingUserError> {
        let transaction = BinderTransactionContext::capture();
        self.users
            .current_or_target_user_id_checked(transaction.calling_pid(), transaction.calling_uid())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum UserLifecycleState {
    Booting = 0,
    RunningLocked = 1,
    RunningUnlocking = 2,
    RunningUnlocked = 3,
    Stopping = 4,
    Shutdown = 5,
}

pub trait UserControllerRecentsSource: Send + Sync + 'static {
    fn is_caller_recents(&self, calling_uid: u32) -> Result<bool, String>;
}

pub trait UserControllerAcrossProfilesSource: Send + Sync + 'static {
    /// PermissionChecker preflight for `INTERACT_ACROSS_PROFILES`, including attribution/AppOps.
    fn can_interact_across_profiles(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<bool, String>;
}

pub trait UserControllerKeyStateSource: Send + Sync + 'static {
    /// StorageManager's live mLocalUnlockedUsers query, without losing its owner failure.
    fn is_user_key_unlocked(&self, user_id: u32) -> Result<bool, CallbackFailure>;
}

/// UserController.Injector's narrow calls to the existing LockSettings, UserManager,
/// SystemServiceManager and ATMS authorities. The implementation is attached by the component
/// owner; none of those services or their state is reconstructed here.
pub trait UserControllerUnlockEffects: Send + Sync + 'static {
    /// Original SystemServiceManager runtime-start fact, not a notification readiness flag.
    fn is_runtime_restarted(&self) -> bool;
    /// Original PackageManager isFirstBoot() || isDeviceUpgrading(), with its short circuit.
    fn is_first_boot_or_upgrade(&self) -> Result<bool, CallbackFailure>;
    /// Original mContext.getString(android_start_title), at setProgress(5)'s argument point.
    fn user_unlock_title(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// UserManagerInternal.getUserJourneyLogger().logUserLifecycleEvent, not an AMS log cache.
    fn log_user_lifecycle_event(&self, user_id: i32, event: i32, state: i32)
        -> Result<(), CallbackFailure>;
    fn unlock_user_key_if_unsecured(&self, user_id: i32) -> Result<(), CallbackFailure>;
    fn on_before_unlock_user(&self, user_id: i32) -> Result<(), CallbackFailure>;
    fn on_user_unlocking(&self, user_id: i32) -> Result<(), CallbackFailure>;
    fn load_user_recents(&self, user_id: i32) -> Result<(), CallbackFailure>;
    fn on_user_unlocked(&self, user_id: i32) -> Result<(), CallbackFailure>;
    /// Original delayed USER_COMPLETED_EVENT_MSG callback, after eligibility filtering.
    fn on_user_completed_event(&self, user_id: i32, flags: u32) -> Result<(), CallbackFailure>;
    /// UserManager's live PackagePartitions fingerprint at the PRE_BOOT decision point.
    fn package_partitions_fingerprint(&self) -> Result<String, CallbackFailure>;
    fn on_user_logged_in(&self, user_id: i32) -> Result<(), CallbackFailure>;
    fn make_initialized(&self, user_id: i32) -> Result<(), CallbackFailure>;
    /// Nullable AppWidgetManagerInternal; when present, posts unlockUser to FgThread.
    fn start_user_widgets(&self, user_id: i32) -> Result<(), CallbackFailure>;
    /// Original conditional FrameworkStatsLog boot elapsed event, using live SSM/Package facts.
    fn report_boot_completed_elapsed_if_needed(&self, user_id: i32)
        -> Result<(), CallbackFailure>;
}

/// UserManagerInternal's synchronous mirror of AMS's committed running-user state.
///
/// UserController remains the lifecycle authority. The User owner stores this narrow projection
/// for direct-boot/package resolution exactly where API 34 calls `setUserState` and
/// `removeUserState`; implementations must not enqueue or cache the handoff.
pub trait UserControllerStateSink: Send + Sync + 'static {
    fn set_user_state(&self, user_id: u32, state: UserLifecycleState) -> Result<(), String>;
    fn remove_user_state(&self, user_id: u32) -> Result<(), String>;
    /// The original STOPPING transition removes the user's mediator display assignment
    /// immediately after mirroring UserManagerInternal.setUserState.
    fn unassign_user_from_display_on_stop(&self, user_id: u32) -> Result<(), String>;
}

struct UserControllerIntegrations {
    recents: Option<Arc<dyn UserControllerRecentsSource>>,
    across_profiles: Option<Arc<dyn UserControllerAcrossProfilesSource>>,
    key_state: Option<Arc<dyn UserControllerKeyStateSource>>,
    unlock_effects: Option<Arc<dyn UserControllerUnlockEffects>>,
    lifecycle_effects: Option<Weak<dyn UserControllerLifecycleEffects>>,
    lifecycle_listener: Option<Arc<dyn UserLifecycleListener>>,
}

/// D03 effects invoked by UserController without retaining a strong reference cycle back through
/// BroadcastQueue/ActiveServices. The ActivityManager component owner retains the implementation;
/// UserController holds only a Weak handle.
pub trait UserControllerLifecycleEffects: Send + Sync + 'static {
    fn broadcast_user_started(&self, user_id: i32, calling_uid: u32, calling_pid: i32)
        -> Result<(), CallbackFailure>;
    fn broadcast_user_starting(&self, user_id: i32, calling_uid: u32, calling_pid: i32)
        -> Result<(), CallbackFailure>;
    /// UserController.Injector's protected, boot-time allowlisted broadcast after RUNNING_LOCKED.
    fn broadcast_locked_boot_completed(&self, user_id: i32,
        result_to: Arc<dyn BroadcastLocalResultReceiver>) -> Result<(), CallbackFailure>;
    /// Registered receivers observe this only after persistent apps/providers are started.
    fn broadcast_user_unlocked(&self, user_id: i32) -> Result<(), CallbackFailure>;
    /// PRE_BOOT_COMPLETED targets come from the live Package snapshot in ResolveInfo order.
    fn query_pre_boot_receivers(&self, user_id: u32)
        -> Result<Vec<ComponentName>, CallbackFailure>;
    /// Called by PreBootBroadcaster's asynchronous Handler on the process-shared UiThread.
    fn pre_boot_progress_show(&self, user_id: i32, max: usize, index: usize)
        -> Result<(), CallbackFailure>;
    fn pre_boot_progress_hide(&self, user_id: i32) -> Result<(), CallbackFailure>;
    /// One explicit receiver and the same result-to callback form the serial barrier.
    fn broadcast_pre_boot_receiver(&self, user_id: i32, component: ComponentName,
        result_to: Arc<dyn BroadcastLocalResultReceiver>) -> Result<(), CallbackFailure>;
    fn broadcast_boot_completed(&self, user_id: i32, calling_uid: u32, calling_pid: i32,
        result_to: Arc<dyn BroadcastLocalResultReceiver>) -> Result<(), CallbackFailure>;
    fn broadcast_user_switch(&self, action: &str, profile_user_id: i32, target_user_id: i32,
        calling_uid: u32, calling_pid: i32) -> Result<(), CallbackFailure>;
    /// AMS.startPersistentApps(MATCH_DIRECT_BOOT_UNAWARE), only for the system user.
    fn start_persistent_apps(&self, match_flags: u32) -> Result<(), CallbackFailure>;
    /// AMS.installEncryptionUnawareProviders, for every actually unlocked user.
    fn install_encryption_unaware_providers(&self, user_id: i32)
        -> Result<(), CallbackFailure>;
    fn clear_broadcast_queue_for_user(&self, user_id: u32) -> Result<(), String>;
    fn broadcast_user_stopping(
        &self,
        user_id: u32,
        completion: Arc<dyn UserControllerStopStageCompletion>,
    ) -> Result<(), String>;
    fn broadcast_user_shutdown(
        &self,
        user_id: u32,
        completion: Arc<dyn UserControllerStopStageCompletion>,
    ) -> Result<(), String>;
    fn finish_user_stopped(&self, user: &UserLifecycleRecord) -> Result<(), String>;
}

pub trait UserControllerStopStageCompletion: Send + Sync + 'static {
    fn complete(&self);
}

struct StopOperation {
    generation: u64,
    pre_created: bool,
    previous_state: UserLifecycleState,
    callbacks: Vec<Arc<dyn UserStopCallback>>,
}

/// A `startUser` request accepted while the prior instance is in `STATE_SHUTDOWN`.
///
/// API 34 retains one entry for every request in `mPendingUserStarts` and replays them in
/// insertion order on the ActivityManager handler after `finishUserStopped`.  Native's current
/// start surface carries the lifecycle state rather than a public Java start-mode integer, so the
/// requested continuation is retained here without introducing a second authority for user
/// start modes.
struct PendingUserStart {
    user_id: u32,
    requested_state: UserLifecycleState,
}

struct UserControllerState {
    initial_config: UserControllerInitialConfig,
    started_users: BTreeMap<u32, UserLifecycleState>,
    /// Native identity of each original UserState object; asynchronous work rejects restarts.
    user_generations: BTreeMap<u32, u64>,
    // UserState.mProviderLastReportedFg follows the original started UserState lifetime.
    // A synchronous CPH callback retains that same map even if reentry removes the user.
    provider_last_reported_fg: BTreeMap<u32, Arc<Mutex<BTreeMap<String, i64>>>>,
    unlock_progress: BTreeMap<u32, Arc<ProgressReporter>>,
    next_user_generation: u64,
    next_stop_generation: u64,
    stop_operations: BTreeMap<u32, StopOperation>,
    pending_user_starts: Vec<PendingUserStart>,
    // UserController.mCurrentProfileIds retains query/append order. Membership
    // and the original RecentTasks read share this one array, not a sorted shadow.
    current_profile_ids: Vec<u32>,
    profile_group_ids: BTreeMap<u32, u32>,
    system_user_started_broadcast_sent: bool,
    system_user_starting_broadcast_sent: bool,
}

/// Original mLock-protected UserController configuration, not a host-selected user policy.
#[derive(Clone, Copy)]
pub struct UserControllerInitialConfig {
    pub user_switch_ui_enabled: bool,
    pub max_running_users: i32,
    pub delay_user_data_locking: bool,
    pub initialized: bool,
}

#[derive(Clone)]
pub struct UserControllerAuthority {
    inner: Arc<UserControllerInner>,
}

struct UserControllerInner {
    // UserController.mLastUserUnlockingUptime is volatile, outside mLock.
    last_user_unlocking_uptime_millis: AtomicU64,
    owner_sources: Mutex<UserControllerOwnerSourcesSlot>,
    permissions: Arc<ActivityManagerPermissionAuthority>,
    // Original volatile fields remain independent of mLock, with one authority.
    current_user_id: AtomicI32,
    target_user_id: AtomicI32,
    // Original volatile mAllowUserUnlocking is not protected by mLock.
    allow_user_unlocking: AtomicBool,
    state_monitor: native_monitor_client::Monitor,
    #[cfg(target_os = "android")]
    user_info_source: Mutex<Option<Arc<dyn UserControllerUserInfoSource>>>,
    state: Mutex<UserControllerState>,
    integrations: Mutex<UserControllerIntegrations>,
    events: TypedHandler<UserControllerEvent>,
    foreground_events: Mutex<Option<TypedHandler<UserControllerEvent>>>,
    user_switch_observers: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    boot_completed: AtomicBool,
    // mCompletedEventTypes has its own monitor, independent of UserController.mLock.
    completed_event_types: Mutex<BTreeMap<u32, u32>>,
}

// Borrowed storage is separate from the original reentrant class monitor.
// New callbacks can release storage while retaining mLock through their RETURN.
struct UserControllerStateGuard<'a> {
    fields: MutexGuard<'a,UserControllerState>,
    _monitor: native_monitor_client::Guard<'a>,
}
impl std::ops::Deref for UserControllerStateGuard<'_> {
    type Target = UserControllerState;
    fn deref(&self) -> &Self::Target { &self.fields }
}
impl std::ops::DerefMut for UserControllerStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.fields }
}
impl UserControllerInner {
    // Only native storage for an already-held UserState's own final fields or
    // its originally unlocked Booting -> RunningLocked state operation.
    fn storage(&self) -> MutexGuard<'_,UserControllerState> { lock_unpoisoned(&self.state) }
    fn state(&self) -> UserControllerStateGuard<'_> {
        let monitor = self.state_monitor.enter();
        UserControllerStateGuard { fields: lock_unpoisoned(&self.state), _monitor: monitor }
    }
}

/// Original Injector.getUserManager().getUserInfo projection. Its implementation
/// borrows the actual UserManagerService owner, not Internal.getUserInfo's map.
#[cfg(target_os = "android")]
pub trait UserControllerUserInfoSource: Send + Sync {
    fn user_info_is_demo(&self, user_id: i32) -> Result<Option<bool>,CallbackFailure>;
}

#[derive(Clone)]
struct UserControllerOwnerSources {
    users: UserSnapshotAuthority,
    user_state_sink: Arc<dyn UserControllerStateSink>,
}

enum UserControllerOwnerSourcesSlot {
    Unattached,
    Attaching,
    Attached(UserControllerOwnerSources),
}

enum UserControllerEvent {
    ReportLockedBootComplete { user_id: u32 },
    BeforeUnlockUser { user_id: u32, generation: u64 },
    UserUnlock { user_id: u32, generation: u64 },
    LoadRecents { user_id: u32 },
    UserUnlockedCompleted { user_id: u32 },
    UserCompletedEvent { user_id: u32 },
    BootCompletedBroadcast { user_id: u32, calling_uid: u32, calling_pid: i32 },
    ScheduleStartProfiles,
    StartProfiles,
    AlreadyStopped {
        user_id: u32,
        callback: Arc<dyn UserStopCallback>,
    },
    BeginStop {
        user_id: u32,
        generation: u64,
    },
    FinishStopping {
        user_id: u32,
        generation: u64,
    },
    FinishStopped {
        user_id: u32,
        generation: u64,
    },
    ResumePendingStart {
        user_id: u32,
        requested_state: UserLifecycleState,
    },
}

struct UserControllerEventDispatcher {
    inner: Weak<UserControllerInner>,
}

struct UserControllerStageCompletion {
    controller: UserControllerAuthority,
    event: Mutex<Option<UserControllerEvent>>,
}

struct BootCompletedResultReceiver {
    controller: Weak<UserControllerInner>,
    user_id: u32,
}

impl BroadcastLocalResultReceiver for BootCompletedResultReceiver {
    fn perform_receive(&self, _delivery: super::broadcast::BroadcastDelivery)
        -> Result<(), CallbackFailure> {
        if let Some(controller) = self.controller.upgrade() {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Finished processing BOOT_COMPLETED for u{}", self.user_id));
            controller.boot_completed.store(true, Ordering::Release);
        }
        Ok(())
    }
}

impl UserControllerStopStageCompletion for UserControllerStageCompletion {
    fn complete(&self) {
        let Some(event) = lock_unpoisoned(&self.event).take() else {
            return;
        };
        if let Err(error) = self.controller.enqueue_event(event) {
            log::error!("UserController could not post ordered-broadcast completion: {error}");
        }
    }
}

impl TypedEventDispatcher<UserControllerEvent> for UserControllerEventDispatcher {
    fn dispatch(&self, event: UserControllerEvent) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if let Err(error) = (UserControllerAuthority { inner }).handle_event(event) {
            log::error!("UserController lifecycle dispatch failed: {error}");
        }
    }

    fn try_dispatch(&self, event: UserControllerEvent) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else { return Ok(()); };
        UserControllerAuthority { inner }.handle_event(event)
    }
}

impl UserControllerAuthority {
    /// Bind the original Injector's same UserManagerService once its constructor
    /// has supplied the actual instance. This facet has only an inward owner edge.
    #[cfg(target_os = "android")]
    pub fn attach_user_info_source(&self, source: Arc<dyn UserControllerUserInfoSource>)
        -> Result<(),String> {
        let mut field = lock_unpoisoned(&self.inner.user_info_source);
        if field.is_some() { return Err("UserController UserManagerService is already attached".into()); }
        *field = Some(source);
        Ok(())
    }

    /// Original getCurrentUser().isDemo read. Permission precedes the volatile
    /// fast path. During a switch only mLock, never native storage, spans User.
    #[cfg(target_os = "android")]
    pub fn current_user_info_is_demo(&self) -> Result<Option<bool>,CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        self.check_current_user_permissions(caller.calling_pid(), caller.calling_uid())
            .map_err(|error| match error {
                ActivityManagerIncomingUserError::Security(message) =>
                    native_framework::native_throwable_sdk::security_message(
                        Some(&message.to_utf16_vec())),
                ActivityManagerIncomingUserError::IllegalArgument(message) =>
                    native_framework::native_throwable_sdk::illegal_argument_message(
                        Some(&message.to_utf16_vec())),
                ActivityManagerIncomingUserError::Unavailable(message) => boot_failure(message),
            })?;
        let read = |user_id| {
            let source = lock_unpoisoned(&self.inner.user_info_source).clone()
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            source.user_info_is_demo(user_id)
        };
        if self.inner.target_user_id.load(Ordering::SeqCst) == USER_NULL {
            return read(self.inner.current_user_id.load(Ordering::SeqCst));
        }
        let _lock = self.inner.state_monitor.enter();
        read(self.current_or_target_user_id_locked())
    }
    /// API-34 sendUserSwitchBroadcasts; the Binder caller is captured before the scoped
    /// identity clear, while all UserManager profile queries and sends see system identity.
    pub fn send_user_switch_broadcasts(&self, old_user_id: i32, new_user_id: i32)
        -> Result<(), CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let sources = self.owner_sources().map_err(boot_failure)?;
        let effects = self.lifecycle_effects().map_err(boot_failure)?;
        for (user_id, action) in [
            (old_user_id, crate::native_activity_manager_user_broadcast_payload::ACTION_USER_BACKGROUND),
            (new_user_id, crate::native_activity_manager_user_broadcast_payload::ACTION_USER_FOREGROUND),
        ] {
            if user_id < 0 { continue; }
            let profiles = sources.users.profile_ids(user_id as u32, false)
                .map_err(boot_failure)?;
            for profile_user_id in profiles {
                let profile_user_id = signed_user_id(profile_user_id)?;
                effects.broadcast_user_switch(action, profile_user_id, profile_user_id,
                    caller.calling_uid(), caller.calling_pid())?;
            }
        }
        if new_user_id >= 0 {
            effects.broadcast_user_switch(
                crate::native_activity_manager_user_broadcast_payload::ACTION_USER_SWITCHED,
                new_user_id, super::broadcast::USER_ALL, caller.calling_uid(),
                caller.calling_pid())?;
        }
        Ok(())
    }
    /// API-34 scheduleStartProfiles: the process-shared FgThread post runs after any queued
    /// parent-unlock work, then deduplicates the main Handler's delayed message 40.
    pub fn schedule_start_profiles(&self) -> Result<(), CallbackFailure> {
        self.foreground_events()?.send(UserControllerEvent::ScheduleStartProfiles,
            MessageOptions::default()).map_err(|error| boot_failure(format!(
                "FgThread rejected scheduleStartProfiles: {error}")))
    }

    fn schedule_start_profiles_on_fg_thread(&self) -> Result<(), CallbackFailure> {
        const START_PROFILES_MSG: i32 = 40;
        if self.inner.events.handler().has_messages(START_PROFILES_MSG, None) { return Ok(()); }
        self.inner.events.send_delayed(UserControllerEvent::StartProfiles, 1_000,
            MessageOptions { what: START_PROFILES_MSG, ..MessageOptions::default() })
            .map_err(|error| boot_failure(format!(
                "ActivityManager Handler rejected START_PROFILES_MSG: {error}")))
    }

    fn start_profiles(&self) -> Result<(), CallbackFailure> {
        let sources = self.owner_sources().map_err(boot_failure)?;
        let current = self.current_user_id();
        let profiles = sources.users.profile_ids(current, false).map_err(boot_failure)?;
        for profile in profiles {
            if profile == current { continue; }
            let Some(record) = sources.users.user_record(profile).map_err(boot_failure)? else {
                continue;
            };
            if record.flags & 0x0000_0010 == 0 { continue; } // UserInfo.FLAG_INITIALIZED.
            // Only an initialized profile reaches shouldStartWithParent and startUser. Their
            // UserProperties/DPM/start-mode owners must be attached before a nonempty branch.
            return Err(boot_failure("UserController.startProfiles initialized-profile startWithParent/visible startUser path is not implemented"));
        }
        Ok(())
    }
    /// Constructs API-34 UserController during AMS construction, before UserManagerService.
    ///
    /// The system user starts in `STATE_BOOTING` under this one AMS authority. Calls which need
    /// UserManagerInternal fail closed until [`Self::attach_user_owner_sources`] installs the
    /// paired read authority and state sink; no lifecycle request is queued for later replay.
    pub fn new_before_user_owner(
        permissions: Arc<ActivityManagerPermissionAuthority>,
        activity_manager_main_handler: &Handler,
    ) -> Result<Self, String> {
        let handler = activity_manager_main_handler.create_handler(false, false);
        let system_progress = user_progress::new_reporter(USER_SYSTEM)
            .map_err(|error| format!("UserState local progress listener construction: {error}"))?;
        let inner = Arc::new_cyclic(|weak| UserControllerInner {
            last_user_unlocking_uptime_millis: AtomicU64::new(0),
            user_switch_observers: native_framework::native_remote_callback_list::RemoteCallbackList::new(),
            boot_completed: AtomicBool::new(false),
            completed_event_types: Mutex::new(BTreeMap::new()),
            owner_sources: Mutex::new(UserControllerOwnerSourcesSlot::Unattached),
            permissions,
            current_user_id: AtomicI32::new(USER_SYSTEM),
            target_user_id: AtomicI32::new(USER_NULL),
            allow_user_unlocking: AtomicBool::new(false),
            state_monitor: native_monitor_client::Monitor::new(),
            #[cfg(target_os = "android")]
            user_info_source: Mutex::new(None),
            state: Mutex::new(UserControllerState {
                initial_config: UserControllerInitialConfig { user_switch_ui_enabled: true,
                    max_running_users: 0, delay_user_data_locking: false, initialized: false },
                started_users: BTreeMap::from([(USER_SYSTEM as u32, UserLifecycleState::Booting)]),
                user_generations: BTreeMap::from([(USER_SYSTEM as u32, 1)]),
                provider_last_reported_fg: BTreeMap::from([(USER_SYSTEM as u32,
                    Arc::new(Mutex::new(BTreeMap::new())))]),
                unlock_progress: BTreeMap::from([(USER_SYSTEM as u32, system_progress)]),
                next_user_generation: 1,
                next_stop_generation: 0,
                stop_operations: BTreeMap::new(),
                pending_user_starts: Vec::new(),
                current_profile_ids: vec![USER_SYSTEM as u32],
                profile_group_ids: BTreeMap::new(),
                system_user_started_broadcast_sent: false,
                system_user_starting_broadcast_sent: false,
            }),
            integrations: Mutex::new(UserControllerIntegrations {
                recents: None,
                across_profiles: None,
                key_state: None,
                unlock_effects: None,
                lifecycle_effects: None,
                lifecycle_listener: None,
            }),
            events: handler.typed(Arc::new(UserControllerEventDispatcher {
                inner: weak.clone(),
            })),
            foreground_events: Mutex::new(None),
        });
        Ok(Self { inner })
    }

    pub fn set_initial_config(&self, user_switch_ui_enabled: bool, max_running_users: i32,
        delay_user_data_locking: bool) {
        self.inner.state().initial_config = UserControllerInitialConfig {
            user_switch_ui_enabled, max_running_users, delay_user_data_locking, initialized: true,
        };
    }

    pub fn initial_config(&self) -> UserControllerInitialConfig {
        self.inner.state().initial_config
    }

    /// Original registration order: name null-check, caller permission, then the owner-local
    /// RemoteCallbackList. Registration has no replay and does not start or switch a user.
    pub fn register_user_switch_observer(&self, observer: Option<binder::SpIBinder>,
        name: Option<&str>) -> binder::Result<()> {
        use binder::{ExceptionCode, Status};
        let name = name.ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("Observer name cannot be null")))?;
        let caller = BinderTransactionContext::capture();
        if !self.inner.permissions.check_permission(Some(INTERACT_ACROSS_USERS_FULL),
            caller.calling_pid(), caller.calling_uid() as i32)
            .map_err(|error| Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(&error)))? {
            let message = format!("Permission denial: registerUserSwitchObserver() from pid={}, uid={} requires {}",
                caller.calling_pid(), caller.calling_uid(), INTERACT_ACROSS_USERS_FULL);
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
            return Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(&message)));
        }
        let observer = observer.ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("User switch observer is null")))?;
        // The original void registration ignores false (dead Binder/killed list).
        self.inner.user_switch_observers.register_with_cookie(observer, Some(Arc::new(name.to_owned())))?;
        Ok(())
    }

    /// Original unregister has no permission check and removes by Binder identity.
    pub fn unregister_user_switch_observer(&self, observer: Option<&binder::SpIBinder>) -> binder::Result<()> {
        let observer = observer.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("User switch observer is null")))?;
        self.inner.user_switch_observers.unregister(observer)?;
        Ok(())
    }

    /// Attaches UserManagerInternal's paired read and state capabilities exactly once.
    ///
    /// Validation and the initial system-user mirror complete before the slot becomes visible.
    /// Failed attachment leaves UserController unattached and does not expose a partial source.
    pub fn attach_user_owner_sources(
        &self,
        users: UserSnapshotAuthority,
        user_state_sink: Arc<dyn UserControllerStateSink>,
    ) -> Result<(), String> {
        {
            let mut slot = lock_unpoisoned(&self.inner.owner_sources);
            match &*slot {
                UserControllerOwnerSourcesSlot::Unattached => {
                    *slot = UserControllerOwnerSourcesSlot::Attaching;
                }
                UserControllerOwnerSourcesSlot::Attaching => {
                    return Err("UserController User owner sources are being attached".to_owned());
                }
                UserControllerOwnerSourcesSlot::Attached(_) => {
                    return Err("UserController User owner sources are already attached".to_owned());
                }
            }
        }

        let attach_result = (|| {
            if !users.exists(USER_SYSTEM as u32)? {
                return Err("User owner has no system user".to_owned());
            }
            user_state_sink.set_user_state(USER_SYSTEM as u32, UserLifecycleState::Booting)
        })();

        let mut slot = lock_unpoisoned(&self.inner.owner_sources);
        match attach_result {
            Ok(()) => {
                *slot = UserControllerOwnerSourcesSlot::Attached(UserControllerOwnerSources {
                    users,
                    user_state_sink,
                });
                Ok(())
            }
            Err(error) => {
                *slot = UserControllerOwnerSourcesSlot::Unattached;
                Err(error)
            }
        }
    }

    fn owner_sources(&self) -> Result<UserControllerOwnerSources, String> {
        match &*lock_unpoisoned(&self.inner.owner_sources) {
            UserControllerOwnerSourcesSlot::Attached(sources) => Ok(sources.clone()),
            UserControllerOwnerSourcesSlot::Unattached
            | UserControllerOwnerSourcesSlot::Attaching => {
                Err("UserController User owner sources are not ready".to_owned())
            }
        }
    }

    pub fn attach_recents_source(
        &self,
        source: Arc<dyn UserControllerRecentsSource>,
    ) -> Result<(), String> {
        let mut integrations = lock_unpoisoned(&self.inner.integrations);
        if integrations.recents.is_some() {
            return Err("UserController Recents source is already attached".to_owned());
        }
        integrations.recents = Some(source);
        Ok(())
    }

    pub fn attach_across_profiles_source(
        &self,
        source: Arc<dyn UserControllerAcrossProfilesSource>,
    ) -> Result<(), String> {
        let mut integrations = lock_unpoisoned(&self.inner.integrations);
        if integrations.across_profiles.is_some() {
            return Err("UserController cross-profile source is already attached".to_owned());
        }
        integrations.across_profiles = Some(source);
        Ok(())
    }

    pub fn attach_key_state_source(
        &self,
        source: Arc<dyn UserControllerKeyStateSource>,
    ) -> Result<(), String> {
        let mut integrations = lock_unpoisoned(&self.inner.integrations);
        if integrations.key_state.is_some() {
            return Err("UserController key-state source is already attached".to_owned());
        }
        integrations.key_state = Some(source);
        Ok(())
    }

    /// Installs UserController's original Injector effects once before AMS.finishBooting.
    pub fn attach_unlock_effects(&self,
        effects: Arc<dyn UserControllerUnlockEffects>) -> Result<(), String> {
        let mut integrations = lock_unpoisoned(&self.inner.integrations);
        if integrations.unlock_effects.is_some() {
            return Err("UserController unlock effects are already attached".to_owned());
        }
        integrations.unlock_effects = Some(effects);
        Ok(())
    }

    fn unlock_effects(&self) -> Result<Arc<dyn UserControllerUnlockEffects>, CallbackFailure> {
        lock_unpoisoned(&self.inner.integrations).unlock_effects.clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
                "UserController unlock effects are not attached")))
    }

    fn key_state_source(&self) -> Result<Arc<dyn UserControllerKeyStateSource>, CallbackFailure> {
        lock_unpoisoned(&self.inner.integrations).key_state.clone().ok_or_else(||
            boot_failure("UserController StorageManager key-state source is not attached"))
    }

    fn foreground_events(&self) -> Result<TypedHandler<UserControllerEvent>, CallbackFailure> {
        let mut slot = lock_unpoisoned(&self.inner.foreground_events);
        if let Some(handler) = &*slot { return Ok(handler.clone()); }
        let foreground = crate::native_fg_thread::FgThread::process_shared().map_err(CallbackFailure::new)?;
        let handler = foreground.handler().typed(Arc::new(UserControllerEventDispatcher {
            inner: Arc::downgrade(&self.inner),
        }));
        *slot = Some(handler.clone());
        Ok(handler)
    }

    /// API-34 `UserController.onBootComplete` after AMS's checkpoint and SSM phase 1000.
    /// This returns after posting the foreground preparation, not after unlock/broadcast delivery.
    pub fn on_boot_complete(&self, result_to: Arc<dyn BroadcastLocalResultReceiver>)
        -> Result<(), CallbackFailure> {
        self.inner.allow_user_unlocking.store(true, Ordering::SeqCst);
        let started = {
            let state = self.inner.state();
            state.started_users.keys().map(|user_id| (*user_id,
                state.user_generations.get(user_id).copied().unwrap_or(0)))
                .collect::<Vec<_>>()
        };
        if started.first().map(|entry| entry.0) != Some(USER_SYSTEM as u32) {
            return Err(boot_failure("UserController started-users snapshot has no system user"));
        }
        for (user_id, generation) in started {
            // UserManager's process-shared cached mode is evaluated at the original loop point.
            if native_framework::native_user_manager::is_headless_system_user_mode()
                .map_err(headless_mode_failure)? {
                self.lifecycle_effects().map_err(boot_failure)?
                    .broadcast_locked_boot_completed(signed_user_id(user_id)?, result_to.clone())?;
                let _ = self.maybe_unlock_user(user_id)?;
            } else {
                self.finish_user_boot(user_id, generation, result_to.clone())?;
            }
        }
        Ok(())
    }

    fn finish_user_boot(&self, user_id: u32, generation: u64,
        result_to: Arc<dyn BroadcastLocalResultReceiver>)
        -> Result<(), CallbackFailure> {
        let _ = native_framework::native_event_log_client::write_event_int32(30_078, signed_user_id(user_id)?);
        if self.inner.state().user_generations.get(&user_id) != Some(&generation) {
            return Ok(());
        }
        let sources = self.owner_sources().map_err(boot_failure)?;
        let Some(user) = sources.users.user_record(user_id).map_err(boot_failure)? else {
            return Ok(());
        };
        if self.transition_user_state(user_id, generation, UserLifecycleState::Booting,
            UserLifecycleState::RunningLocked)? {
            let effects = self.unlock_effects()?;
            if user_id == USER_SYSTEM as u32 && !effects.is_runtime_restarted()
                && !effects.is_first_boot_or_upgrade()? {
                let elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis();
                native_framework::native_framework_stats_log_boot_client::framework_locked_boot_completed(elapsed as i64);
                if elapsed > 120_000 {
                    native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, "SystemServerTiming",
                        &format!("finishUserBoot took too long. elapsedTimeMs={elapsed}"))
                        .map_err(CallbackFailure::new)?;
                }
            }
            if !user.pre_created {
                self.enqueue_event(UserControllerEvent::ReportLockedBootComplete { user_id })
                    .map_err(boot_failure)?;
                let allow_unlocking = self.inner.allow_user_unlocking.load(Ordering::SeqCst);
                if allow_unlocking {
                    self.lifecycle_effects().map_err(boot_failure)?
                        .broadcast_locked_boot_completed(signed_user_id(user_id)?, result_to)?;
                }
            }
        }
        if user.is_profile() {
            let parent = sources.users.profile_parent_id(user.id).map_err(boot_failure)?;
            if parent >= 0 && self.is_user_running_with_flags(parent, 1 << 2)
                .map_err(boot_failure)? {
                let _ = self.maybe_unlock_user(user_id)?;
            }
        } else {
            let _ = self.maybe_unlock_user(user_id)?;
        }
        Ok(())
    }

    /// Original unlockUser2 ingress from LockSettings in the same system_server.
    pub fn unlock_user(&self, user_id: i32, listener: &ProgressListener) -> binder::Result<bool> {
        use binder::{ExceptionCode, Status};
        use native_framework::native_binder_death::failure::callback_failure_to_status;
        let caller = BinderTransactionContext::capture();
        if !self.inner.permissions.check_permission(Some(INTERACT_ACROSS_USERS_FULL),
            caller.calling_pid(), caller.calling_uid() as i32)
            .map_err(|error| Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(&error)))? {
            let message = format!("Permission Denial: unlockUser() from pid={}, uid={} requires {}",
                caller.calling_pid(), caller.calling_uid(), INTERACT_ACROSS_USERS_FULL);
            return Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(&message)));
        }
        let _ = native_framework::native_event_log_client::write_event_int32(30_077, user_id);
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let scheduled = match u32::try_from(user_id) {
            Ok(user) => self.maybe_unlock_user_with_listener(user, Some(listener))
                .map_err(callback_failure_to_status)?,
            Err(_) => false,
        };
        if !scheduled {
            listener.notify_finished(user_id).map_err(callback_failure_to_status)?;
        }
        Ok(scheduled)
    }

    fn maybe_unlock_user(&self, user_id: u32) -> Result<bool, CallbackFailure> {
        self.maybe_unlock_user_with_listener(user_id, None)
    }

    fn maybe_unlock_user_with_listener(&self, user_id: u32, listener: Option<&ProgressListener>)
        -> Result<bool, CallbackFailure> {
        if !self.inner.allow_user_unlocking.load(Ordering::SeqCst) { return Ok(false); }
        let key_state = self.key_state_source()?;
        if !key_state.is_user_key_unlocked(user_id)? {
            self.unlock_effects()?.unlock_user_key_if_unsecured(signed_user_id(user_id)?)?;
        }
        let (generation, progress) = {
            let _monitor = self.inner.state_monitor.enter();
            let state = self.inner.storage();
            if !state.started_users.contains_key(&user_id) { return Ok(false); }
            let generation = state.user_generations.get(&user_id).copied().unwrap_or(0);
            let progress = state.unlock_progress.get(&user_id).cloned()
                .ok_or_else(|| boot_failure("Original UserState unlock progress is missing"))?;
            drop(state);
            progress.add_listener(listener)?;
            (generation, progress)
        };
        let _ = native_framework::native_event_log_client::write_event_int32(30_070, signed_user_id(user_id)?);
        let effects = self.unlock_effects()?;
        effects.log_user_lifecycle_event(signed_user_id(user_id)?, 5, 1)?;
        if !key_state.is_user_key_unlocked(user_id)? { return Ok(false); }
        if !self.is_user_instance_in_state(user_id, generation, UserLifecycleState::RunningLocked) {
            return Ok(false);
        }
        progress.start()?;
        progress.set_progress(5, Some(effects.user_unlock_title()?))?;
        ignore_closed_handler(self.foreground_events()?.send(UserControllerEvent::BeforeUnlockUser {
            user_id, generation,
        }, MessageOptions::default()))?;
        // The original also attempts started managed profiles whose parent is this user, after
        // posting this foreground task. No profile is fabricated when the snapshot is empty.
        let sources = self.owner_sources().map_err(boot_failure)?;
        let started = self.inner.state().started_users.keys().copied()
            .collect::<Vec<_>>();
        for profile_id in started {
            if profile_id == user_id { continue; }
            let profile = sources.users.user_record(profile_id).map_err(boot_failure)?;
            let Some(profile) = profile else { continue; };
            if profile.is_profile() && sources.users.profile_parent_id(profile.id)
                .map_err(boot_failure)? == signed_user_id(user_id)? {
                let _ = self.maybe_unlock_user(profile_id)?;
            }
        }
        Ok(true)
    }

    fn is_user_instance_in_state(&self, user_id: u32, generation: u64,
        expected: UserLifecycleState) -> bool {
        let state = self.inner.state();
        state.user_generations.get(&user_id) == Some(&generation)
            && state.started_users.get(&user_id) == Some(&expected)
    }

    fn user_unlock_progress(&self, user_id: u32) -> Result<Arc<ProgressReporter>, CallbackFailure> {
        self.inner.storage().unlock_progress.get(&user_id).cloned()
            .ok_or_else(|| boot_failure("Original UserState unlock progress is missing"))
    }

    fn transition_user_state(&self, user_id: u32, generation: u64,
        from: UserLifecycleState, to: UserLifecycleState) -> Result<bool, CallbackFailure> {
        let sources = self.owner_sources().map_err(boot_failure)?;
        {
            // finishUserBoot's Booting -> RunningLocked setState is outside
            // mLock; the two unlock transitions use its actual synchronized block.
            let _monitor = if from == UserLifecycleState::Booting
                && to == UserLifecycleState::RunningLocked { None }
                else { Some(self.inner.state_monitor.enter()) };
            let mut state = self.inner.storage();
            if state.user_generations.get(&user_id) != Some(&generation)
                || state.started_users.get(&user_id) != Some(&from) { return Ok(false); }
            state.started_users.insert(user_id, to);
        }
        if to == UserLifecycleState::RunningLocked {
            self.unlock_effects()?.log_user_lifecycle_event(signed_user_id(user_id)?, 4, 0)?;
        }
        sources.user_state_sink.set_user_state(user_id, to).map_err(boot_failure)?;
        Ok(true)
    }

    fn report_locked_boot_complete(&self, user_id: u32) -> Result<(), CallbackFailure> {
        #[cfg(target_os = "android")]
        {
            use binder::FromIBinder;
            use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::
                INativeUserSwitchObserver::INativeUserSwitchObserver;
            let callbacks = self.inner.user_switch_observers.begin_broadcast_explicit()
                .map_err(boot_failure)?;
            for binder in callbacks.callbacks() {
                let observer = <dyn INativeUserSwitchObserver as FromIBinder>::try_from(
                    binder.clone()).map_err(|error|
                    CallbackFailure::new(binder::Status::from(error)))?;
                if let Err(status) = observer.r#onLockedBootComplete(signed_user_id(user_id)?) {
                    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                        return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status));
                    }
                }
            }
            callbacks.finish().map_err(boot_failure)?;
        }
        #[cfg(not(target_os = "android"))]
        let _ = user_id;
        Ok(())
    }

    fn before_unlock_user(&self, user_id: u32, generation: u64)
        -> Result<(), CallbackFailure> {
        if !self.key_state_source()?.is_user_key_unlocked(user_id)? { return Ok(()); }
        self.unlock_effects()?.on_before_unlock_user(signed_user_id(user_id)?)?;
        if !self.transition_user_state(user_id, generation, UserLifecycleState::RunningLocked,
            UserLifecycleState::RunningUnlocking)? { return Ok(()); }
        self.user_unlock_progress(user_id)?.set_progress(20, None)?;
        self.inner.last_user_unlocking_uptime_millis.store(uptime_millis(), Ordering::SeqCst);
        ignore_closed_handler(self.inner.events.send(UserControllerEvent::UserUnlock { user_id, generation },
            MessageOptions { what: 100, ..MessageOptions::default() }))
    }

    fn user_unlock(&self, user_id: u32, generation: u64) -> Result<(), CallbackFailure> {
        let effects = self.unlock_effects()?;
        effects.on_user_unlocking(signed_user_id(user_id)?)?;
        ignore_closed_handler(self.foreground_events()?.send(UserControllerEvent::LoadRecents { user_id },
            MessageOptions::default()))?;
        effects.log_user_lifecycle_event(signed_user_id(user_id)?, 5, 2)?;
        effects.log_user_lifecycle_event(signed_user_id(user_id)?, 6, 1)?;
        let _ = native_framework::native_event_log_client::write_event_int32(30_071, signed_user_id(user_id)?);
        if !self.key_state_source()?.is_user_key_unlocked(user_id)? { return Ok(()); }
        if !self.transition_user_state(user_id, generation, UserLifecycleState::RunningUnlocking,
            UserLifecycleState::RunningUnlocked)? { return Ok(()); }
        self.user_unlock_progress(user_id)?.finish()?;
        let lifecycle = self.lifecycle_effects().map_err(boot_failure)?;
        if user_id == USER_SYSTEM as u32 {
            lifecycle.start_persistent_apps(0x0004_0000)?;
        }
        lifecycle.install_encryption_unaware_providers(signed_user_id(user_id)?)?;
        let sources = self.owner_sources().map_err(boot_failure)?;
        let user = sources.users.user_record(user_id).map_err(boot_failure)?
            .ok_or_else(|| boot_failure(format!("user {user_id} disappeared during finishUserUnlocked")))?;
        if user.is_profile() {
            return Err(boot_failure("UserController profile accessible/managed-profile unlocked broadcasts are not attached"));
        }
        if !user.pre_created {
            lifecycle.broadcast_user_unlocked(signed_user_id(user_id)?)?;
        }
        let fingerprint = self.unlock_effects()?.package_partitions_fingerprint()?;
        let mock_upgrade = native_framework::native_system_properties::get_boolean("persist.pm.mock-upgrade", false)
            .map_err(CallbackFailure::new)?;
        if user.last_logged_in_fingerprint.as_deref() != Some(fingerprint.as_str()) || mock_upgrade {
            let quiet = user.is_managed_profile();
            super::pre_boot_broadcaster::PreBootBroadcaster::start(
                self.clone(), user_id, generation, quiet, lifecycle)?;
        } else {
            self.finish_user_unlocked_completed(user_id, generation)?;
        }
        Ok(())
    }

    /// PRE_BOOT's ordered result callback continues the same UserState instance, not merely the
    /// numeric user ID. UserManager's login record is changed only after the live key recheck.
    pub(crate) fn finish_user_unlocked_completed(&self, user_id: u32, generation: u64)
        -> Result<(), CallbackFailure> {
        if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=user.unlocked_completed.enter user={user_id} generation={generation} payload=REDACTED"));
        }
        let _ = native_framework::native_event_log_client::write_event_int32(30_072, signed_user_id(user_id)?);
        if self.inner.state().user_generations.get(&user_id) != Some(&generation) {
            return Ok(());
        }
        let sources = self.owner_sources().map_err(boot_failure)?;
        let Some(user) = sources.users.user_record(user_id).map_err(boot_failure)? else {
            return Ok(());
        };
        if !self.key_state_source()?.is_user_key_unlocked(user_id)? { return Ok(()); }
        let user_id_signed = signed_user_id(user_id)?;
        let effects = self.unlock_effects()?;
        if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=user.logged_in.call user={user_id} generation={generation} payload=REDACTED"));
        }
        effects.on_user_logged_in(user_id_signed)?;
        if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=user.logged_in.return user={user_id} generation={generation} payload=REDACTED"));
        }
        if !user.is_initialized() {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Initializing user #{user_id}"));
            if user.pre_created {
                effects.make_initialized(user_id_signed)?;
            } else if user_id_signed != USER_SYSTEM {
                return Err(boot_failure("UserController ACTION_USER_INITIALIZE ordered completion is not attached"));
            }
        }
        if user.pre_created {
            return Err(boot_failure("UserController pre-created stopUser(force=true, allowDelayedLocking=false) is not attached"));
        }
        // startUserWidgets posts to FgThread if AppWidgetManagerInternal is present. Its post
        // must precede BOOT_COMPLETED's post to that same queue, even for a nullable service.
        if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=user.widgets.call user={user_id} generation={generation} payload=REDACTED"));
        }
        effects.start_user_widgets(user_id_signed)?;
        if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=user.widgets.return user={user_id} generation={generation} payload=REDACTED"));
        }
        let posted = self.inner.events.send(UserControllerEvent::UserUnlockedCompleted { user_id },
            MessageOptions { what: 105, ..MessageOptions::default() });
        let outcome = match &posted {
            Ok(()) => "accepted", Err(HandlerError::QueueClosed) => "queue_closed", Err(_) => "failure",
        };
        if outcome != "accepted" || native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=user.unlocked_message.post_return user={user_id} generation={generation} outcome={outcome} payload=REDACTED"));
        }
        ignore_closed_handler(posted)?;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "ActivityManager", &format!("Posting BOOT_COMPLETED user #{user_id}"));
        effects.report_boot_completed_elapsed_if_needed(user_id_signed)?;
        let caller = BinderTransactionContext::capture();
        let posted = self.foreground_events()?.send(UserControllerEvent::BootCompletedBroadcast {
            user_id, calling_uid: caller.calling_uid(), calling_pid: caller.calling_pid(),
        }, MessageOptions::default());
        let outcome = match &posted {
            Ok(()) => "accepted", Err(HandlerError::QueueClosed) => "queue_closed", Err(_) => "failure",
        };
        if outcome != "accepted" || native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=user.boot_message.post_return user={user_id} generation={generation} outcome={outcome} payload=REDACTED"));
        }
        ignore_closed_handler(posted)
    }

    pub fn attach_lifecycle_effects(
        &self,
        effects: Weak<dyn UserControllerLifecycleEffects>,
    ) -> Result<(), String> {
        if effects.upgrade().is_none() {
            return Err("UserController lifecycle effects owner is already gone".to_owned());
        }
        let mut integrations = lock_unpoisoned(&self.inner.integrations);
        if integrations.lifecycle_effects.is_some() {
            return Err("UserController lifecycle effects are already attached".to_owned());
        }
        integrations.lifecycle_effects = Some(effects);
        Ok(())
    }

    /// API-34 sendUserStartedBroadcast. AMS.systemReady and startUserInternal must invoke
    /// this at their original positions, NOT from onSystemReady or the state mirror setter.
    /// Only user 0 is deduplicated. The flag commits before sending and is not rolled back
    /// on failure; no external owner is called while mLock is held.
    pub fn send_user_started_broadcast(&self, user_id: i32, calling_uid: u32, calling_pid: i32)
        -> Result<(), CallbackFailure> {
        if user_id == USER_SYSTEM {
            let mut state = self.inner.state();
            if state.system_user_started_broadcast_sent { return Ok(()); }
            state.system_user_started_broadcast_sent = true;
        }
        self.lifecycle_effects().map_err(boot_failure)?
            .broadcast_user_started(user_id, calling_uid, calling_pid)
    }

    /// Separate original once flag and USER_ALL route; success of STARTED must not
    /// suppress STARTING. Caller identity is captured by the original caller before clearing.
    /// Injector converts the source ordered request to unordered for the modern queue.
    pub fn send_user_starting_broadcast(&self, user_id: i32, calling_uid: u32, calling_pid: i32)
        -> Result<(), CallbackFailure> {
        if user_id == USER_SYSTEM {
            let mut state = self.inner.state();
            if state.system_user_starting_broadcast_sent { return Ok(()); }
            state.system_user_starting_broadcast_sent = true;
        }
        self.lifecycle_effects().map_err(boot_failure)?
            .broadcast_user_starting(user_id, calling_uid, calling_pid)
    }

    pub fn on_system_ready(&self) -> Result<(), String> {
        let sources = self.owner_sources()?;
        let listener = {
            let mut integrations = lock_unpoisoned(&self.inner.integrations);
            integrations.lifecycle_listener.get_or_insert_with(|| {
                Arc::new(UserControllerLifecycleListener(Arc::downgrade(&self.inner)))
            }).clone()
        };
        // Original listener registration precedes both queries. Keep the same listener
        // identity and do not invent a one-shot rejection or move fallible reads before it.
        sources.users.add_user_lifecycle_listener(listener);
        let current_user_id = self.current_user_id();
        let profiles = sources.users.profile_ids(current_user_id, false)?;
        let groups = sources.users.profile_group_snapshot()?;
        let mut state = self.inner.state();
        state.current_profile_ids = profiles.to_vec();
        state.profile_group_ids = groups.into_iter().collect();
        drop(state);
        // The original next call is unconditional: AMS.reportCurWakefulnessUsageEvent reports
        // the current (initially awake) screen state to the one UsageStats LocalService for the
        // current user and every profile. No UserController cache or substitute event sink is
        // permitted when the owner has not been published.
        let usage_stats = UsageStatsInternal::get()
            .ok_or_else(|| "UsageStatsManagerInternal LocalService is not published".to_owned())?;
        for user_id in std::iter::once(current_user_id)
            .chain(profiles.into_iter().filter(move |id| *id != current_user_id))
        {
            let user_id = i32::try_from(user_id)
                .map_err(|_| format!("UsageStats user ID {user_id} exceeds signed range"))?;
            usage_stats.report_event("android", user_id, 15)?;
        }
        Ok(())
    }

    pub fn stop_user(
        &self,
        user_id: i32,
        force: bool,
        callback: Arc<dyn UserStopCallback>,
    ) -> Result<UserStopResult, String> {
        self.stop_user_with_optional_callback(user_id, force, Some(callback))
    }

    /// API-34 `stopUser(..., null)` entry used by UserRestrictionsUtils. It shares the exact
    /// UserController state machine but does not manufacture a completion callback.
    pub fn stop_user_without_callback(
        &self,
        user_id: i32,
        force: bool,
    ) -> Result<UserStopResult, String> {
        self.stop_user_with_optional_callback(user_id, force, None)
    }

    fn stop_user_with_optional_callback(
        &self,
        user_id: i32,
        force: bool,
        callback: Option<Arc<dyn UserStopCallback>>,
    ) -> Result<UserStopResult, String> {
        let sources = self.owner_sources()?;
        let user_id =
            u32::try_from(user_id).map_err(|_| format!("invalid Android user ID {user_id}"))?;
        if user_id == USER_SYSTEM as u32 {
            return Ok(UserStopResult::Rejected);
        }
        let _effects = self.lifecycle_effects()?;
        let users_to_stop = {
            let state = self.inner.state();
            if self.inner.current_user_id.load(Ordering::SeqCst) == user_id as i32 {
                return Ok(UserStopResult::Rejected);
            }
            let mut users = vec![user_id];
            if let Some(group_id) = state.profile_group_ids.get(&user_id).copied() {
                users.extend(state.started_users.keys().filter_map(|started_user_id| {
                    (*started_user_id != user_id
                        && state.profile_group_ids.get(started_user_id).copied() == Some(group_id))
                    .then_some(*started_user_id)
                }));
            }
            let related_current_or_system = users.iter().any(|candidate| {
                *candidate == USER_SYSTEM as u32 || self.inner.current_user_id.load(Ordering::SeqCst) == *candidate as i32
            });
            if related_current_or_system {
                if !force {
                    return Ok(UserStopResult::Rejected);
                }
                users.truncate(1);
            }
            users
        };

        let mut pre_created = BTreeMap::new();
        for candidate in &users_to_stop {
            pre_created.insert(
                *candidate,
                sources
                    .users
                    .user_record(*candidate)?
                    .map_or(false, |user| user.pre_created),
            );
        }

        let mut events = Vec::new();
        let mut state_updates = Vec::new();
        {
            let mut state = self.inner.state();
            for candidate in users_to_stop {
                let requested_callback = (candidate == user_id).then(|| callback.clone()).flatten();
                let lifecycle_state = state.started_users.get(&candidate).copied();
                if lifecycle_state.is_none() {
                    if let Some(callback) = requested_callback {
                        events.push(UserControllerEvent::AlreadyStopped {
                            user_id: candidate,
                            callback,
                        });
                    }
                    continue;
                }
                let retained_callbacks = if matches!(
                    lifecycle_state,
                    Some(UserLifecycleState::Stopping | UserLifecycleState::Shutdown)
                ) {
                    if let Some(operation) = state.stop_operations.get_mut(&candidate) {
                        if let Some(callback) = requested_callback {
                            operation.callbacks.push(callback);
                        }
                        continue;
                    }
                    Vec::new()
                } else {
                    state
                        .stop_operations
                        .remove(&candidate)
                        .map(|operation| operation.callbacks)
                        .unwrap_or_default()
                };
                state.next_stop_generation = state
                    .next_stop_generation
                    .checked_add(1)
                    .ok_or_else(|| "UserController stop generation exhausted".to_owned())?;
                let generation = state.next_stop_generation;
                let mut callbacks = retained_callbacks;
                callbacks.extend(requested_callback);
                state.stop_operations.insert(
                    candidate,
                    StopOperation {
                        generation,
                        pre_created: pre_created.get(&candidate).copied().unwrap_or(false),
                        previous_state: lifecycle_state
                            .expect("started state disappeared while locked"),
                        callbacks,
                    },
                );
                match lifecycle_state.expect("started state disappeared while locked") {
                    UserLifecycleState::Shutdown => {
                        events.push(UserControllerEvent::FinishStopped {
                            user_id: candidate,
                            generation,
                        });
                    }
                    UserLifecycleState::Stopping => {
                        events.push(UserControllerEvent::FinishStopping {
                            user_id: candidate,
                            generation,
                        });
                    }
                    _ => {
                        state
                            .started_users
                            .insert(candidate, UserLifecycleState::Stopping);
                        state_updates.push((candidate, UserLifecycleState::Stopping));
                        events.push(UserControllerEvent::BeginStop {
                            user_id: candidate,
                            generation,
                        });
                    }
                }
            }
        }
        for (user_id, state) in state_updates {
            sources.user_state_sink.set_user_state(user_id, state)?;
            sources.user_state_sink.unassign_user_from_display_on_stop(user_id)?;
        }
        for event in events {
            self.enqueue_event(event)?;
        }
        Ok(UserStopResult::Accepted)
    }

    pub fn start_pre_created_user(&self, user_id: i32) -> Result<(), String> {
        let sources = self.owner_sources()?;
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("invalid pre-created Android user {user_id}"))?;
        let user = sources
            .users
            .user_record(user_id)?
            .ok_or_else(|| format!("unknown pre-created Android user {user_id}"))?;
        if !user.pre_created {
            return Err(format!("Android user {user_id} is not pre-created"));
        }
        self.set_user_state(user_id, UserLifecycleState::Booting)
    }

    fn enqueue_event(&self, event: UserControllerEvent) -> Result<(), String> {
        ignore_closed_handler(self.inner
            .events
            .send(event, MessageOptions::default())).map_err(|error| error.to_string())
    }

    fn schedule_user_completed_event(&self, user_id: u32, flags: u32, delay: u64)
        -> Result<(), CallbackFailure> {
        if flags != 0 {
            let mut events = lock_unpoisoned(&self.inner.completed_event_types);
            let previous = events.get(&user_id).copied().unwrap_or(0);
            events.insert(user_id, previous | flags);
        }
        // Integer.equals rather than Message.obj identity: repeated scheduling of the same
        // signed Android ID coalesces even outside Integer's cached-value range.
        let key = user_id as u64;
        self.inner.events.handler().remove_equal_messages(140, Some(key))
            .map_err(CallbackFailure::new)?;
        ignore_closed_handler(self.inner.events.send_delayed(
            UserControllerEvent::UserCompletedEvent { user_id }, delay,
            MessageOptions { what: 140, object_equality_key: Some(key),
                ..MessageOptions::default() }))
    }

    fn report_user_completed_event(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.inner.events.handler().remove_equal_messages(140, Some(user_id as u64))
            .map_err(CallbackFailure::new)?;
        let flags = lock_unpoisoned(&self.inner.completed_event_types).remove(&user_id).unwrap_or(0);
        let eligible = {
            let state = self.inner.state();
            let user = state.started_users.get(&user_id);
            let mut eligible = 0;
            if user.map_or(false, |user| *user != UserLifecycleState::Shutdown) { eligible |= 1; }
            if user == Some(&UserLifecycleState::RunningUnlocked) { eligible |= 2; }
            if self.inner.current_user_id.load(Ordering::SeqCst) == signed_user_id(user_id)? { eligible |= 4; }
            eligible
        };
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!(
            "reportOnUserCompletedEvent({user_id}): stored={flags:b}, eligible={eligible:b}"));
        self.unlock_effects()?.on_user_completed_event(signed_user_id(user_id)?, flags & eligible)
    }

    fn lifecycle_effects(&self) -> Result<Arc<dyn UserControllerLifecycleEffects>, String> {
        lock_unpoisoned(&self.inner.integrations)
            .lifecycle_effects
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(|| "UserController D03 lifecycle effects are not attached".to_owned())
    }

    fn handle_event(&self, event: UserControllerEvent) -> Result<(), CallbackFailure> {
        match event {
            UserControllerEvent::ReportLockedBootComplete { user_id } =>
                self.report_locked_boot_complete(user_id)?,
            UserControllerEvent::BeforeUnlockUser { user_id, generation } =>
                self.before_unlock_user(user_id, generation)?,
            UserControllerEvent::UserUnlock { user_id, generation } =>
                self.user_unlock(user_id, generation)?,
            UserControllerEvent::LoadRecents { user_id } =>
                self.unlock_effects()?.load_user_recents(signed_user_id(user_id)?)?,
            UserControllerEvent::UserUnlockedCompleted { user_id } => {
                if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                        &format!("DIAG tail phase=user.unlocked_dispatch.enter user={user_id} payload=REDACTED"));
                }
                let effects = self.unlock_effects()?;
                effects.on_user_unlocked(signed_user_id(user_id)?)?;
                let current = self.inner.current_user_id.load(Ordering::SeqCst);
                let delay = if current == signed_user_id(user_id)? { 5_000 } else { 1_000 };
                self.schedule_user_completed_event(user_id, 2, delay)?;
                effects.log_user_lifecycle_event(signed_user_id(user_id)?, 6, 2)?;
                if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                        &format!("DIAG tail phase=user.unlocked_dispatch.return user={user_id} payload=REDACTED"));
                }
            }
            UserControllerEvent::UserCompletedEvent { user_id } => self.report_user_completed_event(user_id)?,
            UserControllerEvent::BootCompletedBroadcast { user_id, calling_uid, calling_pid } => {
                let result_to: Arc<dyn BroadcastLocalResultReceiver> = Arc::new(
                    BootCompletedResultReceiver { controller: Arc::downgrade(&self.inner), user_id });
                if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                        &format!("DIAG tail phase=user.boot_broadcast.send_enter user={user_id} payload=REDACTED"));
                }
                let result = self.lifecycle_effects().map_err(boot_failure)?.broadcast_boot_completed(
                    signed_user_id(user_id)?, calling_uid, calling_pid, result_to);
                if result.is_err() || native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                        &format!("DIAG tail phase=user.boot_broadcast.send_return user={user_id} ok={} payload=REDACTED",
                            result.is_ok()));
                }
                result?;
            }
            UserControllerEvent::ScheduleStartProfiles =>
                self.schedule_start_profiles_on_fg_thread()?,
            UserControllerEvent::StartProfiles => self.start_profiles()?,
            UserControllerEvent::AlreadyStopped { user_id, callback } => {
                callback.user_stopped(user_id as i32);
            }
            UserControllerEvent::BeginStop {
                user_id,
                generation,
            } => self.begin_stop(user_id, generation),
            UserControllerEvent::FinishStopping {
                user_id,
                generation,
            } => self.finish_stopping(user_id, generation),
            UserControllerEvent::FinishStopped {
                user_id,
                generation,
            } => self.finish_stopped(user_id, generation),
            UserControllerEvent::ResumePendingStart {
                user_id,
                requested_state,
            } => self.resume_pending_user_start(user_id, requested_state),
        }
        Ok(())
    }

    fn begin_stop(&self, user_id: u32, generation: u64) {
        let pre_created = {
            let state = self.inner.state();
            if state.started_users.get(&user_id) != Some(&UserLifecycleState::Stopping) {
                return;
            }
            let Some(operation) = state.stop_operations.get(&user_id) else {
                return;
            };
            if operation.generation != generation {
                return;
            }
            operation.pre_created
        };
        if pre_created {
            let _ = self.enqueue_event(UserControllerEvent::FinishStopping {
                user_id,
                generation,
            });
            return;
        }
        let Ok(effects) = self.lifecycle_effects() else {
            self.abort_stop(user_id, generation);
            return;
        };
        if effects.clear_broadcast_queue_for_user(user_id).is_err() {
            self.abort_stop(user_id, generation);
            return;
        }
        let completion: Arc<dyn UserControllerStopStageCompletion> =
            Arc::new(UserControllerStageCompletion {
                controller: self.clone(),
                event: Mutex::new(Some(UserControllerEvent::FinishStopping {
                    user_id,
                    generation,
                })),
            });
        if effects
            .broadcast_user_stopping(user_id, completion)
            .is_err()
        {
            self.abort_stop(user_id, generation);
        }
    }

    fn finish_stopping(&self, user_id: u32, generation: u64) {
        let pre_created = {
            let mut state = self.inner.state();
            let Some(operation) = state.stop_operations.get(&user_id) else {
                return;
            };
            if operation.generation != generation
                || state.started_users.get(&user_id) != Some(&UserLifecycleState::Stopping)
            {
                return;
            }
            let pre_created = operation.pre_created;
            state
                .started_users
                .insert(user_id, UserLifecycleState::Shutdown);
            pre_created
        };
        self.require_user_state_mirror(user_id, UserLifecycleState::Shutdown);
        if pre_created {
            let _ = self.enqueue_event(UserControllerEvent::FinishStopped {
                user_id,
                generation,
            });
            return;
        }
        let Ok(effects) = self.lifecycle_effects() else {
            self.abort_stop(user_id, generation);
            return;
        };
        let completion: Arc<dyn UserControllerStopStageCompletion> =
            Arc::new(UserControllerStageCompletion {
                controller: self.clone(),
                event: Mutex::new(Some(UserControllerEvent::FinishStopped {
                    user_id,
                    generation,
                })),
            });
        if effects
            .broadcast_user_shutdown(user_id, completion)
            .is_err()
        {
            self.abort_stop(user_id, generation);
        }
    }

    fn finish_stopped(&self, user_id: u32, generation: u64) {
        let Ok(sources) = self.owner_sources() else {
            self.abort_stop(user_id, generation);
            return;
        };
        let user = match sources.users.user_record(user_id) {
            Ok(Some(user)) => user,
            _ => {
                self.abort_stop(user_id, generation);
                return;
            }
        };
        let (callbacks, progress, provider_usage) = {
            let mut state = self.inner.state();
            let Some(operation) = state.stop_operations.get(&user_id) else {
                return;
            };
            if operation.generation != generation
                || state.started_users.get(&user_id) != Some(&UserLifecycleState::Shutdown)
            {
                drop(state);
                self.abort_stop(user_id, generation);
                return;
            }
            state.started_users.remove(&user_id);
            state.user_generations.remove(&user_id);
            let provider_usage = state.provider_last_reported_fg.remove(&user_id);
            let progress = state.unlock_progress.remove(&user_id);
            let callbacks = state
                .stop_operations
                .remove(&user_id)
                .map(|operation| operation.callbacks)
                .unwrap_or_default();
            (callbacks, progress, provider_usage)
        };
        drop(progress);
        drop(provider_usage);
        self.require_user_state_removal(user_id);
        // API 34 decides `stopped` while holding UserController's state lock.  Once the user has
        // been removed from mStartedUsers, cleanup/broadcast failures do not retroactively turn
        // the terminal callback into `userStopAborted`.
        if let Err(error) = self
            .lifecycle_effects()
            .and_then(|effects| effects.finish_user_stopped(&user))
        {
            log::error!("UserController post-stop cleanup failed for user {user_id}: {error}");
        }
        for callback in callbacks {
            callback.user_stopped(user_id as i32);
        }
        self.resume_pending_user_starts(user_id);
    }

    /// Mirrors `resumePendingUserStarts`: take every matching entry while holding AMS's user
    /// lock, then post each in FIFO order to the existing ActivityManager handler.  Java ignores
    /// `Handler.post`'s boolean return and removes the handled entries unconditionally, so a
    /// rejected Native enqueue is logged but is never retained for a later duplicate replay.
    fn resume_pending_user_starts(&self, user_id: u32) {
        let pending_starts = {
            let mut state = self.inner.state();
            let mut retained = Vec::new();
            let mut pending_starts = Vec::new();
            for pending_start in std::mem::take(&mut state.pending_user_starts) {
                if pending_start.user_id == user_id {
                    pending_starts.push(pending_start);
                } else {
                    retained.push(pending_start);
                }
            }
            state.pending_user_starts = retained;
            pending_starts
        };
        for pending_start in pending_starts {
            if let Err(error) = self.enqueue_event(UserControllerEvent::ResumePendingStart {
                user_id: pending_start.user_id,
                requested_state: pending_start.requested_state,
            }) {
                log::error!(
                    "UserController could not replay pending user start for user {}: {error}",
                    pending_start.user_id
                );
            }
        }
    }

    fn resume_pending_user_start(&self, user_id: u32, requested_state: UserLifecycleState) {
        if let Err(error) = self.set_user_state(user_id, requested_state) {
            log::error!("UserController pending user start for user {user_id} failed: {error}");
        }
    }

    fn abort_stop(&self, user_id: u32, generation: u64) {
        let (callbacks, restored_state) = {
            let mut state = self.inner.state();
            let Some(operation) = state.stop_operations.get(&user_id) else {
                return;
            };
            if operation.generation != generation {
                return;
            }
            let previous_state = operation.previous_state;
            let mut restored_state = None;
            if matches!(
                state.started_users.get(&user_id),
                Some(UserLifecycleState::Stopping | UserLifecycleState::Shutdown)
            ) {
                state.started_users.insert(user_id, previous_state);
                restored_state = Some(previous_state);
            }
            let callbacks = state
                .stop_operations
                .remove(&user_id)
                .map(|operation| operation.callbacks)
                .unwrap_or_default();
            (callbacks, restored_state)
        };
        if let Some(state) = restored_state {
            self.require_user_state_mirror(user_id, state);
        }
        for callback in callbacks {
            callback.user_stop_aborted(user_id as i32);
        }
    }

    /// Publishes one transition already sequenced by UserController's AMS lifecycle path.
    pub fn set_user_state(&self, user_id: u32, state: UserLifecycleState) -> Result<(), String> {
        let sources = self.owner_sources()?;
        if !sources.users.exists(user_id)? {
            return Err(format!("cannot start unknown Android user {user_id}"));
        }
        let mut controller = self.inner.state();
        let previous = controller.started_users.get(&user_id).copied();
        if previous == Some(UserLifecycleState::Shutdown)
            && !matches!(
                state,
                UserLifecycleState::Stopping | UserLifecycleState::Shutdown
            )
        {
            // API 34's startUserInternal records a PendingUserStart and returns success without
            // changing UserManagerInternal while ACTION_SHUTDOWN is still completing.
            controller.pending_user_starts.push(PendingUserStart {
                user_id,
                requested_state: state,
            });
            return Ok(());
        }
        let committed_state = match previous {
            Some(UserLifecycleState::Stopping)
                if !matches!(
                    state,
                    UserLifecycleState::Stopping | UserLifecycleState::Shutdown
                ) =>
            {
                controller
                    .stop_operations
                    .get(&user_id)
                    .map(|operation| operation.previous_state)
                    .unwrap_or(state)
            }
            _ => state,
        };
        let mut replaced_progress = None;
        let mut replaced_provider_usage = None;
        if previous.is_none()
            || (matches!(previous, Some(UserLifecycleState::Stopping | UserLifecycleState::Shutdown))
                && committed_state == UserLifecycleState::Booting) {
            controller.next_user_generation = controller.next_user_generation.checked_add(1)
                .ok_or_else(|| "UserController user generation exhausted".to_owned())?;
            let generation = controller.next_user_generation;
            controller.user_generations.insert(user_id, generation);
            // A stopped-but-not-removed UserState is reused by startUserInternal.
            // Its usage map is reset only when the original UserState is newly created.
            if previous.is_none() {
                replaced_provider_usage = controller.provider_last_reported_fg.insert(user_id,
                    Arc::new(Mutex::new(BTreeMap::new())));
            }
            replaced_progress = controller.unlock_progress.insert(user_id,
                user_progress::new_reporter(user_id as i32).map_err(|error| error.to_string())?);
        }
        controller.started_users.insert(user_id, committed_state);
        if committed_state == UserLifecycleState::RunningUnlocking
            && previous != Some(UserLifecycleState::RunningUnlocking)
        {
            self.inner.last_user_unlocking_uptime_millis.store(uptime_millis(), Ordering::SeqCst);
        }
        drop(controller);
        drop(replaced_progress);
        drop(replaced_provider_usage);
        sources
            .user_state_sink
            .set_user_state(user_id, committed_state)?;
        Ok(())
    }

    pub fn last_user_unlocking_uptime_millis(&self) -> u64 {
        self.inner.last_user_unlocking_uptime_millis.load(Ordering::SeqCst)
    }

    pub fn remove_user_state(&self, user_id: u32) -> Result<(), String> {
        let sources = self.owner_sources()?;
        if user_id == USER_SYSTEM as u32 {
            return Err("cannot remove the system user's AMS state".to_owned());
        }
        let mut state = self.inner.state();
        if self.inner.current_user_id.load(Ordering::SeqCst) == user_id as i32 || self.inner.target_user_id.load(Ordering::SeqCst) == user_id as i32 {
            return Err(format!(
                "cannot remove current or target user state for user {user_id}"
            ));
        }
        state.started_users.remove(&user_id);
        state.user_generations.remove(&user_id);
        let provider_usage = state.provider_last_reported_fg.remove(&user_id);
        let progress = state.unlock_progress.remove(&user_id);
        state.stop_operations.remove(&user_id);
        if let Some(index) = state.current_profile_ids.iter().position(|candidate| *candidate == user_id) {
            state.current_profile_ids.remove(index);
        }
        state.profile_group_ids.remove(&user_id);
        state
            .profile_group_ids
            .retain(|_, parent_id| *parent_id != user_id);
        drop(state);
        drop(provider_usage);
        drop(progress);
        sources.user_state_sink.remove_user_state(user_id)
    }

    fn require_user_state_mirror(&self, user_id: u32, state: UserLifecycleState) {
        let result = self
            .owner_sources()
            .and_then(|sources| sources.user_state_sink.set_user_state(user_id, state));
        if let Err(error) = result {
            panic!("UserManagerInternal.setUserState({user_id}, {state:?}) failed: {error}");
        }
    }

    fn require_user_state_removal(&self, user_id: u32) {
        let result = self
            .owner_sources()
            .and_then(|sources| sources.user_state_sink.remove_user_state(user_id));
        if let Err(error) = result {
            panic!("UserManagerInternal.removeUserState({user_id}) failed: {error}");
        }
    }

    pub fn set_target_user(&self, user_id: Option<u32>) -> Result<(), String> {
        if let Some(user_id) = user_id {
            let sources = self.owner_sources()?;
            if !sources.users.exists(user_id)? {
                return Err(format!("cannot target unknown Android user {user_id}"));
            }
            let _lock = self.inner.state_monitor.enter();
            self.inner.target_user_id.store(user_id as i32, Ordering::SeqCst);
        } else {
            // startUserInForeground's failed-start reset is a volatile write,
            // outside the switchUser synchronized block.
            self.inner.target_user_id.store(USER_NULL, Ordering::SeqCst);
        }
        Ok(())
    }

    pub fn commit_current_user(&self, user_id: u32) -> Result<(), String> {
        let sources = self.owner_sources()?;
        if !sources.users.exists(user_id)? {
            return Err(format!("cannot switch to unknown Android user {user_id}"));
        }
        let mut state = self.inner.state();
        if !state.started_users.contains_key(&user_id) {
            return Err(format!("cannot switch to unstarted Android user {user_id}"));
        }
        self.inner.current_user_id.store(user_id as i32, Ordering::SeqCst);
        self.inner.target_user_id.store(USER_NULL, Ordering::SeqCst);
        state.current_profile_ids.clear();
        state.current_profile_ids.push(user_id);
        let profiles = state
            .profile_group_ids
            .iter()
            .filter_map(|(profile_id, parent_id)| (*parent_id == user_id).then_some(*profile_id))
            .collect::<Vec<_>>();
        for profile in profiles {
            if !state.current_profile_ids.contains(&profile) { state.current_profile_ids.push(profile); }
        }
        Ok(())
    }

    /// Original getCurrentUserId(), unlike a direct volatile field read.
    pub fn current_user_id(&self) -> u32 {
        self.current_user_id_for_internal() as u32
    }

    /// Original getCurrentProfileIds under UserController.mLock. This copies the
    /// ordered scalar array at the call, not a second profile cache or UM query.
    pub fn current_profile_ids(&self) -> Vec<i32> {
        self.inner.state().current_profile_ids.iter()
            .map(|id| *id as i32).collect()
    }

    /// AMS.LocalService.getCurrentUserId delegates to the original synchronized
    /// UserController getter. It does not invoke the checked public Binder API or use target.
    pub fn current_user_id_for_internal(&self) -> i32 {
        let _lock = self.inner.state_monitor.enter();
        self.inner.current_user_id.load(Ordering::SeqCst)
    }

    /// Original `UserController.isSystemUserStarted()`: the pre-created system-user entry is
    /// still BOOTING until its explicit start and must not satisfy AMS's systemReady check.
    pub fn is_system_user_started(&self) -> bool {
        matches!(
            self.inner.state().started_users.get(&(USER_SYSTEM as u32)),
            Some(
                UserLifecycleState::RunningLocked
                    | UserLifecycleState::RunningUnlocking
                    | UserLifecycleState::RunningUnlocked
            )
        )
    }

    /// Mirrors `ActivityManagerInternal.getCurrentAndTargetUserIds()` as one locked snapshot.
    ///
    /// User removal must observe the pair from the same point in UserController's switch state
    /// machine: `target_user_id` is `USER_NULL` before/after a switch and names the in-flight
    /// target between [`Self::set_target_user`] and [`Self::commit_current_user`].
    pub fn current_and_target_user_ids(&self) -> (i32, i32) {
        let _lock = self.inner.state_monitor.enter();
        (self.inner.current_user_id.load(Ordering::SeqCst), self.inner.target_user_id.load(Ordering::SeqCst))
    }

    /// Mirrors `UserController.getCurrentOrTargetUserId()` while a user switch is in flight.
    pub fn current_or_target_user_id(&self) -> u32 {
        let _lock = self.inner.state_monitor.enter();
        self.current_or_target_user_id_locked() as u32
    }

    // getCurrentOrTargetUserIdLU: retain the original volatile read points.
    // The failed-start USER_NULL reset can occur without mLock.
    fn current_or_target_user_id_locked(&self) -> i32 {
        if self.inner.target_user_id.load(Ordering::SeqCst) != USER_NULL {
            self.inner.target_user_id.load(Ordering::SeqCst)
        } else {
            self.inner.current_user_id.load(Ordering::SeqCst)
        }
    }

    pub fn started_user_ids(&self) -> Vec<u32> {
        self.inner.state()
            .started_users
            .iter()
            .filter_map(|(user_id, state)| {
                (!matches!(
                    state,
                    UserLifecycleState::Stopping | UserLifecycleState::Shutdown
                ))
                .then_some(*user_id)
            })
            .collect()
    }

    pub fn has_started_user_state(&self, user_id: u32) -> bool {
        self.inner.state()
            .started_users
            .contains_key(&user_id)
    }

    /// CPH.maybeUpdateProviderUsageStatsLocked on the same started UserState. The caller
    /// owns the original AMS monitor and has already read the publishing app's live state.
    /// No UserController data guard or per-user map guard spans UsageStats/report reentry.
    pub fn maybe_report_provider_usage(&self, user_id: u32, authority: &str,
        report: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let reports = {
            let state = self.inner.state();
            if !state.started_users.contains_key(&user_id) { return Ok(()); }
            state.provider_last_reported_fg.get(&user_id).cloned().ok_or_else(||
                boot_failure("started UserState lost its provider-usage map"))?
        };
        let now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        let last = lock_unpoisoned(&reports).get(authority).copied();
        if last.map_or(true, |last| last < now.wrapping_sub(60 * 1_000)) {
            report()?;
            lock_unpoisoned(&reports).insert(authority.to_owned(), now);
        }
        Ok(())
    }

    /// Original LocalService.shouldConfirmCredentials: a missing started UserState returns
    /// before consulting UserManagerInternal. The credential-sharing branch still needs the
    /// original LockPatternUtils/Keyguard owner and cannot be answered from User flags.
    pub fn should_confirm_credentials(&self, user_id: i32) -> Result<bool, String> {
        let Ok(started_id) = u32::try_from(user_id) else { return Ok(false) };
        if !self.has_started_user_state(started_id) { return Ok(false); }
        let sources = self.owner_sources()?;
        if !sources.users.credential_shareable_with_parent(user_id)?.unwrap_or(false) {
            return Ok(false);
        }
        Err(format!("UserController.shouldConfirmCredentials({user_id}) requires original LockPatternUtils/Keyguard branch"))
    }

    pub fn is_user_running(&self, user_id: u32) -> bool {
        self.inner.state()
            .started_users
            .get(&user_id)
            .map_or(false, |state| {
                !matches!(
                    state,
                    UserLifecycleState::Stopping | UserLifecycleState::Shutdown
                )
            })
    }

    /// `UserController.isUserRunning(userId, flags)` on the same started-user state.
    /// The stopped/shutdown key-state query is deferred until one of the original
    /// unlocked flags actually requires it; flags=0 never consults StorageManager.
    pub fn is_user_running_with_flags(&self, user_id: i32, flags: i32) -> Result<bool, String> {
        let Ok(user_id) = u32::try_from(user_id) else { return Ok(false) };
        let state = self.inner.state()
            .started_users.get(&user_id).copied();
        let Some(state) = state else { return Ok(false) };
        const OR_STOPPED: i32 = 1;
        const AND_LOCKED: i32 = 1 << 1;
        const AND_UNLOCKED: i32 = 1 << 2;
        const AND_UNLOCKING_OR_UNLOCKED: i32 = 1 << 3;
        if flags & OR_STOPPED != 0 { return Ok(true) }
        if flags & AND_LOCKED != 0 {
            return Ok(matches!(state,
                UserLifecycleState::Booting | UserLifecycleState::RunningLocked));
        }
        if flags & (AND_UNLOCKING_OR_UNLOCKED | AND_UNLOCKED) != 0 {
            let matches_running = if flags & AND_UNLOCKING_OR_UNLOCKED != 0 {
                matches!(state, UserLifecycleState::RunningUnlocking
                    | UserLifecycleState::RunningUnlocked)
            } else {
                state == UserLifecycleState::RunningUnlocked
            };
            if matches_running { return Ok(true) }
            if matches!(state, UserLifecycleState::Stopping | UserLifecycleState::Shutdown) {
                let source = lock_unpoisoned(&self.inner.integrations)
                    .key_state.clone().ok_or_else(||
                        "UserController storage key-state source is not attached".to_owned())?;
                return source.is_user_key_unlocked(user_id).map_err(|error| error.to_string());
            }
            return Ok(false);
        }
        Ok(!matches!(state, UserLifecycleState::Stopping | UserLifecycleState::Shutdown))
    }

    pub fn is_user_unlocking_or_unlocked(&self, user_id: u32) -> Result<bool, String> {
        self.owner_sources()?;
        let state = self.inner.state()
            .started_users
            .get(&user_id)
            .copied();
        match state {
            Some(UserLifecycleState::RunningUnlocking | UserLifecycleState::RunningUnlocked) => {
                Ok(true)
            }
            Some(UserLifecycleState::Stopping | UserLifecycleState::Shutdown) => {
                let source = lock_unpoisoned(&self.inner.integrations)
                    .key_state
                    .clone()
                    .ok_or_else(|| {
                        "UserController storage key-state source is not attached".to_owned()
                    })?;
                source.is_user_key_unlocked(user_id).map_err(|error| error.to_string())
            }
            _ => Ok(false),
        }
    }

    pub fn is_user_or_parent_running(&self, user_id: u32) -> Result<bool, String> {
        let sources = self.owner_sources()?;
        if self.is_user_running(user_id) {
            return Ok(true);
        }
        let signed_user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        let parent_id = sources.users.profile_parent_id(signed_user_id)?;
        Ok(parent_id != signed_user_id && self.is_user_running(u32::try_from(parent_id)
            .map_err(|_| format!("User registry returned negative profile parent {parent_id}"))?))
    }

    /// Creates the single synchronous AMS projection needed by AppOps `resetAllModes`.
    ///
    /// The returned value holds only this existing UserController authority. It has no cache,
    /// attachment slot, Handler, or state transition of its own.
    pub fn appops_reset_all_modes_incoming_user_projection(
        &self,
    ) -> AppOpsResetAllModesIncomingUserProjection {
        AppOpsResetAllModesIncomingUserProjection {
            users: self.clone(),
        }
    }

    /// Creates SettingsProvider's fixed AMS projection only after UserManagerInternal's paired
    /// read/state sources have attached to this exact UserController.
    pub fn settings_provider_projection(
        &self,
    ) -> Result<SettingsProviderActivityManagerProjection, String> {
        self.owner_sources()?;
        Ok(SettingsProviderActivityManagerProjection {
            users: self.clone(),
        })
    }

    /// Applies DomainVerificationShell's exact API-34 `handleIncomingUser` tuple.
    ///
    /// The supplied UID/PID are the original synchronous Binder shell identity retained by
    /// DomainVerification before any owner clears identity. Failures keep AMS's typed category.
    pub fn translate_domain_verification_shell_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        if !allow_all {
            return Err(ActivityManagerIncomingUserError::IllegalArgument(
                "DomainVerification shell user translation requires allowAll=true".to_owned(),
            ));
        }
        let calling_uid = u32::try_from(calling_uid).map_err(|_| {
            ActivityManagerIncomingUserError::IllegalArgument(format!(
                "invalid negative DomainVerification shell UID {calling_uid}"
            ))
        })?;
        // Keep the API-34 diagnostic names verbatim. get-app-link-owners intentionally reuses
        // runSetAppLinksAllowed in AOSP's DomainVerificationShell.
        let log_context = match operation {
            "set-app-links-user-selection" => "runSetAppLinksUserState",
            "set-app-links-allowed" => "runSetAppLinksAllowed",
            "get-app-links" => "runGetAppLinks",
            "reset-app-links" => "runResetAppLinks",
            "get-app-link-owners" => "runSetAppLinksAllowed",
            _ => {
                return Err(ActivityManagerIncomingUserError::IllegalArgument(format!(
                    "unsupported DomainVerification shell user operation {operation}"
                )))
            }
        };
        self.handle_incoming_user_typed(
            calling_pid,
            calling_uid,
            requested_user_id,
            true,
            IncomingUserMode::FullOnly,
            log_context,
            Some("pm command"),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_incoming_user_typed(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_all: bool,
        allow_mode: IncomingUserMode,
        operation: &str,
        calling_package: Option<&str>,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        // Binder exposes Android UIDs as a non-negative Java `int`. Keep that signed boundary
        // explicit before deriving the caller's user ID or asking Permission to evaluate it.
        let calling_uid_signed = i32::try_from(calling_uid).map_err(|_| {
            ActivityManagerIncomingUserError::IllegalArgument(format!(
                "Android UID {calling_uid} exceeds the signed range"
            ))
        })?;
        let calling_user_id = calling_uid / PER_USER_RANGE;
        if i32::try_from(calling_user_id).ok() == Some(requested_user_id) {
            return Ok(requested_user_id);
        }

        // This is `unsafeConvertIncomingUser`: it deliberately reads the AMS current-user state
        // under UserController's existing lock without creating a new synchronization edge.
        let mut target_user_id = match requested_user_id {
            USER_CURRENT | USER_CURRENT_OR_SELF => {
                self.inner.current_user_id.load(Ordering::SeqCst)
            }
            value => value,
        };

        // Original isSameProfileGroup reads UserController's own mUserProfileGroupIds,
        // refreshed by updateProfileRelatedCaches; it does not query UserManager here.
        if calling_uid != ROOT_UID && calling_uid != SYSTEM_UID {
            let same_profile_group = if calling_user_id as i32 == target_user_id {
                true
            } else {
                let state = self.inner.state();
                let calling_profile = state.profile_group_ids.get(&calling_user_id);
                let target_profile = u32::try_from(target_user_id).ok()
                    .and_then(|target| state.profile_group_ids.get(&target));
                calling_profile.is_some() && calling_profile == target_profile
            };
            let recents_source = lock_unpoisoned(&self.inner.integrations).recents.clone();
            let recents = recents_source
                .ok_or_else(|| ActivityManagerIncomingUserError::Unavailable(
                    "UserController ATMI Recents source is not attached".to_owned()))?
                .is_caller_recents(calling_uid)
                .map_err(ActivityManagerIncomingUserError::Unavailable)?;
            // Recents in the same profile group never enters either permission query.
            // Preserve short-circuiting, including the absence of their error/side effects.
            let allowed = if (recents && same_profile_group) || self
                .inner
                .permissions
                .check_component_permission(
                    Some(INTERACT_ACROSS_USERS_FULL),
                    calling_pid,
                    calling_uid_signed,
                    -1,
                    true,
                )
                .map_err(ActivityManagerIncomingUserError::Unavailable)? {
                true
            } else {
                match allow_mode {
                    IncomingUserMode::FullOnly => false,
                    IncomingUserMode::NonFull
                    | IncomingUserMode::NonFullInProfile
                    | IncomingUserMode::ProfilesOrNonFull => {
                        let cross_profiles = if allow_mode == IncomingUserMode::ProfilesOrNonFull
                            && same_profile_group
                        {
                            match calling_package {
                                Some(calling_package) => lock_unpoisoned(&self.inner.integrations)
                                    .across_profiles
                                    .clone()
                                    .map(|source| {
                                        source.can_interact_across_profiles(
                                            calling_pid,
                                            calling_uid,
                                            calling_package,
                                        )
                                    })
                                    .transpose()
                                    .map_err(ActivityManagerIncomingUserError::Unavailable)?
                                    .unwrap_or(false),
                                // A null caller package cannot be used for this PermissionChecker
                                // attribution preflight. The only null-package production caller
                                // is resetAllModes, whose fixed FullOnly mode never reaches here.
                                None => false,
                            }
                        } else {
                            false
                        };
                        if cross_profiles {
                            true
                        } else {
                            let non_full = self
                                .inner
                                .permissions
                                .check_component_permission(
                                    Some(INTERACT_ACROSS_USERS),
                                    calling_pid,
                                    calling_uid_signed,
                                    -1,
                                    true,
                                )
                                .map_err(ActivityManagerIncomingUserError::Unavailable)?;
                            non_full
                                && match allow_mode {
                                    IncomingUserMode::NonFull
                                    | IncomingUserMode::ProfilesOrNonFull => true,
                                    IncomingUserMode::NonFullInProfile => same_profile_group,
                                    IncomingUserMode::FullOnly => false,
                                }
                        }
                    }
                }
            };
            if !allowed {
                if requested_user_id == USER_CURRENT_OR_SELF {
                    target_user_id = calling_user_id as i32;
                } else {
                    let message = Self::incoming_user_permission_denial(
                            operation,
                            calling_package,
                            requested_user_id,
                            calling_uid_signed,
                            allow_mode,
                            same_profile_group,
                        );
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
                    return Err(ActivityManagerIncomingUserError::Security(message));
                }
            }
        }

        if !allow_all && target_user_id < 0 {
            return Err(ActivityManagerIncomingUserError::IllegalArgument(format!(
                "Call does not support special user #{target_user_id}"
            )));
        }
        if calling_uid == SHELL_UID && target_user_id >= USER_SYSTEM {
            let sources = self.owner_sources()
                .map_err(ActivityManagerIncomingUserError::Unavailable)?;
            let target_user_id = target_user_id as u32;
            if sources
                .users
                .has_user_restriction(target_user_id, DISALLOW_DEBUGGING_FEATURES)
                .map_err(ActivityManagerIncomingUserError::Unavailable)?
            {
                return Err(ActivityManagerIncomingUserError::Security(format!(
                    "Shell does not have permission to access user {target_user_id}"
                )));
            }
        }
        Ok(target_user_id)
    }

    fn incoming_user_permission_denial(
        operation: &str,
        calling_package: Option<&str>,
        requested_user_id: i32,
        calling_uid: i32,
        allow_mode: IncomingUserMode,
        same_profile_group: bool,
    ) -> String {
        let mut message = format!("Permission Denial: {operation}");
        if let Some(calling_package) = calling_package {
            message.push_str(" from ");
            message.push_str(calling_package);
        }
        message.push_str(" asks to run as user ");
        message.push_str(&requested_user_id.to_string());
        message.push_str(" but is calling from uid ");
        message.push_str(&format_android_uid(calling_uid));
        message.push_str("; this requires ");
        message.push_str(INTERACT_ACROSS_USERS_FULL);
        if allow_mode != IncomingUserMode::FullOnly
            && (matches!(
                allow_mode,
                IncomingUserMode::NonFull | IncomingUserMode::ProfilesOrNonFull
            ) || allow_mode == IncomingUserMode::NonFullInProfile && same_profile_group)
        {
            message.push_str(" or ");
            message.push_str(INTERACT_ACROSS_USERS);
        }
        if allow_mode == IncomingUserMode::ProfilesOrNonFull && same_profile_group {
            message.push_str(" or ");
            message.push_str(INTERACT_ACROSS_PROFILES);
        }
        message
    }

    /// Original getCurrentUserIdChecked, shared by Framework Binder and Settings consumers.
    pub fn current_or_target_user_id_checked(
        &self,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        self.check_current_user_permissions(calling_pid, calling_uid)?;
        if self.inner.target_user_id.load(Ordering::SeqCst) == USER_NULL {
            return Ok(self.inner.current_user_id.load(Ordering::SeqCst));
        }
        Ok(self.current_or_target_user_id() as i32)
    }

    fn check_current_user_permissions(&self, calling_pid: i32, calling_uid: u32)
        -> Result<(), ActivityManagerIncomingUserError> {
        let calling_uid_signed = i32::try_from(calling_uid).map_err(|_| {
            ActivityManagerIncomingUserError::IllegalArgument(format!(
                "Android UID {calling_uid} exceeds the signed range"
            ))
        })?;
        let can_interact = self
            .inner
            .permissions
            .check_component_permission(
                Some(INTERACT_ACROSS_USERS),
                calling_pid,
                calling_uid_signed,
                -1,
                true,
            )
            .map_err(ActivityManagerIncomingUserError::Unavailable)?;
        let can_interact_full = if can_interact {
            false
        } else {
            self.inner
                .permissions
                .check_component_permission(
                    Some(INTERACT_ACROSS_USERS_FULL),
                    calling_pid,
                    calling_uid_signed,
                    -1,
                    true,
                )
                .map_err(ActivityManagerIncomingUserError::Unavailable)?
        };
        if !can_interact && !can_interact_full {
            let message = format!(
                "Permission Denial: getCurrentUser() from pid={calling_pid}, uid={calling_uid} requires {INTERACT_ACROSS_USERS}"
            );
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
            return Err(ActivityManagerIncomingUserError::Security(message));
        }

        Ok(())
    }

    /// ActivityTaskManagerService.handleIncomingUser's exact ActivityManagerInternal tuple.
    /// ActivityStartController.checkTargetUser uses this only when validation is requested;
    /// the caller package is null, not an empty attribution string.
    pub fn handle_incoming_user_for_activity_start(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        reason: &str,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        self.handle_incoming_user_typed(
            calling_pid,
            calling_uid,
            requested_user_id,
            false,
            IncomingUserMode::NonFull,
            reason,
            None,
        )
    }

    /// AppHibernationService's in-process IActivityManager.handleIncomingUser tuple:
    /// allowAll=false, requireFull=true, nullable callingPackage and the exact method name.
    pub fn handle_incoming_user_for_app_hibernation(&self, calling_pid: i32, calling_uid: u32,
        requested_user_id: i32, method_name: &str)
        -> Result<i32, ActivityManagerIncomingUserError> {
        self.handle_incoming_user_typed(calling_pid, calling_uid, requested_user_id, false,
            IncomingUserMode::FullOnly, method_name, None)
    }

    /// AlarmManagerService.getNextAlarmClock's exact AMI tuple and nullable caller package.
    pub fn handle_incoming_user_for_alarm(&self, calling_pid: i32, calling_uid: u32,
        requested_user_id: i32) -> Result<i32, ActivityManagerIncomingUserError> {
        self.handle_incoming_user_typed(calling_pid, calling_uid, requested_user_id, false,
            IncomingUserMode::NonFull, "getNextAlarmClock", None)
    }

    /// AMS's public IActivityManager entry, preserving nullable package and mode selection.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_incoming_user_for_activity_manager(&self, calling_pid: i32, calling_uid: u32,
        requested_user_id: i32, allow_all: bool, require_full: bool,
        name: Option<&str>, calling_package: Option<&str>)
        -> Result<i32, ActivityManagerIncomingUserError> {
        self.handle_incoming_user_typed(calling_pid, calling_uid, requested_user_id, allow_all,
            if require_full { IncomingUserMode::FullOnly } else { IncomingUserMode::NonFull },
            name.unwrap_or("null"), calling_package)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_all: bool,
        allow_mode: IncomingUserMode,
        operation: &str,
        calling_package: &str,
    ) -> Result<i32, String> {
        self.handle_incoming_user_typed(
            calling_pid,
            calling_uid,
            requested_user_id,
            allow_all,
            allow_mode,
            operation,
            Some(calling_package),
        )
        .map_err(|error| error.to_string())
    }

    /// ContentProviderHelper passes a null calling package and ALLOW_NON_FULL. Preserve that
    /// attribution rather than turning it into an empty-string Package identity.
    pub(crate) fn handle_incoming_user_for_content_provider_typed(
        &self, calling_pid: i32, calling_uid: u32, requested_user_id: i32,
        authority: &str,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        self.handle_incoming_user_typed(calling_pid, calling_uid, requested_user_id,
            false, IncomingUserMode::NonFull,
            &format!("checkContentProviderPermissionLocked {authority}"), None)
    }

    /// The original unsafeConvertIncomingUser reads only AMS's current-user state.
    pub(crate) fn content_provider_unsafe_convert_incoming_user(&self, user_id: i32) -> i32 {
        match user_id {
            USER_CURRENT | USER_CURRENT_OR_SELF => self.inner.current_user_id.load(Ordering::SeqCst),
            _ => user_id,
        }
    }

    /// The media-only clone redirection reads the existing UserManagerInternal authority.
    pub(crate) fn content_provider_clone_parent(&self, user_id: i32) -> Result<Option<i32>, String> {
        let sources = self.owner_sources()?;
        let user = sources.users.user_record_signed(user_id)?;
        if user.as_ref().map_or(false, |user| user.is_clone_profile()) {
            sources.users.profile_parent_id(user_id).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn handle_incoming_user_for_content_provider(
        &self, calling_pid: i32, calling_uid: u32, requested_user_id: i32,
        authority: &str,
    ) -> Result<i32, String> {
        self.handle_incoming_user_for_content_provider_typed(
            calling_pid, calling_uid, requested_user_id, authority)
            .map_err(|error| error.to_string())
    }
}

impl ServiceUserSource for UserControllerAuthority {
    fn current_user_id(&self) -> u32 { UserControllerAuthority::current_user_id(self) }
    fn has_started_user_state(&self, user_id: u32) -> bool {
        UserControllerAuthority::has_started_user_state(self, user_id)
    }
    fn is_current_profile(&self, user_id: u32) -> bool {
        self.inner.state().current_profile_ids.contains(&user_id)
    }
    fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_mode: IncomingUserMode,
        calling_package: &str,
    ) -> Result<u32, String> {
        u32::try_from(UserControllerAuthority::handle_incoming_user(
            self,
            calling_pid,
            calling_uid,
            requested_user_id,
            false,
            allow_mode,
            "service",
            calling_package,
        )?)
        .map_err(|_| "service incoming-user result is negative".to_owned())
    }

    fn is_user_running(&self, user_id: u32) -> Result<bool, String> {
        self.owner_sources()?;
        Ok(UserControllerAuthority::is_user_running(self, user_id))
    }
}

impl BroadcastUserSource for UserControllerAuthority {
    fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_all: bool,
        allow_mode: IncomingUserMode,
        calling_package: Option<&str>,
    ) -> Result<i32, String> {
        UserControllerAuthority::handle_incoming_user_typed(
            self,
            calling_pid,
            calling_uid,
            requested_user_id,
            allow_all,
            allow_mode,
            "broadcast",
            calling_package,
        )
        .map_err(|error| error.to_string())
    }

    fn started_user_ids(&self) -> Result<Vec<u32>, String> {
        self.owner_sources()?;
        Ok(UserControllerAuthority::started_user_ids(self))
    }

    fn is_user_or_parent_running(&self, user_id: u32) -> Result<bool, String> {
        UserControllerAuthority::is_user_or_parent_running(self, user_id)
    }

    fn is_user_running(&self, user_id: u32) -> Result<bool, String> {
        self.owner_sources()?;
        Ok(UserControllerAuthority::is_user_running(self, user_id))
    }

    fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String> {
        self.owner_sources()?
            .users
            .has_user_restriction(user_id, restriction)
    }
}

impl PendingIntentUserSource for UserControllerAuthority {
    fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_all: bool,
        calling_package: &str,
    ) -> Result<i32, String> {
        UserControllerAuthority::handle_incoming_user(
            self,
            calling_pid,
            calling_uid,
            requested_user_id,
            allow_all,
            IncomingUserMode::NonFull,
            "getIntentSender",
            calling_package,
        )
    }

    fn current_or_target_user_id(&self) -> u32 {
        UserControllerAuthority::current_or_target_user_id(self)
    }
}

impl super::oom_adjuster::OomAdjusterProcessLimitSource for UserControllerAuthority {
    fn last_user_unlocking_uptime_millis(&self) -> u64 {
        UserControllerAuthority::last_user_unlocking_uptime_millis(self)
    }
}

// User's registry retains this stable listener, not a strong cycle back to the UserController
// which itself retains the User authority. Delivery keeps the actual controller alive locally.
struct UserControllerLifecycleListener(Weak<UserControllerInner>);

impl UserLifecycleListener for UserControllerLifecycleListener {
    fn on_user_created(&self, user: &UserLifecycleRecord) -> Result<(), String> {
        UserControllerAuthority { inner: self.0.upgrade()
            .ok_or_else(|| "UserController was released before user creation delivery".to_owned())? }
            .on_user_created(user)
    }

    fn on_user_removed(&self, user: Option<&UserLifecycleRecord>) -> Result<(), String> {
        UserControllerAuthority { inner: self.0.upgrade()
            .ok_or_else(|| "UserController was released before user removal delivery".to_owned())? }
            .on_user_removed(user)
    }
}

impl UserLifecycleListener for UserControllerAuthority {
    fn on_user_created(&self, user: &UserLifecycleRecord) -> Result<(), String> {
        if !user.is_profile() {
            return Ok(());
        }
        let user_id = u32::try_from(user.id)
            .map_err(|_| format!("User lifecycle delivered negative user ID {}", user.id))?;
        let profile_group_id = u32::try_from(user.profile_group_id).map_err(|_| {
            format!(
                "User lifecycle delivered negative profile group {} for user {}",
                user.profile_group_id, user.id
            )
        })?;
        let mut state = self.inner.state();
        if user.profile_group_id == self.inner.current_user_id.load(Ordering::SeqCst)
            && !state.current_profile_ids.contains(&user_id) {
            state.current_profile_ids.push(user_id);
        }
        state.profile_group_ids.insert(user_id, profile_group_id);
        Ok(())
    }

    fn on_user_removed(&self, user: Option<&UserLifecycleRecord>) -> Result<(), String> {
        let Some(user) = user else {
            return Ok(());
        };
        let user_id = u32::try_from(user.id)
            .map_err(|_| format!("User lifecycle delivered negative user ID {}", user.id))?;
        let mut state = self.inner.state();
        state
            .profile_group_ids
            .retain(|candidate, group| *candidate != user_id && *group != user_id);
        if let Some(index) = state.current_profile_ids.iter().position(|candidate| *candidate == user_id) {
            state.current_profile_ids.remove(index);
        }
        Ok(())
    }
}
