// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-specific value and error types for Native ActivityTaskManager.

use native_framework::native_intent::{ComponentName, Intent};
use std::fmt;
use std::sync::Arc;

/// Linux/Android identity captured at the real call boundary before identity clearing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallerIdentity {
    /// Binder calling UID.
    pub uid: u32,
    /// Binder calling PID.
    pub pid: i32,
}

/// Permissions checked by the ATMS entry points in this minimal owner closure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityTaskPermission {
    /// `android.permission.MANAGE_ACTIVITY_TASKS`.
    ManageActivityTasks,
    /// `android.permission.START_TASKS_FROM_RECENTS`.
    StartTasksFromRecents,
    /// `android.permission.STATUS_BAR_SERVICE`.
    StatusBarService,
    /// Original deprecated alternative checked by enforceTaskPermission.
    ManageActivityStacks,
    /// `android.permission.REMOVE_TASKS`.
    RemoveTasks,
    /// `android.permission.UPDATE_LOCK_TASK_PACKAGES`.
    UpdateLockTaskPackages,
    /// Original permission for unrestricted task queries.
    RealGetTasks,
    /// Original cross-user task query permissions.
    InteractAcrossUsers,
    /// The full cross-user permission is also sufficient for getTasks.
    InteractAcrossUsersFull,
    /// Legacy task query permission, only sufficient for a privileged UID.
    GetTasks,
    /// Original permission for the synchronous WMS snapshot buffer returned by ATMS.
    ReadFrameBuffer,
    /// Original permission for supplying a remote AnimationAdapter or RemoteTransition.
    ControlRemoteAppTransitionAnimations,
}

/// Live permission projection. Implementations must query the Permission owner for every call.
pub trait ActivityTaskPermissionSource: Send + Sync + 'static {
    /// Returns whether this exact PID/UID pair holds the requested permission.
    fn has_permission(
        &self,
        caller: CallerIdentity,
        permission: ActivityTaskPermission,
    ) -> Result<bool, String>;
}

/// Generation-qualified identity of one live `Task` object.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TaskHandle {
    /// Android task ID.
    pub task_id: i32,
    /// Owner generation, preventing stale references after task-ID reuse.
    pub generation: u64,
}

/// Stable owner token corresponding to an ActivityRecord token identity.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ActivityToken(pub u64);

/// Android manifest `ActivityInfo.lockTaskLaunchMode` values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LockTaskLaunchMode {
    /// `LOCK_TASK_LAUNCH_MODE_DEFAULT`.
    Default,
    /// `LOCK_TASK_LAUNCH_MODE_NEVER`.
    Never,
    /// `LOCK_TASK_LAUNCH_MODE_ALWAYS`.
    Always,
    /// `LOCK_TASK_LAUNCH_MODE_IF_ALLOWLISTED`.
    IfAllowlisted,
}

/// `Task.mLockTaskAuth`, computed from the live root Activity and DPC allowlist.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LockTaskAuth {
    /// Task cannot enter lock-task mode.
    DontLock,
    /// Task may enter screen pinning after user approval.
    Pinnable,
    /// Manifest launch mode starts the task when allowlisted.
    Launchable,
    /// App may enter full lock-task mode without user approval.
    Allowlisted,
    /// Privileged manifest launch mode always starts full lock-task mode.
    LaunchablePrivileged,
}

impl LockTaskAuth {
    /// AOSP authorization accepted over an already-active lock-task chain.
    pub(in crate::native_activity_task_manager) fn is_allowlisted(self) -> bool {
        matches!(
            self,
            Self::Launchable | Self::Allowlisted | Self::LaunchablePrivileged
        )
    }

    pub(in crate::native_activity_task_manager) fn is_dpc_allowlisted_form(self) -> bool {
        matches!(self, Self::Launchable | Self::Allowlisted)
    }
}

/// Observable lock-task mode, matching `ActivityManager.LOCK_TASK_MODE_*`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum LockTaskModeState {
    /// No active lock-task mode.
    None = 0,
    /// Device-owner lock-task mode.
    Locked = 1,
    /// User-approved screen pinning.
    Pinned = 2,
}

impl LockTaskModeState {
    pub(in crate::native_activity_task_manager) fn from_i32(value: i32) -> Self {
        match value {
            1 => Self::Locked,
            2 => Self::Pinned,
            _ => Self::None,
        }
    }
}

/// Inputs needed to create one real Task record before activities are attached.
#[derive(Clone, Debug)]
pub struct TaskCreation {
    /// Android task ID assigned by ActivityTaskSupervisor.
    pub task_id: i32,
    /// User owning this task.
    pub user_id: i32,
    /// Display containing the root task at creation.
    pub display_id: i32,
    /// Persisted/live task intent.
    pub intent: Option<Intent>,
    /// Affinity fallback used when `intent` is absent.
    pub affinity_intent: Option<Intent>,
    /// Package from `Task.realActivity`, when resolved.
    pub real_activity_package: Option<String>,
    /// UID whose identity the task currently retains.
    pub effective_uid: u32,
    /// Whether the retained identity belongs to an effective system app.
    pub effectively_system_app: bool,
    /// Initial `FLAG_RELINQUISH_TASK_IDENTITY` result.
    pub never_relinquish_identity: bool,
}

/// Binder-facing ActivityStarter request after wire decoding but before Package resolution.
#[derive(Clone, Debug)]
pub struct ActivityStartRequest {
    /// Requested Intent, retained unchanged until the resolver returns its canonical target.
    pub intent: Intent,
    /// MIME type already resolved by the caller, when supplied.
    pub resolved_type: Option<String>,
    /// Package claiming the call; the security owner verifies it against Binder UID.
    pub calling_package: String,
    /// Optional attribution feature within `calling_package`.
    pub calling_feature_id: Option<String>,
    /// Target Android user.
    pub user_id: i32,
    /// Source Activity token for launches which remain in the source Task.
    pub source_activity: Option<ActivityToken>,
    /// Explicit existing Task constraint.
    pub in_task: Option<TaskHandle>,
    /// Preferred display selected by ActivityOptions/display policy.
    pub display_id: i32,
    /// Public Intent activity-launch flags.
    pub flags: u32,
    /// Non-empty server-side launch reason.
    pub reason: String,
}

/// Package owner's resolved ActivityInfo projection consumed by ActivityStarter.
#[derive(Clone, Debug)]
pub struct ResolvedActivity {
    /// Canonical explicit Intent after Package resolution/alias handling.
    pub intent: Intent,
    /// Resolved Activity package.
    pub package_name: String,
    /// `ActivityInfo.name`, which may differ from the Intent's alias component.
    pub activity_name: String,
    /// `ActivityInfo.getThemeResource()` used by PermissionPolicy's no-display check.
    pub theme_resource: u32,
    /// Resolved application UID.
    pub uid: u32,
    /// User derived from the resolved UID.
    pub user_id: i32,
    /// Manifest `lockTaskLaunchMode`, including privileged validation by Package.
    pub lock_task_launch_mode: LockTaskLaunchMode,
    /// Manifest `FLAG_RELINQUISH_TASK_IDENTITY` result.
    pub relinquish_task_identity: bool,
    /// Whether Task identity rules treat the resolved application as a system app.
    pub effectively_system_app: bool,
}

/// Reached `Task.getTaskInfo()` fields consumed by the activity-launch interceptor.
/// Values are computed by ATMS under its original global monitor, never cached by Permission.
#[derive(Clone, Debug)]
pub struct ActivityInterceptorTaskInfo {
    /// Current Task ID.
    pub task_id: i32,
    /// User owning the Task.
    pub user_id: i32,
    /// Filter clone of Task's base Intent with its original public flags restored.
    pub base_intent: Intent,
    /// Component of the bottom-most non-finishing ActivityRecord.
    pub base_activity: Option<ComponentName>,
    /// Current top non-finishing ActivityInfo name.
    pub top_activity_name: Option<String>,
    /// Number of non-finishing ActivityRecords.
    pub num_activities: usize,
    /// Current Task focus result.
    pub focused: bool,
    /// Whether its top Activity is visible in the current Native lifecycle projection.
    pub visible: bool,
    /// Whether a non-finishing top ActivityRecord exists.
    pub running: bool,
}

/// The current ActivityStarter arguments delivered to an original ordered interceptor.
#[derive(Clone, Debug)]
pub struct ActivityInterceptorInfo {
    /// Captured calling UID/PID.
    pub caller: CallerIdentity,
    /// Binder identity captured before ActivityStarter clears it, independently of callingUid.
    pub real_caller: CallerIdentity,
    /// Requested user.
    pub user_id: i32,
    /// Current Intent after any earlier ordered interception.
    pub intent: Intent,
    /// Current resolved MIME type.
    pub resolved_type: Option<String>,
    /// Claimed calling package.
    pub calling_package: Option<String>,
    /// Claimed calling feature ID, if supplied.
    pub calling_feature_id: Option<String>,
    /// Current Package-resolved ActivityInfo projection.
    pub resolved: ActivityInterceptorResolved,
    /// The original checked ActivityOptions edge is not yet available from this Native starter.
    /// `None` is the actual input of the currently wired request surface, not a fabricated
    /// default for future option-bearing callers.
    pub checked_options_present: bool,
}

/// The ActivityInfo fields consumed by the currently registered PermissionPolicy callback.
/// Both the original tx1 surface and Home's live Package Computer supply these same facts;
/// this callback view does not copy the old TaskHierarchy resolution model.
#[derive(Clone, Debug)]
pub struct ActivityInterceptorResolved {
    /// Resolved ActivityInfo.packageName.
    pub package_name: String,
    /// Resolved ActivityInfo.name.
    pub activity_name: String,
    /// ActivityInfo.getThemeResource() after the application fallback.
    pub theme_resource: u32,
}

/// Non-null result of `ActivityInterceptorCallback.onInterceptActivityLaunch`.
#[derive(Clone, Debug)]
pub struct ActivityInterceptResult {
    /// Replacement Intent supplied by the interceptor.
    pub intent: Intent,
    /// Resolved Activity supplied by the interceptor; `None` requests a new Package resolve.
    pub activity_resolved: Option<ResolvedActivity>,
}

/// ATMS retains these callbacks in ordered-ID order under its reentrant global monitor.
pub trait ActivityStartInterceptorCallback: Send + Sync + 'static {
    /// Optionally replaces the Intent and resolution before ActivityStarter creates a record.
    fn on_intercept_activity_launch(
        &self,
        info: &ActivityInterceptorInfo,
    ) -> Result<Option<ActivityInterceptResult>, String>;

    /// Delivers a successful launch with ATMS's current TaskInfo under its global monitor.
    fn on_activity_launched(
        &self,
        task: &ActivityInterceptorTaskInfo,
        info: &ActivityInterceptorInfo,
    ) -> Result<(), String>;
}

/// Package resolution edge used before ActivityStarter enters the ATMS global lock.
pub trait ActivityResolver: Send + Sync + 'static {
    /// Resolves one Activity without holding the ATMS global lock.
    fn resolve_activity(
        &self,
        caller: CallerIdentity,
        request: &ActivityStartRequest,
    ) -> Result<Option<ResolvedActivity>, String>;
}

/// Security decisions whose facts remain owned by Permission/AppOps/Package/AMS.
pub trait ActivityStartSecurityPolicy: Send + Sync + 'static {
    /// Applies caller-package, component permission, AppOps and background-start policy checks.
    fn check_start_activity(
        &self,
        caller: CallerIdentity,
        request: &ActivityStartRequest,
        resolved: &ResolvedActivity,
    ) -> Result<bool, String>;
}

/// Real server-to-application launch transaction, emitted after LockTask auto-start ordering.
#[derive(Clone, Debug)]
pub struct ActivityLaunchTransaction {
    /// Authority-owned ActivityRecord token.
    pub activity: ActivityToken,
    /// Current generation-qualified Task.
    pub task: TaskHandle,
    /// Canonical explicit launch Intent.
    pub intent: Intent,
    /// Resolved package.
    pub package_name: String,
    /// Resolved UID.
    pub uid: u32,
    /// Resolved user.
    pub user_id: i32,
    /// Desired final resumed state.
    pub resume: bool,
}

/// Pause request sent to the live application process while ActivityRecord remains current.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivityPauseTransaction {
    /// Current ActivityRecord token.
    pub activity: ActivityToken,
    /// Whether pause is part of terminal finish.
    pub finishing: bool,
}

/// Destroy request sent after pause or directly for a non-resumed finishing ActivityRecord.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivityDestroyTransaction {
    /// Current ActivityRecord token.
    pub activity: ActivityToken,
    /// Whether the server will detach the record after client completion.
    pub finishing: bool,
}

/// AMS/process + ActivityThread client transaction edge. It must validate process/Binder liveness.
pub trait ActivityLaunchClient: Send + Sync + 'static {
    /// Schedules `LaunchActivityItem` with the requested final lifecycle state.
    fn schedule_launch(&self, transaction: ActivityLaunchTransaction) -> Result<(), String>;
    /// Schedules the finishing pause transaction.
    fn schedule_pause(&self, transaction: ActivityPauseTransaction) -> Result<(), String>;
    /// Schedules the terminal destroy transaction.
    fn schedule_destroy(&self, transaction: ActivityDestroyTransaction) -> Result<(), String>;
}

/// Observable ActivityStarter success result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityStartResult {
    /// A new ActivityRecord was attached and its client launch transaction was accepted.
    Started {
        /// New authority-owned token.
        activity: ActivityToken,
        /// Task containing the Activity.
        task: TaskHandle,
    },
    /// `FLAG_ACTIVITY_SINGLE_TOP` reused the current top ActivityRecord.
    DeliveredToTop {
        /// Existing current Activity token.
        activity: ActivityToken,
        /// Existing current Task.
        task: TaskHandle,
    },
}

/// Inputs needed to attach one live ActivityRecord to a task.
#[derive(Clone, Debug)]
pub struct ActivityCreation {
    /// Stable token allocated by the Activity client-controller boundary.
    pub token: ActivityToken,
    /// Owning package.
    pub package_name: String,
    /// `ActivityInfo.name` retained by ActivityRecord for TaskInfo projections.
    pub activity_name: String,
    /// Activity UID.
    pub uid: u32,
    /// Activity user.
    pub user_id: i32,
    /// Resolved launch intent.
    pub intent: Intent,
    /// Manifest lock-task launch mode.
    pub lock_task_launch_mode: LockTaskLaunchMode,
    /// Whether this activity permits later task-identity relinquishment.
    pub relinquish_task_identity: bool,
}

/// Result of a start request after AOSP authorization and foreground checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartLockTaskResult {
    /// The Activity token or Task generation was no longer live, matching AOSP's silent return.
    NoChange,
    /// Task was synchronously inserted into the ordered lock-task chain.
    Started,
    /// Task was already in the chain; its first-entry order was retained.
    AlreadyLocked,
    /// SystemUI was asked to show the screen-pinning confirmation.
    PinningRequestShown,
    /// `LOCK_TASK_AUTH_DONT_LOCK` caused the request to be ignored.
    NotAuthorized,
}

/// Result of a stop or clear request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StopLockTaskResult {
    /// No matching active mode or locked task existed.
    NoChange,
    /// One task was removed while the session remains active.
    TaskRemoved,
    /// The root/all-task removal synchronously emptied the chain.
    SessionCleared,
}

/// Errors preserve whether a synchronous state transition committed before an async enqueue failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActivityTaskManagerError {
    /// Caller lacks the named permission.
    PermissionDenied(&'static str),
    /// Caller is neither system nor root for an internal system-server edge.
    SystemCallerRequired,
    /// A task ID is currently live and cannot be reused.
    DuplicateTaskId(i32),
    /// An Activity token is currently live and cannot be reused.
    DuplicateActivityToken(ActivityToken),
    /// The generation-qualified Task reference is absent or stale.
    StaleTask(TaskHandle),
    /// Activity token is absent or no longer current.
    UnknownActivity(ActivityToken),
    /// Activity and Task users do not match.
    UserMismatch,
    /// Reparenting would create a Task-container cycle.
    TaskNestingCycle,
    /// App startLockTask targeted a task other than the focused top-most task.
    TaskNotForeground,
    /// stopLockTask caller does not match the UID which started the mode.
    InvalidLockTaskUid {
        /// Expected UID recorded on Task.
        expected: i32,
        /// Actual Binder caller.
        actual: u32,
        /// Task effective UID fallback.
        effective: u32,
    },
    /// Required external owner seam is not attached; no transition was accepted.
    DependencyUnavailable(&'static str),
    /// A reached updateConfiguration effect has no paired original owner implementation.
    ConfigurationEdgeUnpaired(&'static str),
    /// The original AMS LocalService returned its exact Binder exception before mGlobalLock.
    ConfigurationPermission(Arc<binder::Status>),
    /// Original owned callback failure from the same WMS configuration computation.
    ConfigurationOriginal(native_framework::native_handler_runtime::CallbackFailure),
    /// The shared Binder owner rejected the original UpdateLock token allocation.
    UpdateLockConstruction(native_framework::native_handler_runtime::CallbackFailure),
    /// Original shared FactoryTest property initialization failure.
    FactoryTestOriginal(native_framework::native_handler_runtime::CallbackFailure),
    /// An attached owner rejected an effect.
    ExternalEffect(String),
    /// Existing shared Handler rejected an event after the stated membership commit status.
    HandlerUnavailable {
        /// Whether the lock-task membership mutation already committed.
        committed: bool,
        /// Transition whose side effect could not be enqueued.
        transition: &'static str,
    },
    /// Task has an Intent but no resolved component, which is invalid for lock-task entry.
    MissingTaskComponent(TaskHandle),
    /// Package resolution found no Activity for the requested Intent/user.
    ActivityNotResolved,
    /// Permission/AppOps/background-start policy rejected the launch.
    ActivityStartDenied,
    /// ActivityStarter rejected malformed or contradictory launch facts.
    InvalidActivityStart(String),
    /// An ActivityThread lifecycle callback did not match the server-side ActivityRecord state.
    InvalidActivityLifecycle(ActivityToken),
    /// A required launch authority has not been attached yet.
    LaunchDependencyUnavailable(&'static str),
    /// Owner mutex was poisoned by a prior fatal transition.
    OwnerPoisoned,
}

impl fmt::Display for ActivityTaskManagerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PermissionDenied(permission) => {
                write!(formatter, "permission denied: {permission}")
            }
            Self::SystemCallerRequired => formatter.write_str("system or root caller required"),
            Self::DuplicateTaskId(id) => write!(formatter, "task ID {id} is already live"),
            Self::DuplicateActivityToken(token) => {
                write!(formatter, "activity token {} is already live", token.0)
            }
            Self::StaleTask(handle) => write!(
                formatter,
                "task {} generation {} is absent or stale",
                handle.task_id, handle.generation
            ),
            Self::UnknownActivity(token) => {
                write!(formatter, "activity token {} is absent", token.0)
            }
            Self::UserMismatch => formatter.write_str("activity/task user mismatch"),
            Self::TaskNestingCycle => formatter.write_str("task nesting would create a cycle"),
            Self::TaskNotForeground => formatter.write_str("task is not focused and top-most"),
            Self::InvalidLockTaskUid {
                expected,
                actual,
                effective,
            } => write!(
                formatter,
                "invalid lock-task UID: expected {expected}, actual {actual}, effective {effective}"
            ),
            Self::DependencyUnavailable(owner) => {
                write!(formatter, "{owner} owner is not attached")
            }
            Self::ConfigurationEdgeUnpaired(edge) => {
                write!(formatter, "ATMS updateConfiguration edge is not paired: {edge}")
            }
            Self::ConfigurationPermission(status) => write!(formatter, "{status}"),
            Self::ConfigurationOriginal(original) | Self::FactoryTestOriginal(original) => write!(formatter, "{original}"),
            Self::UpdateLockConstruction(status) => write!(formatter, "{status}"),
            Self::ExternalEffect(error) => {
                write!(formatter, "lock-task external effect failed: {error}")
            }
            Self::HandlerUnavailable {
                committed,
                transition,
            } => write!(
                formatter,
                "ActivityTask Handler rejected {transition}; membership committed={committed}"
            ),
            Self::MissingTaskComponent(handle) => {
                write!(
                    formatter,
                    "task {} has an Intent without a component",
                    handle.task_id
                )
            }
            Self::ActivityNotResolved => formatter.write_str("activity intent was not resolved"),
            Self::ActivityStartDenied => formatter.write_str("activity start denied"),
            Self::InvalidActivityStart(message) => formatter.write_str(message),
            Self::InvalidActivityLifecycle(token) => write!(
                formatter,
                "activity token {} reported an invalid lifecycle transition",
                token.0
            ),
            Self::LaunchDependencyUnavailable(owner) => {
                write!(formatter, "{owner} activity-launch owner is not attached")
            }
            Self::OwnerPoisoned => {
                formatter.write_str("ActivityTaskManager global lock is poisoned")
            }
        }
    }
}

impl std::error::Error for ActivityTaskManagerError {}

impl ActivityTaskManagerError {
    /// Returns the original configuration failure to in-process WMS callers. Native owner
    /// diagnostics remain owned errors, never a guessed Android exception or flattened text.
    pub fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        use native_framework::native_handler_runtime::CallbackFailure;
        match self {
            Self::ConfigurationOriginal(failure) | Self::FactoryTestOriginal(failure)
                | Self::UpdateLockConstruction(failure) => failure,
            Self::ConfigurationPermission(status) => {
                match native_framework::native_binder_death::failure::uncaught_exception(&status) {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(Self::ConfigurationPermission(status)),
                }
            }
            native => CallbackFailure::new(native),
        }
    }
}
