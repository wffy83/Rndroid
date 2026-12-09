// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 ActivityTaskManager Task/LockTask authority required by Package uninstall.
//!
//! The ordered lock-task chain stores generation-qualified references to this owner's live Tasks;
//! package names are derived from each Task's current base Intent while holding the one ATMS lock.
//! Asynchronous UI/policy effects use an injected existing ActivityTask/Supervisor Handler and
//! therefore add no process, thread, queue, cache, or second authority.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[cfg(not(native_services_image))]
extern crate self as native_activity_task_manager;
#[cfg(not(native_services_image))]
extern crate native_activity_manager_memory_stat;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod handler;
#[cfg(target_os = "android")]
mod task_stack_cold_notifications;
#[cfg(target_os = "android")]
mod configuration_update;
#[cfg(target_os = "android")]
mod retrieve_settings;
#[cfg(target_os = "android")]
mod launch_power;
mod lock_task;
mod launch_observer;
#[cfg(target_os = "android")]
mod launch_params_persister;
#[cfg(target_os = "android")]
pub mod launch_params;
#[cfg(target_os = "android")]
pub use launch_params_persister::LaunchParamsError;
#[cfg(target_os = "android")]
mod binder_service;
#[cfg(target_os = "android")]
#[cfg(not(native_services_image))]
pub use binder_service::ActivityTaskManagerStartError;
#[cfg(target_os = "android")]
#[allow(dead_code)] // Constructor state is wired with the adjacent ATMS.initialize owners.
mod app_warnings;
#[cfg(target_os = "android")]
#[allow(dead_code)] // Constructor state is wired with the adjacent ATMS.initialize owners.
mod compat_mode_packages;
mod task_supervisor;
#[cfg(target_os = "android")]
pub use task_supervisor::{ActivityIdleRecord, ActivityTaskKeyguardDisplay, BackPressedState};
#[cfg(target_os = "android")]
mod activity_client_controller;
#[cfg(target_os = "android")]
pub use activity_client_controller::for_token_locked as activity_record_for_token_locked;
#[cfg(target_os = "android")]
mod activity_client_binder;
#[cfg(target_os = "android")]
mod organizer_binder;
#[cfg(target_os = "android")]
mod activity_start_controller;
#[cfg(target_os = "android")]
#[allow(dead_code)] // Tx1 wire is not publishable until the original ActivityStarter chain closes.
mod start_activity_wire;
#[cfg(target_os = "android")]
#[allow(dead_code)] // Called only after tx1's SafeActivityOptions and SDK-sandbox gates are wired.
mod start_activity_preflight;
#[cfg(target_os = "android")]
mod package_config_persister;
#[cfg(target_os = "android")]
mod window_process_controller;
#[cfg(target_os = "android")]
pub use window_process_controller::{ActivityTaskWindowProcessController,
    ActivityTaskWindowProcessInfo, ActivityTaskWindowProcessOwner,
    ActivityTaskWindowProcessError, ActivityTaskBackgroundActivityStartCallback,
    ActivityTaskComputeOomAdjCallback, ActivityTaskDisplayAreaConfiguration};
#[cfg(target_os = "android")]
mod local_service;
#[cfg(target_os = "android")]
pub use local_service::ActivityTaskManagerLocalServiceLease;
#[cfg(native_services_image)]
pub(crate) use local_service::{SleepTokenAcquirer, WindowProcessHandle};
#[cfg(target_os = "android")]
mod mirror_active_uids;
#[cfg(target_os = "android")]
mod sleep_token;
#[cfg(target_os = "android")]
pub use sleep_token::{ActivityTaskSleepTokenError, ActivityTaskSleepTokenRoot};
mod vr_controller;
#[cfg(target_os = "android")]
#[allow(dead_code)] // Constructor and WMS-binding state; back gesture methods are later.
mod back_navigation;
#[cfg(target_os = "android")]
pub use back_navigation::ActivityTaskBackNavigationWindowManager;
#[cfg(target_os = "android")]
#[allow(dead_code)] // Constructor retains the existing android.bg executor.
mod visible_activity_process_tracker;
#[cfg(target_os = "android")]
#[allow(dead_code)] // Reached constructor identity; later Shell transition methods are separate.
mod window_organizer;
#[cfg(target_os = "android")]
mod task_organizer;
#[cfg(target_os="android")]
mod root_task_info;
#[cfg(target_os = "android")]
mod snapshot_api;
#[cfg(target_os = "android")]
mod recents_activation;
#[cfg(target_os = "android")]
pub use recents_activation::{HistoryLaunchOrigin, RecentsPreloadStart};
#[cfg(target_os = "android")]
mod display_area_organizer;
/// Actual WMS DisplayArea inward view used by the original ATMS controller.
#[cfg(target_os = "android")]
pub use display_area_organizer::OrganizedDisplayArea;

/// Actual WMS Task projection used only by this ATMS TaskOrganizer owner.
#[cfg(target_os = "android")]
pub use task_organizer::{OrganizedTask, OrganizerTaskDisplayArea};
#[cfg(target_os = "android")]
pub use window_organizer::{
    ActivityTaskDisplayAreaOrganizerController, ActivityTaskFragmentOrganizerController,
    ActivityTaskTransition, ActivityTaskTransitionController, ActivityTaskTransitionDisplay, ActivityTaskTransitionParticipant,
    TransitionExitWindow, TransitionRootParent, TransitionSurfaceState,
};
#[cfg(target_os = "android")]
pub use task_supervisor::ActivityTaskOpaqueActivity;
#[cfg(target_os = "android")]
#[allow(dead_code)] // TaskPersister's WMS snapshot callback remains in the same open batch.
mod recent_tasks;
#[cfg(target_os = "android")]
mod running_tasks;
#[cfg(target_os = "android")]
pub use running_tasks::{RunningTasksFocus, RunningTasksVisitor};
#[cfg(target_os = "android")]
pub use recent_tasks::{RecentTaskEligibility, RecentTaskProperties, WindowManagerTaskSnapshotCleanup};
pub use launch_observer::{ActivityMetricsLaunchObserver, ActivityMetricsLaunchObserverRegistry};
#[cfg(target_os = "android")]
pub use launch_observer::ActivityMetricsRecord;
mod model;
mod system_ready;
mod task;

pub use handler::{
    DevicePolicyLockTaskEndpoint, LockTaskModeNotificationEndpoint, SystemUiLockTaskEndpoint,
    WindowManagerLockTaskEndpoint,
};
pub use model::{
    ActivityCreation,
    ActivityDestroyTransaction,
    ActivityInterceptResult,
    ActivityInterceptorInfo,
    ActivityInterceptorResolved,
    ActivityInterceptorTaskInfo,
    ActivityLaunchClient,
    ActivityLaunchTransaction,
    ActivityPauseTransaction,
    ActivityResolver,
    ActivityStartInterceptorCallback,
    ActivityStartRequest,
    ActivityStartResult,
    ActivityStartSecurityPolicy,
    ActivityTaskManagerError,
    ActivityTaskPermission,
    ActivityTaskPermissionSource,
    ActivityToken,
    CallerIdentity,
    LockTaskAuth,
    LockTaskLaunchMode,
    LockTaskModeState,
    StartLockTaskResult,
    StopLockTaskResult,
    TaskCreation,
    TaskHandle,
};
#[cfg(not(native_services_image))]
pub use model::{
    ResolvedActivity,
};
pub use system_ready::{
    ActivitySecurityModelConfig,
    ActivityTaskManagerAssistService,
    ActivityTaskManagerAssistServiceSource,
    ActivityTaskManagerDeviceConfigListener,
    ActivityTaskManagerDeviceConfigRegistration,
    ActivityTaskManagerDeviceConfigSource,
    ActivityTaskManagerPackageListRegistration,
    ActivityTaskManagerPackageRemovedObserver,
    ActivityTaskManagerPackageSource,
    ActivityTaskManagerResourcesSource,
    RecentTasksResourceMode,
    ActivityTaskManagerSystemReadyError,
    ActivityTaskManagerSystemReadySnapshot,
    ActivityTaskManagerVrService,
    ActivityTaskManagerVrServiceSource,
};
#[cfg(not(native_services_image))]
pub use system_ready::{
    ActivityTaskManagerVrPersistentModeListener,
};

/// InputConstants.DEFAULT_DISPATCHING_TIMEOUT_MILLIS uses the original signed int product
/// with Build's one process-shared HW_TIMEOUT_MULTIPLIER. No UID/package-derived timeout.
#[cfg(target_os = "android")]
pub fn default_input_dispatching_timeout_millis() -> Result<i64, native_framework::native_handler_runtime::CallbackFailure> {
    native_framework::native_build_time::hw_timeout_multiplier()
        .map(|multiplier| 5000i32.wrapping_mul(multiplier) as i64)
        .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
}

/// Original ATMS static Record overload, read at the caller's actual dereference point.
/// The same nullable app is retained locally only after earlier Record callbacks finish.
#[cfg(target_os = "android")]
pub fn input_dispatching_timeout_millis_for_record(record: Option<&dyn ActivityTaskStarterRecord>)
    -> Result<i64, native_framework::native_handler_runtime::CallbackFailure> {
    match record.and_then(ActivityTaskStarterRecord::process_for_input_dispatching_timeout) {
        Some(process) => process.input_dispatching_timeout_millis(),
        None => default_input_dispatching_timeout_millis(),
    }
}

/// ATMS Lifecycle user callback failure. An unimplemented original successor never reports
/// success, even if an earlier callback side effect already happened.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub enum ActivityTaskManagerUserLifecycleError {
    /// The first unlock's original PersisterQueue Thread.start escaped an error.
    PersisterStart(std::io::Error),
    /// The original Supervisor Handler failed while scheduling START_HOME_MSG.
    ScheduleHome(CallbackFailure),
    /// CE directory, PackageList or FileInputStream failure at the original unlock point.
    LaunchParams(LaunchParamsError),
}

#[cfg(target_os = "android")]
impl std::fmt::Display for ActivityTaskManagerUserLifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PersisterStart(error) => write!(f, "ATMS user unlock PersisterQueue: {error}"),
            Self::ScheduleHome(error) => write!(f, "ATMS user unlock START_HOME_MSG: {error}"),
            Self::LaunchParams(error) => write!(f, "ATMS user unlock: {error}"),
        }
    }
}

#[cfg(target_os = "android")]
impl std::error::Error for ActivityTaskManagerUserLifecycleError {}

#[cfg(target_os = "android")]
impl ActivityTaskManagerUserLifecycleError {
    /// Preserve an original Handler failure rather than rendering and rebuilding its cause.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::ScheduleHome(failure) => failure,
            Self::PersisterStart(error) => CallbackFailure::new(error),
            Self::LaunchParams(error) => error.into_callback_failure(),
        }
    }
}

/// The one WMS RootWindowContainer identity retained by TaskSupervisor after Root's
/// constructor assigns `mTaskSupervisor.mRootWindowContainer = this`.
pub trait ActivityTaskRootWindowContainer: Send + Sync + 'static {
    /// DreamController's root-task removal candidates in the original per-display order.
    #[cfg(target_os = "android")]
    fn remove_dream_root_tasks_in_order(&self, remove: &mut dyn FnMut(Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure>;
    /// Original WMS executeAppTransition on its default DisplayContent.
    #[cfg(target_os = "android")]
    fn execute_default_app_transition_for_recents(&self) -> Result<(), CallbackFailure>;
    /// Original default display area's getOrCreateRootHomeTask and Task.moveToFront.
    #[cfg(target_os = "android")]
    fn move_home_root_task_to_front_for_recents(&self, reason: &str)
        -> Result<(), CallbackFailure>;
    /// Root's real display/window hit test, reached by RecentTasks on the ATMS Handler.
    #[cfg(target_os = "android")]
    fn touchable_window_type_at_point(&self, display_id: i32, x: i32, y: i32)
        -> Result<Option<i32>, CallbackFailure>;
    /// Construct and attach a task read by the original ATMS TaskPersister.
    #[cfg(target_os = "android")]
    fn restore_recent_task(
        &self,
        reader: &mut native_framework::native_xml::ResolvedReader,
        element: native_framework::native_xml::Element,
        task_id: i32,
        user_id: i32,
    ) -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure>;

    /// Original selected Root.dumpActivities, all displays and no client RPC.
    #[cfg(target_os="android")]
    fn dump_anr_activities(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>)
        ->Result<bool,CallbackFailure>;
    /// Original Root.dump(prefix,true), including its independent repeat in Supervisor.
    #[cfg(target_os="android")]
    fn dump_anr_state(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>;
    /// Original Root-owned mUserRootTaskInFront line at Supervisor's read point.
    #[cfg(target_os="android")]
    fn dump_user_root_tasks_in_front(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>;

    /// Original Root.finishTopCrashedActivities, traversing this same live hierarchy.
    #[cfg(target_os = "android")]
    fn finish_top_crashed_activities(&self, app: &Arc<ActivityTaskWindowProcessController>, reason: &str)
        -> Result<i32, CallbackFailure>;
    /// Original same-Root, reverse-display query used only by WPC's error-dialog selection.
    #[cfg(target_os = "android")]
    fn display_contexts_with_non_toast_visible_windows(&self, pid: i32,
        contexts: &mut Vec<native_framework::native_context_impl::NativeApplicationContext>)
        -> Result<(), CallbackFailure>;
    /// Original nullable getDisplayUiContext, without creating or selecting another display.
    #[cfg(target_os = "android")]
    fn display_ui_context(&self, display_id: i32)
        -> Result<Option<native_framework::native_context_impl::NativeApplicationContext>, CallbackFailure>;
    /// Original realStartActivity guard on this same Root's live pausing records.
    #[cfg(target_os = "android")]
    fn all_paused_activities_complete_for_launch(&self) -> Result<bool, CallbackFailure>;
    /// Original normal paused-launch suffix visits every DisplayContent's AppTransition.
    #[cfg(target_os = "android")]
    fn execute_app_transitions_for_launch(&self) -> Result<(), CallbackFailure>;
    /// Original START_HOME_MSG callback, traversing this same Root's empty displays.
    #[cfg(target_os = "android")]
    fn start_home_on_empty_displays_for_launch(&self, reason: &str) -> Result<(), CallbackFailure>;
    /// Original reportResumedActivityLocked's null-starting visibility update.
    #[cfg(target_os = "android")]
    fn ensure_activities_visible_after_resume_for_launch(&self) -> Result<(), CallbackFailure>;
    /// Root.mCurrentUser read by ActivityTaskSupervisor.getNextTaskIdForUser() at Task.Builder's
    /// allocation point, rather than a second ATMS user cache.
    fn current_user(&self) -> Result<i32, String>;
    /// Root.anyTaskForId(id, MATCH_ATTACHED_TASK_OR_RECENT_TASKS) after the RecentTasks check.
    fn has_attached_or_recent_task_id(&self, task_id: i32) -> Result<bool, String>;
    /// Retains the actual focused root Task across both live top-resumed reads and callbacks.
    #[cfg(target_os = "android")]
    fn focused_root_task_for_top_resumed(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure>;
    /// Root.hasAwakeDisplay dynamically evaluates its current DisplayContent children.
    fn has_awake_display(&self) -> Result<bool, String>;
    /// Root.applySleepTokens visits each live display even when no transition is needed.
    #[cfg(not(target_os = "android"))]
    fn apply_sleep_tokens(&self, apply_to_root_tasks: bool) -> Result<(), String>;
    /// Android effects retain the original failure across sleep callbacks.
    #[cfg(target_os = "android")]
    fn apply_sleep_tokens(&self, apply_to_root_tasks: bool) -> Result<(), CallbackFailure>;
    /// Original reverse-z root-task sleep traversal, not a cached task count.
    #[cfg(target_os = "android")]
    fn put_tasks_to_sleep(&self, allow_delay: bool, shutting_down: bool) -> Result<bool, CallbackFailure>;
    /// Recomputes the real task rank after sleep or a committed transient launch.
    #[cfg(target_os = "android")]
    fn rank_task_layers(&self) -> Result<(), CallbackFailure>;
    /// Original focused resumed/pausing/running query at time-tracker evaluation.
    #[cfg(target_os = "android")]
    fn top_resumed_activity_for_sleep(&self) -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Original Root.forAllLeafTaskFragments predicate under ATMS.mGlobalLock. TaskSupervisor
    /// retains this exact Root as its base trait object; policy calls stay in live tree order.
    #[cfg(target_os = "android")]
    fn get_task_to_show_permission_dialog_on(&self, package: &str, uid: i32,
        policy: &dyn ActivityTaskNotificationDialogPolicy)
        -> Result<i32, native_framework::native_handler_runtime::CallbackFailure>;
}

/// The TaskInfo subset read by PermissionPolicy's notification-dialog branch. WMS fills this
/// from the same live Task/ActivityRecord tree under ATMS.mGlobalLock, not TaskHierarchy.
#[cfg(target_os = "android")]
pub struct NotificationDialogTaskInfo {
    /// Original Task ID.
    pub task_id: i32,
    /// TaskInfo.baseIntent, cloned at the original snapshot point.
    pub base_intent: native_framework::native_intent::Intent,
    /// TaskInfo.baseActivity package; null remains distinguishable.
    pub base_activity_package: Option<String>,
    /// TaskInfo.topActivityInfo.name; null remains distinguishable.
    pub top_activity_name: Option<String>,
    /// Non-finishing ActivityRecords counted by TaskInfoHelper.
    pub num_activities: usize,
    /// Task.isFocused from DisplayContent.mFocusedApp.
    pub focused: bool,
    /// Task.hasVisibleChildren, not ActivityRecord.mVisibleRequested.
    pub visible: bool,
    /// Whether TaskInfoHelper found a non-finishing top ActivityRecord.
    pub running: bool,
}

/// Policy decision remains in the one PermissionPolicyInternal owner. WMS only traverses its
/// live tree and calls these methods at RootWindowContainer's original predicate slots.
#[cfg(target_os = "android")]
pub trait ActivityTaskNotificationDialogPolicy: Send + Sync {
    /// Called for each canBeTopRunning && visibleRequested ActivityRecord before UID matching.
    fn is_intent_to_permission_dialog(&self, intent: &native_framework::native_intent::Intent)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Called only after the first qualifying record in a leaf Task matches package and UID.
    fn should_show_notification_dialog_for_task(&self, task: &NotificationDialogTaskInfo,
        current_package: &str, calling_package: Option<&str>,
        intent: &native_framework::native_intent::Intent, activity_name: &str)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
}

#[cfg(target_os = "android")]
impl ActivityTaskNotificationDialogPolicy for
    crate::native_permission_policy_internal_client::PermissionPolicyInternal {
    fn is_intent_to_permission_dialog(&self, intent: &native_framework::native_intent::Intent)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        self.is_intent_to_permission_dialog(intent.action.as_deref(),
            intent.package_name.as_deref())
    }

    fn should_show_notification_dialog_for_task(&self, task: &NotificationDialogTaskInfo,
        current_package: &str, calling_package: Option<&str>,
        intent: &native_framework::native_intent::Intent, activity_name: &str)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        use crate::native_permission_policy_internal_client::{NotificationDialogTaskView, TextView};
        const LAUNCHER: &str = "android.intent.category.LAUNCHER";
        const LEANBACK: &str = "android.intent.category.LEANBACK_LAUNCHER";
        const CAR: &str = "android.intent.category.CAR_LAUNCHER";
        let categories = |intent: &native_framework::native_intent::Intent| {
            u8::from(intent.categories.contains(LAUNCHER))
                | (u8::from(intent.categories.contains(LEANBACK)) << 1)
                | (u8::from(intent.categories.contains(CAR)) << 2)
        };
        let view = NotificationDialogTaskView {
            task_id: task.task_id, focused: task.focused, visible: task.visible,
            running: task.running, num_activities: task.num_activities,
            base_activity_package: TextView::optional(task.base_activity_package.as_deref()),
            top_activity_name: TextView::optional(task.top_activity_name.as_deref()),
            base_intent_action: TextView::optional(task.base_intent.action.as_deref()),
            base_launcher_categories: categories(&task.base_intent),
            base_filter_equals_current: task.base_intent.filter_equals(intent),
        };
        self.should_show_notification_dialog_for_task(&view, current_package,
            calling_package, intent.action.as_deref(), categories(intent), activity_name)
    }
}

/// ATMS.initialize retains AMS's already-constructed IntentFirewall. The callback consults that
/// one live rule/Package source at ActivityStarter.executeRequest; it is not a copied rule set.
#[cfg(target_os = "android")]
pub trait ActivityTaskIntentFirewall: Send + Sync + 'static {
    /// Original IntentFirewall.checkStartActivity for the selected ActivityInfo application.
    fn check_start_activity(&self, component: &native_framework::native_intent::ComponentName,
        intent: &native_framework::native_intent::Intent, calling_uid: i32, calling_pid: i32,
        receiving_uid: i32) -> Result<bool, CallbackFailure>;
}

#[cfg(target_os = "android")]
impl<F> ActivityTaskIntentFirewall for F where F: Fn(&native_framework::native_intent::ComponentName,
    &native_framework::native_intent::Intent, i32, i32, i32) -> Result<bool, CallbackFailure> + Send + Sync + 'static {
    fn check_start_activity(&self, component: &native_framework::native_intent::ComponentName,
        intent: &native_framework::native_intent::Intent, calling_uid: i32, calling_pid: i32,
        receiving_uid: i32) -> Result<bool, CallbackFailure> {
        self(component, intent, calling_uid, calling_pid, receiving_uid)
    }
}

/// Original WMS Task identity selected by ATMS.getTopDisplayFocusedRootTask. The current
/// constructor's empty Home Task has no running ActivityRecord; later records remain live.
#[cfg(target_os = "android")]
pub trait ActivityTaskConfigurationRootTask: Send + Sync + 'static {
    /// Original Task.unhandledBackLocked on this same focused Task allocation.
    fn unhandled_back(&self) -> Result<(), CallbackFailure>;
    /// Same top-running Record, retaining owned failures for the live Launch/config caller.
    fn top_running_configuration_activity(&self)
        -> Result<Option<Arc<dyn ActivityTaskConfigurationActivity>>, CallbackFailure>;
    /// Starter.execute writes this same Task's original configuration-change flag.
    fn set_config_will_change(&self, changing: bool);

}

/// Original ActivityRecord retained across ensureActivityConfiguration and the following Root
/// visibility update. The two calls must use the same record, including after reentry.
#[cfg(target_os = "android")]
pub trait ActivityTaskConfigurationActivity: Send + Sync + 'static {
    /// Pure owner projection of this allocation for WMS's same-record visibility receiver.
    fn configuration_record_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
    /// Original non-ignore-visibility overload, with the original owned failure intact.
    fn ensure_configuration_for_launch(&self, changes: u32, preserve_window: bool)
        -> Result<bool, CallbackFailure>;

}

/// Original dumpActivity arguments selected by server text reporting; never stored/queued.
#[cfg(target_os="android")]
pub struct ActivityHistoryDump<'a> {
    /// Original index in the actual retained list.
    pub index:usize,
    /// Original caller prefix.
    pub prefix:&'a [u16],
    /// Original Hist/Fin/Stop label.
    pub label:&'a [u16],
    /// Original complete argument.
    pub complete:bool,
    /// Original brief argument.
    pub brief:bool,
    /// Original first-entry blank line.
    pub need_newline:bool,
    /// Selected original header Runnable's text; None after its first invocation.
    pub header:Option<&'a [u16]>,
    /// Same actual previous Task, retained over output/callback/failure RETURN.
    pub last_task:Option<&'a Arc<dyn ActivityTaskStarterTask>>,
}

/// ActivityStarter's retained original WMS ActivityRecord. This platform-only projection
/// erases the concrete Rust crate type, not the record, its fields or its authority.
#[cfg(target_os = "android")]
pub trait ActivityTaskStarterRecord: Send + Sync + 'static {
    /// Marks the original ActivityRecord for a visible launch underneath an active dream.
    fn mark_launch_behind_dream(&self);
    /// The WM ActivityRecord allocation behind this ATMS view, for WM-owned hierarchy reads.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Original ActivityRecord focus movement, retaining this same record.
    #[cfg(target_os="android")]
    fn move_focusable_to_top_for_focus(self:Arc<Self>,reason:&str)->Result<bool,CallbackFailure>;
    /// Original ActivityRecord focusable predicate.
    #[cfg(target_os="android")]
    fn focusable_for_task_focus(&self)->Result<bool,CallbackFailure>;
    /// Original nullable parent TaskFragment embedding predicate.
    #[cfg(target_os="android")]
    fn embedded_parent_for_task_focus(&self)->Result<bool,CallbackFailure>;

    /// Original same ActivityRecord.dump(prefix,true), with no copied Record state.
    fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>;

    /// Same original ActivityRecord.dumpActivity, selected client=false/no package filter.
    fn dump_history_entry_for_anr(self:Arc<Self>,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,options:&ActivityHistoryDump<'_>)
        ->Result<bool,CallbackFailure>;

    /// Original actual DisplayContent CLOSE/APP_CRASHED transition after detaching this record.
    fn request_close_transition_for_app_crash(&self) -> Result<(), CallbackFailure>;
    /// Original destroyIfPossible on this same retained ActivityRecord.
    fn destroy_if_possible_for_app_crash(self: Arc<Self>, reason: &str)
        -> Result<bool, CallbackFailure>;
    /// Original nullable ActivityRecord.app field, retaining its same WPC allocation.
    fn window_process(&self) -> Option<Arc<ActivityTaskWindowProcessController>>;
    /// Original WPC removal prefix and same ActivityRecord/TaskFragment death cleanup.
    fn make_finishing_for_process_death(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Handles same Record and TaskFragment death, returning original visible/pausing result.
    fn handle_process_death(self: Arc<Self>, process: &Arc<ActivityTaskWindowProcessController>)
        -> Result<bool, CallbackFailure>;
    /// Cancels this same Record's original idle, pause, stop, destroy and launch-tick timeouts.
    fn remove_timeouts_for_process_death(&self) -> Result<(), CallbackFailure>;
    /// Same ActivityRecord appTimeTracker field, not a task or ATMS snapshot.
    fn app_time_tracker_for_resume(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>>;
    /// Original non-standard Task branch clears this Record's tracker field.
    fn clear_app_time_tracker_for_resume(&self);
    /// Same ActivityRecord voiceSession fallback when its previous Task has none.
    fn voice_session_for_resume(&self) -> Option<binder::SpIBinder>;
    /// Original immutable user identity read at the profile/event points.
    fn user_id_for_resume(&self) -> i32;
    /// Reads the original immersive flag before the UpdateLock Runnable is posted.
    fn immersive_for_resume(&self) -> bool;
    /// Original transition-controller query on this same ActivityRecord allocation.
    fn is_transient_collect_for_resume(&self) -> Result<bool, CallbackFailure>;
    /// Sets focused app on this Record's actual DisplayContent.
    fn set_focused_app_for_resume(self: Arc<Self>) -> Result<bool, CallbackFailure>;
    /// Calls the actual WMS focus receiver after a focused-app change.
    fn update_focused_window_for_resume(&self) -> Result<(), CallbackFailure>;
    /// Original attached-to-process guard, pending-top handoff and single client callback.
    fn schedule_top_resumed_activity_changed(&self, on_top: bool)
        -> Result<bool, CallbackFailure>;
    /// Same Record's timestamp, assigned before Supervisor posts its timeout Message.
    fn set_top_resumed_state_loss_time(&self, time: i64);
    /// Live timeout read of the original Record field.
    fn top_resumed_state_loss_time(&self) -> i64;
    /// Original Message.obj identity shared with this same Record's other H messages.
    fn top_resumed_message_object_raw(&self) -> u64;
    /// Original ActivityRecord.toString at logging argument evaluation.
    fn top_resumed_record_string(&self) -> Result<String, CallbackFailure>;
    /// Borrows this Record's live nullable app at the original timeout helper read point.
    fn process_for_input_dispatching_timeout(&self)
        -> Option<Arc<ActivityTaskWindowProcessController>>;
    /// The original freeze predicate reads Record.app before the supplied process.
    fn start_freezing_screen_for_launch(&self, process: &Arc<ActivityTaskWindowProcessController>,
        config_changes: i32) -> Result<(), CallbackFailure>;
    /// Retains this same Record across its original launch-tick Handler post.
    fn start_launch_ticking(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// The uptime write precedes the original WPC association and its callbacks.
    fn set_last_launch_time_for_launch(&self, time: i64);
    /// Original same-Record setProcess, including its Task and listener associations.
    fn set_launch_process(self: Arc<Self>, process: Arc<ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure>;
    /// Compatibility is queried only after the actual process association is committed.
    fn can_resume_by_compat_for_launch(&self) -> Result<bool, CallbackFailure>;
    /// KeyguardController's original ActivityRecord query, before allowMoveToFront.
    fn check_keyguard_visibility_for_launch(&self) -> Result<bool, CallbackFailure>;
    /// Same ActivityRecord window traversal and pending-relaunch cached flag.
    fn contains_dismiss_keyguard_for_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Original mTurnScreenOn || containsTurnScreenOnWindow short circuit.
    fn turn_screen_on_flag_for_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Same Record's independent one-launch capability.
    fn current_launch_can_turn_screen_on_for_keyguard(&self) -> bool;
    /// Clears the same capability only after the original wakeUp call returns normally.
    fn set_current_launch_can_turn_screen_on_for_keyguard(&self, value: bool);
    /// Original constructor's ActivityOptions.getDismissKeyguard result.
    fn dismiss_keyguard_request_for_keyguard(&self) -> bool;
    /// KeyguardDisplayState resets the actual ActivityRecord field after evaluating it.
    fn clear_dismiss_keyguard_request_for_keyguard(&self);
    /// Same ActivityRecord's embedded/pinned/inherited show-when-locked predicate.
    fn can_show_when_locked_for_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Original ActivityRecord.fillsParent, at the wallpaper occlusion gate.
    fn fills_parent_for_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Reads the same nullable mPendingOptions object, not a request snapshot.
    fn allow_move_to_front_for_launch(&self) -> bool;
    /// Original setVisibility on the same Record and its attached windows.
    fn set_visibility_for_launch(self: Arc<Self>, visible: bool) -> Result<(), CallbackFailure>;
    /// Same Record token used as ClientTransaction's target, not its Task's RemoteToken.
    fn token_for_launch(&self) -> binder::SpIBinder;
    /// ActivityRecord.deliverNewIntentLocked after the original grant and referrer checks.
    fn deliver_new_intent_for_launch(&self,
        intent: Arc<Mutex<native_framework::native_intent::ParcelledIntent>>, referrer: Option<Vec<u16>>)
        -> Result<(), CallbackFailure>;
    /// Existing starting-window overload after a reused task moves up the stack.
    fn show_starting_window_for_recycle(&self) -> Result<(), CallbackFailure>;
    /// Same allocation identity used by this Record's existing EventLog projection.
    fn identity_for_launch(&self) -> i32;
    /// Copies actual global/merged override and commits lastReported before sending.
    fn prepare_reported_configuration_for_launch(&self,
        process: &native_framework::native_configuration::Configuration)
        -> Result<native_framework::native_configuration::MergedConfiguration, CallbackFailure>;
    /// Null lists when not resuming; otherwise retain the actual lists without clearing them.
    fn pending_lists_for_launch(&self, and_resume: bool) -> (
        Option<Vec<Option<Arc<native_framework::native_application_thread_client::
            launch_activity_transport::ActivityResultInfo>>>>,
        Option<Vec<Option<Arc<native_framework::native_application_thread_client::
            launch_activity_transport::ReferrerIntent>>>>);
    /// Original saved Bundle remains its same allocating-owner Parcel body.
    fn saved_state_for_launch(&self) -> Option<native_framework::native_bundle_object::BundleReference>;
    /// Original nullable persistent state is independent of the ordinary saved Bundle.
    fn persistent_state_for_launch(&self)
        -> Option<native_framework::native_persistable_bundle::PersistableBundle>;
    /// Commits pendingOptions=null before the later ProfilerInfo parameter is evaluated.
    fn take_options_for_launch(&self) -> Result<Option<
        native_framework::native_activity_options::ActivityOptionsReference>, CallbackFailure>;
    /// Actual launch referrer with the original same-PM visibility filter.
    fn filtered_referrer_for_launch(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Original starting-data/display transition direction evaluated before item parameters.
    fn is_transition_forward_for_launch(&self) -> Result<bool, CallbackFailure>;
    /// Actual attached TaskFragment token, which is not its organizer RemoteToken.
    fn task_fragment_token_for_launch(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure>;
    /// Same constructor-created assist and shareable tokens, queried separately in arg order.
    fn assist_token_for_launch(&self) -> binder::SpIBinder;
    /// Same original shareable Activity token, independent of the assist token.
    fn shareable_token_for_launch(&self) -> binder::SpIBinder;
    /// Actual bubble bit written by the ActivityOptions constructor path.
    fn launched_from_bubble_for_launch(&self) -> bool;
    /// The original ResumeActivityItem compatibility focus argument, evaluated only on resume.
    fn should_send_compat_fake_focus_for_launch(&self) -> Result<bool, CallbackFailure>;
    /// Original launchCount increment after the first-launch controller selection.
    fn increment_launch_count_for_launch(&self);
    /// Same ActivityRecord.launchFailed, read only by the original RemoteException catch.
    fn launch_failed_for_launch(&self) -> bool;
    /// First remote failure and successful launch write this same original field.
    fn set_launch_failed_for_launch(&self, failed: bool);
    /// Original forceNewConfig=false immediately before AppWarnings.onStartActivity.
    fn clear_force_new_config_for_launch(&self);
    /// Original WPC.stopFreezingActivities visit on this same ActivityRecord.
    fn stop_freezing_screen_for_error(&self) -> Result<(),CallbackFailure>;
    /// First RemoteException detaches this same Record; it does not finish its Task.
    fn detach_from_process_after_launch_failure(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Original non-resumed launch state write, including same-Record state callbacks.
    fn set_paused_after_launch(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// WM_RESTART_ACTIVITY contains the original four fields, unlike WM_CREATE_ACTIVITY.
    fn log_restart_activity_for_launch(&self, task: &Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure>;
    /// Original getOrganizedTaskFragment nullable read and dispatch before launch publication.
    fn dispatch_pending_task_fragment_info_for_launch(&self) -> Result<(), CallbackFailure>;
    /// Original RootWindowContainer.topRunningActivity allocation identity.
    fn is_top_running_activity(&self) -> Result<bool, CallbackFailure>;
    /// Original isInTransition && nullable Task && !Task.isForceHidden, in that order.
    fn animating_for_stopping(&self) -> Result<bool, CallbackFailure>;
    /// Reads the actual attached DisplayContent's sleep tokens at this visit.
    fn display_swapping_for_stopping(&self) -> Result<bool, CallbackFailure>;
    /// Original PAUSING state test, not the WPC's combined pausing/paused predicate.
    fn is_pausing_for_stopping(&self) -> bool;
    /// Original inHistory/finishing choice after this Record leaves mStoppingActivities.
    fn process_stopping_from_idle(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure>;
    /// Task removal consumes existing stopping activities before finishing the whole task.
    fn stop_for_task_removal(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Original inHistory guard after mFinishingActivities has been cleared.
    fn process_finishing_from_idle(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure>;
    /// Original lastLaunchTime, assigned by realStartActivity before WPC membership.
    fn last_launch_time_for_process(&self) -> i64;
    /// Original finishing field used to choose WPC's configuration source.
    fn is_finishing_for_process(&self) -> bool;
    /// Original attached display ID; INVALID_DISPLAY retains the default device ID.
    fn display_id_for_process_configuration(&self) -> Result<i32, String>;
    /// Original ConfigurationContainer listener membership, by WPC allocation identity.
    fn contains_process_configuration_listener(&self,
        process: &window_process_controller::ActivityTaskWindowProcessController) -> bool;
    /// Adds the same WPC to this Record's original listener list and dispatches current config.
    fn register_process_configuration_listener(&self,
        process: Arc<window_process_controller::ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure>;
    /// Removes only this WPC's original listener association.
    fn unregister_process_configuration_listener(&self,
        process: &window_process_controller::ActivityTaskWindowProcessController);
    /// Original ActivityRecord.isInterestingToUserLocked; nowVisible is not WindowToken.mVisible.
    fn is_interesting_to_user_for_anr(&self) -> bool;
    /// WPC's ordered read of this Record's original visibility, lifecycle and Task layer rank.
    /// Tuple: windowVisible, requested, resumed, pausingOrPaused, stopping, finishing, taskLayer.
    fn process_activity_state(&self) -> Result<(bool, bool, bool, bool, bool, bool, Option<i32>),
        CallbackFailure>;
    /// Immediate selected ActivityInfo value; the owner retains the original mutable object.
    fn activity_info(&self) -> native_package_manager_internal_client::ResolvedActivity;
    /// Retains the original selected ActivityInfo object through ATMS.mH, not a new
    /// Package query or a snapshot fabricated by the process-start sender.
    fn activity_info_reference(&self)
        -> Arc<Mutex<native_package_manager_internal_client::ResolvedActivity>>;
    /// Constructor-resolved r.processName, which may differ from manifest processName.
    fn process_name(&self) -> Result<String, CallbackFailure>;
    /// Original Intent.getComponent at message construction; the owned value is retained.
    fn intent_component(&self)
        -> Result<Option<native_framework::native_intent::ComponentName>, CallbackFailure>;
    /// Same mutable Intent object read around the original PackageManager callback.
    fn intent_reference(&self) -> Arc<Mutex<native_framework::native_intent::ParcelledIntent>>;
    /// Original noDisplay/keyguard guards before the per-display visibility owner is notified.
    fn notify_unknown_visibility_launched(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Original ActivityRecord activity type, not the request's desired type.
    fn activity_type(&self) -> i32;
    /// Original constructor-resolved launchMode, which is distinct from raw ActivityInfo.
    fn launch_mode(&self) -> Result<i32, native_framework::native_handler_runtime::CallbackFailure>;
    /// Privilege-normalized ActivityRecord lockTaskLaunchMode.
    fn lock_task_launch_mode(&self) -> i32;
    /// Original visibility predicate, including the real UserManager LocalService query.
    fn show_to_current_user(&self) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// setInitialState writes delayedResume only on the original hidden/behind branch.
    fn set_delayed_resume(&self, delayed: bool);
    /// Original delayedResume field, tested before the top-running User query.
    fn delayed_resume(&self) -> bool;
    /// Reads this same ActivityRecord's original app/thread attachment.
    fn attached_to_process(&self) -> Result<bool, CallbackFailure>;
    /// Original queued ActivityRecord.updateMultiWindowMode callback, not a task DTO update.
    fn update_multi_window_mode(&self) -> Result<(), CallbackFailure>;
    /// Original create-activity EventLog payload on the same Record.
    fn log_start_activity(&self, event: i32, task: &Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure>;
    /// Same nullable Task after original WindowContainer attachment.
    fn task(&self) -> Result<Option<Arc<dyn ActivityTaskStarterTask>>,
        native_framework::native_handler_runtime::CallbackFailure>;
    /// Returns the same Arc allocation for WMS's concrete-class operations. Only the original
    /// ActivityRecord implements this interface; this is not a Binder payload/record registry.
    fn into_wms_activity_record(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
    /// Original effective component/user/window-layout affinity for restored launch bounds.
    fn launch_params_persistence_identity(&self)
        -> Result<(Option<native_framework::native_intent::Utf16ComponentName>, i32,
            Option<Vec<u16>>), native_framework::native_handler_runtime::CallbackFailure>;
    /// Original requestedVrComponent nullable guard after all launch modifiers.
    fn has_requested_vr_component(&self) -> bool;
    /// Original getUriPermissionsLocked lazily constructs one same-Record owner.
    fn uri_permission_owner(self: Arc<Self>)
        -> Result<crate::native_uri_grants::UriPermissionOwnerReference, CallbackFailure>;
    /// Original TransitionController receives this same WindowContainer identity.
    fn window_container_identity(self: Arc<Self>)
        -> Arc<dyn native_framework::native_window_container_token_client::WindowContainerIdentity>;
    /// Original ActivityRecord when it participates in a live WindowContainer transition.
    fn transition_participant(self: Arc<Self>) -> Result<Arc<dyn ActivityTaskTransitionParticipant>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ActivityRecord transition receiver is unavailable")))
    }
    /// Original lifecycle state, not inferred from APP attachment or visibility.
    fn is_resumed(&self) -> bool;
    /// Original Task overlay and PiP launch value reads, independent of APP capability.
    fn is_task_overlay(&self) -> bool;
    /// Original PictureInPictureParams Builder-owned nullable Boolean decision.
    fn is_launch_into_pip(&self) -> bool;
    /// Original launchedFromUid, not the Activity's application UID.
    fn launched_from_uid(&self) -> Result<i32, CallbackFailure>;
    /// Original display-change predicate reads the same last-reported field.
    fn should_update_configuration_for_display_changed(&self) -> Result<bool, CallbackFailure>;
    /// Original finishIfPossible cleanup when Starter fails after Task attachment.
    fn finish_if_possible(self: Arc<Self>, reason: &str, oom_adjustment: bool)
        -> Result<i32, CallbackFailure>;
    /// Same original WindowContainer parent, independent of the nullable Task getter.
    fn has_parent_for_start(&self) -> bool;
    /// Original app field at the metrics query point; not a process-name snapshot.
    fn process_for_metrics(&self) -> Option<Arc<ActivityTaskWindowProcessController>>;
    /// Window visibility and reported-drawn are independent original fields.
    fn is_reported_drawn(&self) -> bool;
    /// Original WindowToken.mVisible read used by launch metrics.
    fn is_visible_for_metrics(&self) -> bool;
    /// Original WindowContainer.mVisibleRequested read used by launch metrics.
    fn is_visible_requested_for_metrics(&self) -> bool;
    /// Original ActivityRecord.mAppStopped, not inferred from lifecycle.
    fn is_app_stopped_for_metrics(&self) -> bool;
    /// Original selected component, independent of an Intent mutation.
    fn component_for_metrics(&self) -> Result<native_framework::native_intent::ComponentName, CallbackFailure>;
    /// Original attached DisplayContent sleeping query.
    fn display_sleeping_for_metrics(&self) -> Result<bool, CallbackFailure>;
    /// Same Arc identity retained by ActivityMetricsLogger's TransitionInfo.
    fn metrics_record(self: Arc<Self>) -> Arc<dyn launch_observer::ActivityMetricsRecord>;
}

/// The original Task retained by ActivityStarter. Each method is a real Task operation
/// on the same WMS allocation; this projection has no task map or copied authority.
#[cfg(target_os = "android")]
pub trait ActivityTaskStarterTask: Send + Sync + 'static {
    /// The original root Activity selection, ignoring relinquish identity.
    fn root_activity_for_recents(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Exact Task.intent (omitting the getBaseIntent() fallback to affinity Intent).
    fn intent_for_recents_activation(&self)
        -> Result<Option<Arc<Mutex<native_framework::native_intent::ParcelledIntent>>>, CallbackFailure>;
    /// The launch identity persisted on this Task. ActivityStarter uses it when the Task
    /// has no root Activity to resume.
    fn origin_for_recents_activation(&self) -> Result<recents_activation::HistoryLaunchOrigin, CallbackFailure>;
    /// ActivityStarter.computeLaunchingTaskFlags sets this Task's base Intent from the new root.
    fn set_intent_for_recents_activation(self: Arc<Self>,
        activity: &Arc<dyn ActivityTaskStarterRecord>) -> Result<(), CallbackFailure>;
    /// Validate the selected task's display/root against the checked options before moving.
    fn resolve_placement_for_recents(self: Arc<Self>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure>;
    /// Original TaskSupervisor/Task move-to-front suffix on the selected hierarchy.
    fn move_to_front_from_recents(self: Arc<Self>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure>;
    /// TaskDisplayArea's root Home visibility for ActivityStarter restart callbacks.
    fn home_task_visible_for_restart(&self) -> Result<bool, CallbackFailure>;
    /// Original Task visibility used by takeTaskSnapshot on its actual children.
    fn is_visible_for_snapshot(&self) -> Result<bool, CallbackFailure>;
    /// Original WMS TaskSnapshotController operation on this same Task instance.
    fn take_task_snapshot(&self, update_cache: bool)
        -> Result<Option<Arc<native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot>>, CallbackFailure>;
    /// Original Task.isActivityTypeStandard, including inherited activity type.
    fn is_activity_type_standard_for_resume(&self) -> bool;
    /// Same Task voiceSession field at the last-resumed voice fallback read.
    fn voice_session_for_resume(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure>;
    /// Live original Task.getTopResumedActivity on this retained Task allocation.
    fn top_resumed_activity(&self) -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Same Task's nullable voice interactor; no inference from ActivityInfo or Home type.
    fn voice_interactor_for_launch(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure>;
    /// Original Task.mLockTaskAuth is read before LockTaskController's live mode state.
    fn lock_task_auth_for_launch(&self) -> Result<LockTaskAuth, CallbackFailure>;
    /// Original getBottomMostActivity traverses this same Task's current descendants.
    fn bottom_most_activity_for_launch(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Original minimalResumeActivityLocked writes RESUMED then calls completeResumeLocked.
    fn minimal_resume_activity_for_launch(self: Arc<Self>,
        activity: &Arc<dyn ActivityTaskStarterRecord>) -> Result<(), CallbackFailure>;
    /// Same root Task's actual display-area allResumedActivitiesComplete predicate.
    fn all_resumed_complete_in_display_area_for_launch(&self) -> Result<bool, CallbackFailure>;
    /// Same Task.mKillProcessesOnDestroyed flag, written by deferred removeTask.
    fn kill_processes_on_destroyed(&self) -> Result<bool, CallbackFailure>;
    /// Original Task flag, cleared by the timeout or matching destroy acknowledgement.
    fn set_kill_processes_on_destroyed(&self, value: bool) -> Result<(), CallbackFailure>;
    /// The same Task identity for Handler's removeMessages(what, task).
    fn removal_message_object(&self) -> native_framework::native_handler_runtime::ObjectToken;
    /// Original deferral gate based on this Task's actual top ActivityRecord.
    fn wait_for_destroy_before_killing_processes(&self) -> Result<bool, CallbackFailure>;
    /// Original move-to-close request on this Task's current TransitionController.
    fn request_close_transition_for_removal(&self) -> Result<(), CallbackFailure>;
    /// Same leaf/parent distinction, keeping active children with WMS.
    fn is_leaf_for_removal(&self) -> Result<bool, CallbackFailure>;
    /// Original forAllLeafTasks, top to bottom, on the actual hierarchy.
    fn leaf_tasks_for_removal(self: Arc<Self>) -> Result<Vec<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure>;
    /// Original getTopNonFinishingActivity check for RunningTasks.
    #[cfg(target_os = "android")]
    fn has_non_finishing_activity_for_running_tasks(&self) -> Result<bool, CallbackFailure>;
    /// Task effective UID and user used by the original query permissions.
    #[cfg(target_os = "android")]
    fn owner_for_running_tasks(&self) -> Result<(i32, i32), CallbackFailure>;
    /// Original WindowContainer visibility, under the same global monitor.
    #[cfg(target_os = "android")]
    fn visible_for_running_tasks(&self) -> Result<bool, CallbackFailure>;
    /// Original TaskInfo snapshot, with query-specific activity time and redaction.
    #[cfg(target_os = "android")]
    fn running_task_info(&self, keep_intent_extra: bool, allowed: bool, visible_active_time: Option<i64>)
        -> Result<Arc<TaskDescriptionInfo>, CallbackFailure>;
    /// Original WMS surface transaction around removal of a root task.
    fn in_surface_transaction_for_root_removal(&self, action: &mut dyn FnMut() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure>;
    /// Original Task.mInRemoveTask recursion flag.
    fn in_remove_task(&self) -> Result<bool, CallbackFailure>;
    /// Updates the same Task recursion flag, with no TaskHierarchy projection.
    fn set_in_remove_task(&self, value: bool) -> Result<(), CallbackFailure>;
    /// Finishes or destroys real ActivityRecords, in the original bottom-to-top order.
    fn remove_activities_for_recents(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure>;
    /// Original mIntent or affinity intent, copied only when posted to AMS.
    fn base_intent_for_removal(&self)
        -> Result<Option<native_framework::native_intent::ParcelledIntent>, CallbackFailure>;
    /// Original nullable child-PiP relation followed before removing activities.
    fn child_pinned_task_for_removal(&self) -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure>;
    /// Original Task.clearRootProcess for WPC's process-death recent-task traversal.
    fn clear_root_process(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Original stable mTaskId, used by the existing RecentTasks ID lookup.
    fn launch_task_id(&self) -> i32;
    /// Reads the same Task's fields for RecentTasks.add; the list retains this Task.
    fn recent_task_properties(&self) -> Result<RecentTaskProperties, CallbackFailure>;
    /// Original task fields read after the visibility, range and user gates.
    fn recent_task_eligibility(&self) -> Result<RecentTaskEligibility, CallbackFailure>;
    /// Original getBaseIntent flags, including the affinity-Intent fallback.
    fn base_intent_flags_for_recents(&self) -> Result<u32, CallbackFailure>;
    /// Original isAlwaysOnTopWhenVisible, without applying Task force-hidden flags.
    fn always_on_top_when_visible_for_recents(&self) -> Result<bool, CallbackFailure>;
    /// Original DisplayContent display policy or the no-display branch.
    fn can_show_in_host_recents(&self) -> Result<bool, CallbackFailure>;
    /// Original default-display predicate on this Task.
    fn is_on_home_display_for_recents(&self) -> Result<bool, CallbackFailure>;
    /// Original mChildPipActivity or its canonical cleared state.
    fn has_child_pip_activity_for_recents(&self) -> Result<bool, CallbackFailure>;
    /// Original elapsed realtime since the same Task's last active time.
    fn inactive_duration_for_recents(&self) -> Result<i64, CallbackFailure>;
    /// Original position-based trimmability, using the same TaskDisplayArea Home.
    fn is_trimmable_for_recents(self: Arc<Self>) -> Result<bool, CallbackFailure>;
    /// Same Task's RecentTaskInfo snapshot with the original access-dependent redaction.
    fn recent_task_info(&self, get_tasks_allowed: bool) -> Result<Arc<
        native_framework::native_activity_task_manager_framework::recent_task_info::RecentTaskInfo>,
        CallbackFailure>;
    /// Original WindowContainer.hasChild, including finishing descendants, at eviction.
    fn has_children_for_recents(&self) -> Result<bool, CallbackFailure>;
    /// Original mutable Task.inRecents, not membership inferred by task ID.
    fn set_in_recents(&self, in_recents: bool) -> Result<(), CallbackFailure>;
    /// Original Task.isAvailable after Package revalidates a restored task.
    fn set_available_for_recents(&self, available: bool) -> Result<(), CallbackFailure>;
    /// Both original affiliate links and their matching persisted IDs.
    fn set_recent_task_affiliates(
        &self,
        previous: Option<Arc<dyn ActivityTaskStarterTask>>,
        next: Option<Arc<dyn ActivityTaskStarterTask>>,
    ) -> Result<(), CallbackFailure>;
    /// TaskWriteQueueItem obtains the original snapshot under the WM monitor.
    fn serialize_task_for_persister(&self) -> Result<Option<(i32, i32, Vec<u8>)>, CallbackFailure>;
    /// Original Task.removedFromRecents, including snapshot cleanup after membership removal.
    fn removed_from_recents(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Original elapsed-realtime writer invoked by Supervisor's RecentTasks callback.
    fn touch_active_time(&self) -> Result<(), CallbackFailure>;
    /// Shares this same Task for LaunchParams calculation.
    fn launch_task(self: Arc<Self>) -> Arc<dyn launch_params::LaunchTask>;
    /// Same Task ancestor returned by getRootTask.
    fn root_task(self: Arc<Self>) -> Result<Arc<dyn ActivityTaskStarterTask>,
        native_framework::native_handler_runtime::CallbackFailure>;
    /// Original getTopLeafTask returns this Task when there is no Task child.
    fn top_leaf_task(self: Arc<Self>) -> Result<Arc<dyn ActivityTaskStarterTask>,
        native_framework::native_handler_runtime::CallbackFailure>;
    /// Original activity traversal tests the stored ActivityInfo uid, including finishing rows.
    fn is_uid_present(&self, uid: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original top non-finishing activity, null for the newly created empty HOME root.
    fn top_non_finishing_activity(&self) -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>,
        native_framework::native_handler_runtime::CallbackFailure>;
    /// Default getTopNonFinishingActivity(true), including task overlays.
    fn top_non_finishing_activity_including_overlays(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Original tree-weight guard and removal for an oversized launch target.
    fn remove_if_over_launch_weight(self: Arc<Self>) -> Result<bool, CallbackFailure>;
    /// Original non-delayed top-running traversal; excludes `not_top` by identity.
    fn top_running_non_delayed_activity(&self, not_top: Option<&Arc<dyn ActivityTaskStarterRecord>>)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Original create-task EventLog payload before create-activity logging.
    fn log_create_task(self: Arc<Self>, user_id: i32) -> Result<(), CallbackFailure>;
    /// Original reuseOrCreateTask Home branch, including Builder, keyguard and layoutTask.
    fn reuse_or_create_home_task(self: Arc<Self>, activity: &Arc<dyn ActivityTaskStarterRecord>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>, to_top: bool)
        -> Result<Arc<dyn ActivityTaskStarterTask>, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original TaskFragment.addChild publication and descendant notifications.
    fn add_activity(self: Arc<Self>, activity: Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Original full snapshot is evaluated even when no listener is registered.
    fn task_info(&self) -> Result<Arc<TaskDescriptionInfo>, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original Task.isVisible at TransitionInfo construction.
    fn is_visible_for_metrics(&self) -> Result<bool, CallbackFailure>;
    /// Original forAllActivities draw predicate on this Task's live children.
    fn has_activity_to_draw_for_metrics(&self) -> Result<bool, CallbackFailure>;
    /// Original root configuration decides whether layoutTask writes bounds or restore bounds.
    fn in_multi_window_mode(&self) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original setBounds for a multi-window leaf.
    fn set_launch_bounds(&self, bounds: native_framework::native_rect::Rect)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Same Task.mLastNonFullscreenBounds, not a persister or ActivityInfo shadow.
    fn set_last_non_fullscreen_bounds(&self, bounds: native_framework::native_rect::Rect);
    /// Task.moveToFront on this same root and its selected leaf, including parent ordering.
    fn move_to_front(self: Arc<Self>, reason: &str,
        selected: Option<&Arc<dyn ActivityTaskStarterTask>>) -> Result<(), CallbackFailure>;
    /// TaskDisplayArea.isTopRootTask reads its actual last child, not focused-root state.
    fn is_top_root_task_in_display_area(&self) -> Result<bool, CallbackFailure>;
    /// TransitionController.collectExistenceChange for this actual newly created Task.
    fn collect_existence_change(&self) -> Result<(), CallbackFailure>;
    /// Original Task when it is the trigger or an explicit transition participant.
    fn transition_participant(self: Arc<Self>) -> Result<Arc<dyn ActivityTaskTransitionParticipant>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Task transition receiver is unavailable")))
    }
    /// Task.startActivityLocked on Home's actual Record/options and previous top root.
    fn start_home_activity_locked(self: Arc<Self>, activity: Arc<dyn ActivityTaskStarterRecord>,
        previous_top_root: Option<&Arc<dyn ActivityTaskStarterTask>>, new_task: bool,
        is_task_switch: bool,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure>;
    /// Same TaskFragment's last-paused slot and descendant fragment traversal.
    fn clear_last_paused_activity(&self) -> Result<(), CallbackFailure>;
    /// Actual Task top-running predicate after startActivityInner returns.
    fn top_running_activity_for_result(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Same root's focusability test, including its actual top ActivityRecord.
    fn is_top_activity_focusable(&self) -> Result<bool, CallbackFailure>;
    /// Actual WindowContainer parent attachment.
    fn is_attached_for_start(&self) -> Result<bool, CallbackFailure>;
    /// Actual child Activity traversal, including finishing records.
    fn has_activity_for_start(&self) -> Result<bool, CallbackFailure>;
    /// Original TaskFragment organizer-created flag.
    fn created_by_organizer_for_start(&self) -> Result<bool, CallbackFailure>;
    /// Real display transition execution, not successful APP resume.
    fn execute_app_transition_for_start(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Actual non-focusable/overlay visibility branch; same Record tree.
    fn ensure_activities_visible_for_start(&self) -> Result<(), CallbackFailure>;
}

/// Root callbacks reached by `ActivityTaskManagerService.setWindowManager`. WMS supplies the
/// same Root allocation that was attached to TaskSupervisor during Root construction.
#[cfg(target_os = "android")]
pub trait ActivityTaskRootWindowManager: ActivityTaskRootWindowContainer {
    /// WindowManager closes the surfaced client windows, then Root finishes
    /// the activities affected by the original Home-key close reason.
    fn close_system_dialogs_for_home_key(&self, reason: &str) -> Result<(), CallbackFailure>;
    /// Root.anyTaskForId(MATCH_ATTACHED_TASK_ONLY) over its original attached hierarchy.
    fn attached_task_for_focus(&self,id:i32)->Result<Option<Arc<dyn ActivityTaskStarterTask>>,CallbackFailure>;

    /// Original nullable RootTaskInfo over the SAME WMS Root/TDA/Task tree.
    fn get_root_task_info(&self,mode:i32,kind:i32)->Result<Option<Arc<
        native_framework::native_activity_task_manager_framework::root_task_info::RootTaskInfo>>,CallbackFailure>;
    /// Same default-TDA HOME Task topRunningActivity, without creating a Task.
    fn home_activity_for_snapshot(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Finds and preloads an attached target. False means an occluding activity allows a cold preload.
    fn preload_recents_activity(&self, component: Option<&native_framework::native_intent::ComponentName>,
        user_id: i32, activity_type: i32) -> Result<bool, CallbackFailure>;
    /// Creates the real background record and task, then starts its process without resuming it.
    fn start_recents_preload_in_background(&self, request: recents_activation::RecentsPreloadStart)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure>;
    /// Restore the existing Task from RecentTasks into its selected root before launching it.
    fn restore_task_for_recents_launch(&self, task: &Arc<dyn ActivityTaskStarterTask>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure>;
    /// Original Root.onSettingsRetrieved after this ATMS commits windowing capabilities.
    fn on_settings_retrieved(&self) -> Result<(), CallbackFailure>;
    /// WOC lifecycle suffix uses null starting and PRESERVE_WINDOWS on this same Root.
    fn ensure_activities_visible_for_organizer(&self) -> Result<(), CallbackFailure>;
    /// Original child-before-parent reverse traversal of the same display-area tree.
    /// Registration's optional filter runs once on each containing display, before
    /// touching its areas; destroy traverses without a trust test.
    fn for_all_display_areas_for_organizer(&self,
        callback: &mut dyn FnMut(Arc<dyn OrganizedDisplayArea>) -> Result<(), CallbackFailure>,
        display_filter: Option<&mut dyn FnMut(i32, bool) -> Result<bool, CallbackFailure>>)
        -> Result<(), CallbackFailure>;
    /// Original Root.forAllTasks(Consumer), child-before-parent and top-to-bottom,
    /// under the same global monitor. The callback receives each actual WMS Task.
    fn for_all_tasks_for_organizer(&self,
        callback: &mut dyn FnMut(Arc<dyn OrganizedTask>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure>;
    /// Visit focus and leaves in display Z-order, optionally scoped to one display.
    #[cfg(target_os = "android")]
    fn for_each_display_running_tasks(&self, display_id: Option<i32>,
        on_focused: &mut RunningTasksFocus<'_>, on_task: &mut RunningTasksVisitor<'_>)
        -> Result<(), CallbackFailure>;
    /// Original getDisplayContent followed by its same default TaskDisplayArea, with no creation.
    fn display_area_for_root_task_creation(&self, id: i32)
        -> Result<Option<Arc<dyn OrganizerTaskDisplayArea>>, CallbackFailure>;
    /// Original live top-display focused Task for window-state metrics.
    fn focused_root_task_for_metrics(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure>;
    /// Original getChildCount followed by live getChildAt during the reverse traversal.
    fn keyguard_display_count(&self) -> usize;
    /// Original live getChildAt at this traversal index, retaining the same display.
    fn keyguard_display_at(&self, index: usize)
        -> Result<Arc<dyn ActivityTaskKeyguardDisplay>, CallbackFailure>;
    /// Original nullable default display lookup on this same Root allocation.
    fn default_keyguard_display(&self)
        -> Result<Option<Arc<dyn ActivityTaskKeyguardDisplay>>, CallbackFailure>;
    /// Looks up the existing DisplayContent selected by Home's launch options.
    fn display_for_activity_start_transition(&self, id: i32)
        -> Result<Option<Arc<dyn ActivityTaskTransitionDisplay>>, CallbackFailure>;
    /// Adds starting windows for the actual visible activities, once per task.
    fn add_starting_windows_for_keyguard(&self) -> Result<(), CallbackFailure>;
    /// Original startHomeOnDisplay for this Root's default display and the same user.
    fn start_home_on_default_display_for_keyguard(&self, user: i32, reason: &str)
        -> Result<(), CallbackFailure>;
    /// Original per-user root-front bookkeeping; same Task identity supplies its root ID.
    fn update_user_root_task_for_start(&self, user: i32,
        task: &Arc<dyn ActivityTaskStarterTask>) -> Result<(), CallbackFailure>;
    /// Original global focused-root identity comparison.
    fn is_top_display_focused_root_task_for_start(&self,
        task: &Arc<dyn ActivityTaskStarterTask>) -> Result<bool, CallbackFailure>;
    /// Real visibility/configuration receiver after a display change.
    fn ensure_visibility_and_config_for_start(&self,
        activity: &Arc<dyn ActivityTaskStarterRecord>) -> Result<(), CallbackFailure>;
    /// Original WindowState traversal above the notification shade.
    fn has_visible_window_above_but_does_not_own_shade_for_start(&self, uid: i32)
        -> Result<bool, CallbackFailure>;
    /// Same Root/Task resume traversal; an asynchronous process start is not APP readiness.
    fn resume_focused_tasks_top_activities(&self,
        target_root: Option<&Arc<dyn ActivityTaskStarterTask>>,
        previous: Option<&Arc<dyn ActivityTaskStarterRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        defer_pause: bool) -> Result<bool, CallbackFailure>;
    /// Same Root default display's actual TaskDisplayArea.
    fn default_launch_task_display_area(&self)
        -> Result<Arc<dyn launch_params::LaunchTaskDisplayArea>, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original preferred area's focused root, not a task chosen from a copied display ID.
    fn focused_root_task_in_area(&self, area: &Arc<dyn launch_params::LaunchTaskDisplayArea>)
        -> Result<Option<Arc<dyn ActivityTaskStarterTask>>,
            native_framework::native_handler_runtime::CallbackFailure>;
    /// Original launch power-mode decision before Task.startActivityLocked.
    fn start_power_mode_launch_if_needed(&self, force_send: bool,
        target: &Arc<dyn ActivityTaskStarterRecord>) -> Result<(), CallbackFailure>;
    /// Reads every DisplayContent's same UnknownAppVisibilityController.
    fn all_unknown_app_visibilities_resolved(&self) -> Result<bool, CallbackFailure>;
    /// Original focused resumed/idle predicate, including its launch-power completion.
    fn all_resumed_activities_idle(&self) -> Result<bool, CallbackFailure>;
    /// Original root-task traversal; an empty tree has no visible resumed Activity.
    fn all_resumed_activities_visible(&self) -> Result<bool, CallbackFailure>;
    /// Original null-starting/zero-change/not-preserved Root visibility traversal.
    /// Its notifyClients value distinguishes idle from failed cold publication cleanup.
    fn ensure_activity_visibility_for_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure>;
    /// Original isAllowedToStart HOME check with allowInstrumenting=true.
    fn can_start_home_record_in_area(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        area: &Arc<dyn launch_params::LaunchTaskDisplayArea>)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Same attached display's actual nullable DWPC before the ASM check.
    fn can_launch_record_on_display(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        intent: &native_framework::native_intent::Intent, display_id: i32,
        target_task: Option<&Arc<dyn ActivityTaskStarterTask>>, new_task: bool)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original Root.findTask and the actual matched record's Task.
    fn find_reusable_task(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        preferred: &Arc<dyn launch_params::LaunchTaskDisplayArea>)
        -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original HOME root selection on the same area, retaining the Task selected by TDA.
    fn get_or_create_home_root_task(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        area: &Arc<dyn launch_params::LaunchTaskDisplayArea>, params: &launch_params::LaunchParams,
        candidate_task: Option<&Arc<dyn ActivityTaskStarterTask>>)
        -> Result<Arc<dyn ActivityTaskStarterTask>, native_framework::native_handler_runtime::CallbackFailure>;
    /// Resolves a restored display unique ID against this same Root's current displays.
    fn launch_area_for_display_unique_id(&self, unique_id: Option<&[u16]>)
        -> Result<Option<Arc<dyn launch_params::LaunchTaskDisplayArea>>,
            native_framework::native_handler_runtime::CallbackFailure>;
    /// Original default/VR display-area selection after modifiers.
    fn launch_area_for_display_id(&self, display_id: i32)
        -> Result<Arc<dyn launch_params::LaunchTaskDisplayArea>,
            native_framework::native_handler_runtime::CallbackFailure>;
    /// TaskLaunchParamsModifier.onCalculate on the actual concrete Record/Task/area owners.
    fn calculate_task_launch_params(&self,
        task: Option<&Arc<dyn launch_params::LaunchTask>>,
        activity: Option<&Arc<dyn ActivityTaskStarterRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        request: Option<launch_params::LaunchRequest>, phase: launch_params::Phase,
        current: &launch_params::LaunchParams)
        -> Result<launch_params::ModifierResult,
            native_framework::native_handler_runtime::CallbackFailure>;
    /// ActivityRecord.Builder.build on the same WMS owner after interceptor/review handling.
    /// Construction does not insert the record into a Task or publish an APP transaction.
    #[allow(clippy::too_many_arguments)] // Original Builder's independent request fields.
    fn build_home_activity_record(&self,
        info: Arc<Mutex<native_package_manager_internal_client::ResolvedActivity>>,
        intent: Arc<Mutex<native_framework::native_intent::ParcelledIntent>>,
        configuration: native_framework::native_configuration::Configuration,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>,
        launched_from_pid: i32, launched_from_uid: i32,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<Arc<dyn ActivityTaskStarterRecord>,
            native_framework::native_handler_runtime::CallbackFailure>;
    /// Builds the original ActivityRecord for a resolved application launch. History requests
    /// carry attribution from the retained Task and have no caller thread or source Activity.
    fn build_app_activity_record(&self,
        info: native_package_manager_internal_client::ResolvedActivity,
        intent: Arc<Mutex<native_framework::native_intent::ParcelledIntent>>,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>,
        source: Option<&Arc<dyn ActivityTaskStarterRecord>>,
        request: &ActivityInterceptorInfo,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<Arc<dyn ActivityTaskStarterRecord>, CallbackFailure>;
    /// Creates the actual fullscreen leaf root Task through the preferred TaskDisplayArea.
    fn create_fullscreen_root_task_for_launch(&self, area: &Arc<dyn launch_params::LaunchTaskDisplayArea>,
        activity: &Arc<dyn ActivityTaskStarterRecord>)
        -> Result<Arc<dyn ActivityTaskStarterTask>, CallbackFailure>;
    /// Applies the launcher Intent's reset request to the same leaf task and its activities.
    fn reset_task_for_app_launch(&self, task: &Arc<dyn ActivityTaskStarterTask>,
        activity: &Arc<dyn ActivityTaskStarterRecord>) -> Result<(), CallbackFailure>;
    /// Releases the newly created Task if ActivityStarter failed before attaching a record.
    fn remove_empty_task_after_start_failure(&self, task: &Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure>;
    /// `WindowContainer.fromBinder` on Home's actual TaskDisplayArea RemoteToken. A null result
    /// is distinct from a synthetic display ID. Wrong RemoteToken/concrete container casts
    /// escape as the original ClassCastException; a valid expired Weak alone returns null.
    fn home_task_display_area_for_token(&self, token: &binder::SpIBinder)
        -> Result<Option<i32>, native_framework::native_handler_runtime::CallbackFailure>;
    /// `getDisplayContentOrCreate`'s currently attached display and retained Display flags for
    /// SafeActivityOptions.isCallerAllowedToLaunchOnDisplay. Secondary creation remains explicit.
    fn home_launch_display_flags(&self, display_id: i32)
        -> Result<Option<i32>, String>;
    /// Original Root.startHomeOnAllDisplays traversal on this same WMS Root allocation.
    fn start_home_on_all_displays(&self, user_id: i32, reason: &str)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Root.startHomeOnDisplay for the display that received the Home key.
    fn start_home_on_display(&self, user_id: i32, reason: &str, display_id: i32,
        allow_instrumenting: bool, from_home_key: bool)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Root.AttachApplicationHelper traverses the same WMS Task/ActivityRecord tree using
    /// the ProcessRecord's already-registered WPC identity, never a second process map.
    fn attach_application(&self, process: &Arc<ActivityTaskWindowProcessController>)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// LocalService.onForceStopPackage queries this same Root/Task/ActivityRecord subtree.
    /// The current admitted caller uses doit=false and filterByClasses=null.
    fn on_force_stop_package(&self, package_name: Option<&str>, doit: bool,
        even_persistent: bool, user_id: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Original ConfigurationContainer.getConfiguration on the same live Root.
    fn global_configuration(&self) -> Result<native_framework::native_configuration::Configuration, String>;
    /// Same actual Root Full Configuration object for configuration-tree source
    /// effects. Clone only retains that final object; no value snapshot is made.
    fn global_configuration_reference_for_tree(&self)
        -> Result<native_framework::native_configuration::ConfigurationReference, CallbackFailure>;

    /// Original Root merged member, freshly selected by WPC.getParent().
    fn merged_configuration_fields_for_process(&self) -> Result<Arc<dyn
        native_framework::native_configuration::ConfigurationFieldAccess + Send + Sync>, CallbackFailure>;
    /// Dispatches the initial default configuration before any display is installed.
    fn on_configuration_changed(&self, config: &dyn native_framework::native_configuration::ConfigurationFieldAccess)
        -> Result<(), CallbackFailure>;
    /// Runs Root's DisplayManager registration and initial DisplayContent construction.
    fn set_window_manager(&self, window_manager: Arc<dyn ActivityTaskWindowManager>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// The same original Root focus query for Starter/Resume. Actual User visibility
    /// exceptions retain their objects rather than entering the legacy String-only adapter.
    fn top_display_focused_root_task_for_launch(&self)
        -> Result<Option<Arc<dyn ActivityTaskConfigurationRootTask>>,
            native_framework::native_handler_runtime::CallbackFailure>;
    /// Same configuration caller/Record, through the original owned-error visibility path.
    fn ensure_activities_visible_after_launch_configuration(&self,
        starting: Arc<dyn ActivityTaskConfigurationActivity>, changes: u32,
        preserve_windows: bool) -> Result<(), CallbackFailure>;
}

/// Identity of WMS's outer SnapshotController, retained by ATMS TransitionController.
#[cfg(target_os = "android")]
pub trait ActivityTaskTransitionSnapshotController: Send + Sync + 'static {}

/// Identity of WMS's TransitionTracer, retained by ATMS TransitionController.
#[cfg(target_os = "android")]
pub trait ActivityTaskTransitionTracer: Send + Sync + 'static {}

/// Listener identity from WMS's original ordered app-transition registrations.
#[cfg(target_os = "android")]
pub trait ActivityTaskAppTransitionListener: Send + Sync + 'static {
    /// Original optional callback at the selected transition's status-bar start time.
    fn on_app_transition_starting_locked(self: Arc<Self>, _start: i64, _duration: i64)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original optional onAppTransitionCancelledLocked callback.
    fn on_app_transition_cancelled_locked(&self, _keyguard_going_away_cancelled: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original optional finish callback for this actual ActivityRecord token.
    fn on_app_transition_finished_locked(self: Arc<Self>, _token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> { Ok(()) }
}

/// The original BLASTSyncEngine listener has stable identity and is appended without invocation.
#[cfg(target_os = "android")]
pub type ActivityTaskSyncIdleListener = Arc<dyn Fn() -> Result<(), native_framework::native_handler_runtime::CallbackFailure>
    + Send + Sync>;

/// Original BLAST TransactionReadyListener, receiving the same mutable Framework
/// Transaction wrapper that is subsequently delivered to the organizer.
#[cfg(target_os = "android")]
pub trait ActivityTaskSyncTransactionListener: Send + Sync + 'static {
    /// Original onTransactionReady; an unchecked failure interrupts group cleanup.
    fn on_transaction_ready(&self, id: i32,
        transaction: Arc<native_framework::native_surface_control_client::sdk_transaction::TransactionObject>)
        -> Result<(), CallbackFailure>;
    /// Original listener Object.toString, evaluated only behind the ProtoLog gate.
    fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure>;
}

/// A prepared original WMS SyncGroup, not a second ATMS sync implementation.
#[cfg(target_os = "android")]
pub trait ActivityTaskSyncGroup: Send + Sync + 'static {
    /// Same incrementing mSyncId.
    fn sync_id(&self) -> i32;
    /// Original BLAST SyncGroup.mSyncMethod.
    fn sync_method(&self) -> i32;
    /// Original orphan transaction for a directly enrolled container removed during sync.
    fn orphan_transaction(&self)
        -> Arc<Mutex<Option<native_framework::native_surface_control_client::Transaction>>>;
    /// Rust concrete-owner cast, without a token registry or cross-process projection.
    fn as_any(&self) -> &dyn std::any::Any;
}

/// The same WindowContainer participating in its original BLAST sync subtree.
#[cfg(target_os = "android")]
pub trait ActivityTaskSyncMember: Send + Sync + 'static {
    /// Identity of the original WindowContainer, including through an outward window lease.
    fn sync_identity(&self) -> *const ();
    /// Original object hash used by ArraySet; not its task ID or a Binder hash.
    fn sync_identity_hash(&self) -> i32;
    /// Original concrete virtual Object.toString.
    fn sync_object_to_string(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original WindowState class test for parallel-group ignore policy.
    fn is_sync_window_state(&self) -> bool;
    /// Original requested visibility during a syncing subtree walk.
    fn is_sync_visible_requested(&self) -> Result<bool, CallbackFailure>;
    /// Original fillsParent, queried only for a visible and finished child.
    fn sync_fills_parent(&self) -> Result<bool, CallbackFailure>;
    /// The direct mSyncGroup field, excluding inherited groups.
    fn own_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure>;
    /// Original inherited getSyncGroup.
    fn inherited_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure>;
    /// Sets this field after the original two-group check; cycle migration uses replace=true.
    fn set_sync_group(&self, group: Arc<dyn ActivityTaskSyncGroup>, replace: bool)
        -> Result<(), CallbackFailure>;
    /// Reverse child preparation and final READY assignment.
    fn prepare_sync(&self) -> Result<bool, CallbackFailure>;
    /// Original visibility/draw/subtree test, not a manufactured ready flag.
    fn is_sync_finished(&self, group: &dyn ActivityTaskSyncGroup)
        -> Result<bool, CallbackFailure>;
    /// Merges the same local transaction and recursively retires this group's subtree.
    fn finish_sync(&self, transaction: &mut native_framework::native_surface_control_client::Transaction,
        group: &dyn ActivityTaskSyncGroup, cancel: bool) -> Result<(), CallbackFailure>;
    /// Original ordered awaiting-commit set and depth increment for this same subtree.
    fn wait_for_sync_commit(&self, awaiting: &mut Vec<Arc<dyn ActivityTaskSyncMember>>)
        -> Result<(), CallbackFailure>;
    /// Decrements depth, then merges the same sync transaction only when fully released.
    fn on_sync_committed(&self, transaction: &mut native_framework::native_surface_control_client::Transaction)
        -> Result<(), CallbackFailure>;
}

/// DisplayArea projection used by ordinary organizer bounds changes.
#[cfg(target_os = "android")]
pub trait WindowOrganizerDisplayArea: Send + Sync {
    /// Walks the original parent hierarchy.
    fn organizer_is_attached(&self) -> Result<bool, CallbackFailure>;
    /// Object identity used by WindowOrganizer's set of changed containers.
    fn organizer_identity_hash(&self) -> i32;
    /// Original container representation used by the detached-container log.
    fn organizer_name(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original requested configuration, before resolving against the parent.
    fn organizer_requested_configuration(&self) -> Result<native_framework::native_configuration::Configuration, CallbackFailure>;
    /// Propagates requested bounds through this DisplayArea and its children.
    fn organizer_request_configuration(
        &self, fields: &dyn native_framework::native_configuration::ConfigurationFieldAccess,
    ) -> Result<(), CallbackFailure>;
    /// Ensures configuration for the actual activities in this DisplayArea.
    fn organizer_ensure_activity_configuration(&self) -> Result<(), CallbackFailure>;
}

/// Original background ActivityRecord and its visible task ordering at launch.
#[cfg(target_os = "android")]
pub struct ExistingRecentsLaunch {
    /// Selected Home or Recents activity.
    pub activity: Arc<dyn ActivityTaskStarterRecord>,
    /// Same activity's containing Task.
    pub task: Arc<dyn WindowOrganizerTask>,
    /// Root of the selected Task, retained through cancellation.
    pub root: Arc<dyn ActivityTaskTransitionParticipant>,
    /// The original adjacent root above the selected root.
    pub restore_below: Option<Arc<dyn ActivityTaskTransitionParticipant>>,
    /// Visible roots above Recents; visibility remains deferred while playing.
    pub hidden_roots: Vec<Arc<dyn ActivityTaskTransitionParticipant>>,
    /// Visible original leaves collected into the same sync group.
    pub visible_leaves: Vec<Arc<dyn ActivityTaskTransitionParticipant>>,
}

/// Original Task methods used by WOC's selected root-task WCT operations.
/// Policy remains in WindowOrganizerController; these are same-WMS-object calls.
#[cfg(target_os = "android")]
pub trait WindowOrganizerTask: ActivityTaskSyncMember {
    /// Same Task as its sync-member trait; Rust1.68 needs this explicit virtual view.
    fn organizer_sync_member(&self) -> Result<Arc<dyn ActivityTaskSyncMember>, CallbackFailure>;
    /// Same Task consumed by the shared LockTaskController policy.
    fn organizer_activity_task(&self) -> Result<Arc<dyn ActivityTaskStarterTask>, CallbackFailure>;
    /// Same concrete Task allocation for WMS's Rust virtual cast.
    fn into_wms_task(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
    /// Original isAttached walks this Task's actual hierarchy.
    fn organizer_is_attached(&self) -> Result<bool, CallbackFailure>;
    /// Actual getDisplayContent null check.
    fn organizer_has_display(&self) -> Result<bool, CallbackFailure>;
    /// Original root test, not createdByOrganizer.
    fn organizer_is_root_task(&self) -> bool;
    /// Same nullable parent Task.
    fn organizer_parent_task(&self) -> Result<Option<Arc<dyn WindowOrganizerTask>>, CallbackFailure>;
    /// Original constructor field.
    fn organizer_created_by_organizer(&self) -> bool;
    /// Same resolved mode.
    fn organizer_windowing_mode(&self) -> Result<i32, CallbackFailure>;
    /// Original actual child-class traversal.
    fn organizer_is_leaf_task(&self) -> Result<bool, CallbackFailure>;
    /// Original TaskFragment policy against the target Task's actual display area.
    fn organizer_supports_multi_window_under(&self, parent: &Arc<dyn WindowOrganizerTask>)
        -> Result<bool, CallbackFailure>;
    /// Requested override copy made at the original Configuration constructor point.
    fn organizer_requested_configuration(&self) -> Result<native_framework::native_configuration::Configuration, CallbackFailure>;
    /// Original masked copy was made by WOC before this configuration callback.
    fn organizer_request_configuration(&self,
        value: &dyn native_framework::native_configuration::ConfigurationFieldAccess) -> Result<(), CallbackFailure>;
    /// Original Task.setForceTranslucent stores this field.
    fn organizer_set_force_translucent(&self, value: bool) -> Result<(), CallbackFailure>;
    /// Original forAllActivities ensureActivityConfiguration, including an actual empty subtree.
    fn organizer_ensure_activity_configuration(&self) -> Result<(), CallbackFailure>;
    /// Real Task.reparent and positionChildAt, not another hierarchy authority.
    fn organizer_reparent_to_task(&self, parent: Arc<dyn WindowOrganizerTask>, on_top: bool)
        -> Result<(), CallbackFailure>;
    /// Original reparent-to-default-TDA overload for a null new-parent token.
    fn organizer_reparent_to_default_area(&self, on_top: bool) -> Result<(), CallbackFailure>;
    /// Same-parent reparent positions the actual containing root, without detaching.
    fn organizer_position_root(&self, on_top: bool) -> Result<(), CallbackFailure>;
    /// Original reorder positions this Task under its immediate parent.
    fn organizer_reorder(&self, on_top: bool) -> Result<(), CallbackFailure>;
    /// Positions the root of the selected Task behind the original restore target.
    fn organizer_restore_transient_order(&self,
        target: Arc<dyn WindowOrganizerTask>) -> Result<(), CallbackFailure>;
    /// Original selected task movement followed by resume with deferPause.
    fn organizer_resume_existing_recents(&self,
        options: &native_framework::native_activity_options::ActivityOptionsReference)
        -> Result<(), CallbackFailure>;
    /// Original adjacent TaskFragment reference.
    fn organizer_adjacent_task(&self) -> Result<Option<Arc<dyn WindowOrganizerTask>>, CallbackFailure>;
    /// Original symmetric adjacency setter.
    fn organizer_set_adjacent_task(&self, other: Arc<dyn WindowOrganizerTask>)
        -> Result<(), CallbackFailure>;
    /// Writes the actual containing TDA's launch-adjacent root, after WOC's checks.
    fn organizer_set_launch_adjacent_root(&self, clear: bool) -> Result<(), CallbackFailure>;
}

/// WMS's one BLASTSyncEngine, shared with TransitionController.
#[cfg(target_os = "android")]
pub trait ActivityTaskSyncEngine: Send + Sync + 'static {
    /// Registers the transition queue's real idle callback; registration does not invoke it.
    fn add_on_idle_listener(&self, listener: ActivityTaskSyncIdleListener)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Allocates the original group and ID without starting or publishing it.
    fn prepare_sync_set(&self, listener: Arc<dyn ActivityTaskSyncTransactionListener>, name: &str)
        -> Result<Arc<dyn ActivityTaskSyncGroup>, CallbackFailure>;
    /// Starts the prepared same group and its original timeout Runnable.
    fn start_sync_set(&self, group: Arc<dyn ActivityTaskSyncGroup>)
        -> Result<(), CallbackFailure>;
    /// Actual nonempty active list.
    fn has_active_sync(&self) -> bool;
    /// Original engine queue used when Shell transitions are disabled.
    fn queue_sync_set(&self, start: ActivityTaskSyncIdleListener,
        apply: ActivityTaskSyncIdleListener) -> Result<(), CallbackFailure>;
    /// Original active-group member insertion.
    fn add_to_sync_set(&self, id: i32, member: Arc<dyn ActivityTaskSyncMember>)
        -> Result<(), CallbackFailure>;
    /// Commits readiness before requesting the same WindowSurfacePlacer.
    fn set_sync_ready(&self, id: i32) -> Result<(), CallbackFailure>;
    /// Selects the original sync method before enrolling participants.
    fn set_sync_method(&self, id: i32, method: i32) -> Result<(), CallbackFailure>;
    /// Changes the original ready gate when a second request joins collection.
    fn set_sync_ready_state(&self, id: i32, ready: bool) -> Result<(), CallbackFailure>;
    /// Aborts this same group and delivers its collected transaction to its listener.
    fn abort_sync_set(&self, id: i32) -> Result<(), CallbackFailure>;
    /// Transition.playNow processes ready groups through the original BLAST engine.
    fn process_ready_syncs(&self) -> Result<(), CallbackFailure>;
}

/// Only a fully constructed WMS instance may implement this binding surface. Every getter
/// returns one of that instance's already-created final subowners, not a replacement object.
#[cfg(target_os = "android")]
pub trait ActivityTaskWindowManager: WindowManagerTaskSnapshotCleanup
    + ActivityTaskBackNavigationWindowManager + WindowManagerLockTaskEndpoint {
    /// Reads the resident cache, then attempts the original per-user disk fallback.
    fn read_task_snapshot(&self, task: i32, user: i32, low_resolution: bool)
        -> Result<Option<Arc<native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot>>, CallbackFailure>;
    /// Resolves the original RemoteToken's weak Task, without a task-ID lookup or registry.
    fn window_organizer_task(&self, token: &binder::SpIBinder)
        -> Result<Option<Arc<dyn WindowOrganizerTask>>, CallbackFailure>;
    /// Resolves the same RemoteToken as a concrete DisplayArea.
    fn window_organizer_display_area(&self, token: &binder::SpIBinder)
        -> Result<Option<Arc<dyn WindowOrganizerDisplayArea>>, CallbackFailure>;
    /// WindowOrganizer's existing animation Handler for a queued launch on ATMS MAIN.
    fn organizer_animation_handler(&self) -> native_framework::native_handler_runtime::Handler;
    /// Top focusable live leaf on the original DisplayContent, as queried by focusTopTask.
    fn top_focusable_task_on_display(&self, display_id: i32)
        -> Result<Option<i32>, CallbackFailure>;
    /// Same background activity and the original roots/leaves it would occlude.
    fn organizer_existing_recents(&self,
        component: &native_framework::native_intent::ComponentName, activity_type: i32)
        -> Result<Option<ExistingRecentsLaunch>, CallbackFailure>;
    /// Original TaskOrganizer root-back queue schedules the same WindowSurfacePlacer.
    fn request_task_organizer_traversal(&self) -> Result<(), CallbackFailure>;
    /// Original KeyguardController.snapshotForSleeping on this same WMS/snapshot owner.
    fn snapshot_for_sleeping_keyguard(&self, display_id: i32) -> Result<(), CallbackFailure>;
    /// Original AOD-changed final placement on this same WindowSurfacePlacer.
    fn perform_surface_placement_for_keyguard(&self) -> Result<(), CallbackFailure>;
    /// Original ATMS LocalService.enableScreenAfterBoot calls this same WMS instance first.
    fn enable_screen_after_boot(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Original WMS.setEventDispatching, including its caller permission and global monitor.
    fn set_event_dispatching(&self, enabled: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Returns the same Root previously assigned to TaskSupervisor by Root's constructor.
    fn root_window_container(&self) -> Arc<dyn ActivityTaskRootWindowManager>;
    /// Returns WMS.mSnapshotController, not its inner TaskSnapshotController.
    fn transition_snapshot_controller(&self) -> Arc<dyn ActivityTaskTransitionSnapshotController>;
    /// Returns WMS.mTransitionTracer.
    fn transition_tracer(&self) -> Arc<dyn ActivityTaskTransitionTracer>;
    /// Reads WMS.mDisplayEnabled at the original TransitionController binding point.
    fn display_enabled(&self) -> bool;
    /// Original KeyguardController trust predicate, from this WMS's retained Policy.
    fn keyguard_trusted_for_visibility(&self) -> Result<bool, CallbackFailure>;
    /// Original secure predicate on the same Policy/Keyguard StateMonitor.
    fn keyguard_secure_for_visibility(&self, user: i32) -> Result<bool, CallbackFailure>;
    /// Original PowerManager.isInteractive read at the turn-screen-on gate.
    fn power_interactive_for_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Original pending Policy occlusion publication before layout deferral.
    fn on_keyguard_occluded_changed(&self, occluded: bool) -> Result<(), CallbackFailure>;
    /// Original immediate apply on this same Policy when no Transition is active.
    fn apply_keyguard_occlusion_change(&self) -> Result<(), CallbackFailure>;
    /// Original WMS.executeAppTransition on its default DisplayContent.
    fn execute_app_transition_for_keyguard(&self) -> Result<(), CallbackFailure>;
    /// Original dismissKeyguard(null, null), preserving permission/dream/global-lock order.
    fn dismiss_keyguard_for_activity(&self) -> Result<(), CallbackFailure>;
    /// Returns the instance-field notifier initialized before WMS constructor body.
    fn app_transition_notifier(&self) -> Arc<dyn ActivityTaskAppTransitionListener>;
    /// Returns WMS.mSyncEngine, which owns the real idle-listener queue.
    fn sync_engine(&self) -> Arc<dyn ActivityTaskSyncEngine>;
    /// Original `WindowManagerService.computeNewConfiguration(displayId)`, called by ATMS
    /// `updateConfiguration(null)` while holding the shared global monitor. A not-ready WMS
    /// returns null; a ready display computes from its live DisplayContent or returns an error.
    fn compute_new_configuration(&self, display_id: i32)
        -> Result<Option<native_framework::native_configuration::Configuration>, CallbackFailure>;

    /// The same WMS.mWindowPlacerLocked state used by ATMS.deferWindowLayout.
    fn is_layout_deferred(&self) -> Result<bool, String> {
        Err("WMS WindowSurfacePlacer.isLayoutDeferred is not paired".into())
    }
    /// Same WindowSurfacePlacer query without the legacy String failure projection.
    fn is_layout_deferred_for_launch(&self)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    /// Same original defer counter; no additional layout owner is allocated.
    fn defer_layout_for_launch(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Actual final synchronous placement retains its original owned failure.
    fn continue_layout_for_launch(&self, has_changes: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Increments WindowSurfacePlacer's original layout-defer depth.
    fn defer_layout(&self) -> Result<(), String> {
        Err("WMS WindowSurfacePlacer.deferLayout is not paired".into())
    }
    /// Decrements that depth and performs placement when final continuation requires it.
    fn continue_layout(&self, _force: bool) -> Result<(), String> {
        Err("WMS WindowSurfacePlacer.continueLayout is not paired".into())
    }
}

/// Identity of the original RootWindowContainer.SleepToken returned by Root's create call.
pub trait ActivityTaskSleepToken: Send + Sync + 'static {
    /// Borrows the same WMS-owned concrete token for Root.removeSleepToken's field reads.
    fn as_any(&self) -> &dyn std::any::Any;
}

/// ATMS's original inner SleepTokenAcquirerImpl, created by WMS Root's constructor.
/// Acquire/release remain tied to the later Root sleep-token and ATMS sleep-state path.
#[allow(dead_code)]
pub struct ActivityTaskSleepTokenAcquirer {
    tag: String,
    tokens: Mutex<BTreeMap<i32, Arc<dyn ActivityTaskSleepToken>>>,
}

impl ActivityTaskSleepTokenAcquirer {
    pub(in crate::native_activity_task_manager) fn new(tag: impl Into<String>) -> Arc<Self> {
        Arc::new(Self { tag: tag.into(), tokens: Mutex::new(BTreeMap::new()) })
    }
}

use handler::{LockTaskAsyncRuntime, LockTaskEvent};
use lock_task::LockTaskState;
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_handler_runtime::{Handler, HandlerError, MessageOptions, TypedEventDispatcher,
    TypedHandler};
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
#[cfg(target_os = "android")]
use native_framework::native_configuration::Configuration;
#[cfg(target_os = "android")]
use native_framework::native_locale_list_client::LocaleList;
use system_ready::ActivityTaskManagerSystemReadyState;
use task::{ActivityLifecycleState, TaskHierarchy};
use task_supervisor::{ActivityTaskSupervisor, KeyguardController};
#[cfg(target_os = "android")]
use activity_client_controller::ActivityClientController;
#[cfg(target_os = "android")]
use activity_start_controller::ActivityStartController;
#[cfg(target_os = "android")]
#[path="diagnostics/atms.rs"] mod anr_diagnostics;

#[cfg(target_os = "android")]
use package_config_persister::PackageConfigPersister;
use vr_controller::VrController;
#[cfg(target_os = "android")]
use back_navigation::BackNavigationController;
#[cfg(target_os = "android")]
use visible_activity_process_tracker::VisibleActivityProcessTracker;
#[cfg(target_os = "android")]
use window_organizer::WindowOrganizerController;
#[cfg(target_os = "android")]
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeSystemActivityThread};
#[cfg(target_os = "android")]
use std::path::PathBuf;

const ROOT_UID: u32 = 0;
const SYSTEM_UID: u32 = 1_000;
const FLAG_ACTIVITY_MULTIPLE_TASK: u32 = 0x0800_0000;
const FLAG_ACTIVITY_NEW_TASK: u32 = 0x1000_0000;
const FLAG_ACTIVITY_SINGLE_TOP: u32 = 0x2000_0000;
const SYSTEM_FIRST_ORDERED_ID: i32 = 0;
const SYSTEM_LAST_ORDERED_ID: i32 = 5;
const MAINLINE_FIRST_ORDERED_ID: i32 = 1000;
const MAINLINE_LAST_ORDERED_ID: i32 = 1001;
const MAINLINE_SDK_SANDBOX_ORDER_ID: i32 = 1001;

pub(in crate::native_activity_task_manager) struct ActivityTaskManagerState {
    tasks: TaskHierarchy,
    #[cfg(target_os = "android")]
    active_dream_component: Option<native_framework::native_intent::ComponentName>,
    lock_task: LockTaskState,
    resolver: Option<Arc<dyn ActivityResolver>>,
    start_security: Option<Arc<dyn ActivityStartSecurityPolicy>>,
    launch_client: Option<Arc<dyn ActivityLaunchClient>>,
    device_owner_uid: i32,
    profile_owner_uids: BTreeSet<i32>,
    system_ready: ActivityTaskManagerSystemReadyState,
    #[cfg(target_os = "android")]
    window_manager_task_snapshot_cleanup: Option<Arc<dyn WindowManagerTaskSnapshotCleanup>>,
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // ATMS.mWindowManager is retained separately from TaskPersister's view.
    window_manager: Option<Arc<dyn ActivityTaskWindowManager>>,
    #[cfg(target_os = "android")]
    root_window_container: Option<Arc<dyn ActivityTaskRootWindowManager>>,
    #[cfg(target_os = "android")]
    sleep_token_root: Option<Arc<dyn ActivityTaskSleepTokenRoot>>,
    #[cfg(target_os = "android")]
    temp_config: Configuration,
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // ATMS mConfigurationSeq remains distinct from mTempConfig.seq.
    configuration_seq: i32,
    asset_configuration_seq: i32,
    #[cfg(target_os = "android")]
    usage_stats_internal: Option<crate::native_usage_stats_internal_client::UsageStatsInternal>,
    #[cfg(target_os = "android")]
    configuration_settings: Option<native_framework::native_content_settings_client::NativeSettingsIntClient>,
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // Original crash/ANR dialog consumers are later than phase-500 UiMode.
    show_dialogs: bool,
    #[cfg(target_os = "android")]
    uri_grants_internal: Option<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>,
    #[cfg(target_os = "android")]
    windowing_capabilities: ActivityTaskWindowingCapabilities,
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // Original retrieveSettings fields precede the first thumbnail consumer.
    thumbnail_width: i32,
    #[cfg(target_os = "android")]
    #[allow(dead_code)]
    thumbnail_height: i32,
    #[cfg(target_os = "android")]
    layout_reasons: i32,
    #[cfg(target_os = "android")]
    power_manager_internal: Option<Arc<power_manager_internal::PowerManagerInternal>>,
    #[cfg(target_os = "android")]
    voice_wake_lock: Option<Arc<native_framework::native_power_manager_client::PowerWakeLock>>,
    #[cfg(target_os = "android")]
    launch_power_mode_reasons: i32,
    #[cfg(target_os = "android")]
    retain_power_mode_and_top_process_state: bool,
    #[cfg(target_os = "android")]
    top_app: Option<Arc<ActivityTaskWindowProcessController>>,
    #[cfg(target_os = "android")]
    previous_process: Option<Arc<ActivityTaskWindowProcessController>>,
    #[cfg(target_os = "android")]
    previous_process_visible_time: i64,
    #[cfg(target_os = "android")]
    top_process_state: i32,
    #[cfg(target_os = "android")]
    // Original mDemoteTopAppReasons, not a top-process snapshot or inferred display flag.
    demote_top_app_reasons: i32,
    #[cfg(target_os = "android")]
    keyguard_shown: bool,
    #[cfg(target_os = "android")]
    shutting_down: bool,
    #[cfg(target_os = "android")]
    running_voice: Option<binder::SpIBinder>,
    #[cfg(target_os = "android")]
    current_app_time_tracker: Option<Arc<dyn std::any::Any + Send + Sync>>,
    #[cfg(target_os = "android")]
    traced_resumed_activity: Option<Arc<dyn ActivityTaskStarterRecord>>,
    #[cfg(target_os = "android")]
    last_resumed_activity: Option<Arc<dyn ActivityTaskStarterRecord>>,
}

/// ATMS-owned fields populated by `retrieveSettings` after WMS's initial DisplayContent build.
/// Their initial false values are observable by WMS during that earlier constructor callback.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, Default)]
pub struct ActivityTaskWindowingCapabilities {
    /// Original mForceResizableActivities; retrieveSettings owns its later write.
    pub force_resizable_activities: bool,
    /// `mSupportsMultiWindow`, as last written under the one ATMS global lock.
    pub supports_multi_window: bool,
    /// `mSupportsFreeformWindowManagement`, read by DisplayWindowSettings.
    pub supports_freeform_window_management: bool,
    /// Original mSupportsMultiDisplay, populated by the same retrieveSettings call.
    pub supports_multi_display: bool,
    /// `mSupportsPictureInPicture`, read by Task.Builder validation.
    pub supports_picture_in_picture: bool,
    /// Original mSupportsExpandedPictureInPicture, committed with the other capabilities.
    pub supports_expanded_picture_in_picture: bool,
    /// Original mSupportsSplitScreenMultiWindow, not the static eligibility predicate.
    pub supports_split_screen_multi_window: bool,
    /// Original development override, independent of activity resizeability.
    pub dev_enable_non_resizable_multi_window: bool,
    /// Original device config policy: 1 supports, -1 rejects, otherwise large screens.
    pub supports_non_resizable_multi_window: i32,
    /// Original device config policy for activity min width/height.
    pub respects_activity_min_width_height_multi_window: i32,
    /// Original height ratio loaded once by retrieveSettings.
    pub min_percentage_multi_window_support_height: f32,
    /// Original width ratio loaded once by retrieveSettings.
    pub min_percentage_multi_window_support_width: f32,
}

impl Default for ActivityTaskManagerState {
    fn default() -> Self {
        Self {
            tasks: TaskHierarchy::default(),
            #[cfg(target_os = "android")]
            active_dream_component: None,
            lock_task: LockTaskState::default(),
            resolver: None,
            start_security: None,
            launch_client: None,
            device_owner_uid: -1,
            profile_owner_uids: BTreeSet::new(),
            system_ready: ActivityTaskManagerSystemReadyState::default(),
            #[cfg(target_os = "android")]
            window_manager_task_snapshot_cleanup: None,
            #[cfg(target_os = "android")]
            window_manager: None,
            #[cfg(target_os = "android")]
            root_window_container: None,
            #[cfg(target_os = "android")]
            sleep_token_root: None,
            #[cfg(target_os = "android")]
            temp_config: Configuration::default(),
            #[cfg(target_os = "android")]
            configuration_seq: 0,
            asset_configuration_seq: 0,
            #[cfg(target_os = "android")]
            usage_stats_internal: None,
            #[cfg(target_os = "android")]
            configuration_settings: None,
            #[cfg(target_os = "android")]
            show_dialogs: true,
            #[cfg(target_os = "android")]
            uri_grants_internal: None,
            #[cfg(target_os = "android")]
            windowing_capabilities: ActivityTaskWindowingCapabilities::default(),
            #[cfg(target_os = "android")]
            thumbnail_width: 0,
            #[cfg(target_os = "android")]
            thumbnail_height: 0,
            #[cfg(target_os = "android")]
            layout_reasons: 0,
            #[cfg(target_os = "android")]
            power_manager_internal: None,
            #[cfg(target_os = "android")]
            voice_wake_lock: None,
            #[cfg(target_os = "android")]
            launch_power_mode_reasons: 0,
            #[cfg(target_os = "android")]
            retain_power_mode_and_top_process_state: false,
            #[cfg(target_os = "android")]
            top_app: None,
            #[cfg(target_os = "android")]
            previous_process: None,
            #[cfg(target_os = "android")]
            previous_process_visible_time: 0,
            #[cfg(target_os = "android")]
            top_process_state: 2, // PROCESS_STATE_TOP
            #[cfg(target_os = "android")]
            demote_top_app_reasons: 0,
            #[cfg(target_os = "android")]
            keyguard_shown: false,
            #[cfg(target_os = "android")]
            shutting_down: false,
            #[cfg(target_os = "android")]
            running_voice: None,
            #[cfg(target_os = "android")]
            current_app_time_tracker: None,
            #[cfg(target_os = "android")]
            traced_resumed_activity: None,
            #[cfg(target_os = "android")]
            last_resumed_activity: None,
        }
    }
}

/// The original WindowManagerGlobalLock is a reentrant Android monitor. Keep its ownership
/// separate from the short Rust data borrow so a callback can re-enter ATMS without retaining
/// an exclusive Rust borrow across the call.
pub(in crate::native_activity_task_manager) struct ActivityTaskGlobal {
    monitor: WindowManagerGlobalLock,
    state: Mutex<ActivityTaskManagerState>,
}

/// Proof that a caller entered this ATMS instance's original global monitor. Logger's
/// transition state must never be accessed with only its Rust storage mutex held.
#[allow(dead_code)] // The first real Starter/Home caller has not been published yet.
pub(in crate::native_activity_task_manager) struct ActivityTaskMonitorGuard<'a> {
    _monitor: GlobalMonitorAcquisition<'a>,
}

// DIAG-only metadata around one unchanged native acquisition. Option keeps the
// original !Send guard (and its thread restriction) and permits an Exit-return observation without
// unsafe drop code, another monitor, or an owner/recursion tracking table.
struct GlobalMonitorAcquisition<'a> {
    guard: Option<native_monitor_client::Guard<'a>>,
    handle: usize,
    caller: &'static std::panic::Location<'static>,
    diagnostics: bool,
}

fn global_monitor_diagnostics_enabled() -> bool {
    #[cfg(target_os = "android")]
    {
        native_framework::native_log_output::is_loggable("NativeWindowDiag", 2)
    }
    #[cfg(not(target_os = "android"))]
    { false }
}

fn global_monitor_diagnostic(enabled: bool, handle: usize,
    caller: &'static std::panic::Location<'static>, phase: &str,
    timeout: Option<(i64, i32)>) {
    if !enabled { return; }
    #[cfg(target_os = "android")]
    {
        let tid = native_framework::native_process_priority::my_tid();
        native_framework::native_log_output::info_record(3, "NativeWindowDiag",
            &format!("DIAG global_monitor phase={phase} monitor=0x{handle:x} tid={tid} caller={}:{} timeout={timeout:?} payload=REDACTED",
                caller.file(), caller.line()));
    }
    #[cfg(not(target_os = "android"))]
    let _ = (handle, caller, phase, timeout);
}

impl<'a> Deref for GlobalMonitorAcquisition<'a> {
    type Target = native_monitor_client::Guard<'a>;
    fn deref(&self) -> &Self::Target {
        self.guard.as_ref().expect("global acquisition is live until Drop")
    }
}

impl GlobalMonitorAcquisition<'_> {
    fn record(&self, phase: &str) {
        global_monitor_diagnostic(self.diagnostics, self.handle, self.caller, phase, None);
    }

    #[track_caller]
    fn notify_all(&self) {
        let caller = std::panic::Location::caller();
        global_monitor_diagnostic(self.diagnostics, self.handle, caller, "notify_all.begin", None);
        self.deref().notify_all();
        global_monitor_diagnostic(self.diagnostics, self.handle, caller, "notify_all.return", None);
    }

    #[track_caller]
    fn wait(&self, millis: i64, nanos: i32) -> Result<(), native_monitor_client::WaitError> {
        let caller = std::panic::Location::caller();
        let timeout = Some((millis, nanos));
        // A call is not proof that unlock occurred: invalid timeouts return
        // before release. An existing interrupt releases, skips blocking, then
        // restores the full original recursion depth before returning.
        global_monitor_diagnostic(self.diagnostics, self.handle, caller, "wait.call", timeout);
        let result = self.deref().wait(millis, nanos);
        let phase = match &result {
            Ok(()) => "wait.normal.return",
            Err(native_monitor_client::WaitError::Interrupted) => "wait.interrupted.return",
            Err(native_monitor_client::WaitError::InvalidTimeout) => "wait.invalid_timeout.return",
        };
        global_monitor_diagnostic(self.diagnostics, self.handle, caller, phase, timeout);
        result
    }
}

impl Drop for GlobalMonitorAcquisition<'_> {
    #[inline(never)]
    fn drop(&mut self) {
        if let Some(guard) = self.guard.take() {
            self.record("exit.begin");
            drop(guard);
            // Only this acquisition's Exit returned. An outer recursive
            // acquisition can still own the same physical monitor.
            self.record("exit.return");
        }
    }
}

/// AOSP WindowManagerGlobalLock identity projected from the ATMS-owned monitor.
/// Clones refer to the same recursive Runtime monitor, not independent locks.
#[derive(Clone)]
pub struct WindowManagerGlobalLock(Arc<Monitor>);

impl WindowManagerGlobalLock {
    #[track_caller]
    #[inline(never)]
    fn enter(&self) -> GlobalMonitorAcquisition<'_> {
        let diagnostics = global_monitor_diagnostics_enabled();
        let handle = self.0.borrowed_native_handle() as usize;
        let caller = std::panic::Location::caller();
        global_monitor_diagnostic(diagnostics, handle, caller, "enter.before", None);
        let guard = self.0.enter();
        global_monitor_diagnostic(diagnostics, handle, caller, "enter.acquired", None);
        GlobalMonitorAcquisition { guard: Some(guard), handle, caller, diagnostics }
    }

    /// Runs the original synchronized section, including reentrant owner callbacks.
    #[track_caller]
    pub fn with_lock<R>(&self, operation: impl FnOnce() -> R) -> R {
        let _guard = self.enter();
        operation()
    }

    /// Original WMS.onAnimationFinished synchronized(mGlobalLock).notifyAll().
    /// This enters the same recursive monitor; it introduces no second wait set.
    #[track_caller]
    pub fn notify_all(&self) {
        let guard = self.enter();
        guard.notify_all();
    }

    /// Object.wait on this same original global monitor. The mature monitor
    /// releases/restores every recursive acquisition, including the caller's
    /// synchronized section; no WindowManager-local wait set is introduced.
    #[track_caller]
    pub fn wait_millis(&self, millis: i64) -> Result<(), native_monitor_client::WaitError> {
        self.enter().wait(millis, 0)
    }
}

pub(in crate::native_activity_task_manager) struct ActivityTaskStateGuard<'a> {
    // Declaration order retains the original state-unlock before monitor-Exit order.
    state: MutexGuard<'a, ActivityTaskManagerState>,
    _monitor: GlobalMonitorAcquisition<'a>,
}

impl Deref for ActivityTaskStateGuard<'_> {
    type Target = ActivityTaskManagerState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl DerefMut for ActivityTaskStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

impl ActivityTaskGlobal {
    fn new() -> Self {
        Self {
            monitor: WindowManagerGlobalLock(Arc::new(Monitor::new())),
            state: Mutex::new(ActivityTaskManagerState::default()),
        }
    }

    #[allow(dead_code)] // Used by the real Starter/Home synchronized section once admitted.
    #[track_caller]
    pub(in crate::native_activity_task_manager) fn enter_monitor(&self) -> ActivityTaskMonitorGuard<'_> {
        ActivityTaskMonitorGuard { _monitor: self.monitor.enter() }
    }

    #[track_caller]
    pub(in crate::native_activity_task_manager) fn lock(&self) -> Result<ActivityTaskStateGuard<'_>, String> {
        let monitor = self.monitor.enter();
        monitor.record("state.before");
        let state = self.state.lock().map_err(|_| "ATMS state lock poisoned".to_owned());
        match state {
            Ok(state) => {
                monitor.record("state.acquired");
                Ok(ActivityTaskStateGuard { state, _monitor: monitor })
            }
            Err(error) => {
                monitor.record("state.poisoned.return");
                Err(error)
            }
        }
    }
}

/// Narrow process-local contract consumed synchronously by Package's uninstall direct effects.
pub trait LockedTaskBasePackageSource: Send + Sync + 'static {
    /// Returns whether any live locked Task currently derives this base package name.
    fn is_base_of_locked_task(&self, package_name: &str) -> Result<bool, String>;

    /// Rejects Package attachment until the unique live Task/LockTask authority can be queried.
    /// WMS/SystemUI/DPM are separate start/stop effect gates and do not affect this read.
    fn ensure_locked_task_query_ready(&self) -> Result<(), String>;
}

/// Local/remote task-stack listener projection retained by ATMS's TaskChange controller.
pub trait LockTaskModeListener: Send + Sync + 'static {
    /// Delivers `ITaskStackListener.onLockTaskModeChanged`.
    fn on_lock_task_mode_changed(&self, mode: LockTaskModeState) -> Result<(), String>;
}

/// Local `TaskStackListener.onTaskMovedToFront` projection. The original DeviceState listener
/// ignores TaskInfo and queries ATMS's live top process when this event is delivered.
pub trait TaskMovedToFrontListener: Send + Sync + 'static {
    /// Original inherited TaskStackListener default when the owner has no restart override.
    fn on_activity_restart_attempt(&self, _task: &TaskDescriptionInfo, _home_visible: bool,
        _cleared: bool, _was_visible: bool) -> Result<(), String> { Ok(()) }
    /// Original inherited TaskStackListener default when the owner has no resize override.
    fn on_activity_forced_resizable(&self, _package: &[u16], _task: i32, _reason: i32)
        -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener inherited no-op, including DeviceState.TaskObserver.
    #[cfg(target_os = "android")]
    fn on_task_focus_changed(&self, _task_id: i32, _focused: bool) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original TaskStackListener empty activity-orientation method, inherited by TaskObserver.
    #[cfg(target_os = "android")]
    fn on_activity_requested_orientation_changed(&self, _task_id: i32, _orientation: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original TaskStackListener inherited no-op for this orientation notification.
    #[cfg(target_os = "android")]
    fn on_task_requested_orientation_changed(&self, _task_id: i32, _orientation: i32)
        -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener default, inherited by DeviceState.TaskObserver.
    fn on_task_stack_changed(&self) -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener no-op default for recent-list changes.
    fn on_recent_task_list_updated(&self) -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener inherited no-op for freeze changes.
    fn on_recent_task_list_frozen_changed(&self, _frozen:bool) -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener inherited no-op for activity rotation.
    fn on_activity_rotation(&self, _display_id:i32) -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener no-op default for removal notifications.
    fn on_task_removed(&self, _task_id: i32) -> Result<(), String> { Ok(()) }
    /// Default local TaskStackListener does not use the same-owner snapshot buffer.
    #[cfg(target_os = "android")]
    fn on_task_snapshot_changed(&self, _task_id: i32,
        _snapshot: &native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot)
        -> Result<(), String> { Ok(()) }
    /// Delivers the original local task-front event before its remote Handler notification.
    fn on_task_moved_to_front(&self) -> Result<(), String>;
    /// The same registered local TaskStackListener receives the Home Task's creation callback.
    /// The current DeviceState TaskStackListener inherits the Java no-op default for this event.
    fn on_task_created(&self, _task_id: i32, _component: Option<&native_framework::native_intent::ComponentName>)
        -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener default is a no-op, but the argument is the complete
    /// snapshot already produced by Task.getTaskInfo even when this listener ignores it.
    #[cfg(target_os = "android")]
    fn on_task_description_changed(&self, _info: &TaskDescriptionInfo)
        -> Result<(), String> { Ok(()) }
    /// TaskStackListener's original default, also inherited by DeviceState.TaskObserver.
    #[cfg(target_os = "android")]
    fn on_task_moved_to_back(&self, _info: &TaskDescriptionInfo)
        -> Result<(), String> { Ok(()) }
    /// Original TaskStackListener default; the caller still produces the complete TaskInfo.
    #[cfg(target_os = "android")]
    fn on_task_removal_started(&self, _info: &TaskDescriptionInfo)
        -> Result<(), String> { Ok(()) }
}

/// The original RunningTaskInfo snapshot with the same retained ActivityRecord.info.
/// This value does not introduce another Task or Package authority.
#[cfg(target_os = "android")]
pub type TaskDescriptionInfo = native_framework::native_activity_manager_task_values::task_info::
    TaskInfo<Mutex<native_package_manager_internal_client::ResolvedActivity>>;

// These are two representations of entries in the ONE original local ArrayList,
// not a second registry: existing native system-server listeners and real Binder
// TaskStackListener instances preserve one common registration/reentrant order.
#[derive(Clone)]
enum LocalTaskStackListener {
    Internal(Arc<dyn TaskMovedToFrontListener>),
    #[cfg(target_os = "android")]
    Binder(native_framework::native_activity_task_manager_framework::task_stack_listener::TaskStackListenerReference),
}

struct TaskCreatedEvent {
    task_id: i32,
    component: Option<Arc<native_framework::native_intent::ComponentName>>,
}
struct TaskCreatedRemoteDispatch {
    #[cfg(target_os = "android")]
    list: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    #[cfg(target_os = "android")]
    monitor: Arc<Monitor>,
}
impl TypedEventDispatcher<TaskCreatedEvent> for TaskCreatedRemoteDispatch {
    fn dispatch(&self, event: TaskCreatedEvent) {
        self.try_dispatch(event).expect("Task-created callback failed");
    }
    fn try_dispatch(&self, event: TaskCreatedEvent) -> Result<(), CallbackFailure> {
        #[cfg(target_os = "android")]
        {
            use native_framework::native_activity_task_manager_framework::task_stack_listener::Event;
            let component = event.component.map(
                native_framework::native_intent::component_reference::ComponentReference::from_component);
            task_stack_remote_broadcast(&self.list, &self.monitor, Event::Created(event.task_id, component))
        }
        #[cfg(not(target_os = "android"))]
        { let _ = (event.task_id, event.component); Ok(()) }
    }
}

#[cfg(target_os = "android")]
struct TaskDescriptionChangedEvent { info: Arc<TaskDescriptionInfo> }
#[cfg(target_os = "android")]
struct TaskDescriptionChangedRemoteDispatch {
    list: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: Arc<Monitor>,
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<TaskDescriptionChangedEvent> for TaskDescriptionChangedRemoteDispatch {
    fn dispatch(&self, event: TaskDescriptionChangedEvent) {
        self.try_dispatch(event).expect("Task-description callback failed");
    }
    fn try_dispatch(&self, event: TaskDescriptionChangedEvent) -> Result<(), CallbackFailure> {
        task_stack_remote_broadcast(&self.list, &self.monitor,
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::Description(Some(event.info)))
    }
}

#[cfg(target_os = "android")]
struct TaskMovedEvent { info: Arc<TaskDescriptionInfo>, front: bool }
#[cfg(target_os = "android")]
struct TaskMovedRemoteDispatch {
    list: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: Arc<Monitor>,
}

#[cfg(target_os = "android")]
struct TaskListUpdatedRemoteDispatch {
    list: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: Arc<Monitor>,
    stack_changed: bool,
}
#[cfg(target_os = "android")]
struct TaskRemovedRemoteDispatch {
    list: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: Arc<Monitor>,
}
#[cfg(target_os = "android")]
struct TaskRemovalStartedRemoteDispatch {
    list: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: Arc<Monitor>,
}
#[cfg(target_os = "android")]
struct TaskRequestedOrientationRemoteDispatch {
    list: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: Arc<Monitor>,
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<(i32, i32)> for TaskRequestedOrientationRemoteDispatch {
    fn dispatch(&self, event: (i32, i32)) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: (i32, i32)) -> Result<(), CallbackFailure> {
        task_stack_remote_broadcast(&self.list, &self.monitor,
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::RequestedOrientation(event.0, event.1))
    }
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<Arc<TaskDescriptionInfo>> for TaskRemovalStartedRemoteDispatch {
    fn dispatch(&self, info: Arc<TaskDescriptionInfo>) {
        if let Err(failure) = self.try_dispatch(info) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, info: Arc<TaskDescriptionInfo>) -> Result<(), CallbackFailure> {
        task_stack_remote_broadcast(&self.list, &self.monitor,
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::RemovalStarted(Some(info)))
    }
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<i32> for TaskRemovedRemoteDispatch {
    fn dispatch(&self, task_id: i32) {
        self.try_dispatch(task_id).expect("Task-removal callback failed");
    }
    fn try_dispatch(&self, task_id: i32) -> Result<(), CallbackFailure> {
        task_stack_remote_broadcast(&self.list, &self.monitor,
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::Removed(task_id))
    }
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<()> for TaskListUpdatedRemoteDispatch {
    fn dispatch(&self, event: ()) { self.try_dispatch(event).expect("Recent-list callback failed"); }
    fn try_dispatch(&self, _event: ()) -> Result<(), CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::task_stack_listener::Event;
        task_stack_remote_broadcast(&self.list, &self.monitor,
            if self.stack_changed { Event::StackChanged } else { Event::RecentUpdated })
    }
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<TaskMovedEvent> for TaskMovedRemoteDispatch {
    fn dispatch(&self, event: TaskMovedEvent) {
        self.try_dispatch(event).expect("Task-movement callback failed");
    }
    fn try_dispatch(&self, event: TaskMovedEvent) -> Result<(), CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::task_stack_listener::Event;
        task_stack_remote_broadcast(&self.list, &self.monitor,
            if event.front { Event::Front(Some(event.info)) } else { Event::Back(Some(event.info)) })
    }
}

// This is forAllRemoteListeners' real RemoteCallbackList and explicit finish point.
// Empty membership still begins/finishes. Only a checked RemoteException is caught;
// an unchecked failure skips the original finishBroadcast, retaining that snapshot.
#[cfg(target_os = "android")]
fn task_stack_remote_broadcast(
    list: &Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: &Monitor,
    event: native_framework::native_activity_task_manager_framework::task_stack_listener::Event)
    -> Result<(), CallbackFailure> {
    let _monitor = monitor.enter();
    let snapshot = list.begin_broadcast_explicit_typed().map_err(task_stack_broadcast_failure)?;
    for index in (0..snapshot.callbacks().len()).rev() {
        use native_framework::native_activity_task_manager_framework::task_stack_listener::TaskStackListenerReference;
        let listener = snapshot.cookie(index).and_then(|cookie| cookie.downcast_ref::<TaskStackListenerReference>())
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "TaskChangeNotificationController callback lacks its registered ITaskStackListener")))?;
        if let Err(original) = listener.invoke(event.clone()) {
            if !native_framework::native_binder_death::is_remote_callback_failure(&original) { return Err(original); }
        }
    }
    snapshot.finish_typed().map_err(task_stack_broadcast_failure)
}

#[cfg(target_os = "android")]
fn task_stack_broadcast_failure(
    failure: native_framework::native_remote_callback_list::BroadcastFailure) -> CallbackFailure {
    use native_framework::native_remote_callback_list::BroadcastFailure;
    match failure {
        // These facts come from the original shared owner's state checks.
        // Diagnostic text is only the exception message, never its classification.
        BroadcastFailure::AlreadyBroadcasting | BroadcastFailure::NotBroadcasting =>
            native_throwable_sdk::illegal_state_message(Some(
                &failure.to_string().to_utf16_vec())),
        BroadcastFailure::LockPoisoned => CallbackFailure::new(failure),
    }
}

fn local_listener_failure(message: String) -> CallbackFailure {
    // Only the preexisting native LocalService diagnostic representation enters
    // this conversion; real Binder/APP Throwable failures remain CallbackFailure.
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn task_notification_enqueue(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(original)) => Err(original),
        Err(original) => Err(CallbackFailure::new(original)),
    }
}

/// API-34 TaskChangeNotificationController's same local/remote membership and messages.
pub struct TaskChangeNotificationController {
    #[allow(dead_code)]
    supervisor: Arc<ActivityTaskSupervisor>,
    #[allow(dead_code)]
    main_handler: Handler,
    listeners: Mutex<Vec<Arc<dyn LockTaskModeListener>>>,
    task_moved_monitor: Monitor,
    task_moved_listeners: Mutex<Vec<LocalTaskStackListener>>,
    task_created_remote_queue: TypedHandler<TaskCreatedEvent>,
    #[cfg(target_os = "android")]
    remote_listeners: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    #[cfg(target_os = "android")]
    remote_listeners_monitor: Arc<Monitor>,
    #[cfg(target_os = "android")]
    task_description_changed_remote_queue: TypedHandler<TaskDescriptionChangedEvent>,
    #[cfg(target_os = "android")]
    task_moved_remote_queue: TypedHandler<TaskMovedEvent>,
    #[cfg(target_os = "android")]
    task_list_updated_remote_queue: TypedHandler<()>,
    #[cfg(target_os = "android")]
    task_stack_changed_remote_queue: TypedHandler<()>,
    #[cfg(target_os = "android")]
    task_removed_remote_queue: TypedHandler<i32>,
    #[cfg(target_os = "android")]
    task_removal_started_remote_queue: TypedHandler<Arc<TaskDescriptionInfo>>,
    #[cfg(target_os = "android")]
    task_requested_orientation_remote_queue: TypedHandler<(i32, i32)>,
}

/// Process-local equivalent of ActivityTaskManagerInternal.ScreenObserver.
///
/// Registration is owned by ATMS; callbacks are delivered by the existing screen-state
/// ingress when that ingress is wired by the display/power owner. No observer owns a thread.
pub trait ActivityTaskManagerScreenObserver: Send + Sync + 'static {
    /// Delivers ActivityTaskManagerInternal.onScreenAwakeChanged.
    fn on_awake_state_changed(&self, is_awake: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Delivers ActivityTaskManagerInternal.setLockScreenShown.
    fn on_keyguard_state_changed(&self, is_showing: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

#[derive(Debug)]
struct ScreenObserverIndexOutOfBounds { index: usize, length: usize }
impl std::fmt::Display for ScreenObserverIndexOutOfBounds {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "ATMS screen observer index {} out of bounds for length {}", self.index, self.length)
    }
}
impl std::error::Error for ScreenObserverIndexOutOfBounds {}

impl TaskChangeNotificationController {
    #[cfg(target_os = "android")]
    fn for_local_listeners(&self,
        event: native_framework::native_activity_task_manager_framework::task_stack_listener::Event,
        internal: impl Fn(&dyn TaskMovedToFrontListener) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.task_moved_monitor.enter();
        let count = self.task_moved_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.task_moved_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let result = match listener {
                LocalTaskStackListener::Internal(listener) => internal(listener.as_ref()),
                LocalTaskStackListener::Binder(listener) => listener.invoke(event.clone()),
            };
            if let Err(original) = result {
                // forAllLocalListeners catches each checked RemoteException,
                // even for local Binder calls. Unchecked failures retain the
                // same Throwable and leave this reverse live-list iteration.
                if !native_framework::native_binder_death::is_remote_callback_failure(&original) {
                    return Err(original);
                }
            }
        }
        Ok(())
    }
    /// Original local Binder classification, same ArrayList and RemoteCallbackList.
    /// Permissions belong to ATMS's entry, not to this notification controller.
    #[cfg(target_os = "android")]
    pub fn task_stack_listener_registration(&self,
        listener: Option<&native_framework::native_activity_task_manager_framework::task_stack_listener::TaskStackListenerReference>,
        register: bool) -> Result<(), CallbackFailure> {
        let Some(listener) = listener else { return Ok(()); };
        if listener.is_local_binder() {
            let _monitor = self.task_moved_monitor.enter();
            let mut listeners = self.task_moved_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let existing = listeners.iter().position(|entry| matches!(entry, LocalTaskStackListener::Binder(entry)
                if entry.binder() == listener.binder()));
            if register && existing.is_none() {
                listener.set_is_local();
                listeners.push(LocalTaskStackListener::Binder(listener.clone()));
            } else if !register {
                let removed = existing.map(|index| listeners.remove(index));
                drop(listeners); drop(removed);
            }
        } else {
            let _monitor = self.remote_listeners_monitor.enter();
            if register {
                self.remote_listeners.register_with_cookie(listener.binder().clone(),
                    Some(Arc::new(listener.clone())))
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            } else {
                self.remote_listeners.unregister(listener.binder())
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            }
        }
        Ok(())
    }
    /// Original synchronous reverse local listeners, then message 12 on the same H.
    #[cfg(target_os = "android")]
    pub fn notify_activity_requested_orientation_changed(self: &Arc<Self>, task_id: i32, orientation: i32)
        -> Result<(), CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::task_stack_listener::Event;
        self.for_local_listeners(Event::ActivityRequestedOrientation(task_id, orientation),
            |listener| listener.on_activity_requested_orientation_changed(task_id, orientation))?;
        post_owner_message(&self.main_handler, (task_id, orientation),
            Arc::new(ActivityRequestedOrientationDispatch(Arc::clone(self))), 0,
            native_framework::native_handler_runtime_owner::MessageOptions {
                what: 12, ..Default::default()
            }, Arc::clone(self))
    }
    /// Original synchronous reverse local listeners, then message 24 on the same H.
    #[cfg(target_os = "android")]
pub fn notify_task_focus_changed(self: &Arc<Self>, task_id: i32, focused: bool)
        -> Result<(), CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::task_stack_listener::Event;
        self.for_local_listeners(Event::Focus(task_id, focused),
            |listener| listener.on_task_focus_changed(task_id, focused))?;
        post_owner_message(&self.main_handler, (task_id, focused),
            Arc::new(TaskFocusChangedDispatch(Arc::clone(self))), 0,
            native_framework::native_handler_runtime_owner::MessageOptions {
                what: 24, ..Default::default()
            }, Arc::clone(self))
    }
    /// Original local callback prefix, followed by message 25 on the same controller Handler.
    #[cfg(target_os = "android")]
pub fn notify_task_requested_orientation_changed(&self, task_id: i32, orientation: i32)
        -> Result<(), CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::task_stack_listener::Event;
        self.for_local_listeners(Event::RequestedOrientation(task_id, orientation),
            |listener| listener.on_task_requested_orientation_changed(task_id, orientation).map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_requested_orientation_remote_queue.send((task_id, orientation),
            MessageOptions { what: 25, ..MessageOptions::default() }))
    }
    /// Original metrics first, cancel message 1, synchronous local callbacks, delayed remote.
    #[cfg(target_os = "android")]
pub fn notify_task_stack_changed(&self) -> Result<(), CallbackFailure> {
        self.supervisor.metrics_logger.log_window_state()?;
        self.main_handler.remove_messages(1);
        self.for_local_listeners(
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::StackChanged,
            |listener| listener.on_task_stack_changed().map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_stack_changed_remote_queue.send_delayed((), 100,
            MessageOptions { what: 1, ..MessageOptions::default() }))
    }
    /// Local removal callbacks precede message 9 on the original controller Handler.
    #[cfg(target_os = "android")]
pub fn notify_task_removed(&self, task_id: i32) -> Result<(), CallbackFailure> {
        self.for_local_listeners(
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::Removed(task_id),
            |listener| listener.on_task_removed(task_id).map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_removed_remote_queue.send(task_id,
            MessageOptions { what: 9, ..MessageOptions::default() }))
    }
    /// Original local notification and message 13, before the closing task's surfaces disappear.
    #[cfg(target_os = "android")]
pub fn notify_task_removal_started(&self, info: Arc<TaskDescriptionInfo>)
        -> Result<(), CallbackFailure> {
        self.for_local_listeners(
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::RemovalStarted(Some(info.clone())),
            |listener| listener.on_task_removal_started(&info).map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_removal_started_remote_queue.send(info,
            MessageOptions { what: 13, ..MessageOptions::default() }))
    }
    /// Original synchronous local callback followed by message 22 on the same Handler.
    #[cfg(target_os = "android")]
pub fn notify_task_list_updated(&self) -> Result<(), CallbackFailure> {
        self.for_local_listeners(
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::RecentUpdated,
            |listener| listener.on_recent_task_list_updated().map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_list_updated_remote_queue.send((),
            MessageOptions { what: 22, ..MessageOptions::default() }))
    }
    fn new(supervisor: Arc<ActivityTaskSupervisor>, atm_handler: &Handler) -> Arc<Self> {
        #[cfg(target_os = "android")]
        let remote_listeners = native_framework::native_remote_callback_list::RemoteCallbackList::new();
        #[cfg(target_os = "android")]
        let remote_listeners_monitor = Arc::new(Monitor::new());
        #[cfg(target_os = "android")]
        let main_handler=task_stack_cold_notifications::handler(atm_handler,&remote_listeners,&remote_listeners_monitor);
        #[cfg(not(target_os = "android"))]
        let main_handler=atm_handler.queue().create_handler(false,false);
        let task_created_remote_queue =
            main_handler.typed(Arc::new(TaskCreatedRemoteDispatch {
                #[cfg(target_os = "android")]
                list: Arc::clone(&remote_listeners),
                #[cfg(target_os = "android")]
                monitor: Arc::clone(&remote_listeners_monitor),
            }));
        #[cfg(target_os = "android")]
        let task_description_changed_remote_queue =
            main_handler.typed(Arc::new(TaskDescriptionChangedRemoteDispatch {
                list: Arc::clone(&remote_listeners), monitor: Arc::clone(&remote_listeners_monitor) }));
        #[cfg(target_os = "android")]
        let task_moved_remote_queue = main_handler.typed(Arc::new(TaskMovedRemoteDispatch {
            list: Arc::clone(&remote_listeners), monitor: Arc::clone(&remote_listeners_monitor) }));
        #[cfg(target_os = "android")]
        let task_list_updated_remote_queue = main_handler.typed(Arc::new(TaskListUpdatedRemoteDispatch {
            list: Arc::clone(&remote_listeners), monitor: Arc::clone(&remote_listeners_monitor), stack_changed: false }));
        #[cfg(target_os = "android")]
        let task_stack_changed_remote_queue = main_handler.typed(Arc::new(TaskListUpdatedRemoteDispatch {
            list: Arc::clone(&remote_listeners), monitor: Arc::clone(&remote_listeners_monitor), stack_changed: true }));
        #[cfg(target_os = "android")]
        let task_removed_remote_queue = main_handler.typed(Arc::new(TaskRemovedRemoteDispatch {
            list: Arc::clone(&remote_listeners), monitor: Arc::clone(&remote_listeners_monitor) }));
        #[cfg(target_os = "android")]
        let task_removal_started_remote_queue = main_handler.typed(Arc::new(TaskRemovalStartedRemoteDispatch {
            list: Arc::clone(&remote_listeners), monitor: Arc::clone(&remote_listeners_monitor) }));
        #[cfg(target_os = "android")]
        let task_requested_orientation_remote_queue = main_handler.typed(Arc::new(TaskRequestedOrientationRemoteDispatch {
            list: Arc::clone(&remote_listeners), monitor: Arc::clone(&remote_listeners_monitor) }));
        Arc::new(Self {
            supervisor,
            main_handler,
            listeners: Mutex::new(Vec::new()),
            task_moved_monitor: Monitor::new(),
            task_moved_listeners: Mutex::new(Vec::new()),
            task_created_remote_queue,
            #[cfg(target_os = "android")]
            remote_listeners,
            #[cfg(target_os = "android")]
            remote_listeners_monitor,
            #[cfg(target_os = "android")]
            task_description_changed_remote_queue,
            #[cfg(target_os = "android")]
            task_moved_remote_queue,
            #[cfg(target_os = "android")]
            task_list_updated_remote_queue,
            #[cfg(target_os = "android")]
            task_stack_changed_remote_queue,
            #[cfg(target_os = "android")]
            task_removed_remote_queue,
            #[cfg(target_os = "android")]
            task_removal_started_remote_queue,
            #[cfg(target_os = "android")]
            task_requested_orientation_remote_queue,
        })
    }

    /// Task.java's `notifyTaskCreated(taskId, null)`: local listeners run immediately in
    /// reverse registration order, then the distinct controller Handler receives message 8.
    /// A dead Looper makes Message.sendToTarget return false; it does not undo local callbacks.
pub fn notify_task_created(&self, task_id: i32,
        component: Option<native_framework::native_intent::ComponentName>) -> Result<(), CallbackFailure> {
        // One immutable value allocation belongs to this notification, shared by
        // synchronous local callbacks and the accepted remote Message.obj.
        let component = component.map(Arc::new);
        #[cfg(target_os = "android")]
        {
            use native_framework::native_activity_task_manager_framework::task_stack_listener::Event;
            let loan = component.as_ref().map(|value|
                native_framework::native_intent::component_reference::ComponentReference::from_component(value.clone()));
            self.for_local_listeners(Event::Created(task_id, loan),
                |listener| listener.on_task_created(task_id, component.as_deref()).map_err(local_listener_failure))?;
        }
        #[cfg(not(target_os = "android"))]
        {
            let _monitor = self.task_moved_monitor.enter();
            let count = self.task_moved_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let listener = self.task_moved_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let LocalTaskStackListener::Internal(listener) = listener;
                listener.on_task_created(task_id, component.as_deref()).map_err(local_listener_failure)?;
            }
        }
        task_notification_enqueue(self.task_created_remote_queue.send(TaskCreatedEvent { task_id, component },
            MessageOptions { what: 8, ..MessageOptions::default() }))
    }

    /// Original root Task constructor passes a null realActivity to this same controller.
pub fn notify_root_home_task_created(&self, task_id: i32) -> Result<(), CallbackFailure> {
        self.notify_task_created(task_id, None)
    }

    /// Task.updateTaskDescription invokes local listeners synchronously, then sends its one
    /// TaskChangeNotificationController Handler message (what=11) even with no remote listener.
    #[cfg(target_os = "android")]
pub fn notify_task_description_changed(&self, info: Arc<TaskDescriptionInfo>) -> Result<(), CallbackFailure> {
        self.for_local_listeners(
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::Description(Some(info.clone())),
            |listener| listener.on_task_description_changed(&info).map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_description_changed_remote_queue.send(TaskDescriptionChangedEvent { info },
            MessageOptions { what: 11, ..MessageOptions::default() }))
    }

    /// Original local Binder/TaskStackListener list: duplicate registration uses object identity.
    pub fn register_task_moved_listener(
        &self, listener: Arc<dyn TaskMovedToFrontListener>,
    ) -> Result<(), String> {
        let _guard = self.task_moved_monitor.enter();
        let mut listeners = self.task_moved_listeners.lock()
            .map_err(|_| "ATMS task-stack listener registry lock poisoned".to_owned())?;
        let identity = Arc::as_ptr(&listener) as *const ();
        if !listeners.iter().any(|entry| matches!(entry, LocalTaskStackListener::Internal(entry)
            if std::ptr::eq(Arc::as_ptr(entry) as *const (), identity))) {
            listeners.push(LocalTaskStackListener::Internal(listener));
        }
        Ok(())
    }

    /// Original local listeners run synchronously at the TaskDisplayArea producer, in reverse
    /// registration order; the remote Handler/Binder branch is separate and not copied here.
    #[cfg(target_os = "android")]
pub fn notify_task_moved_to_front(&self, info: Arc<TaskDescriptionInfo>) -> Result<(), CallbackFailure> {
        self.for_local_listeners(
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::Front(Some(info.clone())),
            |listener| listener.on_task_moved_to_front().map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_moved_remote_queue.send(TaskMovedEvent { info, front: true },
            MessageOptions { what: 10, ..MessageOptions::default() }))
    }

    /// Original notifyTaskMovedToBack, with the full Task.getTaskInfo already evaluated.
    #[cfg(target_os = "android")]
pub fn notify_task_moved_to_back(&self, info: Arc<TaskDescriptionInfo>) -> Result<(), CallbackFailure> {
        self.for_local_listeners(
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::Back(Some(info.clone())),
            |listener| listener.on_task_moved_to_back(&info).map_err(local_listener_failure))?;
        task_notification_enqueue(self.task_moved_remote_queue.send(TaskMovedEvent { info, front: false },
            MessageOptions { what: 27, ..MessageOptions::default() }))
    }

    /// Registers a live listener without transferring notification authority.
    pub fn register_listener(&self, listener: Arc<dyn LockTaskModeListener>) -> Result<(), String> {
        let mut listeners = self
            .listeners
            .lock()
            .map_err(|_| "ATMS task-listener registry lock poisoned".to_owned())?;
        let listener_data = Arc::as_ptr(&listener) as *const ();
        if listeners
            .iter()
            .any(|entry| std::ptr::eq(Arc::as_ptr(entry) as *const (), listener_data))
        {
            return Ok(());
        }
        listeners.push(listener);
        Ok(())
    }

    /// Unregisters the same listener object previously registered with this controller.
    pub fn unregister_listener(
        &self,
        listener: &Arc<dyn LockTaskModeListener>,
    ) -> Result<(), String> {
        let listener_data = Arc::as_ptr(listener) as *const ();
        self.listeners
            .lock()
            .map_err(|_| "ATMS task-listener registry lock poisoned".to_owned())?
            .retain(|entry| !std::ptr::eq(Arc::as_ptr(entry) as *const (), listener_data));
        Ok(())
    }
}

impl LockTaskModeNotificationEndpoint for TaskChangeNotificationController {
    fn notify_lock_task_mode_changed(&self, mode: LockTaskModeState) -> Result<(), String> {
        let listeners = self
            .listeners
            .lock()
            .map_err(|_| "ATMS task-listener registry lock poisoned".to_owned())?
            .clone();
        for listener in listeners {
            if let Err(error) = listener.on_lock_task_mode_changed(mode) {
                log::warn!("ATMS lock-task listener delivery failed: {error}");
            }
        }
        Ok(())
    }
}

/// Dependencies present at AOSP's `ActivityTaskManagerService.initialize` boundary.
pub struct NativeActivityTaskManagerSystemServerDependencies<'a> {
    /// Handler backed by `DisplayThread.get().getLooper()`, shared with ActivityTaskSupervisor.
    pub display_thread_handler: &'a Handler,
    /// Existing SystemServer/application main Handler used by Context's main executor.
    pub system_server_main_handler: &'a Handler,
    /// Live Permission owner queried for every privileged entry point.
    pub permissions: Arc<dyn ActivityTaskPermissionSource>,
    /// Same AMS IntentFirewall Arc constructed immediately before ATMS.initialize.
    #[cfg(target_os = "android")]
    pub intent_firewall: Arc<dyn ActivityTaskIntentFirewall>,
    /// RRO-resolved framework Resources owned by the existing resource graph.
    pub resources: Arc<dyn ActivityTaskManagerResourcesSource>,
    /// ActivityThread's already-cached System UI Context, retained by AppWarnings.
    #[cfg(target_os = "android")]
    pub ui_context: NativeApplicationContext,
    /// The same ActivityThread.currentActivityThread retained as ATMS.mSystemThread. Per-display
    /// System UI Contexts come from this owner's cache at the original consumer call site.
    #[cfg(target_os = "android")]
    pub system_thread: Arc<NativeSystemActivityThread>,
    /// ATMS.mContext: the System Context, distinct from the cached System UI Context.
    #[cfg(target_os = "android")]
    pub context: NativeApplicationContext,
    /// SystemServiceManager.ensureSystemDir's process-cached directory.
    #[cfg(target_os = "android")]
    pub system_directory: PathBuf,
}

/// Sole Native ATMS owner for live Task and LockTask state.
pub struct ActivityTaskManagerAuthority {
    #[cfg(target_os = "android")]
    last_anr_state: Mutex<Option<Arc<native_framework::native_fast_print_writer::StringWriterSnapshot>>>,
    supervisor: Arc<ActivityTaskSupervisor>,
    #[cfg(target_os = "android")]
    intent_firewall: Arc<dyn ActivityTaskIntentFirewall>,
    #[cfg(target_os = "android")]
    permission_policy_internal: Mutex<Option<
        crate::native_permission_policy_internal_client::PermissionPolicyInternal>>,
    #[cfg(target_os = "android")]
    package_manager_internal: Mutex<Option<
        native_package_manager_internal_client::PackageManagerInternal>>,
    // Original volatile mSleeping: LocalService.isSleeping is a lock-free field read,
    // even when called with AMS/mProcLock held. Keep a single field, not a copied cache.
    #[cfg(target_os = "android")]
    sleeping: std::sync::atomic::AtomicBool,
    #[cfg(target_os = "android")]
    defer_advanced_home_handoff_for_core_diagnostic: std::sync::atomic::AtomicBool,
    #[cfg(target_os = "android")]
    vr_2d_display_id: std::sync::atomic::AtomicI32,
    #[cfg(target_os = "android")]
    visible_activity_process_tracker: VisibleActivityProcessTracker,
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // ATMS retains the boot-time GL version for its later display consumers.
    gl_es_version: i32,
    #[cfg(target_os = "android")]
    back_navigation_controller: BackNavigationController,
    #[cfg(target_os = "android")]
    window_organizer_controller: Arc<WindowOrganizerController>,
    #[allow(dead_code)] // Same KeyguardController owner also retained by TaskSupervisor.
    keyguard_controller: Arc<KeyguardController>,
    #[allow(dead_code)] // Keep ATMS's original strong VrController field through systemReady.
    vr_controller: Arc<VrController>,
    #[cfg(target_os = "android")]
    context: NativeApplicationContext,
    #[cfg(target_os = "android")]
    ui_context: NativeApplicationContext,
    #[cfg(target_os = "android")]
    system_thread: Arc<NativeSystemActivityThread>,
    #[cfg(target_os = "android")]
    activity_client_controller: Arc<ActivityClientController>,
    #[cfg(target_os = "android")]
    activity_client_controller_binder: binder::SpIBinder,
    // Original ATMS profile fields. Their initial nulls are state, not a getter
    // that silently discards an unexpected profiler. Active profiling still needs
    // its original ProfileFd dup/close producer and is reported explicitly.
    #[cfg(target_os = "android")]
    profiler_info: Mutex<Option<Arc<native_framework::native_application_thread_client::
        launch_activity_transport::NativeProfilerInfo>>>,
    #[cfg(target_os = "android")]
    profile_app: Mutex<Option<String>>,
    #[cfg(target_os = "android")]
    profile_process: Mutex<Option<Weak<ActivityTaskWindowProcessController>>>,
    #[cfg(target_os = "android")]
    internal_service: Arc<local_service::ActivityTaskManagerLocalService>,
    #[cfg(target_os = "android")]
    activity_start_controller: Arc<ActivityStartController>,
    #[cfg(target_os = "android")]
    package_config_persister: PackageConfigPersister,
    #[cfg(target_os = "android")]
    process_names: Mutex<BTreeMap<String, BTreeMap<i32, Arc<ActivityTaskWindowProcessController>>>>,
    #[cfg(target_os = "android")]
    process_map: Mutex<window_process_controller::WindowProcessControllerMap>,
    #[cfg(target_os = "android")]
    home_process: Mutex<Option<Arc<ActivityTaskWindowProcessController>>>,
    #[cfg(target_os = "android")]
    heavy_weight_process: Mutex<Option<Arc<ActivityTaskWindowProcessController>>>,
    #[cfg(target_os = "android")]
    app_switches_state: std::sync::atomic::AtomicI32,
    last_stop_app_switches_time: std::sync::atomic::AtomicU64,
    #[cfg(target_os = "android")]
    active_uids: mirror_active_uids::MirrorActiveUids,
    #[cfg(target_os = "android")]
    process_package_cache: Mutex<window_process_controller::ProcessPackageCache>,
    #[cfg(target_os = "android")]
    activity_manager_internal: Mutex<Option<ActivityManagerInternal>>,
    // Original mAnrController is one CoreOj ArrayList, not a policy snapshot/cache.
    #[cfg(target_os = "android")]
    anr_controllers: Arc<native_core_oj::native_array_list::ArrayList>,
    // Original nullable, lazily initialized mUserManager. Reading this cache must not
    // move getUserManager's ServiceManager query into maybeHideLockedProfile.
    #[cfg(target_os = "android")]
    user_manager: Mutex<Option<binder::Strong<dyn native_user_service_aidl::aidl::com::android::
        server::pm::nativeuser::INativeUser::INativeUser>>>,
    #[cfg(target_os = "android")]
    background_start_callback: Mutex<Option<Arc<dyn window_process_controller::ActivityTaskBackgroundActivityStartCallback>>>,
    // Original ATMS.mController initializer; external setActivityController is unselected here.
    #[cfg(target_os = "android")]
    activity_controller: Mutex<Option<binder::SpIBinder>>,
    task_handler: Handler,
    #[cfg(target_os = "android")]
    update_oom_adj_callback: native_framework::native_handler_runtime::CallbackToken,
    #[cfg(target_os = "android")]
    update_lock: Arc<native_framework::native_update_lock::UpdateLock>,
    #[cfg(target_os = "android")]
    configuration_messages: TypedHandler<configuration_update::ConfigurationMessage>,
    #[cfg(target_os = "android")]
    ui_handler: Handler,
    #[cfg(target_os = "android")]
    #[allow(dead_code)]
    app_warnings: Arc<app_warnings::AppWarnings>,
    #[cfg(target_os = "android")]
    #[allow(dead_code)]
    compat_mode_packages: compat_mode_packages::CompatModePackages,
    #[cfg(target_os = "android")]
    #[allow(dead_code)]
    recent_tasks: recent_tasks::RecentTasks,
    factory_test_mode: i32,
    global_lock: Arc<ActivityTaskGlobal>,
    activity_interceptors: Mutex<BTreeMap<i32, Arc<dyn ActivityStartInterceptorCallback>>>,
    permissions: Arc<dyn ActivityTaskPermissionSource>,
    asynchronous: LockTaskAsyncRuntime,
    task_change_notifications: Arc<TaskChangeNotificationController>,
    screen_observers: Mutex<Vec<Arc<dyn ActivityTaskManagerScreenObserver>>>,
    system_ready: system_ready::ActivityTaskManagerSystemReadyRuntime,
}

#[cfg(target_os = "android")]
struct UpdateOomAdjDispatch;
#[cfg(target_os = "android")]
struct ResumeForegroundAppSwitches;
#[cfg(target_os = "android")]
const RESUME_FG_APP_SWITCH_MSG: i32 = 4;

#[cfg(target_os = "android")]
impl TypedEventDispatcher<Arc<ActivityTaskManagerAuthority>> for ResumeForegroundAppSwitches {
    fn dispatch(&self, owner: Arc<ActivityTaskManagerAuthority>) {
        let _global = owner.global_lock.monitor.enter();
        // H.RESUME_FG_APP_SWITCH_MSG leaves an explicit resumeAppSwitches intact.
        let _ = owner.app_switches_state.compare_exchange(0, 1,
            std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(target_os = "android")]
fn unpaired_top_resume(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}

// Original ATMS/Supervisor H, adopted from its SDK-compatible owned handle. Only the
// escaping view acquires the actual original Runnable/Message source root.
#[cfg(target_os = "android")]
fn post_owner_message<E: Send + 'static, T: std::any::Any + Send + Sync>(
    handler: &Handler, event: E,
    dispatcher: Arc<dyn native_framework::native_handler_runtime_owner::TypedEventDispatcher<E>>,
    delay: u64, options: native_framework::native_handler_runtime_owner::MessageOptions,
    source: Arc<T>) -> Result<(), CallbackFailure> {
    use native_framework::native_handler_runtime_owner as owner;
    let rooted = unsafe { owner::handler_with_source_lease(handler.clone().into_owned_native_handle(),
        native_framework::native_application_abi::SourceLease::Rust(source)) };
    let handler = unsafe { owner::handler_from_owned_native_handle(rooted) };
    match handler.typed(dispatcher).send_delayed(event, delay, options) {
        Ok(()) | Err(owner::HandlerError::QueueClosed) => Ok(()),
        Err(owner::HandlerError::CallbackFailed(failure)) => Err(unsafe {
            CallbackFailure::from_owned_handle(failure.into_owned_runtime_handle()) }),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

#[cfg(target_os = "android")]
struct UpdateLockDispatch {
    service: Arc<ActivityTaskManagerAuthority>,
    _record: Arc<dyn ActivityTaskStarterRecord>,
}
#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime_owner::TypedEventDispatcher<bool> for UpdateLockDispatch {
    fn dispatch(&self, next: bool) {
        if let Err(failure) = self.try_dispatch(next) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, next: bool) -> Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        if self.service.update_lock.is_held() != next {
            if next { self.service.update_lock.acquire() }
            else { self.service.update_lock.release() }
                .map_err(|failure| unsafe {
                    native_framework::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                        failure.into_owned_handle()) })?;
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
struct ActivityRequestedOrientationDispatch(Arc<TaskChangeNotificationController>);
#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime_owner::TypedEventDispatcher<(i32, i32)> for ActivityRequestedOrientationDispatch {
    fn dispatch(&self, event: (i32, i32)) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: (i32, i32)) -> Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        task_stack_remote_broadcast(&self.0.remote_listeners, &self.0.remote_listeners_monitor,
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::ActivityRequestedOrientation(event.0, event.1))
            .map_err(|failure| unsafe { native_framework::native_handler_runtime_owner::CallbackFailure::
                from_owned_runtime_handle(failure.into_owned_handle()) })
    }
}
#[cfg(target_os = "android")]
struct TaskFocusChangedDispatch(Arc<TaskChangeNotificationController>);
#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime_owner::TypedEventDispatcher<(i32, bool)> for TaskFocusChangedDispatch {
    fn dispatch(&self, event: (i32, bool)) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: (i32, bool)) -> Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        task_stack_remote_broadcast(&self.0.remote_listeners, &self.0.remote_listeners_monitor,
            native_framework::native_activity_task_manager_framework::task_stack_listener::Event::Focus(event.0, event.1))
            .map_err(|failure| unsafe { native_framework::native_handler_runtime_owner::CallbackFailure::
                from_owned_runtime_handle(failure.into_owned_handle()) })
    }
}
#[cfg(target_os = "android")]
struct TrimApplicationsDispatch;
#[cfg(target_os = "android")]
impl TypedEventDispatcher<Arc<ActivityTaskManagerAuthority>> for TrimApplicationsDispatch {
    fn dispatch(&self, service: Arc<ActivityTaskManagerAuthority>) {
        if let Err(failure) = self.try_dispatch(service) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, service: Arc<ActivityTaskManagerAuthority>) -> Result<(), CallbackFailure> {
        // The original lambda reads mAmInternal on mH execution, rather than
        // binding the service at admission. The queued work roots the same ATMS.
        let internal = service.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        internal.trim_applications()
    }
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<Arc<ActivityTaskManagerAuthority>> for UpdateOomAdjDispatch {
    fn dispatch(&self, service: Arc<ActivityTaskManagerAuthority>) {
        if let Err(failure) = self.try_dispatch(service) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, service: Arc<ActivityTaskManagerAuthority>)
        -> Result<(), CallbackFailure> {
        // mUpdateOomAdjRunnable reads mAmInternal at execution, unlike a bound method
        // reference. The same service allocation stays live through execution/discard.
        let manager = service.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .update_oom_adj(1) // OOM_ADJ_REASON_ACTIVITY
    }
}

/// One original ActivityOptions object held across WMS root HOME Task creation, then moved
/// back to its ATMS Starter. WMS never owns a second options authority or decodes its payload.
#[cfg(target_os = "android")]
pub struct HomeActivityOptions(native_framework::native_activity_options::ActivityOptionsReference);

impl ActivityTaskManagerAuthority {
    /// Original idle footer's unconditional mH.post, with post(false) ignored.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn post_trim_applications_for_idle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        match self.task_handler.typed(Arc::new(TrimApplicationsDispatch))
            .send(Arc::clone(self), MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// Original Supervisor message 202, on its existing mHandler, not a new resume queue.
    #[cfg(target_os = "android")]
    pub fn schedule_resume_top_activities(&self) -> Result<(), CallbackFailure> {
        self.supervisor.schedule_resume_top_activities()
    }

    /// Original LocalService.onHandleAppCrash, with the same WPC and global monitor.
    #[cfg(target_os = "android")]
    pub fn on_handle_app_crash(&self, process: &Arc<ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        process.handle_app_crash()
    }

    /// Original LocalService.finishTopCrashedActivities, including nullable Root task selection.
    #[cfg(target_os = "android")]
    pub fn finish_top_crashed_activities(&self, process: &Arc<ActivityTaskWindowProcessController>,
        reason: &str) -> Result<i32, CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        let root = self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone();
        let root = root.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.finish_top_crashed_activities(process, reason)
    }

    /// Original LocalService.resumeTopActivities: synchronous Root resume, then optional idle.
    #[cfg(target_os = "android")]
    pub fn resume_top_activities(&self, schedule_idle: bool) -> Result<(), CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        let root = self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.resume_focused_tasks_top_activities(None, None, None, false)?;
        if schedule_idle { self.supervisor.schedule_idle()?; }
        Ok(())
    }

    /// Original finish bookkeeping on this same Supervisor. Caller keeps mGlobalLock;
    /// short field locks release before any observer, waiting or final reference drop.
    #[cfg(target_os = "android")]
    pub fn remove_no_history_activity_for_finish(&self, activity: &Arc<dyn ActivityTaskStarterRecord>) {
        self.supervisor.remove_no_history_activity(activity);
    }
    /// Original startPausing adds the same non-finishing no-history Record once.
    #[cfg(target_os = "android")]
    pub fn add_no_history_activity_for_pause(&self, activity: Arc<dyn ActivityTaskStarterRecord>) {
        self.supervisor.add_no_history_activity(activity);
    }
    /// Original mH.post(mAmInternal::updateCpuStats), retaining the published AMS service.
    #[cfg(target_os = "android")]
    pub fn update_cpu_stats_for_pause(&self) -> Result<(), CallbackFailure> {
        let internal = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match native_framework::native_handler_runtime::HandlerExecutor::new(&self.task_handler)
            .execute(move || internal.update_cpu_stats()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// The posted original Holder runnable reads this same mAmInternal only on execution.
    #[cfg(target_os = "android")]
    pub fn disconnect_activity_services(&self, holder: &dyn
        native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder)
        -> Result<(), CallbackFailure> {
        let internal = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        internal.disconnect_activity_from_services(holder)
    }
    /// Acquires the single launch lock initialized by the original power prefix.
    #[cfg(target_os = "android")]
    pub fn acquire_launch_wake_lock_for_pause(&self) -> Result<(), CallbackFailure> {
        self.supervisor.acquire_launch_wake_lock()
    }
    /// Original logAppTooSlow has an unconditional `true || Build.IS_USER` early return.
    /// Inputs are still evaluated by the caller; no ANR dump or disk read is reachable.
    #[cfg(target_os = "android")]
    pub fn log_app_too_slow(&self, _process: Option<&Arc<ActivityTaskWindowProcessController>>,
        _start_time: i64, _message: &str) {}
    /// Retains the actual Record in original mFinishingActivities until idle/cleanup.
    #[cfg(target_os = "android")]
    pub fn add_finishing_activity_for_finish(&self, activity: Arc<dyn ActivityTaskStarterRecord>) {
        self.supervisor.add_finishing_activity(activity);
    }
    /// Original cleanupActivity removes finishing then releases visibility waiters.
    #[cfg(target_os = "android")]
    pub fn cleanup_activity_for_finish(&self, activity: &Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let guard = self.global_lock.enter_monitor();
        self.supervisor.cleanup_activity_for_finish(&guard, activity)
    }
    /// Original mStoppingActivities identity removal, independent of finishing.
    #[cfg(target_os = "android")]
    pub fn remove_stopping_activity_for_finish(&self, activity: &Arc<dyn ActivityTaskStarterRecord>) {
        self.supervisor.remove_stopping_activity(activity);
    }
    /// Same original mStoppingActivities membership before its event/write point.
    #[cfg(target_os = "android")]
    pub fn contains_stopping_activity_for_finish(&self, activity: &Arc<dyn ActivityTaskStarterRecord>) -> bool {
        self.supervisor.contains_stopping_activity(activity)
    }
    /// Original caller has already written the add-to-stopping event.
    #[cfg(target_os = "android")]
    pub fn add_stopping_activity_for_finish(&self, activity: Arc<dyn ActivityTaskStarterRecord>) {
        self.supervisor.add_stopping_activity(activity);
    }
    /// Reads the actual list size for MAX_STOPPING_TO_FORCE.
    #[cfg(target_os = "android")]
    pub fn stopping_activity_count_for_finish(&self) -> usize { self.supervisor.stopping_activity_count() }
    /// Original IDLE_NOW_MSG, not a separate finish queue.
    #[cfg(target_os = "android")]
    pub fn schedule_idle_for_finish(&self) -> Result<(), CallbackFailure> { self.supervisor.schedule_idle() }
    /// Original IDLE_TIMEOUT_MSG retains this Record and its original Message.obj identity.
    #[cfg(target_os = "android")]
    pub fn schedule_idle_timeout_for_finish(&self, record: Arc<dyn ActivityIdleRecord>) -> Result<(), CallbackFailure> {
        self.supervisor.schedule_idle_timeout(Some(record))
    }
    /// Removes the actual Supervisor idle message for this Record.
    #[cfg(target_os = "android")]
    pub fn remove_idle_timeout_for_finish(&self, object: native_framework::native_handler_runtime::ObjectToken) {
        self.supervisor.remove_idle_timeout_for_finish(object);
    }
    /// Destroy ACK reads the original nullable Task and the same Task-owned deferred-kill flag.
    #[cfg(target_os = "android")]
    pub fn kill_task_processes_on_destroyed_if_needed(&self,
        task: Option<&Arc<dyn ActivityTaskStarterTask>>) -> Result<(), CallbackFailure> {
        self.supervisor.kill_task_processes_on_destroyed_if_needed(task)
    }

    /// Original clearHeavyWeightProcessIfEquals commits mHeavyWeightProcess before posting.
    #[cfg(target_os = "android")]
    pub fn clear_heavy_weight_process_if_equals(&self,
        process: &Arc<ActivityTaskWindowProcessController>) -> Result<(), CallbackFailure> {
        let previous = {
            let mut heavy = self.heavy_weight_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !heavy.as_ref().map_or(false, |heavy| Arc::ptr_eq(heavy, process)) { return Ok(()); }
            heavy.take()
        };
        drop(previous);
        // The non-null heavy-weight producer/notification path has not been migrated.
        // Preserve the committed field and the precise missing post, not successful cancellation.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ATMS cancelHeavyWeightProcessNotification same NotificationManager receiver is not paired")))
    }
    /// Task.resume reads the original Supervisor's counter under this global monitor.
    #[cfg(target_os = "android")]
    pub fn ready_to_resume_for_launch(&self) -> bool {
        let guard = self.global_lock.enter_monitor();
        self.supervisor.ready_to_resume(&guard)
    }

    /// Same mNoAnimActivities membership used by the TaskFragment transition choice.
    #[cfg(target_os = "android")]
    pub fn is_no_animation_activity_for_resume(&self, activity: &Arc<dyn ActivityTaskStarterRecord>) -> bool {
        self.supervisor.contains_no_animation_activity(activity)
    }

    /// Task.startActivityLocked removes only its same Record under the original global monitor.
    #[cfg(target_os = "android")]
    pub fn remove_no_animation_activity_for_start(&self, activity: &Arc<dyn ActivityTaskStarterRecord>) {
        self.supervisor.remove_no_animation_activity(activity);
    }

    /// Original list clear occurs only after options animation completes.
    #[cfg(target_os = "android")]
    pub fn clear_no_animation_activities_for_resume(&self) { self.supervisor.clear_no_animation_activities(); }

    /// The sleep-resume branch reads Supervisor's original no-history list.
    #[cfg(target_os = "android")]
    pub fn finish_no_history_activities_for_resume(&self,
        next: &Arc<dyn ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        self.supervisor.finish_no_history_activities_for_resume(next)
    }

    /// Original shutting-down bit, distinct from the sleeping/display predicates.
    #[cfg(target_os = "android")]
    pub fn is_shutting_down_for_resume(&self) -> Result<bool, CallbackFailure> {
        Ok(self.lock_state().map_err(CallbackFailure::new)?.shutting_down)
    }
    /// Original LocalService.canShowErrorDialogs; short stored-field reads do
    /// not hold a Rust borrow across Keyguard, AMS, User or Settings callbacks.
    #[cfg(target_os = "android")]
    pub fn can_show_error_dialogs(&self) -> Result<bool,CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        {
            let state = self.lock_state().map_err(CallbackFailure::new)?;
            if !state.show_dialogs || self.is_sleeping() || state.shutting_down { return Ok(false); }
        }
        if self.keyguard_controller.is_keyguard_or_aod_showing(0) { return Ok(false); }
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = am.current_user_id();
        if self.get_user_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .hasUserRestriction("no_system_error_dialogs", user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            return Ok(false);
        }
        let settings = self.lock_state().map_err(CallbackFailure::new)?.configuration_settings.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !native_framework::native_user_manager::is_device_in_demo_mode(&settings)? {
            return Ok(true);
        }
        Ok(!am.current_user_is_demo()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    /// Original Keyguard display state compares the same ActivityRecord identity.
    #[cfg(target_os = "android")]
    pub fn top_activity_occludes_keyguard_for_finish(&self, display_id: i32,
        activity: &dyn ActivityTaskStarterRecord) -> bool {
        self.keyguard_controller.top_activity_occludes_keyguard(display_id, activity)
    }
    /// Original KeyguardController query on this instance's canonical display state.
    /// Display identity is read at the original two predicate evaluation points.
    #[cfg(target_os = "android")]
    pub fn check_keyguard_visibility_for_finish(&self, can_show_with_insecure_keyguard: bool,
        display_id: impl FnMut() -> Result<i32, CallbackFailure>, activity: &dyn ActivityTaskStarterRecord)
        -> Result<bool, CallbackFailure> {
        self.keyguard_controller.check_activity_visibility(self, can_show_with_insecure_keyguard,
            display_id, activity)
    }
    /// Original getCurrentUserId reads mAmInternal, not a display/user snapshot.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn current_user_id_for_keyguard(&self) -> Result<i32, CallbackFailure> {
        let manager = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(manager.current_user_id())
    }
    /// Original current dream state held by this service's one KeyguardController.
    #[cfg(target_os = "android")]
    pub fn is_showing_dream_for_keyguard(&self) -> bool {
        self.keyguard_controller.is_showing_dream()
    }
    /// Original visibility flag on the one TaskSupervisor.
    #[cfg(target_os = "android")]
    pub fn app_visibilities_changed_since_last_pause(&self) -> bool {
        self.supervisor.app_visibilities_changed_since_last_pause()
    }
    /// Commit only at the original setVisibility/completePause points.
    #[cfg(target_os = "android")]
    pub fn set_app_visibilities_changed_since_last_pause(&self, changed: bool) {
        self.supervisor.set_app_visibilities_changed_since_last_pause(changed);
    }
    /// Original pause-completion notification, before clearing the Supervisor flag.
    #[cfg(target_os = "android")]
    pub fn notify_task_stack_changed_for_pause(&self) -> Result<(), CallbackFailure> {
        self.task_change_notifications.notify_task_stack_changed()
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn focused_root_task_for_metrics(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure> {
        let root = self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone();
        root.ok_or_else(native_throwable_sdk::null_pointer_failure)?.focused_root_task_for_metrics()
    }

    /// Task.removeIfPossible always visits the original LockTaskController first.
    #[cfg(target_os = "android")]
    pub fn clear_locked_task_for_finish(&self) -> Result<(), CallbackFailure> {
        let _global = self.global_lock.enter_monitor();
        if self.lock_state().map_err(CallbackFailure::new)?.lock_task.is_empty() { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "LockTaskController.clearLockedTask live WMS Task membership is not paired")))
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn activity_blocked_from_finish(&self, record: &dyn ActivityIdleRecord)
        -> Result<bool, CallbackFailure> {
        // LockTaskController.java:255 evaluates mLockTaskAuth before isRootTask.
        if record.task_lock_auth_for_finish()? == LockTaskAuth::LaunchablePrivileged {
            return Ok(false);
        }
        if self.lock_state().map_err(CallbackFailure::new)?.lock_task.root().is_none() {
            return Ok(false);
        }
        // The existing nonempty LockTask model has no same-WMS-Task membership projection.
        // Neither a task ID comparison nor a fabricated false can replace that relationship.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "LockTaskController.activityBlockedFromFinish live Task membership is not paired")))
    }

    /// Task.canMoveTaskToBack: LockTaskController.canMoveTaskToBack, then the
    /// IActivityController preflight when the root task is top in its display area.
    #[cfg(target_os = "android")]
    pub fn can_move_task_to_back(&self, top_root_task_in_area: bool) -> Result<bool, CallbackFailure> {
        if self.lock_state().map_err(CallbackFailure::new)?.lock_task.root().is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "LockTaskController.canMoveTaskToBack live Task membership is not paired")));
        }
        if top_root_task_in_area && self.activity_controller_for_finish().is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Task.canMoveTaskToBack IActivityController.activityResuming is not paired")));
        }
        Ok(true)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn activity_controller_for_finish(&self) -> Option<binder::SpIBinder> {
        self.activity_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Task.checkReadyForSleep uses this same Supervisor and global monitor.
    #[cfg(target_os = "android")]
    pub fn check_ready_for_sleep(&self, allow_delay: bool) -> Result<(), CallbackFailure> {
        self.supervisor.check_ready_for_sleep(allow_delay)
    }

    /// Original TaskFragment membership check on Supervisor.mStoppingActivities.
    #[cfg(target_os = "android")]
    pub fn contains_stopping_activity_for_sleep(&self, task: &dyn ActivityTaskStarterTask)
        -> Result<bool, CallbackFailure> {
        self.supervisor.contains_stopping_activity_for_sleep(task)
    }

    /// Original VisibleActivityProcessTracker CPU diff on the retained AMS LocalService.
    pub(in crate::native_activity_task_manager) fn update_foreground_time_if_on_battery(&self, package: &str,
        uid: i32, cpu_time_diff: i64) -> Result<(), CallbackFailure> {
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        am.update_foreground_time_if_on_battery(package, uid, cpu_time_diff)
    }

    /// Original AMS boot flags, queried on the constructor-retained LocalService.
    #[cfg(target_os = "android")]
    pub fn boot_flags_for_activity_resume(&self) -> Result<(bool, bool), CallbackFailure> {
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok((am.is_booting(), am.is_booted()))
    }

    /// hasStartedUserState means membership, including a stopping UserState.
    #[cfg(target_os = "android")]
    pub fn has_started_user_state_for_resume(&self, user: i32) -> Result<bool, CallbackFailure> {
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        am.is_user_running(user, 1).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    /// Original mStoppingActivities.remove followed by launch-lock attribution.
    #[cfg(target_os = "android")]
    pub fn prepare_activity_resume(&self, activity: &Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        self.supervisor.remove_stopping_activity(activity);
        self.supervisor.set_launch_source(activity.activity_info().uid)
    }

    /// Original package-unstop catch spans the metrics query and the PM call.
    #[cfg(target_os = "android")]
    pub fn unstop_package_for_activity_resume(&self, package: &str, user: i32)
        -> Result<(), CallbackFailure> {
        let result = (|| {
            self.supervisor.metrics_logger.notify_before_package_unstopped(package)?;
            let manager = native_framework::native_package_client::NativePackageClient::connect()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            manager.set_package_stopped_state(package, false, user)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        })();
        if let Err(failure) = result {
            let status = native_framework::native_binder_death::failure::callback_failure_to_status(failure.clone());
            if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                return Ok(());
            }
            if native_framework::native_binder_death::failure::parcel_catch_membership(&status)
                == Some(native_framework::native_binder_death::failure::CatchMembership::IllegalArgument) {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                    &format!("Failed trying to unstop package {package}: {failure}"));
                return Ok(());
            }
            return Err(failure);
        }
        Ok(())
    }

    /// Original Supervisor entry on the same Record and constructor-registered process.
    /// This keeps the global monitor across the original prefix and its finally.
    #[cfg(target_os = "android")]
    pub fn real_start_activity_for_launch(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        process: &Arc<ActivityTaskWindowProcessController>, and_resume: bool,
        check_configuration: bool) -> Result<bool, CallbackFailure> {
        if !process.belongs_to(self) {
            return Err(CallbackFailure::new(ActivityTaskWindowProcessError::WrongHandle));
        }
        let guard = self.global_lock.enter_monitor();
        self.supervisor.real_start_activity_locked(&guard, activity, process,
            and_resume, check_configuration)
    }

    /// Original startSpecificActivity process lookup and cold process sender.
    #[cfg(target_os = "android")]
    pub fn start_specific_activity_for_resume(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        and_resume: bool, check_configuration: bool)
        -> Result<(), CallbackFailure> {
        let process = self.find_activity_process(activity)?;
        let mut known_to_be_dead = false;
        if let Some(process) = &process {
            if process.application_thread().map_err(CallbackFailure::new)?.is_some() {
                match self.real_start_activity_for_launch(activity, process, and_resume,
                    check_configuration) {
                    // The original ignores false (pauses incomplete), then returns.
                    Ok(_) => return Ok(()),
                    Err(failure) => {
                        if !native_framework::native_binder_death::
                            is_remote_callback_failure(&failure) { return Err(failure); }
                        let component = activity.intent_component()?.ok_or_else(||
                            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                                "startSpecificActivity null Intent component error receiver is not paired")))?;
                        let message: Vec<u16> = format!("Exception when starting activity {}",
                            component.flatten_to_short_string()).to_utf16_vec();
                        let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
                        let Some(readout) = native_throwable_sdk::borrowed_readout(&failure)
                            else { return Err(failure); };
                        unsafe { native_framework::native_log_output::write_exception_utf16(
                            native_framework::native_log_output::SYSTEM, 5, &tag, &message, readout) }
                            .map_err(native_framework::native_log_output::LogPrintFailure::
                                into_callback_failure)?;
                    }
                }
                // Original removal follows a completed WARN. Names and PID/UID maps
                // remain the same owners; destruction occurs after their field guards.
                known_to_be_dead = true;
                self.on_process_removed(process.process_name(), process.uid())?;
                self.on_process_unmapped(process.pid())?;
            }
        }
        let intent = activity.intent_reference();
        // Java's sandbox test belongs to the else-if, not the caught-Remote branch.
        let sandbox = if known_to_be_dead { false }
        else if intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.action.as_deref() == Some("android.app.sdksandbox.action.START_SANDBOXED_ACTIVITY") {
            true
        } else {
            let manager = self.context.package_manager().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let name = manager.sdk_sandbox_package_name()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            let value = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            name.as_deref().map_or(false, |name| value.value.package_name.as_deref() == Some(name)
                || value.value.component.as_ref().map(native_framework::native_intent::ComponentName::package_name)
                    == Some(name))
        };
        if sandbox {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Sandbox no-process finish/detach receiver is not paired")));
        }
        Arc::clone(activity).notify_unknown_visibility_launched()?;
        // Original isTopRunningActivity is evaluated after the unknown-visibility
        // callback, not captured by a Task caller before process/sandbox queries.
        let is_top = and_resume && activity.is_top_running_activity()?;
        self.start_activity_process_async(activity, known_to_be_dead, is_top, false)
    }

    #[cfg(target_os = "android")]
    fn find_activity_process(&self, activity: &Arc<dyn ActivityTaskStarterRecord>)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, CallbackFailure> {
        let name = activity.process_name()?;
        let uid = activity.activity_info().uid;
        let processes = self.process_names.lock().map_err(|_| CallbackFailure::new(
            ActivityTaskWindowProcessError::OwnerPoisoned))?;
        Ok(processes.get(&name).and_then(|processes| processes.get(&uid)).cloned())
    }

    /// Keep the next activity's process active during the outgoing Activity's pause.
    #[cfg(target_os = "android")]
    pub fn prepare_process_for_pending_resume(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        is_top: bool) -> Result<(), CallbackFailure> {
        if activity.attached_to_process()? {
            let process = activity.window_process().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return process.update_process_info(false, true, false, false);
        }
        let running = match activity.window_process() {
            Some(process) => Some(process),
            None => self.find_activity_process(activity)?,
        };
        if let Some(process) = running {
            if process.application_thread().map_err(CallbackFailure::new)?.is_some() {
                return Ok(());
            }
        }
        self.start_activity_process_async(activity, false, is_top, true)
    }

    /// Original startProcessAsync for the activity resume hosting cases. The
    /// mAmInternal receiver and same ApplicationInfo are retained at send time; AMS is
    /// entered only on this service's original mH, outside the WMS global monitor.
    #[cfg(target_os = "android")]
    fn start_activity_process_async(&self, activity: &Arc<dyn ActivityTaskStarterRecord>,
        known_to_be_dead: bool, is_top: bool, next_activity: bool)
        -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::HandlerExecutor;
        const TAG: u64 = 1 << 5; // TRACE_TAG_WINDOW_MANAGER
        let result = (|| {
            if native_framework::native_trace_client::is_tag_enabled(TAG) {
                native_framework::native_trace_client::trace_begin(TAG,
                    Some(&format!("dispatchingStartProcess:{}", activity.process_name()?)));
            }
            let manager = self.activity_manager_internal.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let process_name = activity.process_name()?;
            let info = activity.activity_info_reference();
            let component = activity.intent_component()?;
            let posted = HandlerExecutor::new(&self.task_handler).execute_fallible(move || {
                let (package_name, uid, package_generation) = {
                    let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (info.package_name.clone(), info.uid, info.package_generation)
                };
                let component = component.ok_or_else(
                    native_throwable_sdk::null_pointer_failure)?;
                let request = native_framework::native_activity_manager_internal_client::ActivityProcessStart {
                    process_name, package_name, uid, package_generation, known_to_be_dead, is_top,
                    next_activity,
                    component_package: component.package_name().to_owned(),
                    component_class: component.class_name().to_owned(),
                };
                manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .start_activity_process(&request)
            });
            match posted {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        })();
        // This Java finally executes even when the conditional traceBegin was skipped.
        native_framework::native_trace_client::trace_end(TAG);
        result
    }

    /// AMS invokes this at the original SystemServer InitPowerManagement point. The
    /// Supervisor and ATMS use this same Context and original global monitor. Earlier
    /// assignments remain observable if a later constructor or lookup fails.
    #[cfg(target_os = "android")]
    pub fn on_init_power_management(&self) -> Result<(), CallbackFailure> {
        let _global = self.global_lock.enter_monitor();
        self.supervisor.init_power_management(&self.context)?;
        let manager = self.context.power_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let internal = power_manager_internal::PowerManagerInternal::get()
            .map(Arc::new);
        let previous = std::mem::replace(
            &mut self.lock_state().map_err(CallbackFailure::new)?.power_manager_internal,
            internal);
        drop(previous);
        let manager = manager.ok_or_else(
            native_throwable_sdk::null_pointer_failure)?;
        let voice = Arc::new(manager.new_wake_lock(1, "*voice*")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?);
        let previous = self.lock_state().map_err(CallbackFailure::new)?
            .voice_wake_lock.replace(Arc::clone(&voice));
        drop(previous);
        voice.set_reference_counted(false);
        Ok(())
    }

    /// ActivityRecord's original Supervisor chooser cache, evaluated under mGlobalLock.
    /// The resource reader must use this service's mContext at the original lazy read point.
    #[cfg(target_os = "android")]
    pub fn system_chooser_activity(&self,
        read_config: impl FnOnce() -> Result<String, CallbackFailure>)
        -> Result<Option<native_framework::native_intent::ComponentName>, CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        self.supervisor.system_chooser_activity(read_config)
    }

    /// Original WindowState constructor reads the same CompatModePackages owner while
    /// holding WMS/ATMS's shared global monitor. No scale or property is cached here.
    #[cfg(target_os = "android")]
    pub fn window_compat_scale_utf16(&self, package: Option<&[u16]>, uid: i32) -> Result<f32, CallbackFailure> {
        let leanback = self.system_ready.snapshot().map_err(|message|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))?
            .has_leanback_feature;
        self.compat_mode_packages.compat_scale(package, uid,
            &|| self.global_configuration_for_record(), leanback)
    }

    /// Task.shouldIgnoreInput reads this same ATMS systemReady feature field.
    #[cfg(target_os = "android")]
    pub fn has_leanback_feature_for_window(&self) -> Result<bool, CallbackFailure> {
        Ok(self.system_ready.snapshot().map_err(|message|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))?
            .has_leanback_feature)
    }

    /// Original LocalService.compatibilityInfoForPackage, under this same ATMS global monitor.
    #[cfg(target_os = "android")]
    pub fn compatibility_info_for_package(&self, package: &str, uid: i32,
        info: native_framework::native_default_compatibility_info_client::ApplicationScreenInfo,
    ) -> Result<native_framework::native_default_compatibility_info_client::CompatibilityInfo,
        native_framework::native_handler_runtime::CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let leanback = self.system_ready.snapshot().map_err(|message|
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))?.has_leanback_feature;
        self.compat_mode_packages.compatibility_info_for_package_locked(package, uid, info,
            || {
                // getGlobalConfiguration is evaluated at each original call point, not
                // projected from mTempConfig before the compatibility queries.
                let root = self.lock_state()
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
                    .root_window_container.clone();
                // End the Native state borrow before the same Root's synchronous getter.
                match root {
                    Some(root) => root.global_configuration().map_err(|message|
                        native_framework::native_handler_runtime::CallbackFailure::new(
                            std::io::Error::new(std::io::ErrorKind::Other, message))),
                    // Original ATMS.getGlobalConfiguration before WMS installs Root.
                    None => Ok(native_framework::native_configuration::Configuration::default()),
                }
            }, leanback)
    }

    /// Default-display `canStartHomeOnDisplayArea` process-instrumentation guard. The
    /// lookup and volatile read use the same ProcessMap WPC that ProcessRecord updates.
    #[cfg(target_os = "android")]
    pub fn can_start_primary_home_on_default_display(
        &self,
        activity: &native_package_manager_internal_client::ResolvedActivity,
    ) -> Result<bool, CallbackFailure> {
        self.can_start_primary_home_with_instrumentation(activity, false)
    }

    #[cfg(target_os = "android")]
    /// Original Root canStartHomeOnDisplayArea always reads the process, but only the
    /// allowInstrumenting=false caller inspects its instrumentation bit.
    pub fn can_start_primary_home_with_instrumentation(&self,
        activity: &native_package_manager_internal_client::ResolvedActivity,
        allow_instrumenting: bool) -> Result<bool, CallbackFailure> {
        if self.factory_test_mode == native_framework::native_factory_test::FACTORY_TEST_LOW_LEVEL {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Original low-level factory mTopAction Home condition is not paired")));
        }
        let process = self.process_controller_for_launch_name(&activity.process_name, activity.uid)?;
        Ok(allow_instrumenting || !process.as_ref().map_or(false, |process| process.is_instrumenting()))
    }


    /// Original updateBatteryStats posts the original component, app UID and Activity user.
    #[cfg(target_os = "android")]
    pub fn post_activity_battery_stats(&self,
        component: native_framework::native_intent::ComponentName, uid: i32,
        user_id: i32, resumed: bool) -> Result<(), CallbackFailure> {
        let manager = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match native_framework::native_handler_runtime::HandlerExecutor::new(&self.task_handler)
            .execute_fallible(move || {
                manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .update_battery_stats(&component, uid, user_id, resumed)
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Original updateActivityUsageStats captures the current AMI receiver and
    /// complete ActivityId in its mH message; execution, not posting, dereferences it.
    #[cfg(target_os = "android")]
    pub fn post_activity_usage_stats(&self,
        component: native_framework::native_intent::ComponentName, user: i32, event: i32,
        token: binder::SpIBinder, task_root: Option<native_framework::native_intent::ComponentName>,
        activity_id: native_framework::native_activity_manager_internal_client::ActivityUsageId,
    ) -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::HandlerExecutor;
        let manager = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match HandlerExecutor::new(&self.task_handler).execute_fallible(move || {
            let manager = manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            manager.update_activity_usage_stats(&component, user, event, &token,
                task_root.as_ref(), &activity_id)
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// ActivityRecord constructor's original PackageConfigPersister call. WMS passes the same
    /// selected per-user ActivityInfo identity; this delegates to ATMS's one persister after
    /// the resource/configuration fields and before ActivityRecordInputSink construction.
    #[cfg(target_os = "android")]
    pub fn update_package_config_for_activity(&self, uid: i32, package_name: &str)
        -> Result<(), String> {
        self.package_config_persister.update_config_if_needed(
            uid.div_euclid(100_000), package_name)
    }

    /// Java `getPermissionPolicyInternal` lazily caches only a nonnull LocalService. A lookup
    /// before PermissionPolicy's constructor may return null and is retried on a later call;
    /// ATMS never creates a second policy object or retains a copied decision.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn permission_policy_internal(&self)
        -> Option<crate::native_permission_policy_internal_client::PermissionPolicyInternal> {
        let mut slot = self.permission_policy_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = crate::native_permission_policy_internal_client::PermissionPolicyInternal::get();
        }
        slot.clone()
    }

    /// Applies the request-Intent side effect of `PermissionPolicy.checkStartActivity` and
    /// returns its boolean result. The extra is written into the same request Intent later used
    /// for the ActivityRecord, as Java's `intent.putExtra(EXTRA_CALLING_PACKAGE, pkg)`.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn apply_start_activity_policy(
        decision: crate::native_permission_policy_internal_client::StartActivityDecision,
        intent: &mut native_framework::native_intent::ParcelledIntent,
        calling_package: Option<&str>) -> Result<bool, CallbackFailure> {
        use crate::native_permission_policy_internal_client::StartActivityDecision;
        if decision != StartActivityDecision::AllowedWithCallingPackageExtra {
            return Ok(decision.allowed());
        }
        if intent.extras.is_some() {
            // Shared Bundle has no put into an already parcelled payload; never drop entries.
            return Err(recents_activation::unfinished(
                "EXTRA_CALLING_PACKAGE put into an existing parcelled Intent extras Bundle"));
        }
        intent.extras = Some(native_framework::native_bundle::Bundle::from_original_typed_entries(&[
            native_framework::native_bundle::BundleWriteEntry {
                key: "android.intent.extra.CALLING_PACKAGE",
                value: native_framework::native_bundle::BundleWriteValue::String(calling_package),
            }])?);
        Ok(true)
    }

    /// NotificationManagerService enters the original mInternal LocalService directly. Root's
    /// live leaf traversal and PermissionPolicy decisions both execute while mGlobalLock is held;
    /// a genuinely unpublished PermissionPolicy owner yields INVALID_TASK_ID.
    #[cfg(target_os = "android")]
    pub fn get_task_to_show_permission_dialog_on(&self, package: &str, uid: i32)
        -> Result<i32, CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let root = self.supervisor.root_window_container().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "ATMS.mRootWindowContainer is null for notification task query")))?;
        let Some(policy) = self.permission_policy_internal() else { return Ok(-1); };
        root.get_task_to_show_permission_dialog_on(package, uid, &policy)
    }

    /// `getPackageManagerInternalLocked` caches the first nonnull Package LocalService under
    /// ATMS's original global monitor; a premature null lookup remains retryable.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn package_manager_internal_locked(&self)
        -> Option<native_package_manager_internal_client::PackageManagerInternal> {
        let mut slot = self.package_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = native_package_manager_internal_client::PackageManagerInternal::get();
        }
        slot.clone()
    }

    /// `ActivityTaskManagerInternal.startHomeOnAllDisplays`: the global monitor spans WMS Root's
    /// entire traversal. A true result only means the original Starter accepted a launch.
    #[cfg(target_os = "android")]
    pub fn start_home_on_all_displays(&self, user_id: i32, reason: &str)
        -> Result<bool, CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let root = self.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    "ATMS.mRootWindowContainer is null at startHomeOnAllDisplays")))?;
        root.start_home_on_all_displays(user_id, reason)
    }

    /// ActivityTaskManagerInternal.startHomeOnDisplay holds the same global monitor
    /// across display resolution, Home selection and Starter admission.
    #[cfg(target_os = "android")]
    pub fn start_home_on_display(&self, user_id: i32, display_id: i32, reason: &str,
        allow_instrumenting: bool, from_home_key: bool) -> Result<bool, CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        let root = self.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.start_home_on_display(user_id, reason, display_id, allow_instrumenting, from_home_key)
    }

    /// PhoneWindow.sendCloseSystemWindows from the system Policy Home callback.
    /// That callback runs on UiThread or after Keyguard's identity is cleared.
    #[cfg(target_os = "android")]
    pub fn close_system_dialogs_for_home_key(&self) -> Result<(), CallbackFailure> {
        const REASON: &str = "homekey";
        let am = self.activity_manager_internal_for_input()?;
        if !am.is_system_ready() {
            return Ok(());
        }
        am.enforce_calling_permission("android.permission.BROADCAST_CLOSE_SYSTEM_DIALOGS",
            "closeSystemDialogs").map_err(
                native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let _identity = BinderCallingIdentity::clear();
        {
            let _global = self.global_lock.monitor.enter();
            let root = self.lock_state().map_err(CallbackFailure::new)?.root_window_container
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            root.close_system_dialogs_for_home_key(REASON)?;
        }
        am.broadcast_close_system_dialogs(REASON)
    }

    /// Explicit core-recovery diagnostic selection, installed before the first Home launch.
    /// Normal products retain the false initializer and the complete original Home path.
    #[cfg(target_os = "android")]
    pub fn defer_advanced_home_handoff_for_core_diagnostic(&self) {
        self.defer_advanced_home_handoff_for_core_diagnostic.store(true,
            std::sync::atomic::Ordering::Release);
    }

    /// Same original last-resumed Record, used only to identify the authorized User0
    /// FallbackHome finishing handoff. This does not change resolution or Activity state.
    #[cfg(target_os = "android")]
    pub fn last_resumed_for_core_home_handoff(&self, user: i32)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure> {
        if user != 0 || !self.defer_advanced_home_handoff_for_core_diagnostic
            .load(std::sync::atomic::Ordering::Acquire) { return Ok(None); }
        Ok(self.lock_state().map_err(CallbackFailure::new)?.last_resumed_activity.clone())
    }

    /// LocalService.enableScreenAfterBoot: the boot-progress EventLog write and WMS call precede
    /// the ATMS global monitor. Only the event-dispatching update runs under that monitor.
    #[cfg(target_os = "android")]
    pub fn enable_screen_after_boot(&self, booted: bool) -> Result<(), CallbackFailure> {
        const BOOT_PROGRESS_ENABLE_SCREEN: i32 = 3050;
        let _ = native_framework::native_event_log_client::write_event_int64(BOOT_PROGRESS_ENABLE_SCREEN,
            native_framework::native_handler_runtime::uptime_millis() as i64);
        let window_manager = self.lock_state().map_err(CallbackFailure::new)?
            .window_manager.clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    "ATMS.mWindowManager is null at enableScreenAfterBoot")))?;
        window_manager.enable_screen_after_boot()?;
        let _monitor = self.global_lock.monitor.enter();
        let shutting_down = self.lock_state().map_err(CallbackFailure::new)?.shutting_down;
        window_manager.set_event_dispatching(booted && !shutting_down)
    }

    /// ATMS.postFinishBooting posts the two original calls onto mH in order. This never
    /// substitutes Activity idle or drawn; the Supervisor alone decides when to post it.
    #[cfg(target_os = "android")]
    fn post_finish_booting(self: &Arc<Self>, finish_booting: bool,
        enable_screen: bool) -> Result<(), CallbackFailure> {
        let am = self.activity_manager_internal.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "ATMS.mAmInternal field poisoned")))?.clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "ATMS.mAmInternal is null at postFinishBooting")))?;
        let owner = Arc::clone(self);
        match native_framework::native_handler_runtime::HandlerExecutor::new(&self.task_handler)
            .execute_fallible(move || {
                if finish_booting { am.finish_booting()?; }
                if enable_screen { owner.enable_screen_after_boot(am.is_booted())?; }
                Ok(())
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// LocalService.attachApplication after AMS bindApplication accepted the same APP process.
    /// The WPC must belong to this ATMS instance; Root checks the matching ActivityRecord and
    /// launches it, returning false only when no record was started.
    #[cfg(target_os = "android")]
    pub fn attach_application(&self, process: Arc<ActivityTaskWindowProcessController>)
        -> Result<bool, CallbackFailure> {
        if !process.belongs_to(self) {
            return Err(CallbackFailure::new(ActivityTaskWindowProcessError::WrongHandle));
        }
        let _monitor = self.global_lock.monitor.enter();
        let root = self.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    "ATMS.mRootWindowContainer is null at attachApplication")))?;
        root.attach_application(&process)
    }

    /// Original LocalService query under ATMS.mGlobalLock. A null Root before
    /// setWindowManager returns false exactly as the Java LocalService does.
    #[cfg(target_os = "android")]
    pub fn on_force_stop_package(&self, package_name: Option<&str>, doit: bool,
        even_persistent: bool, user_id: i32) -> Result<bool, CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let root = self.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone();
        match root {
            Some(root) => root.on_force_stop_package(package_name, doit,
                even_persistent, user_id),
            None => Ok(false),
        }
    }

    /// LocalService.showSystemReadyErrorDialogsIfNeeded holds the same recursive monitor while
    /// querying AppGlobals PackageManager and Build. RemoteException from Package alone is
    /// caught; other owner failures retain their original CallbackFailure. A true condition
    /// requires the original UiHandler/BaseErrorDialog producer and cannot silently succeed.
    #[cfg(target_os = "android")]
    pub fn show_system_ready_error_dialogs_if_needed(&self)
        -> Result<(), CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let package_error = native_framework::native_package_client::NativePackageClient::connect()
            .and_then(|client| client.ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AppGlobals PackageManager is null"))))
            .and_then(|client| client.has_system_uid_errors());
        match package_error {
            Ok(false) => (),
            Ok(true) => return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "ATMS system UID inconsistency BaseErrorDialog is not paired"))),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => (),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        if !native_framework::native_build_time::is_build_consistent().map_err(CallbackFailure::new)? {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "ATMS inconsistent build BaseErrorDialog is not paired")));
        }
        Ok(())
    }

    /// ActivityStartController.startHomeActivity prepares one ActivityOptions bundle, then
    /// defers resume only while the selected WMS TaskDisplayArea gets its root HOME Task.
    /// The callback runs under the already-held recursive ATMS global monitor; the original
    /// finally pairs endDeferResume on both success and error before Starter.execute.
    #[cfg(target_os = "android")]
    pub fn prepare_home_start<T>(&self, activity_name: &str, display_id: i32,
        task_display_area_token: &binder::SpIBinder,
        create_root_home_task: impl FnOnce() -> Result<T, CallbackFailure>,
    ) -> Result<(HomeActivityOptions, T), CallbackFailure> {
        let options = self.activity_start_controller.prepare_home_options(
            activity_name, display_id, task_display_area_token);
        let guard = self.global_lock.enter_monitor();
        self.supervisor.begin_defer_resume(&guard);
        let root_task = create_root_home_task();
        self.supervisor.end_defer_resume(&guard);
        let task = root_task?;
        // AOSP next obtains the Starter and sets its first request fields; the Native
        // same-owner typed view is read at the original setActivityOptions evaluation slot.
        Ok((HomeActivityOptions(options), task))
    }

    /// Continue the original internal Home Starter after its WMS root Task is attached. The
    /// selected ActivityInfo and Intent are moved into this one request; external tx1/Alarm
    /// options never use this Home-only typed Bundle reader.
    #[cfg(target_os = "android")]
    pub fn start_home_activity(&self, intent: native_framework::native_intent::Intent,
        activity_info: native_package_manager_internal_client::ResolvedActivity,
        reason: String, options: HomeActivityOptions)
        -> Result<(), CallbackFailure> {
        self.activity_start_controller.start_home_activity(intent, activity_info,
            reason, options.0)
    }

    /// Original getHomeIntent → TaskSupervisor.resolveIntent part of Root's default-display
    /// Home traversal. A null Package result remains null; it must not pick a persisted-name
    /// hint or allocate an ActivityRecord. Root handles the original WTF/false branch.
    #[cfg(target_os = "android")]
    pub fn resolve_primary_home_for_user(&self, user_id: i32)
        -> Result<(native_framework::native_intent::Intent,
            Option<native_package_manager_internal_client::ResolvedActivity>),
            CallbackFailure> {
        if self.factory_test_mode == native_framework::native_factory_test::FACTORY_TEST_LOW_LEVEL {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "ATMS low-level factory Home component is not paired")));
        }
        let mut intent = native_framework::native_intent::Intent::with_action("android.intent.action.MAIN");
        intent.add_flags(0x0000_0100); // FLAG_DEBUG_TRIAGED_MISSING
        intent.add_category("android.intent.category.HOME");
        let caller = BinderTransactionContext::capture();
        let calling_uid = i32::try_from(caller.calling_uid())
            .map_err(CallbackFailure::new)?;
        let calling_pid = caller.calling_pid();
        let resolved = ActivityTaskSupervisor::resolve_intent_for_start(
            &intent, None, user_id, calling_uid, calling_pid)?;
        Ok((intent, resolved))
    }

    /// ActivityRecord.restoreFromXml uses TaskSupervisor.resolveActivity with zero
    /// start flags, no profiler and the original Binder UID as its visibility caller.
    #[cfg(target_os = "android")]
    pub fn resolve_activity_for_task_restore(
        &self,
        intent: &mut native_framework::native_intent::Intent,
        resolved_type: Option<&str>,
        user_id: i32,
    ) -> Result<Option<native_package_manager_internal_client::ResolvedActivity>, CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        let calling_uid = i32::try_from(caller.calling_uid()).map_err(CallbackFailure::new)?;
        let info = ActivityTaskSupervisor::resolve_intent_for_start(
            intent, resolved_type, user_id, calling_uid, 0)?;
        if let Some(info) = &info {
            intent.component = Some(native_framework::native_intent::ComponentName::new(
                &info.package_name, &info.class_name));
        }
        Ok(info)
    }

    /// Original LocalService.loadRecentTasksForUser from USER_UNLOCK_MSG's FgThread post.
    /// The two ATMS subowners execute in Java order under the one recursive global monitor.
    #[cfg(target_os = "android")]
    pub fn load_recent_tasks_for_user(&self, user_id: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        self.recent_tasks.load_user_recents_locked(user_id)?;
        self.package_config_persister.load_user_packages(user_id)
    }

    /// Original ActivityTaskManagerInternal.isSleeping volatile read; no global-lock entry.
    #[cfg(target_os = "android")]
    pub fn is_sleeping(&self) -> bool {
        self.sleeping.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Original LocalService.getTopApp reads the same mTopApp; no new global-lock entry.
    #[cfg(target_os = "android")]
    pub fn top_app(&self)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, ActivityTaskManagerError> {
        Ok(self.lock_state()?.top_app.clone())
    }

    /// Original updateTopApp: null input selects Root's actual resumed/pausing/focused record.
    /// Keep the original strong WPC field and release replaced roots outside Rust field storage.
    #[cfg(target_os = "android")]
    pub fn update_top_app(&self, top: Option<Arc<dyn ActivityTaskStarterRecord>>)
        -> Result<(), CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        let top = match top {
            Some(top) => Some(top),
            None => self.supervisor.root_window_container()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .top_resumed_activity_for_sleep()?,
        };
        let process = top.and_then(|top| top.window_process());
        let (previous_top, previous_process) = {
            let mut state = self.lock_state().map_err(CallbackFailure::new)?;
            let previous_top = std::mem::replace(&mut state.top_app, process);
            let is_previous = match (&state.top_app, &state.previous_process) {
                (None, None) => true,
                (Some(top), Some(previous)) => Arc::ptr_eq(top, previous),
                _ => false,
            };
            let previous_process = if is_previous { state.previous_process.take() } else { None };
            (previous_top, previous_process)
        };
        drop(previous_top);
        drop(previous_process);
        Ok(())
    }

    /// WMS Root.isAnimating checks its real Task/Activity subtree on the selected display.
    /// The current Home Task has no ActivityRecord; nonempty subtrees remain WMS-owned work.
    #[cfg(target_os = "android")]
    pub fn has_activity_on_display(&self, display_id: i32) -> Result<bool, String> {
        let _monitor = self.global_lock.monitor.enter();
        self.lock_state().map_err(|error| error.to_string())?
            .tasks.has_activity_on_display(display_id)
            .map_err(|error| error.to_string())
    }
    /// Task constructor's original `notifyTaskCreated(id, null)` after setIntent/settings.
    /// The same ATMS global monitor is re-entered from WMS Task.Builder; the controller sends
    /// local callbacks now and posts its remote message before Task reads current AMS user.
    #[cfg(target_os = "android")]
    pub fn notify_root_home_task_created(&self, task_id: i32) -> Result<(), CallbackFailure> {
        let _global_monitor = self.global_lock.monitor.enter();
        self.task_change_notifications.notify_root_home_task_created(task_id)
    }

    /// Task.Builder's child leaf constructor supplies realActivity, unlike the root HOME Task.
    #[cfg(target_os = "android")]
    pub fn notify_home_leaf_task_created(&self, task_id: i32,
        real_activity: native_framework::native_intent::ComponentName) -> Result<(), CallbackFailure> {
        let _global_monitor = self.global_lock.monitor.enter();
        self.task_change_notifications.notify_task_created(task_id, Some(real_activity))
    }

    /// Task.updateTaskDescription's same TaskChangeNotificationController instance.
    #[cfg(target_os = "android")]
    pub fn notify_task_description_changed(&self, info: Arc<TaskDescriptionInfo>) -> Result<(), CallbackFailure> {
        let _global_monitor = self.global_lock.monitor.enter();
        self.task_change_notifications.notify_task_description_changed(info)
    }

    /// Original ActivityRecord finish notification uses this same TaskChange controller.
    #[cfg(target_os = "android")]
    pub fn notify_task_removal_started(&self, info: Arc<TaskDescriptionInfo>)
        -> Result<(), CallbackFailure> {
        self.task_change_notifications.notify_task_removal_started(info)
    }

    /// Original updateOomAdj coalesces the one Runnable on ATMS.mH, not on an OOM worker.
    #[cfg(target_os = "android")]
    pub fn schedule_oom_adjustment(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.task_handler.remove_callbacks(self.update_oom_adj_callback, None);
        let queue = self.task_handler.typed(Arc::new(UpdateOomAdjDispatch));
        match queue.send(Arc::clone(self), MessageOptions {
            callback_token: Some(self.update_oom_adj_callback), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Original ActivityRecord.onRemovedFromDisplay calls the same metrics owner
    /// before removing stopping activities and destroying its Letterbox controller.
    #[cfg(target_os = "android")]
    pub fn notify_activity_removed_for_finish(&self, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        let guard = self.global_lock.enter_monitor();
        self.supervisor.metrics_logger.notify_activity_removed(&guard, &activity)
    }

    /// Original BackNavigationController transition-monitoring predicate.
    #[cfg(target_os = "android")]
    pub fn is_monitoring_back_transition(&self) -> Result<bool, CallbackFailure> {
        self.back_navigation_controller.is_monitoring_transition()
    }
    /// Original ActivityMetricsLogger transition-start receiver under the same
    /// ATMS global monitor. Reader retains each actual ActivityRecord, not a DTO.
    #[cfg(target_os = "android")]
    pub fn notify_activity_transition_starting(&self, count: usize,
        reader: &mut dyn FnMut(usize) -> Result<(Arc<dyn ActivityMetricsRecord>, i32), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _guard = self.global_lock.enter_monitor();
        self.supervisor.metrics_logger.notify_transition_starting(count, reader)
    }
    /// Same ActivityRecord.onWindowsDrawn metrics and launch-waiter receivers.
    #[cfg(target_os = "android")]
    pub fn notify_activity_windows_drawn(&self, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        let guard = self.global_lock.enter_monitor();
        let info = self.supervisor.metrics_logger.notify_windows_drawn(&activity)?;
        if info.is_some() || activity.is_top_running_in_display_area_for_metrics()? {
            let (delay, launch_state) = info.unwrap_or((-1, 0));
            self.supervisor.report_activity_launched(&guard, false, &activity.starter_record(),
                i64::from(delay), launch_state)?;
        }
        Ok(())
    }

    /// Starting-window draw updates the same active launch, under the WM/ATMS lock.
    #[cfg(target_os = "android")]
    pub fn notify_activity_starting_window_drawn(&self, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        let _guard = self.global_lock.enter_monitor();
        self.supervisor.metrics_logger.notify_starting_window_drawn(&activity)
    }
    /// Records the same Activity's relaunch on its active launch-metrics transition.
    #[cfg(target_os = "android")]
    pub fn notify_activity_relaunched(&self, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        self.supervisor.metrics_logger.notify_activity_relaunched(&activity)
    }
    /// Rechecks the original display-size warning on ActivityRecord's relaunch/resume path.
    #[cfg(target_os = "android")]
    pub fn on_activity_resumed_for_app_warnings(&self, activity: &Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        self.app_warnings.on_resume_activity(activity)
    }

    /// Original stopWaitingForActivityVisible on the same Supervisor list.
    #[cfg(target_os = "android")]
    pub fn stop_waiting_for_activity_visible(&self, activity: Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let guard = self.global_lock.enter_monitor();
        self.supervisor.stop_waiting_for_activity_visible(&guard, &activity)
    }

    /// Original visible-window stopping/finishing scheduler and its same H.
    #[cfg(target_os = "android")]
    pub fn schedule_process_stopping_and_finishing_for_visible(&self) -> Result<(), CallbackFailure> {
        self.supervisor.schedule_process_stopping_and_finishing_if_needed()
    }

    /// Same metrics owner and same Record, called after ActivityRecord.setVisibility's layout reason.
    #[cfg(target_os = "android")]
    pub fn notify_activity_visibility_changed(&self, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        self.supervisor.metrics_logger.notify_visibility_changed(activity)
    }

    /// Original ActivityRecord.setVisibleRequested calls this same metrics owner,
    /// before reading the last IME visibility and removing replacing windows.
    #[cfg(target_os = "android")]
    pub fn log_activity_app_compat_state(&self, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        let _global = self.global_lock.enter_monitor();
        self.supervisor.metrics_logger.log_app_compat_state(activity)
    }

    /// LockTaskController.getLockTaskAuth for the live WMS Task's root ActivityRecord. Reuse
    /// this controller's original per-user allowlist, but never translate the record into the
    /// older TaskHandle hierarchy: the caller owns the same Task/ActivityRecord tree as WMS.
    #[cfg(target_os = "android")]
    pub fn lock_task_auth_for_activity(&self, user_id: i32, package: &str,
        launch_mode: i32) -> Result<LockTaskAuth, String> {
        let state = self.global_lock.lock()?;
        Ok(match launch_mode {
            0 => if state.lock_task.is_package_allowlisted(user_id, package) {
                LockTaskAuth::Allowlisted
            } else { LockTaskAuth::Pinnable },
            1 => LockTaskAuth::DontLock,
            2 => LockTaskAuth::LaunchablePrivileged,
            3 => if state.lock_task.is_package_allowlisted(user_id, package) {
                LockTaskAuth::Launchable
            } else { LockTaskAuth::Pinnable },
            _ => LockTaskAuth::DontLock,
        })
    }

    /// Original LockTaskController check for the new, still-unparented ActivityRecord.
    /// Its CellBroadcast query precedes the locked-task-list read even when that list
    /// is empty. Native field guards never span PM/permission or toast callbacks.
    #[cfg(target_os = "android")]
    pub fn is_new_task_lock_task_mode_violation(&self,
        activity: &Arc<dyn ActivityTaskStarterRecord>, intent: &native_framework::native_intent::Intent)
        -> Result<bool, CallbackFailure> {
        if let Some(task) = activity.task()? {
            return self.lock_task_blocks_existing_task(&task);
        }
        let info = activity.activity_info();
        let user = info.uid.div_euclid(100_000);
        let auth = self.lock_task_auth_for_activity(user, &info.package_name,
            activity.lock_task_launch_mode()).map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        let features = self.lock_state().map_err(CallbackFailure::new)?
            .lock_task.features_for_user(user);
        if activity.activity_type() == 3 && features & (1 << 3) != 0 { return Ok(false); }
        if features & (1 << 5) != 0 {
            // The same original positive guard requires Telecom's emergency-call
            // predicate. Do not guess false from a missing Native Telecom projection.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "LockTask emergency-call Telecom predicate with KEYGUARD policy is not paired")));
        }
        if activity.activity_type() == 5 { return Ok(false); }
        let alert = native_framework::native_cell_broadcast_utils::default_alert_dialog_component(
            &self.context)?;
        if alert.as_ref().map_or(false, |component| intent.component.as_ref() == Some(component)) {
            return Ok(false);
        }
        let empty = self.lock_state().map_err(CallbackFailure::new)?.lock_task.is_empty();
        let violation = !(auth.is_allowlisted() || empty);
        if violation && self.lock_task_mode_state() == LockTaskModeState::Pinned {
            // This existing status-bar endpoint still has its legacy String error
            // boundary; it is not promoted to a typed RemoteException catch here.
            self.asynchronous.show_pinning_escape_toast().map_err(CallbackFailure::new)?;
        }
        Ok(violation)
    }

    /// Task ctor's `new ActivityTaskHandler(mTaskSupervisor.mLooper)` at its original slot
    /// between notifyTaskCreated and AMS.getCurrentUserId. Each call creates a new Handler
    /// identity attached to the existing Supervisor Looper.
    #[cfg(target_os = "android")]
    pub fn new_root_task_handler(&self) -> Handler {
        self.supervisor.new_task_handler()
    }

    /// Internal same-product borrow of ATMS.mH for ActivityRecord's original tick cancellation.
    /// It is neither the Supervisor Handler nor an additional Handler identity.
    pub fn activity_idle_launch_handler(&self) -> Handler { self.task_handler.clone() }

    /// Reads the original mUgmInternal field, not a new LocalServices lookup.
    #[cfg(target_os = "android")]
    pub fn uri_grants_internal_for_launch(&self)
        -> Result<Option<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>, CallbackFailure> {
        Ok(self.lock_state().map_err(CallbackFailure::new)?.uri_grants_internal.clone())
    }

    /// Root.rankTaskLayers adds the same process to Supervisor's original batch.
    #[cfg(target_os = "android")]
    pub fn note_process_activity_state_changed_for_rank(&self,
        process: Arc<ActivityTaskWindowProcessController>) -> Result<(), CallbackFailure> {
        self.supervisor.note_process_activity_state_changed_for_rank(process);
        Ok(())
    }

    /// Original ActivityRecord.setState/setVisibility notification on its same WPC.
    #[cfg(target_os = "android")]
    pub fn on_process_activity_state_changed(&self,
        process: Arc<ActivityTaskWindowProcessController>, force_batch: bool)
        -> Result<(), CallbackFailure> {
        self.supervisor.on_process_activity_state_changed(process, force_batch)
    }

    /// Root only drains that batch outside an activity-visibility transaction.
    #[cfg(target_os = "android")]
    pub fn finish_process_activity_state_batch_for_rank(&self) -> Result<(), CallbackFailure> {
        self.supervisor.finish_process_activity_state_batch_for_rank()
    }

    /// Original LocalService.setVr2dDisplayId updates ATMS's own field, not WMS's projection.
    #[cfg(target_os = "android")]
    pub fn set_vr_2d_display_id(&self, display_id: i32) {
        let _global = self.global_lock.monitor.enter();
        self.vr_2d_display_id.store(display_id, std::sync::atomic::Ordering::Relaxed);
    }

    /// Original mVr2dDisplayId read below the shared global monitor.
    #[cfg(target_os = "android")]
    pub fn vr_2d_display_id(&self) -> i32 {
        self.vr_2d_display_id.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Original deferWindowLayout clears reasons only before the first defer.
    #[cfg(target_os = "android")]
    pub fn defer_window_layout_for_launch(&self) -> Result<(), CallbackFailure> {
        let wm = self.lock_state().map_err(CallbackFailure::new)?.window_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !wm.is_layout_deferred_for_launch()? {
            self.lock_state().map_err(CallbackFailure::new)?.layout_reasons = 0;
        }
        wm.defer_layout_for_launch()
    }

    /// Original continueWindowLayout reads reasons before entering the same placer.
    #[cfg(target_os = "android")]
    pub fn continue_window_layout_for_launch(&self) -> Result<(), CallbackFailure> {
        let (wm, reasons) = {
            let state = self.lock_state().map_err(CallbackFailure::new)?;
            (state.window_manager.clone(), state.layout_reasons)
        };
        wm.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .continue_layout_for_launch(reasons != 0)
    }

    /// Original ensureConfigAndVisibilityAfterUpdate, retaining the actual starting Record
    /// across configuration callbacks and the following Root visibility traversal.
    #[cfg(target_os = "android")]
    pub fn ensure_config_and_visibility_after_launch_update(&self,
        mut starting: Option<Arc<dyn ActivityTaskConfigurationActivity>>, changes: u32)
        -> Result<bool, CallbackFailure> {
        let root = self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let main_root_task = root.top_display_focused_root_task_for_launch()?;
        if let Some(main_root_task) = main_root_task {
            if changes != 0 && starting.is_none() {
                starting = main_root_task.top_running_configuration_activity()?;
            }
            if let Some(starting) = starting {
                let kept = starting.ensure_configuration_for_launch(changes, false)?;
                root.ensure_activities_visible_after_launch_configuration(starting, changes, false)?;
                return Ok(kept);
            }
        }
        Ok(true)
    }

    /// Original same RecentTasks.add receiver shared by ActivityStarter and
    /// TaskFragment's RESUMED callback. Caller retains the ATMS global monitor;
    /// task identity, callbacks, persistence and failure prefix stay with Recents.
    #[cfg(target_os = "android")]
    pub fn add_recent_task_for_start(&self, task: Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        self.recent_tasks.add(task)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn on_activity_idle_recent_tasks(&self, activity: &Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        self.recent_tasks.on_activity_idle(self, activity)
    }

    /// Original RecentTasks.remove is invoked even when this Task was never in the list.
    #[cfg(target_os = "android")]
    pub fn remove_recent_task_for_finish(&self, task: Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        self.recent_tasks.remove(task)
    }

    /// Original same RecentTasks/TaskPersister owner, not a second membership projection.
    #[cfg(target_os = "android")]
    pub fn notify_task_persister_for_finish(&self, task: &Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        self.recent_tasks.notify_task_persister_locked(task)
    }

    /// ActivityRecord delegates its task-description Bitmap to the original RecentTasks owner.
    #[cfg(target_os = "android")]
    pub fn save_task_description_icon(&self, task_id: i32, user_id: i32, create_time: i64,
        bitmap: Arc<native_framework::native_bitmap::Bitmap>) -> Result<Vec<u16>, CallbackFailure> {
        self.recent_tasks.save_task_description_icon(task_id, user_id, create_time, bitmap)
    }

    /// Original updatePreviousProcess, called under the same global WM monitor.
    #[cfg(target_os = "android")]
    pub fn update_previous_process_for_stop(&self,
        process: Option<Arc<ActivityTaskWindowProcessController>>, last_visible_time: i64)
        -> Result<(), CallbackFailure> {
        let Some(process) = process else { return Ok(()); };
        {
            let state = self.lock_state().map_err(CallbackFailure::new)?;
            let Some(top) = state.top_app.as_ref() else { return Ok(()); };
            if Arc::ptr_eq(&process, top)
                || last_visible_time <= state.previous_process_visible_time { return Ok(()); }
        }
        if self.is_home_process(process.as_ref()) { return Ok(()); }
        let previous = {
            let mut state = self.lock_state().map_err(CallbackFailure::new)?;
            let previous = std::mem::replace(&mut state.previous_process, Some(process));
            state.previous_process_visible_time = last_visible_time;
            previous
        };
        drop(previous);
        Ok(())
    }

    /// Original ACC.activityStopped direct call outside mGlobalLock and before
    /// identity restoration; unlike idle trimming this is not posted on mH.
    #[cfg(target_os = "android")]
    pub fn trim_applications_for_stopped(&self) -> Result<(), CallbackFailure> {
        let internal = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        internal.trim_applications()
    }

    /// Original stopAppSwitches and its delayed foreground-only transition on ATMS.mH.
    #[cfg(target_os = "android")]
    pub fn stop_app_switches(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.activity_manager_internal_for_input()?
            .enforce_calling_permission("android.permission.STOP_APP_SWITCHES", "stopAppSwitches")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let _global = self.global_lock.monitor.enter();
        self.app_switches_state.store(0, std::sync::atomic::Ordering::Relaxed);
        self.last_stop_app_switches_time.store(native_framework::native_handler_runtime::uptime_millis(),
            std::sync::atomic::Ordering::Relaxed);
        self.task_handler.remove_messages(RESUME_FG_APP_SWITCH_MSG);
        match self.task_handler.typed(Arc::new(ResumeForegroundAppSwitches))
            .send_delayed(Arc::clone(self), 500, MessageOptions {
                what: RESUME_FG_APP_SWITCH_MSG, ..MessageOptions::default()
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn resume_app_switches(&self) -> Result<(), CallbackFailure> {
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        am.enforce_calling_permission("android.permission.STOP_APP_SWITCHES", "resumeAppSwitches")
            .map_err(native_framework::native_binder_death::failure::
                status_to_callback_failure)?;
        let _global = self.global_lock.monitor.enter();
        self.app_switches_state.store(2, std::sync::atomic::Ordering::Relaxed);
        self.task_handler.remove_messages(RESUME_FG_APP_SWITCH_MSG);
        Ok(())
    }

    /// Original ActivityRecord.setProcess writes this same ATMS Home-process reference.
    #[cfg(target_os = "android")]
    pub fn set_home_process(&self, process: Arc<ActivityTaskWindowProcessController>) {
        let previous = self.home_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(process);
        drop(previous);
    }

    /// Original Supervisor.updateHomeProcess, using this authority's sole Supervisor.
    #[cfg(target_os = "android")]
    pub fn update_home_process_for_launch(&self,
        process: Option<Arc<ActivityTaskWindowProcessController>>) -> Result<(), CallbackFailure> {
        self.supervisor.update_home_process_for_launch(process)
    }

    /// Original completeResumeLocked report to the same Supervisor and Root.
    #[cfg(target_os = "android")]
    pub fn report_resumed_activity_for_launch(&self,
        activity: Arc<dyn ActivityTaskStarterRecord>) -> Result<bool, CallbackFailure> {
        self.supervisor.report_resumed_activity_for_launch(activity)
    }

    /// Original completeResumeLocked wake-up delegation; no additional queue or manager.
    #[cfg(target_os = "android")]
    pub fn wake_up_for_launch(&self, reason: &str) -> Result<(), CallbackFailure> {
        self.supervisor.wake_up_for_launch(reason)
    }

    /// Original LocalService cleanup, under mGlobalLockWithoutBoost. Identity is the
    /// captured WPC, not its process name/PID or a subsequently constructed controller.
    #[cfg(target_os = "android")]
    pub fn on_clean_up_application_record(&self, process: &Arc<ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure> {
        let _global = self.global_lock.enter_monitor();
        let old_home = {
            let mut home = self.home_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if home.as_ref().map_or(false, |home| Arc::ptr_eq(home, process)) { home.take() }
            else { None }
        };
        drop(old_home);
        let old_previous = {
            let mut state = self.lock_state().map_err(CallbackFailure::new)?;
            if state.previous_process.as_ref().map_or(false, |previous| Arc::ptr_eq(previous, process)) {
                state.previous_process.take()
            } else { None }
        };
        drop(old_previous);
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn is_home_process_uid(&self, uid: i32) -> bool {
        let home = self.home_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        home.map_or(false, |process| process.uid() == uid)
    }

    /// Original LocalService.handleAppDied, separate from onCleanUpApplicationRecord.
    #[cfg(target_os = "android")]
    pub fn handle_app_died(&self, process: &Arc<ActivityTaskWindowProcessController>, restarting: bool,
        finish_instrumentation: &mut dyn FnMut() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        {
            let global = self.global_lock.enter_monitor();
            self.supervisor.begin_defer_resume(&global);
            let result = process.handle_app_died();
            self.supervisor.end_defer_resume(&global);
            let visible = result?;
            if !restarting && visible {
                self.defer_window_layout_for_launch()?;
                let result = (|| {
                    let root = self.lock_state().map_err(CallbackFailure::new)?
                        .root_window_container.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if !root.resume_focused_tasks_top_activities(None, None, None, false)? {
                        root.ensure_activity_visibility_for_finish(true)?;
                    }
                    Ok::<(), CallbackFailure>(())
                })();
                // Original finally overrides a body error if continuation itself throws.
                self.continue_window_layout_for_launch()?;
                result?;
            }
        }
        if process.is_instrumenting() { finish_instrumentation()?; }
        Ok(())
    }

    /// Original WPC.isHomeProcess observes the same ATMS mHomeProcess allocation.
    #[cfg(target_os = "android")]
    pub fn is_home_process(&self, process: &ActivityTaskWindowProcessController) -> bool {
        self.home_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false, |home| std::ptr::eq(home.as_ref(), process))
    }

    /// Original nullable mHomeProcess read before a crashed Task reads activityBelow.app.
    #[cfg(target_os = "android")]
    pub fn home_process_for_crash(&self) -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.home_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Original WPC.isPreviousProcess reads the original strong authority field.
    #[cfg(target_os = "android")]
    pub fn is_previous_process(&self, process: &ActivityTaskWindowProcessController)
        -> Result<bool, ActivityTaskManagerError> {
        Ok(self.lock_state()?.previous_process.as_ref()
            .map_or(false, |previous| std::ptr::eq(previous.as_ref(), process)))
    }

    /// Original WPC.isHeavyWeightProcess uses object identity, not UID/package equality.
    #[cfg(target_os = "android")]
    pub fn is_heavy_weight_process(&self, process: &ActivityTaskWindowProcessController) -> bool {
        self.heavy_weight_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false, |heavy| std::ptr::eq(heavy.as_ref(), process))
    }

    /// Original LocalService.getTopProcessState, including the launching power-mode override.
    #[cfg(target_os = "android")]
    pub fn top_process_state(&self) -> Result<i32, ActivityTaskManagerError> {
        let state = self.lock_state()?;
        Ok(if state.retain_power_mode_and_top_process_state { 2 } else { state.top_process_state })
    }

    /// Original LocalService.useTopSchedGroupForTopProcess reads this same ATMS field.
    #[cfg(target_os = "android")]
    pub fn use_top_sched_group_for_top_process(&self) -> Result<bool, ActivityTaskManagerError> {
        Ok(self.lock_state()?.demote_top_app_reasons == 0)
    }

    /// Original resolveToHeavyWeightSwitcherIfNeeded prefix on the selected request Info.
    /// This method reads the original ATMS feature/process fields; it does not query PM at
    /// a new time or infer a missing switcher from the current target's class name.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn resolve_home_heavy_weight_switch(&self,
        info: &native_package_manager_internal_client::ResolvedActivity)
        -> Result<(), CallbackFailure> {
        let enabled = self.lock_state().map_err(CallbackFailure::new)?.system_ready.has_heavy_weight_feature;
        if !enabled || info.application_private_flags & 0x0000_0002 == 0 {
            return Ok(());
        }
        if info.process_name != info.package_name { return Ok(()); }
        let heavy = self.heavy_weight_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if heavy.map_or(true, |process|
            process.uid() == info.uid && process.process_name() == info.process_name) {
            return Ok(());
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Original nonempty heavy-weight switcher request is not paired")))
    }

    /// TaskFragment.setResumedActivity enters the original Supervisor under mGlobalLock.
    #[cfg(target_os = "android")]
    pub fn update_top_resumed_activity_if_needed(&self, reason: &str)
        -> Result<(), CallbackFailure> {
        let _global_monitor = self.global_lock.monitor.enter();
        self.supervisor.update_top_resumed_activity_if_needed(reason)
    }

    /// Original Supervisor.mUserLeaving, written by WMS's pointer-focus normal prefix/suffix.
    #[cfg(target_os="android")]
    pub fn set_user_leaving_for_pointer(&self,value:bool){self.supervisor.set_user_leaving(value);}

    /// Reads the Supervisor's original leave flag before pausing an outgoing Activity.
    #[cfg(target_os = "android")]
    pub fn user_leaving_for_activity_pause(&self) -> bool {
        self.supervisor.user_leaving()
    }

    /// Whether the original ActivityStarter is executing, for the resume wakeup policy.
    #[cfg(target_os = "android")]
    pub fn activity_start_in_execution(&self) -> bool {
        self.activity_start_controller.in_execution()
    }

    /// Original focusTopTask Binder entry for the active Recents animation.
    #[cfg(target_os = "android")]
    fn focus_top_task(self: &Arc<Self>, display_id: i32) -> Result<(), CallbackFailure> {
        self.enforce_task_permission("focusTopTask()")?;
        let _identity = BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let wm = self.lock_state().map_err(CallbackFailure::new)?.window_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(task) = wm.top_focusable_task_on_display(display_id)? {
            self.set_focused_task_for_pointer(task, None)?;
        }
        Ok(())
    }

    /// Original internal setFocusedTask over the actual Root/Task/Record owners.
    /// The caller holds the same ATMS/WMS global monitor; this is not the Binder permission entry.
    #[cfg(target_os="android")]
    pub fn set_focused_task_for_pointer(self:&Arc<Self>,id:i32,touched:Option<Arc<dyn ActivityTaskStarterRecord>>)
        ->Result<(),CallbackFailure>{
        let root=self.root_for_task_organizer()?;
        let Some(task)=root.attached_task_for_focus(id)? else{return Ok(());};
        let Some(record)=task.top_running_activity_for_result()? else{return Ok(());};
        // Original ActivityRecord identity, independent of trait-object vtables.
        // Both strong handles stay live while their actual allocation is compared.
        if touched.as_ref().map_or(true,|touched|std::ptr::eq(
            Arc::as_ptr(touched).cast::<()>(),Arc::as_ptr(&record).cast::<()>()))&&record.is_resumed()
            &&root.top_resumed_activity_for_sleep()?.as_ref().map_or(false,|top|std::ptr::eq(
                Arc::as_ptr(top).cast::<()>(),Arc::as_ptr(&record).cast::<()>())){
            return self.set_last_resumed_activity_unchecked(record,"setFocusedTask-alreadyTop");
        }
        let controller=self.get_transition_controller();
        if !controller.is_collecting()&&controller.is_shell_transitions_enabled(){
            return Err(unpaired_top_resume("setFocusedTask positive Shell transition creation/request"));
        }
        let moved=record.clone().move_focusable_to_top_for_focus("setFocusedTask")?;
        if moved{root.resume_focused_tasks_top_activities(None,None,None,false)?;}
        else if let Some(touched)=touched{
            if touched.focusable_for_task_focus()?&&touched.embedded_parent_for_task_focus()?{
                touched.clone().set_focused_app_for_resume()?;
                touched.update_focused_window_for_resume()?;
            }
        }
        Ok(())
    }

    /// Original setLastResumedActivityUncheckLocked on the retained actual WMS Record.
    #[cfg(target_os = "android")]
    pub fn set_last_resumed_activity_unchecked(self: &Arc<Self>, record: Arc<dyn ActivityTaskStarterRecord>,
        reason: &str) -> Result<(), CallbackFailure> {
        let _global = self.global_lock.enter_monitor();
        let task = record.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if task.is_activity_type_standard_for_resume() {
            let current = self.lock_state().map_err(CallbackFailure::new)?.current_app_time_tracker.clone();
            let next = record.app_time_tracker_for_resume();
            let same = match (current.as_ref(), next.as_ref()) {
                (None, None) => true,
                (Some(current), Some(next)) => std::ptr::eq(Arc::as_ptr(current).cast::<()>(),
                    Arc::as_ptr(next).cast::<()>()), _ => false,
            };
            if !same {
                if current.is_some() { return Err(unpaired_top_resume("AppTimeTracker.stop/report/clearOther")); }
                if let Some(next) = next {
                    self.lock_state().map_err(CallbackFailure::new)?.current_app_time_tracker = Some(next);
                    self.start_time_tracking_focused_activity_for_resume()?;
                }
            } else { self.start_time_tracking_focused_activity_for_resume()?; }
        } else { record.clear_app_time_tracker_for_resume(); }
        if task.voice_interactor_for_launch()?.is_some() {
            return Err(unpaired_top_resume("startRunningVoiceLocked"));
        } else {
            if self.lock_state().map_err(CallbackFailure::new)?.running_voice.is_some() {
                return Err(unpaired_top_resume("finishRunningVoiceLocked"));
            }
            let last = self.lock_state().map_err(CallbackFailure::new)?.last_resumed_activity.clone();
            if let Some(last) = last {
                let last_task = last.task()?;
                let session = match last_task.as_ref() {
                    Some(task) => match task.voice_session_for_resume()? {
                        Some(session) => Some(session), None => last.voice_session_for_resume(),
                    }, None => last.voice_session_for_resume(),
                };
                if session.is_some() { return Err(unpaired_top_resume("finishVoiceTask")); }
            }
        }
        let last = self.lock_state().map_err(CallbackFailure::new)?.last_resumed_activity.clone();
        if last.as_ref().map_or(false, |last| record.user_id_for_resume() != last.user_id_for_resume()) {
            return Err(unpaired_top_resume("ActivityManagerInternal.sendForegroundProfileChanged"));
        }
        let previous_task = self.lock_state().map_err(CallbackFailure::new)?.last_resumed_activity.clone()
            .map(|last| last.task()).transpose()?.flatten();
        self.update_resumed_app_trace(Some(Arc::clone(&record)))?;
        let previous = self.lock_state().map_err(CallbackFailure::new)?.last_resumed_activity.replace(Arc::clone(&record));
        drop(previous);
        let mut focus_changed = false;
        if !record.is_transient_collect_for_resume()? {
            focus_changed = Arc::clone(&record).set_focused_app_for_resume()?;
            if focus_changed { record.update_focused_window_for_resume()?; }
        }
        if previous_task.as_ref().map_or(true, |previous| !std::ptr::eq(
            Arc::as_ptr(previous).cast::<()>(), Arc::as_ptr(&task).cast::<()>())) {
            self.recent_tasks.add(task)?;
        }
        if focus_changed { self.apply_update_lock_state(Arc::clone(&record))?; }
        if self.vr_controller.service_present() { return Err(unpaired_top_resume("applyUpdateVrModeLocked")); }
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let component = record.component_for_metrics()?.flatten_to_short_string();
        let _ = write_event_array(30043, Some(&[EventItem::Int32(record.user_id_for_resume()),
            EventItem::String(&component), EventItem::String(reason)]));
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn start_time_tracking_focused_activity_for_resume(&self) -> Result<(), CallbackFailure> {
        let resumed = self.supervisor.root_window_container()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .top_resumed_activity_for_sleep()?;
        if !self.is_sleeping()
            && self.lock_state().map_err(CallbackFailure::new)?.current_app_time_tracker.is_some()
            && resumed.is_some() {
            return Err(unpaired_top_resume("AppTimeTracker.start"));
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn update_resumed_app_trace(&self, resumed: Option<Arc<dyn ActivityTaskStarterRecord>>)
        -> Result<(), CallbackFailure> {
        let tag = 1u64 << 5; // TRACE_TAG_WINDOW_MANAGER
        if native_framework::native_trace_client::is_tag_enabled(tag) {
            let previous = self.lock_state().map_err(CallbackFailure::new)?.traced_resumed_activity.clone();
            if let Some(previous) = previous {
                native_framework::native_trace_client::async_trace_for_track_end(tag, Some("Focused app"), previous.identity_for_launch());
            }
            if let Some(resumed) = resumed.as_ref() {
                native_framework::native_trace_client::async_trace_for_track_begin(tag, Some("Focused app"),
                    Some(&resumed.component_for_metrics()?.flatten_to_short_string()), resumed.identity_for_launch());
            }
        }
        let previous = std::mem::replace(&mut self.lock_state().map_err(CallbackFailure::new)?.traced_resumed_activity, resumed);
        drop(previous);
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn apply_update_lock_state(self: &Arc<Self>, record: Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let next = record.immersive_for_resume();
        let source = Arc::new(UpdateLockDispatch { service: Arc::clone(self), _record: record });
        post_owner_message(&self.task_handler, next, Arc::clone(&source) as Arc<dyn
            native_framework::native_handler_runtime_owner::TypedEventDispatcher<bool>>, 0,
            native_framework::native_handler_runtime_owner::MessageOptions {
                callback_token: Some(native_framework::native_handler_runtime_owner::CallbackToken::new()),
                ..Default::default()
            }, source)
    }

    /// DisplayContent.shouldSleep reads the live ATMS voice session, not a WMS default.
    #[cfg(target_os = "android")]
    pub fn running_voice_active(&self) -> Result<bool, ActivityTaskManagerError> {
        let _global_monitor = self.global_lock.monitor.enter();
        Ok(self.lock_state()?.running_voice.is_some())
    }

    /// `LAYOUT_REASON_CONFIG_CHANGED` passed by DisplayContent after requested-override
    /// configuration propagation. This is the same ATMS mLayoutReasons field later consumed by
    /// continueWindowLayout; a non-deferred call still ORs the bit in the original service.
    #[cfg(target_os = "android")]
    pub fn add_config_changed_window_layout_reason(&self) -> Result<(), ActivityTaskManagerError> {
        const LAYOUT_REASON_CONFIG_CHANGED: i32 = 0x1;
        let _global_monitor = self.global_lock.monitor.enter();
        self.lock_state()?.layout_reasons |= LAYOUT_REASON_CONFIG_CHANGED;
        Ok(())
    }

    /// TaskFragment removal contributes the original visibility bit to mLayoutReasons.
    #[cfg(target_os = "android")]
    pub fn add_visibility_layout_reason(&self) -> Result<(), CallbackFailure> {
        let _global = self.global_lock.enter_monitor();
        self.lock_state().map_err(CallbackFailure::new)?.layout_reasons |= 0x2;
        Ok(())
    }

    /// Reads the live ATMS capability fields under the same reentrant global monitor as WMS.
    /// WMS construction observes the original false initial values; `retrieveSettings` must
    /// later update this owner before Task.Builder relies on its post-settings values.
    #[cfg(target_os = "android")]
    pub fn windowing_capabilities(&self)
        -> Result<ActivityTaskWindowingCapabilities, ActivityTaskManagerError> {
        let _global_monitor = self.global_lock.monitor.enter();
        Ok(self.lock_state()?.windowing_capabilities)
    }

    /// Original Task configuration callback on the same TaskSupervisor Handler/list.
    #[cfg(target_os = "android")]
    pub fn schedule_update_multi_window_mode(&self, activities: Vec<Arc<dyn ActivityTaskStarterRecord>>)
        -> Result<(), CallbackFailure> {
        self.supervisor.schedule_update_multi_window_mode(activities)
    }

    /// The same KeyguardController/display state used by Task.shouldSleepActivities.
    #[cfg(target_os = "android")]
    pub fn keyguard_going_away_for_display(&self, display_id: i32) -> bool {
        let _global_monitor = self.global_lock.monitor.enter();
        self.keyguard_controller.is_keyguard_going_away(display_id)
    }

    /// Original KeyguardController.isKeyguardOrAodShowing on the same per-display state.
    #[cfg(target_os = "android")]
    pub fn is_keyguard_locked_for_launch(&self, display_id: i32) -> bool {
        let _global = self.global_lock.monitor.enter();
        self.keyguard_controller.is_keyguard_locked(display_id)
    }

    /// Original WMS notifyKeyguardTrustedChanged query on this same controller/display.
    /// Unlike isKeyguardLocked, this excludes an occluded keyguard and does not include AOD.
    #[cfg(target_os = "android")]
    pub fn is_keyguard_showing_for_window(&self, display_id: i32) -> bool {
        let _global = self.global_lock.monitor.enter();
        self.keyguard_controller.is_keyguard_showing(display_id)
    }

    /// Original KeyguardController.isKeyguardOrAodShowing on the same per-display state.
    #[cfg(target_os = "android")]
    pub fn is_keyguard_or_aod_showing(&self, display_id: i32) -> bool {
        let _global = self.global_lock.monitor.enter();
        self.keyguard_controller.is_keyguard_or_aod_showing(display_id)
    }

    /// Visibility of the same display's AOD including while Keyguard is occluded or going away.
    #[cfg(target_os = "android")]
    pub fn is_aod_showing_for_window(&self, display_id: i32) -> bool {
        let _global = self.global_lock.monitor.enter();
        self.keyguard_controller.is_aod_showing(display_id)
    }

    /// Returns whether this display is occluded and the Task actually occluding Keyguard.
    #[cfg(target_os = "android")]
    pub fn keyguard_occlusion_for_wake(&self, display_id: i32)
        -> Result<(bool, Option<Arc<dyn ActivityTaskTransitionParticipant>>), CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        self.keyguard_controller.occlusion_for_wake(display_id)
    }

    /// Original DisplayPolicy.setAwake callback to the same KeyguardController.
    #[cfg(target_os = "android")]
    pub fn update_defer_transition_for_aod(&self, waiting: bool) -> Result<(), CallbackFailure> {
        let _global = self.global_lock.monitor.enter();
        self.keyguard_controller.update_defer_transition_for_aod(self, waiting)
    }

    /// The original visibility batch, under the same ATMS/WMS global monitor.
    #[cfg(target_os = "android")]
    pub fn begin_activity_visibility_update(&self) -> Result<(), CallbackFailure> {
        self.supervisor.begin_activity_visibility_update()
    }
    /// Original finally decrement and process-state batch commit.
    #[cfg(target_os = "android")]
    pub fn end_activity_visibility_update(&self) -> Result<(), CallbackFailure> {
        self.supervisor.end_activity_visibility_update()
    }
    /// Original recursion/defer guards, not a view of Task or APP readiness.
    #[cfg(target_os = "android")]
    pub fn activity_visibility_update_deferred(&self) -> bool {
        self.supervisor.activity_visibility_update_deferred()
    }

    /// Task.reuseOrCreateTask delegates to this Supervisor's one LaunchParamsController.
    #[cfg(target_os = "android")]
    pub fn layout_task_for_launch(&self, task: &Arc<dyn ActivityTaskStarterTask>,
        activity: &Arc<dyn ActivityTaskStarterRecord>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<bool, CallbackFailure> {
        self.supervisor.layout_task(task, activity, options)
    }

    /// WindowContainer's `super(service)` retains the exact ATMS organizer's transition owner.
    #[cfg(target_os = "android")]
    pub fn get_transition_controller(&self) -> Arc<ActivityTaskTransitionController> {
        self.window_organizer_controller.transition_controller()
    }

    /// Applies the Shell reply through the original WindowOrganizerController from WMS H.
    #[cfg(target_os = "android")]
    pub fn apply_display_rotation_transaction(&self,
        transaction: Arc<native_framework::native_window_container_transaction::WindowContainerTransaction>)
        -> Result<(), CallbackFailure> {
        self.window_organizer_controller.apply_original(Some(transaction))
    }

    /// DisplayArea's constructor retains the organizer created by this same ATMS
    /// WindowOrganizerController, without constructing or querying a second owner.
    #[cfg(target_os = "android")]
    pub fn get_display_area_organizer_controller(
        &self,
    ) -> Arc<ActivityTaskDisplayAreaOrganizerController> {
        self.window_organizer_controller.display_area_organizer_controller()
    }

    /// TaskFragment's constructor retains the exact controller created by this ATMS
    /// WindowOrganizerController; no second organizer owner or registration is created.
    #[cfg(target_os = "android")]
    pub fn task_fragment_organizer_controller(
        &self,
    ) -> Arc<ActivityTaskFragmentOrganizerController> {
        self.window_organizer_controller.task_fragment_organizer_controller()
    }

    /// Delegates to the same TaskSupervisor with the actual starting allocation identity.
    #[cfg(target_os = "android")]
    pub fn get_visible_opaque_activity(&self,
        activities: &[Arc<dyn ActivityTaskOpaqueActivity>],
        starting: Option<&dyn ActivityTaskOpaqueActivity>)
        -> Result<Option<Arc<dyn ActivityTaskOpaqueActivity>>, CallbackFailure> {
        self.supervisor.get_visible_opaque_activity(activities, starting)
    }

    /// Task.onParentChanged's true organizer query after its SurfaceControl exists. The
    /// WindowOrganizerController still owns the deque and Binder identity; WMS receives only
    /// its live peekLast result under the original recursive ATMS global monitor.
    #[cfg(target_os = "android")]
    pub fn task_organizer_for_root_task(&self) -> Result<Option<binder::SpIBinder>, String> {
        Ok(self.window_organizer_controller.task_organizer().map(|organizer| organizer.binder().clone()))
    }

    /// Task's original organizer-state query retains its actual local/proxy interface,
    /// rather than losing a same-process interface by projecting only its Binder.
    pub fn task_organizer_reference(&self)
        -> Option<native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference> {
        self.window_organizer_controller.task_organizer()
    }

    /// Same original TaskOrganizerController.onTaskAppeared registration/event owner.
    pub fn organized_task_appeared(&self,
        organizer: &native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference,
        task: Arc<dyn OrganizedTask>) {
        self.window_organizer_controller.task_organizer_controller().on_appeared(organizer, task);
    }

    /// Same original TaskOrganizerController.onTaskVanished removal/event owner.
    pub fn organized_task_vanished(&self,
        organizer: &native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference,
        task: Arc<dyn OrganizedTask>) -> Result<(), CallbackFailure> {
        self.window_organizer_controller.task_organizer_controller().on_vanished(organizer, task)
    }

    /// Same original TaskOrganizerController.addStartingWindow organizer call.
    pub fn add_starting_window_for_organizer(&self,
        info: &mut dyn FnMut() -> Result<native_framework::native_activity_task_manager_framework::
            starting_window_info::StartingWindowInfo, CallbackFailure>,
        launch_theme: i32, app_token: binder::SpIBinder) -> Result<bool, CallbackFailure> {
        self.window_organizer_controller.task_organizer_controller()
            .add_starting_window(info, launch_theme, app_token)
    }

    /// Same original TaskOrganizerController.removeStartingWindow organizer call.
    pub fn remove_starting_window_for_organizer(&self,
        info: &mut dyn FnMut() -> Result<native_framework::native_activity_task_manager_framework::
            task_organizer::StartingWindowRemovalInfo, CallbackFailure>) -> Result<(), CallbackFailure> {
        self.window_organizer_controller.task_organizer_controller().remove_starting_window(info)
    }

    /// Original KeyguardController.isDisplayOccluded read by Task.getStartingWindowInfo.
    pub fn is_display_occluded_for_starting_window(&self, display_id: i32) -> bool {
        self.supervisor.keyguard_controller().is_display_occluded(display_id)
    }

    /// Same original forced/deferred TaskInfo change queue.
    pub fn organized_task_info_changed(&self, task: Arc<dyn OrganizedTask>, force: bool)
        -> Result<(), CallbackFailure> {
        self.window_organizer_controller.task_organizer_controller().on_info_changed(task, force)
    }

    pub(in crate::native_activity_task_manager) fn root_for_task_organizer(&self)
        -> Result<Arc<dyn ActivityTaskRootWindowManager>, CallbackFailure> {
        self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original root-back interception on the actual WMS Task. Callers hold
    /// this same ATMS global monitor, as in ActivityClientController.onBackPressed.
    pub fn handle_intercept_back_pressed_on_task_root(&self, task: Option<Arc<dyn OrganizedTask>>)
        -> Result<bool, CallbackFailure> {
        self.window_organizer_controller.task_organizer_controller().handle_root_back_pressed(task)
    }
    pub(in crate::native_activity_task_manager) fn request_task_organizer_traversal(&self) -> Result<(), CallbackFailure> {
        let window_manager = self.lock_state().map_err(CallbackFailure::new)?.window_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window_manager.request_task_organizer_traversal()
    }

    /// Original instrumentationSourceHasPermission reads the same raw PID map
    /// under Global, then queries the same AMS permission authority for sourceUid.
    /// The non-null permission uses the identical checkComponentPermission args
    /// (pid=-1, owningUid=-1, exported=true) through Context's existing AM client.
    #[cfg(target_os = "android")]
    pub fn instrumentation_source_has_permission(&self, pid: i32, permission: &str) -> Result<bool, CallbackFailure> {
        let process = {
            let _global = self.global_lock.enter_monitor();
            self.process_controller_for_session_pid(pid)
        };
        let Some(process) = process else { return Ok(false); };
        if !process.is_instrumenting() { return Ok(false); }
        let source_uid = process.instrumentation_source_uid();
        self.context.check_permission(Some(permission), -1, source_uid)
            .map(|result| result == 0).map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
    }

    /// Root.setWindowManager obtains DisplayManager from the same ATMS mContext, preserving
    /// that ContextImpl's SystemServiceRegistry cache and lookup error at the original slot.
    #[cfg(target_os = "android")]
    pub fn context(&self) -> NativeApplicationContext {
        self.context.clone()
    }

    /// Root.setWindowManager registers its DisplayListener on ATMS mUiHandler, not WMS mH.
    /// Cloning retains the original Handler identity and Looper.
    #[cfg(target_os = "android")]
    pub fn ui_handler(&self) -> Handler {
        self.ui_handler.clone()
    }

    /// Root constructor's direct write to the same TaskSupervisor instance.
    pub fn attach_root_window_container(
        &self,
        root: Arc<dyn ActivityTaskRootWindowContainer>,
    ) {
        self.supervisor.attach_root_window_container(root);
    }

    /// ActivityRecord.getProcessGlobalConfiguration's null-app branch reads this
    /// same Root at the call point; before Root installation Java returns new Configuration.
    #[cfg(target_os = "android")]
    pub fn global_configuration_for_record(&self)
        -> Result<native_framework::native_configuration::Configuration, CallbackFailure> {
        let root = self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone();
        match root {
            Some(root) => root.global_configuration().map_err(|message|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))),
            None => Ok(native_framework::native_configuration::Configuration::default()),
        }
    }

    /// Original getGlobalConfiguration object used as an actual tree source.
    /// Before Root installation the original branch constructs a fresh local
    /// Configuration; it never publishes a replacement global configuration.
    #[cfg(target_os = "android")]
    pub fn global_configuration_reference_for_tree(&self)
        -> Result<native_framework::native_configuration::ConfigurationReference, CallbackFailure> {
        let root = {
            let state = self.lock_state().map_err(CallbackFailure::new)?;
            state.root_window_container.clone()
        };
        match root {
            Some(root) => root.global_configuration_reference_for_tree(),
            None => Ok(native_framework::native_configuration::ConfigurationReference::new()),
        }
    }

    /// Root's `mService.new SleepTokenAcquirerImpl("Display-off")` constructor.
    pub fn new_display_off_sleep_token_acquirer(&self) -> Arc<ActivityTaskSleepTokenAcquirer> {
        ActivityTaskSleepTokenAcquirer::new("Display-off")
    }

    /// Original nullable `getRecentTasks().getInputListener()` at DisplayContent construction.
    /// This returns the one listener created with RecentTasks before its constructor body.
    #[cfg(target_os = "android")]
    pub fn recent_tasks_input_listener(&self)
        -> Option<Arc<dyn native_framework::native_window_manager_policy_constants::PointerEventListener>> {
        Some(self.recent_tasks.input_listener())
    }

    /// Returns the constructor-retained `mUiContext`, not `mContext` or a newly derived Context.
    #[cfg(target_os = "android")]
    pub fn ui_context(&self) -> NativeApplicationContext {
        self.ui_context.clone()
    }

    /// ATMS.mSystemThread.getSystemUiContext(displayId), evaluated by DisplayPolicy for a
    /// non-default display. ActivityThread owns the per-display Context/Resources cache and
    /// its original construction error; ATMS does not alias its default mUiContext here.
    #[cfg(target_os = "android")]
    pub fn system_ui_context(&self, display_id: i32)
        -> Result<NativeApplicationContext, CallbackFailure> {
        self.system_thread.system_ui_context(display_id)
    }

    /// TaskDisplayArea.getNextRootTaskId delegates to the original TaskSupervisor allocator.
    /// The existing ATMS monitor spans the RecentTasks and same WMS Root queries; it is
    /// reentrant when called from Root.setWindowManager's initial HomeTask construction.
    #[cfg(target_os = "android")]
    pub fn next_root_task_id_for_current_user(&self) -> Result<i32, String> {
        let _monitor = self.global_lock.monitor.enter();
        let root = self.supervisor.root_window_container()
            .ok_or_else(|| "NullPointerException: TaskSupervisor.mRootWindowContainer".to_owned())?;
        let user_id = root.current_user()?;
        self.supervisor.next_task_id_for_user(user_id,
            |candidate, user| Ok(self.recent_tasks.contains_task_id(candidate, user)),
            |candidate| root.has_attached_or_recent_task_id(candidate))
    }

    /// Task.reuseOrCreateTask's leaf Builder allocates for the selected ActivityRecord user,
    /// not automatically for Root.mCurrentUser.
    #[cfg(target_os = "android")]
    pub fn next_leaf_task_id_for_user(&self, user_id: i32) -> Result<i32, String> {
        let _monitor = self.global_lock.monitor.enter();
        let root = self.supervisor.root_window_container()
            .ok_or_else(|| "NullPointerException: TaskSupervisor.mRootWindowContainer".to_owned())?;
        self.supervisor.next_task_id_for_user(user_id,
            |candidate, user| Ok(self.recent_tasks.contains_task_id(candidate, user)),
            |candidate| root.has_attached_or_recent_task_id(candidate))
    }

    /// Root.anyTaskForId's second RecentTasks.getTask(id) lookup after attached Task search.
    /// This reads the live ordered task list, not the separately cached persisted-ID set.
    #[cfg(target_os = "android")]
    pub fn recent_task_exists(&self, task_id: i32) -> bool {
        let _monitor = self.global_lock.monitor.enter();
        self.recent_tasks.state().has_live_task(task_id)
    }

    /// IActivityTaskManager.getRecentTasks. Resolve the requested user and
    /// validate the actual Binder caller before acquiring the shared WM lock.
    #[cfg(target_os = "android")]
    pub fn get_recent_tasks(&self, maximum: i32, flags: i32, user: i32)
        -> Result<Vec<Arc<native_framework::native_activity_task_manager_framework::recent_task_info::RecentTaskInfo>>,
            CallbackFailure> {
        let caller = CallerIdentity {
            uid: native_framework::native_binder_process::calling_uid(),
            pid: native_framework::native_binder_process::calling_pid(),
        };
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = am.handle_incoming_user_non_full(caller.pid, caller.uid as i32, user,
            Some("getRecentTasks"))?;
        let allowed = self.is_get_tasks_allowed(caller)?;
        let _monitor = self.global_lock.monitor.enter();
        self.recent_tasks.query(self, maximum, flags, allowed, user, caller.uid as i32)
    }

    #[cfg(target_os = "android")]
    fn is_get_tasks_allowed(&self, caller: CallerIdentity) -> Result<bool, CallbackFailure> {
        if self.is_caller_recents(caller.uid as i32).map_err(CallbackFailure::new)? {
            return Ok(true);
        }
        let check = |permission| self.permissions.has_permission(caller, permission)
            .map_err(|error| CallbackFailure::new(std::io::Error::other(error)));
        if check(ActivityTaskPermission::RealGetTasks)? {
            return Ok(true);
        }
        if !check(ActivityTaskPermission::GetTasks)? {
            return Ok(false);
        }
        let pm = native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match pm.is_uid_privileged(caller.uid as i32) {
            Ok(allowed) => Ok(allowed),
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) =>
                Ok(false), // Original catch (RemoteException) for the compatibility permission.
            Err(failure) => Err(failure),
        }
    }

    /// Original ATMS Lifecycle.onStart calls this after publishing the activity_task Binder.
    /// It registers the constructor-created mInternal identity, without creating any token.
    #[cfg(target_os = "android")]
    pub fn publish_internal_service(self: &Arc<Self>)
        -> Result<(), native_framework::native_local_services::DuplicateService> {
        local_service::publish(self, &self.internal_service)
    }

    /// Original Lifecycle.onUserUnlocked enters ATMS global monitor and first starts the
    /// Supervisor's same unstarted PersisterQueue, restores that user's launch parameters,
    /// then schedules the same de-duplicated START_HOME_MSG used by Home-process changes.
    #[cfg(target_os = "android")]
    pub fn on_user_unlocked(&self, user_id: i32)
        -> Result<(), ActivityTaskManagerUserLifecycleError> {
        let global = self.global_lock.enter_monitor();
        self.supervisor.persister_queue().start_persisting()
            .map_err(ActivityTaskManagerUserLifecycleError::PersisterStart)?;
        self.supervisor.launch_params_persister().on_unlock_user(&global, user_id)
            .map_err(ActivityTaskManagerUserLifecycleError::LaunchParams)?;
        self.supervisor.schedule_start_home("userUnlocked")
            .map_err(ActivityTaskManagerUserLifecycleError::ScheduleHome)
    }

    /// Original Lifecycle.onUserStopped removes only this user's LaunchParamsPersister map
    /// entry under ATMS global monitor. The live map has not yet been migrated.
    #[cfg(target_os = "android")]
    pub fn on_user_stopped(&self, user_id: i32)
        -> Result<(), ActivityTaskManagerUserLifecycleError> {
        let global = self.global_lock.enter_monitor();
        self.supervisor.launch_params_persister().on_cleanup_user(&global, user_id);
        Ok(())
    }

    /// AOSP getGlobalLock: WMS uses this same recursive monitor, never a second lock.
    pub fn window_manager_global_lock(&self) -> WindowManagerGlobalLock {
        self.global_lock.monitor.clone()
    }

    /// Original RecentTasks.isCallerRecents reads its current UID and compares app IDs.
    pub fn is_caller_recents(&self, calling_uid: i32) -> Result<bool, ActivityTaskManagerError> {
        self.system_ready.is_caller_recents(calling_uid).map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Original RecentTasks.isRecentsComponent compares the component and the app ID.
    #[cfg(target_os = "android")]
    pub fn is_recents_component(&self, component: &native_framework::native_intent::ComponentName,
        uid: i32) -> Result<bool, ActivityTaskManagerError> {
        if self.recent_tasks.state().recents_component().as_ref() != Some(component) {
            return Ok(false);
        }
        self.is_caller_recents(uid)
    }
    /// Constructs and publishes ATMS at the native equivalent of AOSP `initialize`.
    pub fn new(dependencies: NativeActivityTaskManagerSystemServerDependencies<'_>) -> Result<Arc<Self>, ActivityTaskManagerError> {
        // Original final field initialization precedes the constructor body.
        #[cfg(target_os = "android")]
        let update_lock = Arc::new(native_framework::native_update_lock::UpdateLock::new(
            Some("immersive".to_utf16_vec()))
            .map_err(ActivityTaskManagerError::UpdateLockConstruction)?);
        let factory_test_mode = native_framework::native_factory_test::get_mode();
        #[cfg(target_os="android")]
        let factory_test_mode=factory_test_mode.map_err(ActivityTaskManagerError::FactoryTestOriginal)?;
        #[cfg(not(target_os="android"))]
        let factory_test_mode=factory_test_mode.map_err(ActivityTaskManagerError::ExternalEffect)?;
        let global_lock = Arc::new(ActivityTaskGlobal::new());
        // ATMS constructor starts/gets android.bg before reading the GL property and before
        // WindowOrganizer/TransitionController can lazily obtain the android.fg Handler.
        #[cfg(target_os = "android")]
        let visible_activity_process_tracker = VisibleActivityProcessTracker::construct()
            .map_err(ActivityTaskManagerError::ExternalEffect)?;
        #[cfg(target_os = "android")]
        let internal_service = local_service::ActivityTaskManagerLocalService::new();
        #[cfg(target_os = "android")]
        let gl_es_version = native_framework::native_system_properties::get_int("ro.opengles.version", 0)
            .map_err(|error| ActivityTaskManagerError::ExternalEffect(error.to_string()))?;
        // ATMS's own constructor creates WindowOrganizerController before initialize's mH.
        #[cfg(target_os = "android")]
        let window_organizer_controller = WindowOrganizerController::construct(
            Arc::clone(&global_lock)).map_err(ActivityTaskManagerError::ExternalEffect)?;
        #[cfg(target_os = "android")]
        let back_navigation_controller = BackNavigationController::construct()
            .map_err(ActivityTaskManagerError::ExternalEffect)?;
        // ATMS.initialize first creates mH on DisplayThread. UiHandler construction lazily
        // obtains the one android.ui Looper before either synchronous XML recovery.
        let task_handler = dependencies.display_thread_handler.queue().create_handler(false, false);
        #[cfg(target_os = "android")]
        let configuration_messages = task_handler.typed(Arc::new(
            configuration_update::ConfigurationMessageDispatcher));
        #[cfg(target_os = "android")]
        let ui_handler = crate::native_ui_thread::UiThread::process_shared()
            .map_err(|error| ActivityTaskManagerError::ExternalEffect(error.to_string()))?
            .create_handler(true, false);
        #[cfg(target_os = "android")]
        let app_warnings = Arc::new(app_warnings::AppWarnings::construct(
            dependencies.ui_context.clone(), &task_handler, &ui_handler,
            &dependencies.system_directory)
            .map_err(|error| ActivityTaskManagerError::ExternalEffect(error.to_string()))?);
        #[cfg(target_os = "android")]
        let compat_mode_packages = compat_mode_packages::CompatModePackages::construct(
            &dependencies.system_directory, &task_handler)
            .map_err(|error| ActivityTaskManagerError::ExternalEffect(error.to_string()))?;
        let supervisor = Arc::new(ActivityTaskSupervisor::construct(&task_handler,
            #[cfg(target_os = "android")]
            &global_lock)
            .map_err(ActivityTaskManagerError::ExternalEffect)?);
        #[cfg(target_os = "android")]
        let activity_client_controller = ActivityClientController::construct(
            Arc::clone(&global_lock), Arc::clone(&supervisor), dependencies.context.clone());
        #[cfg(target_os = "android")]
        let activity_client_controller_binder = activity_client_binder::as_binder(
            Arc::clone(&activity_client_controller));
        let task_change_notifications = TaskChangeNotificationController::new(
            Arc::clone(&supervisor), &task_handler);
        let asynchronous = LockTaskAsyncRuntime::new(
            &task_handler,
            Arc::downgrade(&global_lock),
            task_change_notifications.clone(),
        );
        #[cfg(target_os = "android")]
        let activity_start_controller = ActivityStartController::construct(
            Arc::clone(&supervisor), Arc::clone(&global_lock),
            &task_handler, dependencies.context.clone());
        #[cfg(target_os = "android")]
        let recent_tasks = recent_tasks::RecentTasks::construct(
            &dependencies.system_directory, dependencies.resources.as_ref(),
            Arc::clone(&supervisor), Arc::clone(&global_lock),
            &task_handler,
            Arc::clone(&task_change_notifications))
            .map_err(ActivityTaskManagerError::ExternalEffect)?;
        #[cfg(target_os = "android")]
        supervisor.set_recent_tasks(recent_tasks.state());
        let vr_controller = VrController::construct(Arc::clone(&global_lock));
        let keyguard_controller = supervisor.keyguard_controller();
        #[cfg(target_os = "android")]
        let package_config_persister = PackageConfigPersister::construct(
            Arc::clone(supervisor.persister_queue()));
        let system_ready = system_ready::ActivityTaskManagerSystemReadyRuntime::new(
            dependencies.system_server_main_handler,
            Arc::downgrade(&global_lock),
            dependencies.resources,
            #[cfg(target_os = "android")]
            recent_tasks.state(),
            #[cfg(target_os = "android")]
            Arc::clone(&activity_client_controller),
            #[cfg(target_os = "android")]
            Arc::clone(supervisor.launch_params_persister()),
            Arc::clone(&vr_controller),
        );
        let authority = Arc::new(Self {
            supervisor,
            #[cfg(target_os = "android")]
            intent_firewall: dependencies.intent_firewall,
            #[cfg(target_os = "android")]
            permission_policy_internal: Mutex::new(None),
            #[cfg(target_os = "android")]
            package_manager_internal: Mutex::new(None),
            #[cfg(target_os = "android")]
            sleeping: std::sync::atomic::AtomicBool::new(false),
            #[cfg(target_os = "android")]
            defer_advanced_home_handoff_for_core_diagnostic: std::sync::atomic::AtomicBool::new(false),
            #[cfg(target_os = "android")]
            vr_2d_display_id: std::sync::atomic::AtomicI32::new(-1),
            #[cfg(target_os = "android")]
            visible_activity_process_tracker,
            #[cfg(target_os = "android")]
            gl_es_version,
            #[cfg(target_os = "android")]
            back_navigation_controller,
            #[cfg(target_os = "android")]
            window_organizer_controller,
            keyguard_controller,
            vr_controller,
            #[cfg(target_os = "android")]
            context: dependencies.context,
            #[cfg(target_os = "android")]
            ui_context: dependencies.ui_context,
            #[cfg(target_os = "android")]
            system_thread: dependencies.system_thread,
            #[cfg(target_os = "android")]
            activity_client_controller,
            #[cfg(target_os = "android")]
            activity_client_controller_binder,
            #[cfg(target_os = "android")]
            profiler_info: Mutex::new(None),
            #[cfg(target_os = "android")]
            profile_app: Mutex::new(None),
            #[cfg(target_os = "android")]
            profile_process: Mutex::new(None),
            #[cfg(target_os = "android")]
            internal_service,
            #[cfg(target_os = "android")]
            activity_start_controller,
            #[cfg(target_os = "android")]
            last_anr_state: Mutex::new(None),
            #[cfg(target_os = "android")]
            package_config_persister,
            #[cfg(target_os = "android")]
            process_names: Mutex::new(BTreeMap::new()),
            #[cfg(target_os = "android")]
            process_map: Mutex::new(window_process_controller::WindowProcessControllerMap::default()),
            #[cfg(target_os = "android")]
            home_process: Mutex::new(None),
            #[cfg(target_os = "android")]
            heavy_weight_process: Mutex::new(None),
            #[cfg(target_os = "android")]
            app_switches_state: std::sync::atomic::AtomicI32::new(2),
            last_stop_app_switches_time: std::sync::atomic::AtomicU64::new(0),
            #[cfg(target_os = "android")]
            active_uids: mirror_active_uids::MirrorActiveUids::default(),
            #[cfg(target_os = "android")]
            process_package_cache: Mutex::new(window_process_controller::ProcessPackageCache::default()),
            #[cfg(target_os = "android")]
            activity_manager_internal: Mutex::new(None),
            #[cfg(target_os = "android")]
            anr_controllers: native_core_oj::native_array_list::ArrayList::new(),
            #[cfg(target_os = "android")]
            user_manager: Mutex::new(None),
            #[cfg(target_os = "android")]
            background_start_callback: Mutex::new(None),
            #[cfg(target_os = "android")]
            activity_controller: Mutex::new(None),
            task_handler,
            #[cfg(target_os = "android")]
            update_oom_adj_callback: native_framework::native_handler_runtime::CallbackToken::new(),
            #[cfg(target_os = "android")]
            update_lock,
            #[cfg(target_os = "android")]
            configuration_messages,
            #[cfg(target_os = "android")]
            ui_handler,
            #[cfg(target_os = "android")]
            app_warnings,
            #[cfg(target_os = "android")]
            compat_mode_packages,
            #[cfg(target_os = "android")]
            recent_tasks,
            factory_test_mode,
            global_lock,
            activity_interceptors: Mutex::new(BTreeMap::new()),
            permissions: dependencies.permissions,
            asynchronous,
            task_change_notifications,
            screen_observers: Mutex::new(Vec::new()),
            system_ready,
        });
        #[cfg(target_os = "android")]
        {
            authority.supervisor.bind_service(Arc::downgrade(&authority));
            authority.visible_activity_process_tracker.bind_service(Arc::downgrade(&authority));
            authority.window_organizer_controller.bind_service(Arc::downgrade(&authority));
            authority.back_navigation_controller.bind_service(Arc::downgrade(&authority));
            authority.app_warnings.bind_atm(Arc::downgrade(&authority));
            authority.compat_mode_packages.bind_atm(Arc::downgrade(&authority));
            authority.activity_client_controller.bind_service(Arc::downgrade(&authority));
            authority.activity_start_controller.bind_service(Arc::downgrade(&authority));
            authority.package_config_persister.bind_service(Arc::downgrade(&authority));
        }
        Ok(authority)
    }

    /// Original `ActivityTaskManagerService.setWindowManager`, called from AMS while its
    /// monitor is held. Each assignment remains visible if a later callback fails; the one
    /// reentrant ATMS global monitor spans the entire sequence, but no Rust data mutex is held
    /// across a WMS, Root or SyncEngine callback.
    #[cfg(target_os = "android")]
    pub fn set_window_manager<W>(&self, window_manager: Arc<W>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>>
    where W: ActivityTaskWindowManager + 'static {
        let _global_monitor = self.global_lock.monitor.enter();
        let wm: Arc<dyn ActivityTaskWindowManager> = window_manager.clone();
        let snapshot_cleanup: Arc<dyn WindowManagerTaskSnapshotCleanup> = window_manager.clone();
        let (old_wm, old_cleanup) = {
            let mut state = self.lock_state()?;
            let old_wm = state.window_manager.replace(Arc::clone(&wm));
            // TaskPersister reads the original mWindowManager only when its queue listener runs.
            let old_cleanup = state.window_manager_task_snapshot_cleanup.replace(snapshot_cleanup);
            (old_wm, old_cleanup)
        };
        drop((old_wm, old_cleanup));
        let root = window_manager.root_window_container();
        let old_root = self.lock_state()?.root_window_container.replace(root);
        drop(old_root);
        self.get_transition_controller().set_window_manager(wm.as_ref())
            .map_err(ActivityTaskManagerError::ExternalEffect)?;

        let defaults = Configuration::defaults();
        self.lock_state()?.temp_config = defaults;
        // LocaleList.getDefault is evaluated after setToDefaults, not at WMS construction.
        let locales = LocaleList::default_list(false)
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?;
        let mut config = self.lock_state()?.temp_config.clone();
        // Original Configuration.setLocales(null) assigns the EMPTY singleton.
        let locale_result = config.set_locales(locales.unwrap_or_else(LocaleList::empty));
        self.lock_state()?.temp_config = config;
        locale_result.map_err(ActivityTaskManagerError::ExternalEffect)?;
        {
            let mut state = self.lock_state()?;
            state.configuration_seq = 1;
            state.temp_config.seq = 1;
        }
        self.current_root_window_container()?.on_configuration_changed(
            &configuration_update::TempConfigurationFields::new(self))?;

        let lock_task_wm: Arc<dyn WindowManagerLockTaskEndpoint> = window_manager.clone();
        self.asynchronous.set_window_manager(lock_task_wm);
        self.supervisor.set_window_manager(Arc::clone(&wm), ||
            Ok(self.lock_state()?.root_window_container.clone()))?;
        self.current_root_window_container()?.set_window_manager(Arc::clone(&wm))?;
        let back_wm: Arc<dyn ActivityTaskBackNavigationWindowManager> = window_manager;
        self.back_navigation_controller.set_window_manager(back_wm)
            .map_err(ActivityTaskManagerError::ExternalEffect)?;
        Ok(())
    }

    /// Original ATMS configuration sequence allocator, under its same recursive monitor.
    /// Java int overflow is followed by Math.max(value, 1), not a saturating counter.
    pub(in crate::native_activity_task_manager) fn increase_configuration_seq_locked(&self)
        -> Result<i32, ActivityTaskManagerError> {
        let _global_monitor = self.global_lock.monitor.enter();
        let mut state = self.lock_state()?;
        state.configuration_seq = state.configuration_seq.wrapping_add(1).max(1);
        Ok(state.configuration_seq)
    }

    #[cfg(target_os = "android")]
    fn current_root_window_container(&self)
        -> Result<Arc<dyn ActivityTaskRootWindowManager>, ActivityTaskManagerError> {
        self.lock_state()?.root_window_container.clone().ok_or_else(||
            ActivityTaskManagerError::ExternalEffect(
                "NullPointerException: ATMS.mRootWindowContainer".to_owned()))
    }

    /// AOSP ActivityTaskManagerService.onActivityManagerInternalAdded: resolve the already
    /// published LocalServices owner while holding ATMS's global lock.
    #[cfg(target_os = "android")]
    pub fn on_activity_manager_internal_added(&self) -> Result<(), ActivityTaskManagerError> {
        let mut state = self.lock_state()?;
        *self.activity_manager_internal.lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)? =
            ActivityManagerInternal::get();
        state.uri_grants_internal =
            crate::native_uri_grants_internal_client::UriGrantsManagerInternal::get();
        Ok(())
    }

    /// Original AMS.setUsageStatsManager passes the same published LocalService reference into
    /// ATMS under mGlobalLock; configuration changes never re-query LocalServices.
    #[cfg(target_os = "android")]
    pub fn set_usage_stats_manager(
        &self,
        usage_stats: crate::native_usage_stats_internal_client::UsageStatsInternal,
    ) -> Result<(), ActivityTaskManagerError> {
        let _monitor = self.global_lock.monitor.enter();
        self.lock_state()?.usage_stats_internal = Some(usage_stats);
        Ok(())
    }

    /// Retains the system Context's original Settings Global reader for
    /// `updateShouldShowDialogsLocked`; no second provider holder is created.
    #[cfg(target_os = "android")]
    pub fn attach_configuration_settings(
        &self,
        settings: native_framework::native_content_settings_client::NativeSettingsIntClient,
    ) -> Result<(), ActivityTaskManagerError> {
        let _monitor = self.global_lock.monitor.enter();
        let resolver = self.context.content_resolver()
            .map_err(ActivityTaskManagerError::ExternalEffect)?;
        if !settings.matches_resolver(&resolver) {
            return Err(ActivityTaskManagerError::ExternalEffect(
                "ATMS configuration Settings reader is not from mContext".to_owned()));
        }
        let mut state = self.lock_state()?;
        if state.configuration_settings.is_some() {
            return Err(ActivityTaskManagerError::ExternalEffect(
                "ATMS configuration Settings reader attached twice".to_owned()));
        }
        state.configuration_settings = Some(settings);
        Ok(())
    }

    /// Original LocalService -> TaskSupervisor -> ActivityMetricsLogger registry identity.
    pub fn launch_observer_registry(&self) -> &ActivityMetricsLaunchObserverRegistry {
        &self.supervisor.metrics_logger.launch_observers
    }

    /// `ActivityTaskManagerInternal.registerActivityStartInterceptor`: the callback object stays
    /// owned by its registering service while ATMS retains the same live object in ID order.
    pub fn register_activity_start_interceptor(
        &self,
        id: i32,
        callback: Arc<dyn ActivityStartInterceptorCallback>,
    ) -> Result<(), ActivityTaskManagerError> {
        let _global_monitor = self.global_lock.monitor.enter();
        let mut callbacks = self.activity_interceptors.lock().map_err(|_| {
            ActivityTaskManagerError::OwnerPoisoned
        })?;
        if callbacks.contains_key(&id) {
            return Err(ActivityTaskManagerError::ExternalEffect(format!(
                "Duplicate id provided: {id}"
            )));
        }
        if !((SYSTEM_FIRST_ORDERED_ID..=SYSTEM_LAST_ORDERED_ID).contains(&id)
            || (MAINLINE_FIRST_ORDERED_ID..=MAINLINE_LAST_ORDERED_ID).contains(&id))
        {
            return Err(ActivityTaskManagerError::ExternalEffect(format!(
                "Provided id {id} is not in range of valid ids for system services [{SYSTEM_FIRST_ORDERED_ID},{SYSTEM_LAST_ORDERED_ID}] nor in range of valid ids for mainline module services [{MAINLINE_FIRST_ORDERED_ID},{MAINLINE_LAST_ORDERED_ID}]"
            )));
        }
        callbacks.insert(id, callback);
        Ok(())
    }

    /// `ActivityTaskManagerInternal.unregisterActivityStartInterceptor` has no automatic
    /// lifetime rollback on a failed service registration elsewhere.
    pub fn unregister_activity_start_interceptor(
        &self,
        id: i32,
    ) -> Result<(), ActivityTaskManagerError> {
        let _global_monitor = self.global_lock.monitor.enter();
        let removed = {
            self.activity_interceptors.lock()
                .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)?
                .remove(&id)
        };
        if removed.is_none() {
            return Err(ActivityTaskManagerError::ExternalEffect(format!(
                "ActivityInterceptorCallback with id ({id}) is not registered"
            )));
        }
        Ok(())
    }

    fn activity_interceptor_at(
        &self,
        index: usize,
    ) -> Result<Option<(i32, Arc<dyn ActivityStartInterceptorCallback>)>, ActivityTaskManagerError> {
        Ok(self.activity_interceptors.lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)?
            .iter().nth(index).map(|(id, callback)| (*id, callback.clone())))
    }

    /// ActivityStartInterceptor's live ordered callback loop for the real Home Starter. The
    /// currently registered PermissionPolicy callback receives the same typed callback view as
    /// external starts; no old TaskHierarchy Activity is invented for this Package result.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn intercept_home_registered_callbacks(&self, info: &ActivityInterceptorInfo)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let mut index = 0;
        while let Some((id, callback)) = self.activity_interceptor_at(index)
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)? {
            if id == MAINLINE_SDK_SANDBOX_ORDER_ID {
                // Intent.isSandboxActivity checks the action first, then the same Context's
                // PackageManager even for an ordinary MAIN/HOME Intent.
                if info.intent.action.as_deref() != Some("android.intent.action.MAIN") {
                    return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "non-MAIN Home SDK sandbox Intent classification is not paired")));
                }
                let manager = self.context.package_manager()
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
                    .ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::NotFound,
                            "Home interceptor Context PackageManager is null")))?;
                let sandbox = manager.sdk_sandbox_package_name()
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
                let is_sandbox = sandbox.as_deref().map_or(false, |sandbox| {
                    info.intent.package_name.as_deref() == Some(sandbox)
                        || info.intent.component.as_ref()
                            .map(native_framework::native_intent::ComponentName::package_name) == Some(sandbox)
                });
                if !is_sandbox {
                    index += 1;
                    continue;
                }
                return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "SDK sandbox Home interceptor callback needs its original ActivityInfo view")));
            }
            if id != 1 {
                return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    format!("Home interceptor callback {id} is not paired with its ActivityInfo"))));
            }
            if callback.on_intercept_activity_launch(info)
                .map_err(|message| native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, message)))?
                .is_some() {
                return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "Home replacement Activity from registered interceptor is not paired")));
            }
            index += 1;
        }
        Ok(())
    }

    /// The Starter first evaluates Task.getTaskInfo's complete snapshot. This
    /// existing callback contract projects only fields actually read by its receiver.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_interceptors_activity_launched(&self, snapshot: &TaskDescriptionInfo,
        info: &ActivityInterceptorInfo) -> Result<(), CallbackFailure> {
        let top_activity_name = snapshot.top_activity_info.as_ref().map(|info|
            info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).class_name.clone());
        let task = ActivityInterceptorTaskInfo {
            task_id: snapshot.task_id, user_id: snapshot.user_id,
            base_intent: snapshot.base_intent.value.clone(), base_activity: snapshot.base_activity.clone(),
            top_activity_name, num_activities: snapshot.num_activities as usize,
            focused: snapshot.is_focused, visible: snapshot.is_visible, running: snapshot.is_running,
        };
        let mut index = 0;
        while let Some((_id, callback)) = self.activity_interceptor_at(index).map_err(CallbackFailure::new)? {
            callback.on_activity_launched(&task, info).map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?;
            index += 1;
        }
        Ok(())
    }

    /// LocalService entry called by AMS after its pre-ready process cleanup.
    pub fn update_top_component_for_factory_test(&self) -> Result<(), ActivityTaskManagerError> {
        let _state = self.lock_state()?;
        if self.factory_test_mode != native_framework::native_factory_test::FACTORY_TEST_LOW_LEVEL {
            return Ok(());
        }
        Err(ActivityTaskManagerError::ExternalEffect(
            "ATMS low-level factory activity resolution and FactoryErrorDialog are unfinished".to_owned(),
        ))
    }

    /// Registers the one live observer list backing ActivityTaskManagerInternal.ScreenObserver.
    pub fn register_screen_observer(
        &self,
        observer: Arc<dyn ActivityTaskManagerScreenObserver>,
    ) -> Result<(), ActivityTaskManagerError> {
        let mut observers = self.screen_observers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        observers.push(observer);
        Ok(())
    }

    /// ActivityTaskManagerInternal.registerTaskStackListener still enters ATMS's original
    /// permission gate before retaining the same listener in TaskChangeNotificationController.
    pub fn register_task_moved_to_front_listener(
        &self, listener: Arc<dyn TaskMovedToFrontListener>,
    ) -> Result<(), ActivityTaskManagerError> {
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity { uid: transaction.calling_uid(), pid: transaction.calling_pid() };
        self.enforce_permission(caller, ActivityTaskPermission::ManageActivityTasks)?;
        self.task_change_notifications.register_task_moved_listener(listener)
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Posts only onScreenAwakeChanged's observer Runnable on this same ATMS mH. The
    /// WMS/Power ingress and the separate process-animation suffix remain unconnected.
    /// Queue-closed false is ignored as in mH.post; observer failure escapes its actual dispatch.
    pub fn on_screen_awake_changed(self: &Arc<Self>, is_awake: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.post_screen_observers(is_awake, false)
    }

    /// Original public ingress, including permission, partial state, same H and all displays.
    #[cfg(target_os = "android")]
    pub fn set_lock_screen_shown(self: &Arc<Self>, showing: bool, aod: bool)
        -> Result<(), CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !am.check_device_power_permission(caller.calling_pid(), caller.calling_uid() as i32)? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Requires permission android.permission.DEVICE_POWER".to_utf16_vec())));
        }
        {
            let _global = self.global_lock.monitor.enter();
            let identity = native_framework::native_binder_process::clear_calling_identity();
            // The original try starts AFTER these two message-admission prefixes.
            // A prefix error does not undo mKeyguardShown or the demotion flag.
            let changed = {
                let mut state = self.lock_state().map_err(CallbackFailure::new)?;
                if state.keyguard_shown == showing { false }
                else { state.keyguard_shown = showing; true }
            };
            if changed {
                let target = am;
                match native_framework::native_handler_runtime::HandlerExecutor::new(&self.task_handler)
                    .execute_fallible(move || target.report_cur_keyguard_usage_event(showing)) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {},
                    Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
            let restore_top = {
                let mut state = self.lock_state().map_err(CallbackFailure::new)?;
                if state.demote_top_app_reasons & 1 == 0 { None }
                else {
                    state.demote_top_app_reasons &= !1;
                    state.top_app.clone()
                }
            };
            if let Some(process) = restore_top { process.schedule_update_oom_adj()?; }
            let result = (|| {
                native_framework::native_trace_client::trace_begin(1 << 5, Some("setLockScreenShown"));
                let root = self.lock_state().map_err(CallbackFailure::new)?
                    .root_window_container.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let count = root.keyguard_display_count();
                for index in (0..count).rev() {
                    let display = root.keyguard_display_at(index)?;
                    self.keyguard_controller.set_keyguard_shown(self, display, showing, aod)?;
                }
                self.maybe_hide_locked_profile_for_keyguard()
            })();
            native_framework::native_trace_client::trace_end(1 << 5);
            native_framework::native_binder_process::restore_calling_identity(identity);
            result?;
        }
        self.post_screen_observers(showing, true)
    }

    /// Original keyguardGoingAway before and after the ATMS/WMS global monitor.
    #[cfg(target_os = "android")]
    pub fn keyguard_going_away(&self, flags: i32) -> Result<(), CallbackFailure> {
        let uid = BinderTransactionContext::capture().calling_uid() as i32;
        if native_framework::native_process_uid::is_isolated_uid(uid) {
            return Err(native_throwable_sdk::security_message(Some(
                &"Isolated process not allowed to call keyguardGoingAway".to_utf16_vec())));
        }
        let _identity = BinderCallingIdentity::clear();
        {
            let _global = self.global_lock.monitor.enter();
            if flags & task_supervisor::KEYGUARD_GOING_AWAY_FLAG_CLEAR_SNAPSHOT != 0 {
                self.activity_client_controller.invalidate_home_task_snapshot(None)?;
            } else {
                let mut state = self.lock_state().map_err(CallbackFailure::new)?;
                if state.keyguard_shown { state.demote_top_app_reasons |= 1; }
            }
            let root = self.lock_state().map_err(CallbackFailure::new)?.root_window_container
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for index in (0..root.keyguard_display_count()).rev() {
                let display = root.keyguard_display_at(index)?;
                self.keyguard_controller.keyguard_going_away(self, display.display_id(), flags)?;
            }
        }
        #[cfg(native_services_image)]
        if let Some(wallpaper) = crate::wallpaper::WallpaperManagerService::get_local_service() {
            wallpaper.on_keyguard_going_away()?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn maybe_hide_locked_profile_for_keyguard(&self) -> Result<(), CallbackFailure> {
        if !self.keyguard_controller.is_keyguard_locked(0) { return Ok(()); }
        let Some(activity) = self.lock_state().map_err(CallbackFailure::new)?
            .last_resumed_activity.clone() else { return Ok(()); };
        let user = self.get_user_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .findUser(activity.user_id_for_resume())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let Some(user) = user else { return Ok(()); };
        if user.userType != "android.os.usertype.profile.MANAGED" { return Ok(()); }
        let am = self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if am.should_confirm_credentials(activity.user_id_for_resume())? {
            let current_user = am.current_user_id();
            self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .start_home_on_default_display_for_keyguard(current_user,
                    "maybeHideLockedProfileActivityLocked")?;
        }
        Ok(())
    }

    /// Original cache initializer shared by ATMS consumers of UserManager.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn get_user_manager(&self) -> Result<Option<binder::Strong<dyn
        native_user_service_aidl::aidl::com::android::server::pm::nativeuser::INativeUser::INativeUser>>, CallbackFailure> {
        if let Some(service) = self.user_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone() { return Ok(Some(service)); }
        let binder = native_framework::native_framework_service_manager::get_service_original("user")?;
        let service = binder.map(<dyn native_user_service_aidl::aidl::com::android::server::pm::
            nativeuser::INativeUser::INativeUser as binder::FromIBinder>::try_from)
            .transpose().map_err(|status| native_framework::native_binder_death::failure::
                status_to_callback_failure(binder::Status::from(status)))?;
        let previous = std::mem::replace(&mut *self.user_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), service.clone());
        drop(previous);
        Ok(service)
    }

    /// Posts only the original observer suffix; setLockScreenShown calls it after lock release.
    pub fn on_keyguard_state_changed(self: &Arc<Self>, is_showing: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.post_screen_observers(is_showing, true)
    }

    fn post_screen_observers(self: &Arc<Self>, value: bool, keyguard: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let owner = Arc::clone(self);
        match native_framework::native_handler_runtime::HandlerExecutor::new(&self.task_handler).execute_fallible(move || {
            // Collections.synchronizedList protects each size/get, not the whole loop or
            // callbacks. Read the live list at dispatch, in reverse; do not clone a snapshot.
            let length = owner.screen_observers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..length).rev() {
                let observer = {
                    let observers = owner.screen_observers.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    observers.get(index).cloned().ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                        ScreenObserverIndexOutOfBounds { index, length: observers.len() }))?
                };
                if keyguard { observer.on_keyguard_state_changed(value)?; }
                else { observer.on_awake_state_changed(value)?; }
            }
            Ok(())
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(native_framework::native_handler_runtime::CallbackFailure::new(error)),
        }
    }

    /// Returns the one TaskChange controller created during this ATMS initialize boundary.
    pub fn task_change_notifications(&self) -> Arc<TaskChangeNotificationController> {
        self.task_change_notifications.clone()
    }

    /// Applies `ActivityTaskManagerInternal.setDeviceOwnerUid` followed by
    /// `setProfileOwnerUids` under ATMS's existing global lock.
    pub fn set_device_and_profile_owner_uids(
        &self,
        device_owner_uid: i32,
        profile_owner_uids: BTreeSet<i32>,
    ) -> Result<(), ActivityTaskManagerError> {
        let mut state = self.lock_state()?;
        state.device_owner_uid = device_owner_uid;
        state.profile_owner_uids = profile_owner_uids;
        Ok(())
    }

    /// Mirrors ATMS's device-owner UID check.
    pub fn is_device_owner(&self, uid: i32) -> Result<bool, ActivityTaskManagerError> {
        Ok(uid >= 0 && self.lock_state()?.device_owner_uid == uid)
    }

    /// Mirrors ATMS's profile-owner UID membership check.
    pub fn is_profile_owner(&self, uid: i32) -> Result<bool, ActivityTaskManagerError> {
        Ok(uid >= 0 && self.lock_state()?.profile_owner_uids.contains(&uid))
    }

    /// Attaches Package's live ActivityInfo resolver once; resolution runs outside mGlobalLock.
    pub fn attach_activity_resolver(
        &self,
        resolver: Arc<dyn ActivityResolver>,
    ) -> Result<(), ActivityTaskManagerError> {
        let mut state = self.lock_state()?;
        if state.resolver.is_some() {
            return Err(ActivityTaskManagerError::ExternalEffect(
                "Activity resolver attached twice".to_owned(),
            ));
        }
        state.resolver = Some(resolver);
        Ok(())
    }

    /// Attaches the combined live Permission/AppOps/background-start policy projection once.
    pub fn attach_activity_start_security(
        &self,
        security: Arc<dyn ActivityStartSecurityPolicy>,
    ) -> Result<(), ActivityTaskManagerError> {
        let mut state = self.lock_state()?;
        if state.start_security.is_some() {
            return Err(ActivityTaskManagerError::ExternalEffect(
                "Activity start security attached twice".to_owned(),
            ));
        }
        state.start_security = Some(security);
        Ok(())
    }

    /// Attaches AMS/process + ActivityThread's live launch-transaction edge once.
    pub fn attach_activity_launch_client(
        &self,
        client: Arc<dyn ActivityLaunchClient>,
    ) -> Result<(), ActivityTaskManagerError> {
        let mut state = self.lock_state()?;
        if state.launch_client.is_some() {
            return Err(ActivityTaskManagerError::ExternalEffect(
                "Activity launch client attached twice".to_owned(),
            ));
        }
        state.launch_client = Some(client);
        Ok(())
    }

    /// Attaches PackageManagerInternal's exact late-created Package projection once.
    pub fn attach_system_ready_package_source(
        &self,
        source: Arc<dyn ActivityTaskManagerPackageSource>,
    ) -> Result<(), ActivityTaskManagerError> {
        self.system_ready
            .attach_package(source)
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Attaches Context/ServiceManager's AssistUtils service lookup projection once.
    pub fn attach_system_ready_assist_source(
        &self,
        source: Arc<dyn ActivityTaskManagerAssistServiceSource>,
    ) -> Result<(), ActivityTaskManagerError> {
        self.system_ready
            .attach_assist(source)
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Attaches SettingsProvider's DeviceConfig projection used by ASM initialization.
    pub fn attach_system_ready_device_config_source(
        &self,
        source: Arc<dyn ActivityTaskManagerDeviceConfigSource>,
    ) -> Result<(), ActivityTaskManagerError> {
        self.system_ready
            .attach_device_config(source)
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Attaches the optional original VrManagerInternal lookup projection once.
    pub fn attach_system_ready_vr_source(
        &self,
        source: Arc<dyn ActivityTaskManagerVrServiceSource>,
    ) -> Result<(), ActivityTaskManagerError> {
        self.system_ready
            .attach_vr(source)
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Synchronous API-34 `ActivityTaskManagerService.onSystemReady`.
    pub fn on_system_ready(&self) -> Result<(), ActivityTaskManagerSystemReadyError> {
        self.system_ready.on_system_ready()
    }

    /// Read-only owner snapshot used by AMS readiness validation and diagnostics.
    pub fn system_ready_snapshot(
        &self,
    ) -> Result<ActivityTaskManagerSystemReadySnapshot, ActivityTaskManagerError> {
        self.system_ready
            .snapshot()
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Real Binder ActivityStarter entry: resolve outside mGlobalLock, then mutate under it with
    /// the inbound identity cleared and restored before the lock is released.
    pub fn start_activity_from_binder(
        &self,
        request: ActivityStartRequest,
    ) -> Result<ActivityStartResult, ActivityTaskManagerError> {
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        };
        self.start_activity(caller, request)
    }

    /// Process-local ActivityStarter entry for system-server owners which already captured caller.
    pub fn start_activity(
        &self,
        caller: CallerIdentity,
        mut request: ActivityStartRequest,
    ) -> Result<ActivityStartResult, ActivityTaskManagerError> {
        if request.reason.is_empty() {
            return Err(ActivityTaskManagerError::InvalidActivityStart(
                "ActivityStarter requires a non-empty reason".to_owned(),
            ));
        }
        let (resolver, security, client) = {
            let state = self.lock_state()?;
            (
                state.resolver.clone().ok_or(
                    ActivityTaskManagerError::LaunchDependencyUnavailable("Package resolver"),
                )?,
                state.start_security.clone().ok_or(
                    ActivityTaskManagerError::LaunchDependencyUnavailable("start security"),
                )?,
                state.launch_client.clone().ok_or(
                    ActivityTaskManagerError::LaunchDependencyUnavailable(
                        "AMS/ActivityThread client",
                    ),
                )?,
            )
        };
        let mut resolved = resolver
            .resolve_activity(caller, &request)
            .map_err(ActivityTaskManagerError::ExternalEffect)?
            .ok_or(ActivityTaskManagerError::ActivityNotResolved)?;
        // ActivityStarter resolves outside mGlobalLock, then enters the monitor and clears
        // Binder identity before executeRequest's security/interception and task mutations.
        let _global_monitor = self.global_lock.monitor.enter();
        let _identity = BinderCallingIdentity::clear();
        if !security
            .check_start_activity(caller, &request, &resolved)
            .map_err(ActivityTaskManagerError::ExternalEffect)?
        {
            return Err(ActivityTaskManagerError::ActivityStartDenied);
        }
        if resolved.user_id != request.user_id {
            return Err(ActivityTaskManagerError::UserMismatch);
        }

        // ActivityStartInterceptor calls every currently registered callback by sorted ID.
        // Read each slot afresh: Java's SparseArray iteration can observe reentrant mutation
        // of the same table while the recursive global monitor remains held.
        let mut interceptor_index = 0;
        while let Some((id, callback)) = self.activity_interceptor_at(interceptor_index)? {
            if id == MAINLINE_SDK_SANDBOX_ORDER_ID {
                return Err(ActivityTaskManagerError::LaunchDependencyUnavailable(
                    "SDK Sandbox Intent classification",
                ));
            }
            let info = ActivityInterceptorInfo {
                caller,
                real_caller: caller,
                user_id: request.user_id,
                intent: request.intent.clone(),
                resolved_type: request.resolved_type.clone(),
                calling_package: Some(request.calling_package.clone()),
                calling_feature_id: request.calling_feature_id.clone(),
                resolved: ActivityInterceptorResolved {
                    package_name: resolved.package_name.clone(),
                    activity_name: resolved.activity_name.clone(),
                    theme_resource: resolved.theme_resource,
                },
                checked_options_present: false,
            };
            if let Some(result) = callback.on_intercept_activity_launch(&info)
                .map_err(ActivityTaskManagerError::ExternalEffect)?
            {
                request.flags = result.intent.flags;
                request.intent = result.intent;
                resolved = match result.activity_resolved {
                    Some(activity) => activity,
                    None => resolver.resolve_activity(caller, &request)
                        .map_err(ActivityTaskManagerError::ExternalEffect)?
                        .ok_or(ActivityTaskManagerError::ActivityNotResolved)?,
                };
                break;
            }
            interceptor_index += 1;
        }

        let mut state = self.lock_state()?;
        let source_task = match request.source_activity {
            Some(token) => Some(state.tasks.activity(token)?.task),
            None => None,
        };
        let mut created_task = false;
        let target_task = if let Some(task) = request.in_task {
            let record = state.tasks.task(task)?;
            if record.user_id != request.user_id {
                return Err(ActivityTaskManagerError::UserMismatch);
            }
            task
        } else if request.flags & FLAG_ACTIVITY_NEW_TASK == 0 {
            match source_task {
                Some(task) => task,
                None => {
                    created_task = true;
                    state.tasks.create_next_task(TaskCreation {
                        task_id: 0,
                        user_id: resolved.user_id,
                        display_id: request.display_id,
                        intent: Some(resolved.intent.clone()),
                        affinity_intent: None,
                        real_activity_package: Some(resolved.package_name.clone()),
                        effective_uid: resolved.uid,
                        effectively_system_app: resolved.effectively_system_app,
                        never_relinquish_identity: !resolved.relinquish_task_identity,
                    })?
                }
            }
        } else if request.flags & FLAG_ACTIVITY_MULTIPLE_TASK == 0 {
            match state.tasks.find_reusable_task(
                resolved.user_id,
                request.display_id,
                &resolved.intent,
            ) {
                Some(task) => task,
                None => {
                    created_task = true;
                    state.tasks.create_next_task(TaskCreation {
                        task_id: 0,
                        user_id: resolved.user_id,
                        display_id: request.display_id,
                        intent: Some(resolved.intent.clone()),
                        affinity_intent: None,
                        real_activity_package: Some(resolved.package_name.clone()),
                        effective_uid: resolved.uid,
                        effectively_system_app: resolved.effectively_system_app,
                        never_relinquish_identity: !resolved.relinquish_task_identity,
                    })?
                }
            }
        } else {
            created_task = true;
            state.tasks.create_next_task(TaskCreation {
                task_id: 0,
                user_id: resolved.user_id,
                display_id: request.display_id,
                intent: Some(resolved.intent.clone()),
                affinity_intent: None,
                real_activity_package: Some(resolved.package_name.clone()),
                effective_uid: resolved.uid,
                effectively_system_app: resolved.effectively_system_app,
                never_relinquish_identity: !resolved.relinquish_task_identity,
            })?
        };

        if request.flags & FLAG_ACTIVITY_SINGLE_TOP != 0 {
            if let Some((token, top)) = state.tasks.top_non_finishing_activity(target_task) {
                if top.intent.component == resolved.intent.component {
                    state.tasks.move_task_root_to_front(target_task)?;
                    return Ok(ActivityStartResult::DeliveredToTop {
                        activity: token,
                        task: target_task,
                    });
                }
            }
        }

        let token = state.tasks.allocate_activity_token();
        state.tasks.attach_activity(
            target_task,
            ActivityCreation {
                token,
                package_name: resolved.package_name.clone(),
                activity_name: resolved.activity_name.clone(),
                uid: resolved.uid,
                user_id: resolved.user_id,
                intent: resolved.intent.clone(),
                lock_task_launch_mode: resolved.lock_task_launch_mode,
                relinquish_task_identity: resolved.relinquish_task_identity,
            },
        )?;
        state
            .tasks
            .update_task_identity_from_activity(target_task, token, None)?;
        Self::recompute_task_auth(&mut state, target_task)?;
        state.tasks.move_task_root_to_front(target_task)?;
        self.auto_start_lock_task_locked(&mut state, token)?;

        let launch = ActivityLaunchTransaction {
            activity: token,
            task: target_task,
            intent: resolved.intent.clone(),
            package_name: resolved.package_name.clone(),
            uid: resolved.uid,
            user_id: resolved.user_id,
            resume: true,
        };
        // Client scheduling is an external Binder edge under mGlobalLock in AOSP. Release only
        // the Rust data borrow, not the recursive Android monitor, before that call.
        drop(state);
        let schedule_result = client.schedule_launch(launch);
        let mut state = self.lock_state()?;
        if let Err(error) = schedule_result {
            let _ = state.tasks.mark_activity_finishing(token);
            let _ = self.clear_locked_task_locked(&mut state, target_task);
            let _ = state.tasks.remove_activity_record(token);
            if created_task && state.tasks.task(target_task)?.children.is_empty() {
                state.tasks.remove_task_record(target_task)?;
            }
            return Err(ActivityTaskManagerError::ExternalEffect(error));
        }
        state.tasks.mark_activity_resumed(token)?;
        let task_info = state.tasks.interceptor_task_info(target_task)?;
        drop(state);
        let launched_info = ActivityInterceptorInfo {
            caller,
            real_caller: caller,
            user_id: request.user_id,
            intent: request.intent,
            resolved_type: request.resolved_type,
            calling_package: Some(request.calling_package),
            calling_feature_id: request.calling_feature_id,
            resolved: ActivityInterceptorResolved {
                package_name: resolved.package_name,
                activity_name: resolved.activity_name,
                theme_resource: resolved.theme_resource,
            },
            checked_options_present: false,
        };
        let mut interceptor_index = 0;
        while let Some((id, callback)) = self.activity_interceptor_at(interceptor_index)? {
            if id == MAINLINE_SDK_SANDBOX_ORDER_ID {
                return Err(ActivityTaskManagerError::LaunchDependencyUnavailable(
                    "SDK Sandbox Intent classification",
                ));
            }
            callback.on_activity_launched(&task_info, &launched_info)
                .map_err(ActivityTaskManagerError::ExternalEffect)?;
            interceptor_index += 1;
        }
        Ok(ActivityStartResult::Started {
            activity: token,
            task: target_task,
        })
    }

    /// Attaches the sole live StatusBar/SystemUI connector before lock-task effects are enabled.
    pub fn attach_system_ui(
        &self,
        endpoint: Arc<dyn SystemUiLockTaskEndpoint>,
    ) -> Result<(), ActivityTaskManagerError> {
        self.asynchronous.attach_system_ui(endpoint)
    }

    /// Attaches DevicePolicy's live LockTask connector before lock-task effects are enabled.
    pub fn attach_device_policy(
        &self,
        endpoint: Arc<dyn DevicePolicyLockTaskEndpoint>,
    ) -> Result<(), ActivityTaskManagerError> {
        self.asynchronous.attach_device_policy(endpoint)
    }

    /// Preflights every dependency touched when a new LockTask session starts.
    pub fn ensure_lock_task_start_ready(&self) -> Result<(), ActivityTaskManagerError> {
        self.asynchronous.ensure_start_ready()
    }

    /// MANAGE_ACTIVITY_TASKS reparent operation over current Task generations.
    pub fn reparent_task_from_binder(
        &self,
        task_id: i32,
        root_task_id: Option<i32>,
        on_top: bool,
    ) -> Result<bool, ActivityTaskManagerError> {
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        };
        self.enforce_permission(caller, ActivityTaskPermission::ManageActivityTasks)?;
        let mut state = self.lock_state()?;
        let _identity = BinderCallingIdentity::clear();
        let Some(child) = state.tasks.current_handle(task_id) else {
            return Ok(false);
        };
        match root_task_id {
            Some(root_task_id) => {
                let Some(parent) = state.tasks.current_handle(root_task_id) else {
                    return Ok(false);
                };
                state.tasks.attach_child_task(parent, child, on_top)?;
            }
            None => state.tasks.detach_child_task(child)?,
        }
        if on_top {
            state.tasks.move_task_root_to_front(child)?;
        }
        Ok(true)
    }

    /// MANAGE_ACTIVITY_TASKS focus operation over the live RootWindowContainer ordering.
    pub fn set_focused_task_from_binder(
        &self,
        task_id: i32,
    ) -> Result<bool, ActivityTaskManagerError> {
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        };
        self.enforce_permission(caller, ActivityTaskPermission::ManageActivityTasks)?;
        let mut state = self.lock_state()?;
        let _identity = BinderCallingIdentity::clear();
        let Some(task) = state.tasks.current_handle(task_id) else {
            return Ok(false);
        };
        if state.tasks.top_non_finishing_activity(task).is_none() {
            return Ok(false);
        }
        state.tasks.move_task_root_to_front(task)?;
        Ok(true)
    }

    /// Whether this exact Task generation is still live.
    pub fn is_task_current(&self, task: TaskHandle) -> Result<bool, ActivityTaskManagerError> {
        Ok(self.lock_state()?.tasks.contains(task))
    }

    /// App-side `Activity.startLockTask`, using the unforgeable Activity token lookup path.
    pub fn start_lock_task_by_activity(
        &self,
        caller: CallerIdentity,
        activity: ActivityToken,
    ) -> Result<StartLockTaskResult, ActivityTaskManagerError> {
        let mut state = self.lock_state()?;
        let task = match state.tasks.activity(activity) {
            Ok(activity) => activity.task,
            Err(ActivityTaskManagerError::UnknownActivity(_)) => {
                return Ok(StartLockTaskResult::NoChange)
            }
            Err(error) => return Err(error),
        };
        if state.tasks.task(task)?.lock_task_auth == LockTaskAuth::DontLock {
            return Ok(StartLockTaskResult::NotAuthorized);
        }
        if !state.tasks.is_focused_top_most(task)? {
            return Err(ActivityTaskManagerError::TaskNotForeground);
        }
        self.start_lock_task_locked(&mut state, task, false, caller.uid, true)
    }

    /// SystemUI/system `startSystemLockTaskMode`, including permission and foreground ordering.
    pub fn start_system_lock_task_mode(
        &self,
        caller: CallerIdentity,
        task: TaskHandle,
    ) -> Result<StartLockTaskResult, ActivityTaskManagerError> {
        self.enforce_permission(caller, ActivityTaskPermission::ManageActivityTasks)?;
        let mut state = self.lock_state()?;
        if !state.tasks.contains(task) {
            return Ok(StartLockTaskResult::NoChange);
        }
        state.tasks.move_task_root_to_front(task)?;
        if !state.tasks.is_focused_top_most(task)? {
            return Err(ActivityTaskManagerError::TaskNotForeground);
        }
        self.start_lock_task_locked(&mut state, task, true, caller.uid, true)
    }

    fn auto_start_lock_task_locked(
        &self,
        state: &mut ActivityTaskManagerState,
        activity: ActivityToken,
    ) -> Result<Option<StartLockTaskResult>, ActivityTaskManagerError> {
        let task = state.tasks.activity(activity)?.task;
        let auth = state.tasks.task(task)?.lock_task_auth;
        let should_start = matches!(
            auth,
            LockTaskAuth::Launchable | LockTaskAuth::LaunchablePrivileged
        ) || (auth == LockTaskAuth::Allowlisted
            && self.asynchronous.mode() == LockTaskModeState::Locked);
        if !should_start {
            return Ok(None);
        }
        self.start_lock_task_locked(state, task, false, 0, true)
            .map(Some)
    }

    /// App-side `Activity.stopLockTask`, preserving mLockTaskUid/effectiveUid checks.
    pub fn stop_lock_task_by_activity(
        &self,
        caller: CallerIdentity,
        activity: ActivityToken,
    ) -> Result<StopLockTaskResult, ActivityTaskManagerError> {
        let mut state = self.lock_state()?;
        if self.asynchronous.mode() == LockTaskModeState::None {
            return Ok(StopLockTaskResult::NoChange);
        }
        let task = match state.tasks.activity(activity) {
            Ok(activity) => activity.task,
            Err(ActivityTaskManagerError::UnknownActivity(_)) => {
                return Ok(StopLockTaskResult::NoChange)
            }
            Err(error) => return Err(error),
        };
        let record = state.tasks.task(task)?;
        let actual = i32::try_from(caller.uid).unwrap_or(i32::MAX);
        if actual != record.lock_task_uid
            && (record.lock_task_uid != 0 || caller.uid != record.effective_uid)
        {
            return Err(ActivityTaskManagerError::InvalidLockTaskUid {
                expected: record.lock_task_uid,
                actual: caller.uid,
                effective: record.effective_uid,
            });
        }
        self.clear_locked_task_locked(&mut state, task)
    }

    /// SystemUI `stopSystemLockTaskMode`; only pinned mode is cleared by this entry point.
    pub fn stop_system_lock_task_mode(
        &self,
        caller: CallerIdentity,
    ) -> Result<StopLockTaskResult, ActivityTaskManagerError> {
        self.enforce_permission(caller, ActivityTaskPermission::ManageActivityTasks)?;
        let mut state = self.lock_state()?;
        match self.asynchronous.mode() {
            LockTaskModeState::None => Ok(StopLockTaskResult::NoChange),
            LockTaskModeState::Pinned => self.clear_all_locked_tasks_locked(&mut state),
            LockTaskModeState::Locked => Ok(StopLockTaskResult::NoChange),
        }
    }

    /// UserController foreground-user path; unlike app stop it clears the entire chain.
    pub fn on_foreground_user_start(
        &self,
        caller: CallerIdentity,
        _reason: &str,
    ) -> Result<StopLockTaskResult, ActivityTaskManagerError> {
        self.enforce_system_caller(caller)?;
        let mut state = self.lock_state()?;
        if state.lock_task.is_empty() {
            return Ok(StopLockTaskResult::NoChange);
        }
        self.clear_all_locked_tasks_locked(&mut state)
    }

    /// DevicePolicy allowlist update with reverse removal and top-task auto-start semantics.
    pub fn update_lock_task_packages(
        &self,
        caller: CallerIdentity,
        user_id: i32,
        packages: Vec<String>,
    ) -> Result<(), ActivityTaskManagerError> {
        if caller.uid != ROOT_UID && caller.uid != SYSTEM_UID {
            self.enforce_permission(caller, ActivityTaskPermission::UpdateLockTaskPackages)?;
        }
        let mut state = self.lock_state()?;
        state.lock_task.replace_allowlist(user_id, packages);
        let mut committed_error = None;
        for task in state.lock_task.ordered_snapshot().into_iter().rev() {
            let was_allowlisted = state
                .tasks
                .task(task)?
                .lock_task_auth
                .is_dpc_allowlisted_form();
            Self::recompute_task_auth(&mut state, task)?;
            let is_allowlisted = state
                .tasks
                .task(task)?
                .lock_task_auth
                .is_dpc_allowlisted_form();
            if self.asynchronous.mode() != LockTaskModeState::Locked
                || state.tasks.task(task)?.user_id != user_id
                || !was_allowlisted
                || is_allowlisted
            {
                continue;
            }
            if let Some(error) = self.remove_locked_task_locked(&mut state, task)? {
                committed_error.get_or_insert(error);
            }
            state.tasks.clear_activities_for_reuse(task)?;
        }

        for task in state.tasks.all_handles() {
            Self::recompute_task_auth(&mut state, task)?;
        }
        if state.lock_task.is_empty() {
            if let Some(task) = state.tasks.top_running_task() {
                if state.tasks.task(task)?.lock_task_auth == LockTaskAuth::Launchable {
                    if let Err(error) =
                        self.start_lock_task_locked(&mut state, task, false, 0, false)
                    {
                        committed_error.get_or_insert(error);
                    }
                }
            }
        }
        match committed_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// DevicePolicy feature update, posting UI/keyguard refresh only for the root task's user.
    pub fn update_lock_task_features(
        &self,
        caller: CallerIdentity,
        user_id: i32,
        features: u32,
    ) -> Result<(), ActivityTaskManagerError> {
        if caller.uid != ROOT_UID && caller.uid != SYSTEM_UID {
            self.enforce_permission(caller, ActivityTaskPermission::UpdateLockTaskPackages)?;
        }
        let mut state = self.lock_state()?;
        if !state.lock_task.update_features(user_id, features) {
            return Ok(());
        }
        let root_matches =
            state
                .lock_task
                .mode_matches_root_user(self.asynchronous.mode(), user_id, |task| {
                    state.tasks.task(task).ok().map(|task| task.user_id)
                });
        if root_matches {
            self.asynchronous.ensure_feature_refresh_ready()?;
            self.asynchronous.send(
                LockTaskEvent::RefreshFeatures { user_id },
                "refreshLockTaskFeatures",
                true,
            )?;
        }
        Ok(())
    }

    /// Real ActivityClientController finish entry; the Activity token is the caller capability.
    pub fn finish_activity_from_binder(
        &self,
        activity: ActivityToken,
        end_task: bool,
    ) -> Result<(), ActivityTaskManagerError> {
        let _transaction = BinderTransactionContext::capture();
        let _global_monitor = self.global_lock.monitor.enter();
        let mut state = self.lock_state()?;
        let _identity = BinderCallingIdentity::clear();
        let client = state.launch_client.clone().ok_or(
            ActivityTaskManagerError::LaunchDependencyUnavailable("AMS/ActivityThread client"),
        )?;
        let task = state.tasks.mark_activity_finishing(activity)?;
        let mut committed_error = None;
        if end_task {
            if let Err(error) = self.clear_locked_task_locked(&mut state, task) {
                committed_error = Some(error);
            }
        }
        // The Task stays current until ActivityThread's destroy completion detaches the final
        // ActivityRecord, matching ActivityRecord DESTROYING semantics.
        let transition = state.tasks.begin_finish_transition(activity)?;
        drop(state);
        let schedule_result = match transition {
            ActivityLifecycleState::Pausing => client.schedule_pause(ActivityPauseTransaction {
                activity,
                finishing: true,
            }),
            ActivityLifecycleState::Destroying => {
                client.schedule_destroy(ActivityDestroyTransaction {
                    activity,
                    finishing: true,
                })
            }
            _ => return Err(ActivityTaskManagerError::InvalidActivityLifecycle(activity)),
        };
        if let Err(error) = schedule_result {
            let mut state = self.lock_state()?;
            state.tasks.force_activity_destroying(activity)?;
            state.tasks.activity_destroyed(activity)?;
            self.finalize_activity_destroyed_locked(&mut state, activity)?;
            committed_error.get_or_insert(ActivityTaskManagerError::ExternalEffect(error));
        }
        match committed_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// ActivityThread callback after the finishing resumed Activity completed pause.
    pub fn activity_paused_from_binder(
        &self,
        activity: ActivityToken,
    ) -> Result<(), ActivityTaskManagerError> {
        let _transaction = BinderTransactionContext::capture();
        let _identity = BinderCallingIdentity::clear();
        let _global_monitor = self.global_lock.monitor.enter();
        let mut state = self.lock_state()?;
        let client = state.launch_client.clone().ok_or(
            ActivityTaskManagerError::LaunchDependencyUnavailable("AMS/ActivityThread client"),
        )?;
        state.tasks.activity_paused(activity)?;
        drop(state);
        if let Err(error) = client.schedule_destroy(ActivityDestroyTransaction {
            activity,
            finishing: true,
        }) {
            let mut state = self.lock_state()?;
            state.tasks.activity_destroyed(activity)?;
            self.finalize_activity_destroyed_locked(&mut state, activity)?;
            return Err(ActivityTaskManagerError::ExternalEffect(error));
        }
        Ok(())
    }

    /// ActivityThread callback which performs the actual ActivityRecord detach/currentness step.
    pub fn activity_destroyed_from_binder(
        &self,
        activity: ActivityToken,
    ) -> Result<(), ActivityTaskManagerError> {
        let _transaction = BinderTransactionContext::capture();
        let _identity = BinderCallingIdentity::clear();
        let mut state = self.lock_state()?;
        state.tasks.activity_destroyed(activity)?;
        self.finalize_activity_destroyed_locked(&mut state, activity)
    }

    fn finalize_activity_destroyed_locked(
        &self,
        state: &mut ActivityTaskManagerState,
        activity: ActivityToken,
    ) -> Result<(), ActivityTaskManagerError> {
        let (task, task_empty) = state.tasks.remove_activity_record(activity)?;
        if task_empty {
            let _ = self.clear_locked_task_locked(state, task)?;
            state.tasks.remove_task_record(task)?;
        }
        Ok(())
    }

    /// `REMOVE_TASKS` Binder path, including every descendant Task and lock reference.
    pub fn remove_task_from_binder(&self, task_id: i32) -> Result<bool, ActivityTaskManagerError> {
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        };
        self.enforce_permission(caller, ActivityTaskPermission::RemoveTasks)?;
        let mut state = self.lock_state()?;
        let _identity = BinderCallingIdentity::clear();
        let Some(task) = state.tasks.current_handle(task_id) else {
            return Ok(false);
        };
        let postorder = state.tasks.subtree_postorder(task)?;
        let mut committed_error = None;
        for handle in &postorder {
            if state.lock_task.contains(*handle) {
                if let Err(error) = self.clear_locked_task_locked(&mut state, *handle) {
                    committed_error.get_or_insert(error);
                }
            }
        }
        for handle in postorder {
            state.tasks.remove_task_record(handle)?;
        }
        match committed_error {
            Some(error) => Err(error),
            None => Ok(true),
        }
    }

    /// Current asynchronous mode value, intentionally distinct from synchronous membership.
    pub fn lock_task_mode_state(&self) -> LockTaskModeState {
        self.asynchronous.mode()
    }

    fn start_lock_task_locked(
        &self,
        state: &mut ActivityTaskManagerState,
        task: TaskHandle,
        system_caller: bool,
        calling_uid: u32,
        and_resume: bool,
    ) -> Result<StartLockTaskResult, ActivityTaskManagerError> {
        let auth = state.tasks.task(task)?.lock_task_auth;
        if auth == LockTaskAuth::DontLock {
            return Ok(StartLockTaskResult::NotAuthorized);
        }

        let mut committed_error = None;
        if !system_caller {
            state
                .tasks
                .set_lock_task_uid(task, i32::try_from(calling_uid).unwrap_or(i32::MAX))?;
            if auth == LockTaskAuth::Pinnable {
                self.asynchronous
                    .show_screen_pinning_request(task.task_id)?;
                return Ok(StartLockTaskResult::PinningRequestShown);
            }
            if self.asynchronous.mode() == LockTaskModeState::Pinned {
                // The existing pinned session must stop before this full session can start.
                self.asynchronous.ensure_stop_ready()?;
                if state.tasks.task_intent_package(task)?.is_some() {
                    self.asynchronous.ensure_start_ready()?;
                }
                if let Err(error) = self.clear_all_locked_tasks_locked(state) {
                    committed_error = Some(error);
                }
            }
        }

        let auth = state.tasks.task(task)?.lock_task_auth;
        if state.lock_task.violation(task, auth.is_allowlisted()) {
            if self.asynchronous.mode() == LockTaskModeState::Pinned {
                self.asynchronous.show_pinning_escape_toast()?;
            }
            return Ok(StartLockTaskResult::NotAuthorized);
        }
        let already_locked = state.lock_task.contains(task);
        if state.lock_task.is_empty() {
            if let Some(package_name) = state.tasks.task_intent_package(task)? {
                self.asynchronous.ensure_start_ready()?;
                let mode = if system_caller {
                    LockTaskModeState::Pinned
                } else {
                    LockTaskModeState::Locked
                };
                if mode == LockTaskModeState::Locked {
                    let user_id = state.tasks.task(task)?.user_id;
                    state.tasks.remove_non_allowlisted_tasks_for_user(user_id)?;
                }
                if let Err(error) = self.asynchronous.send(
                    LockTaskEvent::Start {
                        package_name,
                        user_id: state.tasks.task(task)?.user_id,
                        mode,
                    },
                    "startLockTask",
                    true,
                ) {
                    committed_error.get_or_insert(error);
                }
            }
        }
        state.lock_task.add_if_absent(task);
        if state.tasks.task(task)?.lock_task_uid == -1 {
            let effective_uid = state.tasks.task(task)?.effective_uid;
            state
                .tasks
                .set_lock_task_uid(task, i32::try_from(effective_uid).unwrap_or(i32::MAX))?;
        }
        if and_resume {
            state.tasks.move_task_root_to_front(task)?;
        }
        if let Some(error) = committed_error {
            return Err(error);
        }
        Ok(if already_locked {
            StartLockTaskResult::AlreadyLocked
        } else {
            StartLockTaskResult::Started
        })
    }

    fn clear_all_locked_tasks_locked(
        &self,
        state: &mut ActivityTaskManagerState,
    ) -> Result<StopLockTaskResult, ActivityTaskManagerError> {
        match state.lock_task.root() {
            Some(root) => self.clear_locked_task_locked(state, root),
            None => Ok(StopLockTaskResult::NoChange),
        }
    }

    fn clear_locked_task_locked(
        &self,
        state: &mut ActivityTaskManagerState,
        task: TaskHandle,
    ) -> Result<StopLockTaskResult, ActivityTaskManagerError> {
        if state.lock_task.is_empty() || !state.lock_task.contains(task) {
            return Ok(StopLockTaskResult::NoChange);
        }
        let was_root = state.lock_task.is_root(task);
        let mut committed_error = None;
        if was_root {
            let dependents: Vec<_> = state
                .lock_task
                .ordered_snapshot()
                .into_iter()
                .skip(1)
                .rev()
                .collect();
            for dependent in dependents {
                if let Err(error) = self.clear_locked_task_locked(state, dependent) {
                    committed_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = self.remove_locked_task_locked(state, task)? {
            committed_error.get_or_insert(error);
        }
        let result = if state.lock_task.is_empty() {
            StopLockTaskResult::SessionCleared
        } else {
            state.tasks.clear_activities_for_reuse(task)?;
            StopLockTaskResult::TaskRemoved
        };
        match committed_error {
            Some(error) => Err(error),
            None => Ok(result),
        }
    }

    fn remove_locked_task_locked(
        &self,
        state: &mut ActivityTaskManagerState,
        task: TaskHandle,
    ) -> Result<Option<ActivityTaskManagerError>, ActivityTaskManagerError> {
        let user_id = state.tasks.task(task)?.user_id;
        if state.lock_task.contains(task) && state.lock_task.len() == 1 {
            self.asynchronous.ensure_stop_ready()?;
        }
        if !state.lock_task.remove(task) {
            return Ok(None);
        }
        if state.lock_task.is_empty() {
            return Ok(self
                .asynchronous
                .send(LockTaskEvent::Stop { user_id }, "stopLockTask", true)
                .err());
        }
        Ok(None)
    }

    fn recompute_task_auth(
        state: &mut ActivityTaskManagerState,
        task: TaskHandle,
    ) -> Result<(), ActivityTaskManagerError> {
        let task_record = state.tasks.task(task)?;
        let Some(root_activity) = state.tasks.root_activity(task) else {
            return state.tasks.set_lock_task_auth(task, LockTaskAuth::Pinnable);
        };
        let package_name = task_record
            .real_activity_package
            .as_deref()
            .unwrap_or(&root_activity.package_name);
        let allowlisted = state
            .lock_task
            .is_package_allowlisted(task_record.user_id, package_name);
        let auth = match root_activity.lock_task_launch_mode {
            LockTaskLaunchMode::Default => {
                if allowlisted {
                    LockTaskAuth::Allowlisted
                } else {
                    LockTaskAuth::Pinnable
                }
            }
            LockTaskLaunchMode::Never => LockTaskAuth::DontLock,
            LockTaskLaunchMode::Always => LockTaskAuth::LaunchablePrivileged,
            LockTaskLaunchMode::IfAllowlisted => {
                if allowlisted {
                    LockTaskAuth::Launchable
                } else {
                    LockTaskAuth::Pinnable
                }
            }
        };
        state.tasks.set_lock_task_auth(task, auth)
    }

    #[track_caller]
    fn lock_state(
        &self,
    ) -> Result<ActivityTaskStateGuard<'_>, ActivityTaskManagerError> {
        self.global_lock
            .lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)
    }

    fn enforce_system_caller(
        &self,
        caller: CallerIdentity,
    ) -> Result<(), ActivityTaskManagerError> {
        if caller.uid == ROOT_UID || caller.uid == SYSTEM_UID {
            Ok(())
        } else {
            Err(ActivityTaskManagerError::SystemCallerRequired)
        }
    }

    /// Original static enforceTaskPermission, using the same AMS component-
    /// permission projection and Binder PID/UID, not a caller/self Context check.
    /// Original IActivityTaskManager methods enforce permission before the controller,
    /// including a null listener; neither clears Binder identity nor takes mGlobalLock.
    #[cfg(target_os = "android")]
    pub fn task_stack_listener_registration(&self,
        listener: Option<&native_framework::native_activity_task_manager_framework::task_stack_listener::TaskStackListenerReference>,
        register: bool) -> Result<(), CallbackFailure> {
        self.enforce_task_permission(if register { "registerTaskStackListener()" } else { "unregisterTaskStackListener()" })?;
        self.task_change_notifications.task_stack_listener_registration(listener, register)
    }

    /// Original static enforceTaskPermission, using the same AMS component-
    /// permission projection and Binder PID/UID, not a caller/self Context check.
    #[cfg(target_os = "android")]
    pub fn enforce_task_permission(&self, function: &str) -> Result<(), CallbackFailure> {
        let caller = CallerIdentity {
            pid: native_framework::native_binder_process::calling_pid(),
            uid: native_framework::native_binder_process::calling_uid(),
        };
        let check = |permission| self.permissions.has_permission(caller, permission)
            .map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, format!("NativeBoundary: original AMS permission query: {error}"))));
        if check(ActivityTaskPermission::ManageActivityTasks)? { return Ok(()); }
        let tag = "ActivityTaskManager".to_utf16_vec();
        if check(ActivityTaskPermission::ManageActivityStacks)? {
            native_framework::native_log_output::warning_nullable(
                native_framework::native_log_output::SYSTEM, Some(&tag), Some(
                    &"MANAGE_ACTIVITY_STACKS is deprecated, please use alternative permission: MANAGE_ACTIVITY_TASKS"
                        .to_utf16_vec()))?;
            return Ok(());
        }
        let message = format!("Permission Denial: {function} from pid={}, uid={} requires android.permission.MANAGE_ACTIVITY_TASKS",
            caller.pid, caller.uid).to_utf16_vec();
        native_framework::native_log_output::warning_nullable(
            native_framework::native_log_output::SYSTEM, Some(&tag), Some(&message))?;
        Err(native_throwable_sdk::security_message(Some(&message)))
    }

    fn enforce_permission(
        &self,
        caller: CallerIdentity,
        permission: ActivityTaskPermission,
    ) -> Result<(), ActivityTaskManagerError> {
        if caller.uid == ROOT_UID || caller.uid == SYSTEM_UID {
            return Ok(());
        }
        let granted = self
            .permissions
            .has_permission(caller, permission)
            .map_err(ActivityTaskManagerError::ExternalEffect)?;
        if granted {
            Ok(())
        } else {
            Err(ActivityTaskManagerError::PermissionDenied(
                match permission {
                    ActivityTaskPermission::ManageActivityTasks => "MANAGE_ACTIVITY_TASKS",
                    ActivityTaskPermission::StartTasksFromRecents => "START_TASKS_FROM_RECENTS",
                    ActivityTaskPermission::StatusBarService => "STATUS_BAR_SERVICE",
                    ActivityTaskPermission::ManageActivityStacks => "MANAGE_ACTIVITY_STACKS",
                    ActivityTaskPermission::RemoveTasks => "REMOVE_TASKS",
                    ActivityTaskPermission::UpdateLockTaskPackages => "UPDATE_LOCK_TASK_PACKAGES",
                    ActivityTaskPermission::RealGetTasks => "REAL_GET_TASKS",
                    ActivityTaskPermission::InteractAcrossUsers => "INTERACT_ACROSS_USERS",
                    ActivityTaskPermission::InteractAcrossUsersFull => "INTERACT_ACROSS_USERS_FULL",
                    ActivityTaskPermission::GetTasks => "GET_TASKS",
                    ActivityTaskPermission::ReadFrameBuffer => "READ_FRAME_BUFFER",
                    ActivityTaskPermission::ControlRemoteAppTransitionAnimations =>
                        "CONTROL_REMOTE_APP_TRANSITION_ANIMATIONS",
                },
            ))
        }
    }
}

impl LockedTaskBasePackageSource for ActivityTaskManagerAuthority {
    fn is_base_of_locked_task(&self, package_name: &str) -> Result<bool, String> {
        let state = self.lock_state().map_err(|error| error.to_string())?;
        for task in state.lock_task.ordered() {
            let base_package = state
                .tasks
                .base_package_name(*task)
                .map_err(|error| error.to_string())?;
            if package_name == base_package {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn ensure_locked_task_query_ready(&self) -> Result<(), String> {
        self.lock_state()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "android")]
impl ActivityTaskManagerAuthority {
    /// Original getAnrController's null package gate and ArrayList copy under Global.
    /// The registered ExternalStorageService controller path remains unissued; it is not
    /// inferred absent from this constructor's initial empty list or transcode config.
    pub fn anr_controller(&self, info: Option<&native_framework::native_application_info_client::ApplicationInfoReference>)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::AnrController>>,CallbackFailure> {
        let Some(info)=info else {return Ok(None);};
        let Some(_fields)=info.get().generated_fields() else {return Ok(None);};
        let controllers={
            let _global=self.global_lock.monitor.enter();
            native_core_oj::native_array_list::ArrayList::copy_of(&self.anr_controllers)?
        };
        if controllers.size()>0 {
            controllers.get(0)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // No Native registered-controller issuer is fabricated to replace the actual
            // StorageManagerService transcodeEnabled registration/AnrController object.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ExternalStorageService registered AnrController invocation is not paired")));
        }
        Ok(None)
    }
    /// Same original LocalService field, copied before entering its real caller.
    pub fn activity_manager_internal_for_input(&self)
        -> Result<ActivityManagerInternal,CallbackFailure> {
        self.activity_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}

#[cfg(target_os="android")]
impl ActivityTaskManagerAuthority {
    /// Original Root dumpActivities tail on this Authority's same Supervisor lists.
    pub fn dump_anr_pending_activity_history(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>)->Result<bool,CallbackFailure>{
        self.supervisor.dump_anr_pending_activity_history(writer)
    }
}
