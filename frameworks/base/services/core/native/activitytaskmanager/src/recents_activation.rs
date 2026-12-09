// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ActivityTaskSupervisor's selection and resumption of tasks from Overview.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use crate::native_activity_task_manager::{ActivityInterceptorInfo, ActivityInterceptorResolved, ActivityTaskManagerAuthority,
    ActivityTaskManagerError, ActivityTaskPermission, ActivityTaskRootWindowManager, ActivityTaskStarterRecord,
    ActivityTaskStarterTask, ActivityTaskSupervisor, CallerIdentity, LockTaskModeState};
use native_framework::{native_activity_options::{self, ActivityOptionsReference},
    native_binder_process::{BinderCallingIdentity, BinderTransactionContext},
    native_bundle::Bundle, native_handler_runtime::CallbackFailure, native_intent::ParcelledIntent,
    native_log_output};
use crate::native_safe_activity_options::SafeActivityOptions;
use native_utf16::EncodeUtf16 as _;
use std::{io, sync::{Arc, Mutex}};

const TAG: &str = "ActivityTaskManager";
const START_TASK_TO_FRONT: i32 = 2;
const START_INTENT_NOT_RESOLVED: i32 = -91;
const START_CLASS_NOT_FOUND: i32 = -92;
const START_CANCELED: i32 = -96;
const START_ABORTED: i32 = 102;
const START_LOCK_TASK_VIOLATION: i32 = 101;
const FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY: u32 = 0x0010_0000;
const ACTIVITY_TYPE_UNDEFINED: i32 = 0;
const ACTIVITY_TYPE_HOME: i32 = 2;
const ACTIVITY_TYPE_RECENTS: i32 = 3;
const SYSTEM_UID: u32 = 1000;

/// The original RecentsAnimation background ActivityStarter inputs after user and target selection.
pub struct RecentsPreloadStart {
    /// Resolved ActivityInfo for the current user.
    pub info: native_package_manager_internal_client::ResolvedActivity,
    /// The actual Home/Recents Intent plus NEW_TASK and NO_ANIMATION.
    pub intent: Arc<Mutex<ParcelledIntent>>,
    /// Original RecentTasks component UID, used as the caller even when Launcher is cold.
    pub calling_uid: i32,
    /// Package from the original RecentTasks component.
    pub calling_package: String,
    /// The true source feature of the IApplicationThread, if the caller was present.
    pub calling_feature: Option<String>,
    /// The launch options set by RecentsAnimation before invoking ActivityStarter.
    pub options: ActivityOptionsReference,
}

/// Calling attribution persisted on the same WMS Task.
pub struct HistoryLaunchOrigin {
    /// Original Task.mCallingUid.
    pub uid: i32,
    /// Original Task.mCallingPackage.
    pub package: Option<String>,
    /// Original Task.mCallingFeatureId.
    pub feature: Option<String>,
}

struct HistoryLaunch {
    task: Arc<dyn ActivityTaskStarterTask>,
    task_id: i32,
    user_id: i32,
    origin: HistoryLaunchOrigin,
    base: Arc<Mutex<ParcelledIntent>>,
    intent: ParcelledIntent,
}

enum RecentTaskActivation {
    Resumed(i32),
    Start(HistoryLaunch),
}

pub(super) fn unfinished(description: &'static str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, description))
}

impl ActivityTaskManagerAuthority {
    pub(in crate::native_activity_task_manager) fn preload_recents_activity(&self, intent: &native_framework::native_intent::ParcelledIntent)
        -> Result<(), CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        let guard = self.global_lock.enter_monitor();
        let recent_tasks = self.recent_tasks.state();
        let recents = recent_tasks.recents_component();
        let target = intent.value.component.as_ref();
        let activity_type = if target.is_some() && target == recents.as_ref() {
            ACTIVITY_TYPE_RECENTS
        } else { ACTIVITY_TYPE_HOME };
        let user = self.activity_manager_internal_for_input()?.current_user_id();
        let root = self.current_root_window_container().map_err(ActivityTaskManagerError::into_callback_failure)?;
        if root.preload_recents_activity(target, user, activity_type)? { return Ok(()); }
        let recents = recents.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let calling_uid = recent_tasks.recents_uid().load(std::sync::atomic::Ordering::Relaxed);
        let Some(target) = target else { return Ok(()); };
        if calling_uid < 0 || (activity_type == ACTIVITY_TYPE_HOME
            && (intent.value.action.as_deref() != Some("android.intent.action.MAIN")
                || intent.value.categories.len() != 1
                || !intent.value.categories.contains("android.intent.category.HOME"))) {
            return Err(unfinished("RecentsAnimation cold target must be the configured Recents or actual Home"));
        }
        if intent.has_file_descriptors() || intent.value.data_uri.is_some() || intent.selector.is_some()
            || intent.value.mime_type.is_some() || intent.value.flags & !(0x1000_0000 | 0x0001_0000 | 0x0020_0000) != 0 {
            return Err(unfinished("RecentsAnimation cold preload does not select a data or selector Intent"));
        }
        let mut intent = intent.clone();
        intent.value.flags |= 0x1000_0000 | 0x0001_0000; // NEW_TASK | NO_ANIMATION
        let pid = std::process::id() as i32;
        let Some(info) = crate::native_activity_task_manager::ActivityTaskSupervisor::resolve_intent_for_start(
            &intent.value, None, user, calling_uid, pid)? else {
            native_log_output::warning(native_log_output::SYSTEM, TAG, "Cannot resolve the Recents preload target");
            return Ok(());
        };
        if info.uid.div_euclid(100_000) != user {
            return Err(unfinished("RecentsAnimation preload resolved a different user"));
        }
        let am = self.activity_manager_internal_for_input()?;
        let privileged = am.check_start_any_activity_permission(-1, calling_uid)?;
        if !privileged && info.uid != calling_uid {
            let allowed = if let Some(permission) = info.permission.as_deref() {
                self.context.check_permission(Some(permission), -1, calling_uid)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0
            } else { true };
            if !info.exported || !allowed {
                return Err(native_throwable_sdk::security_message(Some(
                    &"Recents preload target is private or requires a permission".to_utf16_vec())));
            }
            if info.permission.is_some() {
                return Err(unfinished("Recents preload target permission-to-AppOp policy"));
            }
        }
        if !self.intent_firewall.check_start_activity(target, &intent.value, calling_uid, pid, info.uid)? {
            return Ok(());
        }
        let calling_package = recents.package_name().to_owned();
        let permission_policy = self.permission_policy_internal().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let decision = permission_policy.check_start_activity(intent.value.action.as_deref(),
            calling_uid, Some(&calling_package))?;
        if !Self::apply_start_activity_policy(decision, &mut intent, Some(&calling_package))? {
            return Ok(());
        }
        let callback = crate::native_activity_task_manager::ActivityInterceptorInfo {
            caller: CallerIdentity { pid, uid: calling_uid as u32 },
            real_caller: CallerIdentity { pid, uid: SYSTEM_UID }, user_id: user,
            intent: intent.value.clone(), resolved_type: None, calling_package: Some(calling_package.clone()),
            calling_feature_id: None,
            resolved: crate::native_activity_task_manager::ActivityInterceptorResolved { package_name: info.package_name.clone(),
                activity_name: info.class_name.clone(), theme_resource: info.theme_resource_id() },
            checked_options_present: true,
        };
        self.activity_start_controller.intercept_resolved_foreground_start(&info, &callback, self, &am)?;
        let package = self.package_manager_internal_locked().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if package.is_permissions_review_required(&info.package_name, user)? {
            return Err(unfinished("Recents preload requires the original permissions review"));
        }
        self.resolve_home_heavy_weight_switch(&info)?;
        let intent = Arc::new(Mutex::new(intent));
        let metrics = &self.supervisor.metrics_logger;
        let launching = metrics.notify_activity_launching(&guard, intent.clone(), None, calling_uid)
            .map_err(|error| match error {
                native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
                other => CallbackFailure::new(other),
            })?;
        let request = RecentsPreloadStart { info, intent, calling_uid, calling_package,
            calling_feature: None, options: ActivityOptionsReference::make_recents_preload(activity_type) };
        self.defer_window_layout_for_launch()?;
        let started = root.start_recents_preload_in_background(request);
        let continued = self.continue_window_layout_for_launch();
        continued?;
        let activity = started?;
        if let Some(activity) = activity.as_ref() {
            self.supervisor.report_waiting_activity_launched_for_start(activity, 0)?;
            if let Some(task) = activity.task()? {
                if task.is_attached_for_start()? {
                    let info = task.task_info()?;
                    self.notify_interceptors_activity_launched(info.as_ref(), &callback)?;
                }
            }
        }
        let success = activity.is_some();
        metrics.notify_basic_activity_launched(&guard, &launching, if success { 0 } else { 102 },
            success, activity.map(|activity| activity.metrics_record()))?;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn start_activity_from_recents(&self, task_id: i32, bundle: Option<&Bundle>)
        -> Result<i32, CallbackFailure> {
        self.enforce_task_binder_permission(ActivityTaskPermission::StartTasksFromRecents,
            "android.permission.START_TASKS_FROM_RECENTS", "startActivityFromRecents()")?;
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity { pid: transaction.calling_pid(), uid: transaction.calling_uid() };
        let options = bundle.map(|bundle| SafeActivityOptions::from_recents_bundle(bundle, caller.pid, caller.uid))
            .transpose()?;
        let _identity = BinderCallingIdentity::clear();
        let options = options.as_ref().map(|safe| self.check_recents_activity_options(safe))
            .transpose()?;
        let activation = {
            let guard = self.global_lock.enter_monitor();
            let from_recents = self.is_caller_recents(caller.uid as i32).map_err(CallbackFailure::new)?;
            if let Some(options) = options {
                if options.freeze_recent_tasks_reordering()
                    && (from_recents || self.has_recents_launch_permission(caller, ActivityTaskPermission::ManageActivityTasks)?) {
                    self.recent_tasks.set_freeze_task_list_reordering()?;
                }
                let kind = native_activity_options::home_options_from_reference(options).launch_activity_type;
                if matches!(kind, ACTIVITY_TYPE_HOME | ACTIVITY_TYPE_RECENTS) {
                    let message = format!("startActivityFromRecents: Task {task_id} can't be launch in the home/recents root task.");
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())));
                }
            }

            self.defer_window_layout_for_launch()?;
            match self.prepare_recent_task_activation(&guard, task_id, caller, from_recents, options) {
                Ok(RecentTaskActivation::Start(launch)) => launch,
                Ok(RecentTaskActivation::Resumed(result)) =>
                    return self.continue_window_layout_for_launch().map(|()| result),
                Err(failure) => {
                    let _ = self.continue_window_layout_for_launch();
                    return Err(failure);
                }
            }
        };
        // Package resolution and URI grant policy can call back into the activity owners.
        // Keep the layout defer active, while releasing the global monitor before resolution.
        let result = self.start_recent_history(activation, caller, options);
        let _guard = self.global_lock.enter_monitor();
        let continued = self.continue_window_layout_for_launch();
        result.and_then(|result| continued.map(|()| result))
    }

    fn check_recents_activity_options<'a>(&self, safe: &'a SafeActivityOptions)
        -> Result<&'a ActivityOptionsReference, CallbackFailure> {
        let (pid, uid) = safe.original_calling_identity();
        let caller = CallerIdentity { pid, uid };
        let options = safe.original_options();
        if options.disable_starting_window()
            && !self.is_caller_recents(uid as i32).map_err(CallbackFailure::new)?
            && !self.has_recents_launch_permission(caller, ActivityTaskPermission::StartTasksFromRecents)? {
            return Err(recents_option_denied(caller, "launchTaskId=-1"));
        }
        if options.transient_launch()
            && !self.is_caller_recents(uid as i32).map_err(CallbackFailure::new)?
            && !self.has_recents_launch_permission(caller, ActivityTaskPermission::ManageActivityTasks)? {
            let message = format!("Permission Denial: starting transient launch from null, pid={pid}, uid={uid}");
            native_log_output::warning(native_log_output::SYSTEM, "ActivityTaskManager", &message);
            return Err(native_throwable_sdk::security_message(Some(&message.to_utf16_vec())));
        }
        let adapter = options.remote_animation_adapter();
        let remote = options.remote_transition();
        if adapter.is_some() || remote.is_some() {
            if !self.has_recents_launch_permission(caller, ActivityTaskPermission::ControlRemoteAppTransitionAnimations)? {
                let option = if adapter.is_some() { "remoteAnimationAdapter" } else { "remoteTransition" };
                return Err(recents_option_denied(caller, option));
            }
        }
        let from_bubble = options.launched_from_bubble();
        let kind = native_activity_options::home_options_from_reference(options).launch_activity_type;
        if (from_bubble || kind != ACTIVITY_TYPE_UNDEFINED) && uid != SYSTEM_UID
            && !self.has_recents_launch_permission(caller, ActivityTaskPermission::StatusBarService)? {
            if from_bubble {
                return Err(recents_option_denied(caller, "launchedFromBubble=true"));
            }
            // SafeActivityOptions allows the active assistant to request its own type.
            if kind == 4 {
                return Err(unfinished("SafeActivityOptions active assistant package check is pending"));
            }
            let label = match kind {
                1 => "standard".to_owned(),
                ACTIVITY_TYPE_HOME => "home".to_owned(),
                ACTIVITY_TYPE_RECENTS => "recents".to_owned(),
                5 => "dream".to_owned(),
                other => other.to_string(),
            };
            return Err(recents_option_denied(caller, &format!("launchActivityType={label}")));
        }
        if let Some(adapter) = adapter {
            if caller.pid == std::process::id() as i32 {
                native_log_output::warning(native_log_output::SYSTEM, TAG,
                    "Safe activity options constructed after clearing calling id");
            } else {
                adapter.set_calling_pid_uid(caller.pid, caller.uid as i32);
            }
        }
        Ok(options)
    }

    fn has_recents_launch_permission(&self, caller: CallerIdentity, permission: ActivityTaskPermission)
        -> Result<bool, CallbackFailure> {
        self.permissions.has_permission(caller, permission)
            .map_err(|error| CallbackFailure::new(io::Error::other(error)))
    }

    fn prepare_recent_task_activation(&self, guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>,
        task_id: i32, caller: CallerIdentity, from_recents: bool,
        options: Option<&ActivityOptionsReference>) -> Result<RecentTaskActivation, CallbackFailure> {
        let root = self.current_root_window_container()
            .map_err(ActivityTaskManagerError::into_callback_failure)?;
        let supervisor_root = self.supervisor.root_window_container()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(task) = self.attached_or_recent_task(task_id)? else {
            supervisor_root.execute_default_app_transition_for_recents()?;
            let message = format!("startActivityFromRecents: Task {task_id} not found.");
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())));
        };

        root.restore_task_for_recents_launch(&task, options)?;
        if options.and_then(|options| options.launch_root_task()).is_none() {
            supervisor_root.move_home_root_task_to_front_for_recents("startActivityFromRecents")?;
        }
        let user_id = task.recent_task_properties()?.user_id;
        if self.activity_manager_internal_for_input()?.should_confirm_credentials(user_id)? {
            return Err(unfinished("Recent task launch requires the original locked-profile credential interceptor"));
        }
        if task.root_activity_for_recents()?.is_none() {
            let origin = task.origin_for_recents_activation()?;
            let base = task.intent_for_recents_activation()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let intent = {
                let mut base = base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                base.value.flags |= FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY;
                base.clone()
            };
            return Ok(RecentTaskActivation::Start(HistoryLaunch {
                task, task_id, user_id, origin, base, intent,
            }));
        }
        let result = self.resume_recent_task(guard, &root, &task, caller, from_recents, options)?;
        Ok(RecentTaskActivation::Resumed(result))
    }

    fn resume_recent_task(&self, guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>,
        root: &Arc<dyn ActivityTaskRootWindowManager>, task: &Arc<dyn ActivityTaskStarterTask>,
        caller: CallerIdentity, from_recents: bool, options: Option<&ActivityOptionsReference>)
        -> Result<i32, CallbackFailure> {
        let top = task.top_non_finishing_activity()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;

        root.start_power_mode_launch_if_needed(true, &top)?;
        let intent = task.intent_for_recents_activation()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metrics = &self.supervisor.metrics_logger;
        let uid = if from_recents { -1 } else { caller.uid as i32 };
        let launching = metrics.notify_activity_launching(guard, intent, None, uid)
            .map_err(|error| match error {
                native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
                other => CallbackFailure::new(other),
            })?;
        let moved = self.move_recent_task_to_front(task, options);
        let logged = metrics.notify_basic_activity_launched(guard, &launching,
            START_TASK_TO_FRONT, false, Some(Arc::clone(&top).metrics_record()));
        logged?;
        moved?;
        if let Some(top) = task.top_non_finishing_activity()? {
            self.activity_start_controller.post_start_activity_processing_for_last_starter(self, &top)?;
        }
        self.resume_app_switches()?;
        Ok(START_TASK_TO_FRONT)
    }

    fn start_recent_history(&self, mut launch: HistoryLaunch, real_caller: CallerIdentity,
        options: Option<&ActivityOptionsReference>) -> Result<i32, CallbackFailure> {
        const URI_GRANT_ACCESS: u32 = 3;
        let status = |result| {
            if let Some(options) = options { options.abort()?; }
            Ok(if result == START_ABORTED { 0 } else { result })
        };
        if launch.intent.has_file_descriptors() {
            let message = "File descriptors passed in Intent".to_utf16_vec();
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let Some(component) = launch.intent.value.component.clone() else {
            return status(START_INTENT_NOT_RESOLVED);
        };
        if launch.intent.value.flags & URI_GRANT_ACCESS != 0 || launch.intent.selector.is_some() {
            return Err(unfinished("Recent task Intent requires URI grant resolution or a selector"));
        }
        let Some(info) = ActivityTaskSupervisor::resolve_intent_for_start(
            &launch.intent.value, None, launch.user_id, launch.origin.uid, real_caller.pid)?
        else { return status(START_CLASS_NOT_FOUND); };
        if launch.origin.uid < 0 || !self.history_launch_origin_is_current(&launch.origin)? {
            return status(START_CANCELED);
        }

        let guard = self.global_lock.enter_monitor();
        // The resolver ran without the WM monitor. A competing launch can restore this
        // Task, and a removal can retire or replace it before we reenter the owner.
        let Some(current) = self.attached_or_recent_task(launch.task_id)? else {
            return status(START_CANCELED);
        };
        let properties = current.recent_task_properties()?;
        if !Arc::ptr_eq(&current, &launch.task) || !properties.in_recents
            || properties.user_id != launch.user_id || !current.is_attached_for_start()?
            || !current.intent_for_recents_activation()?.as_ref()
                .is_some_and(|base| Arc::ptr_eq(base, &launch.base))
        {
            return status(START_CANCELED);
        }
        let am = self.activity_manager_internal_for_input()?;
        if am.should_confirm_credentials(launch.user_id)? {
            return Err(unfinished("Recent task launch requires the original locked-profile credential interceptor"));
        }
        let root = self.current_root_window_container()
            .map_err(ActivityTaskManagerError::into_callback_failure)?;
        if current.root_activity_for_recents()?.is_some() {
            let from_recents = self.is_caller_recents(real_caller.uid as i32).map_err(CallbackFailure::new)?;
            return self.resume_recent_task(&guard, &root, &current, real_caller, from_recents, options);
        }
        if !self.has_started_user_state_for_resume(launch.user_id)?
            || info.uid.div_euclid(100_000) != launch.user_id
        {
            return status(START_CANCELED);
        }
        let uid = launch.origin.uid;
        if !self.history_launch_allows_background_start(uid, launch.origin.package.as_deref())? {
            return status(START_ABORTED);
        }
        if !am.check_start_any_activity_permission(-1, uid)? && uid != info.uid {
            let allowed = if let Some(permission) = info.permission.as_deref() {
                self.context.check_permission(Some(permission), -1, uid)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0
            } else { true };
            if !info.exported || !allowed {
                let message = format!("Permission Denial: starting {component} from uid={uid}");
                return Err(native_throwable_sdk::security_message(Some(&message.to_utf16_vec())));
            }
            if info.permission.is_some() {
                return Err(unfinished("Recent task launch requires the permission-to-AppOp check"));
            }
        }
        let firewall = self.intent_firewall.check_start_activity(&component, &launch.intent.value,
            uid, -1, info.uid)?;
        let permission = self.permission_policy_internal().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let decision = permission.check_start_activity(launch.intent.value.action.as_deref(),
            uid, launch.origin.package.as_deref())?;
        let permitted = Self::apply_start_activity_policy(decision, &mut launch.intent,
            launch.origin.package.as_deref())?;
        let interceptor = ActivityInterceptorInfo {
            caller: CallerIdentity { pid: -1, uid: uid as u32 },
            real_caller, user_id: launch.user_id, intent: launch.intent.value.clone(),
            resolved_type: None, calling_package: launch.origin.package,
            calling_feature_id: launch.origin.feature,
            resolved: ActivityInterceptorResolved { package_name: info.package_name.clone(),
                activity_name: info.class_name.clone(), theme_resource: info.theme_resource_id() },
            checked_options_present: options.is_some(),
        };
        self.activity_start_controller.intercept_resolved_foreground_start(&info, &interceptor, self, &am)?;
        if !firewall || !permitted { return status(START_ABORTED); }
        let package = self.package_manager_internal_locked().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if package.is_permissions_review_required(&info.package_name, launch.user_id)? {
            return Err(unfinished("Recent task launch requires the original permissions review"));
        }
        self.resolve_home_heavy_weight_switch(&info)?;

        let intent = Arc::new(Mutex::new(launch.intent));
        let record = root.build_app_activity_record(info, intent.clone(), None, None, &interceptor, options)?;
        let area = root.default_launch_task_display_area()?;
        let display_id = area.display_id()?;
        let root_task = Arc::clone(&current).root_task()?;
        if record.activity_type() > 1 || !root.can_launch_record_on_display(
            &record, &interceptor.intent, display_id, Some(&current), false)?
        {
            return status(START_CANCELED);
        }
        if self.lock_task_blocks_existing_task(&current)? {
            return status(START_LOCK_TASK_VIOLATION);
        }

        let metrics = &self.supervisor.metrics_logger;
        let launching = metrics.notify_activity_launching(&guard, intent, None, uid)
            .map_err(|error| match error {
                native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
                other => CallbackFailure::new(other),
            })?;
        let placed = self.place_recent_history(&root, current, root_task, &record, &area, &interceptor, options);
        let logged = metrics.notify_basic_activity_launched(&guard, &launching,
            if placed.is_ok() { 0 } else { START_ABORTED }, placed.is_ok(),
            placed.is_ok().then(|| Arc::clone(&record).metrics_record()));
        placed?;
        logged?;
        Ok(0)
    }

    fn history_launch_origin_is_current(&self, origin: &HistoryLaunchOrigin)
        -> Result<bool, CallbackFailure> {
        if origin.uid == 0 || origin.uid == SYSTEM_UID as i32 { return Ok(true); }
        let Some(package) = origin.package.as_deref() else { return Ok(false); };
        let client = native_framework::native_package_client::NativePackageClient::connect()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // A Task can outlive an uninstall or a UID reassignment. Resolve its
        // recorded package against the current owner before using that UID's grants.
        client.package_uid_zero_flags(package, origin.uid.div_euclid(100_000))
            .map(|uid| uid == origin.uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn history_launch_allows_background_start(&self, uid: i32, calling_package: Option<&str>)
        -> Result<bool, CallbackFailure> {
        const PER_USER_RANGE: i32 = 100_000;
        const NFC_UID: i32 = 1027;
        const PROCESS_STATE_PERSISTENT_UI: i32 = 1;
        if uid == 0 || matches!(uid % PER_USER_RANGE, 1000 | NFC_UID)
            || self.is_home_process_uid(uid)
            || self.is_caller_recents(uid).map_err(CallbackFailure::new)?
            || self.active_uids.get_uid_state(uid) <= PROCESS_STATE_PERSISTENT_UI
        {
            return Ok(true);
        }
        let switches_allowed = self.app_switches_state.load(std::sync::atomic::Ordering::Relaxed) != 0;
        let non_app_visible = self.active_uids.has_non_app_visible_window(uid);
        if non_app_visible || (switches_allowed && self.visible_activity_process_tracker.has_visible_activity(uid)) {
            return Ok(true);
        }
        // BAL checks the persisted calling UID, rather than granting this launch
        // the permissions of the Launcher process that selected the task card.
        let has_permission = self.context.check_permission(Some("android.permission.START_ACTIVITIES_FROM_BACKGROUND"),
            -1, uid).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
        if !has_permission {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                &format!("Background history launch blocked for {calling_package:?}, uid={uid}"));
        }
        Ok(has_permission)
    }

    #[allow(clippy::too_many_arguments)]
    fn place_recent_history(&self, root: &Arc<dyn ActivityTaskRootWindowManager>,
        task: Arc<dyn ActivityTaskStarterTask>, root_task: Arc<dyn ActivityTaskStarterTask>,
        record: &Arc<dyn ActivityTaskStarterRecord>, area: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>,
        request: &ActivityInterceptorInfo, options: Option<&ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        const NO_USER_ACTION: u32 = 0x0004_0000;
        const REASON: &str = "startActivityFromRecents";
        let previous = root.focused_root_task_in_area(area)?;
        let transition = self.get_transition_controller();
        let owned = if transition.is_shell_transitions_enabled() {
            let display = root.display_for_activity_start_transition(area.display_id()?)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            transition.begin_home_start(display)?
        } else { None };
        self.supervisor.set_user_leaving(request.intent.flags & NO_USER_ACTION == 0);
        let result = (|| {
            if transition.is_collecting() {
                transition.collect_transition_participant(Arc::clone(record).transition_participant()?, false)?;
            }
            Arc::clone(&task).set_intent_for_recents_activation(record)?;
            Arc::clone(&task).add_activity(Arc::clone(record))?;
            let grants = self.uri_grants_internal_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            grants.grant_uri_permission_unchecked_from_intent(None, &Arc::clone(record).uri_permission_owner()?)?;
            record.log_start_activity(30005, &task)?;
            task.clear_last_paused_activity()?;
            root.start_power_mode_launch_if_needed(false, record)?;
            if !options.is_some_and(|options| options.avoid_move_to_front()) {
                Arc::clone(&root_task).move_to_front(REASON, Some(&task))?;
            }
            Arc::clone(&root_task).start_home_activity_locked(Arc::clone(record), previous.as_ref(),
                false, true, options)?;
            root.resume_focused_tasks_top_activities(Some(&root_task), Some(record), options, false)?;
            root.update_user_root_task_for_start(request.user_id, &root_task)?;
            self.add_recent_task_for_start(task.clone())?;
            if let Some(owned) = &owned {
                transition.start_collected_home(owned, Some(task.task_info()?))?;
            }
            Ok(())
        })();
        self.supervisor.set_user_leaving(false);
        if let Err(failure) = result {
            let aborted = owned.as_ref().map_or(Ok(()), |owned| transition.abort_collected_transition(owned));
            let finished = record.task().and_then(|task| {
                if task.is_some() { Arc::clone(record).finish_if_possible(REASON, true).map(|_| ()) }
                else { Ok(()) }
            });
            if let Err(cleanup) = aborted.and(finished) {
                native_log_output::warning(native_log_output::SYSTEM, TAG,
                    &format!("Failed to clean up history launch: {cleanup}"));
            }
            return Err(failure);
        }
        self.resume_app_switches()?;
        self.supervisor.report_waiting_activity_launched_for_start(record, 0)?;
        if task.is_attached_for_start()? {
            self.notify_interceptors_activity_launched(task.task_info()?.as_ref(), request)?;
        }
        Ok(())
    }

    fn move_recent_task_to_front(&self, task: &Arc<dyn ActivityTaskStarterTask>,
        options: Option<&ActivityOptionsReference>) -> Result<(), CallbackFailure> {
        if self.lock_task_blocks_existing_task(task)? {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                "moveTaskToFront: Attempt to violate Lock Task Mode");
            return Ok(());
        }
        self.supervisor.set_user_leaving(true);
        let deferred = self.defer_window_layout_for_launch();
        let result = deferred.and_then(|()| {
            let moved = Arc::clone(task).move_to_front_from_recents(options);
            let continued = self.continue_window_layout_for_launch();
            continued?;
            moved
        });
        self.supervisor.set_user_leaving(false);
        result
    }

    /// LockTaskController's existing-task policy, shared with Task.returnsToHomeRootTask.
    pub fn lock_task_blocks_existing_task(&self, task: &Arc<dyn ActivityTaskStarterTask>)
        -> Result<bool, CallbackFailure> {
        let properties = task.recent_task_properties()?;
        let user = properties.user_id;
        let (features, empty) = {
            let state = self.lock_state().map_err(CallbackFailure::new)?;
            (state.lock_task.features_for_user(user), state.lock_task.is_empty())
        };
        if !empty {
            // Reaching this state needs the original identity on the locked Task list.
            // The legacy TaskHandle records cannot stand in for a WMS Task.
            return Err(unfinished("LockTaskController active locked WMS Task identity is pending"));
        }
        if properties.activity_type == ACTIVITY_TYPE_RECENTS && features & (1 << 3) != 0 {
            return Ok(false);
        }
        if features & (1 << 5) != 0 {
            return Err(unfinished("LockTaskController emergency-call Telecom policy is pending"));
        }
        if properties.activity_type == 5 {
            return Ok(false);
        }
        let alert = native_framework::native_cell_broadcast_utils::default_alert_dialog_component(&self.context)?;
        if let Some(alert) = alert {
            if let Some(intent) = task.intent_for_recents_activation()? {
                let intent = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if intent.value.component.as_ref() == Some(&alert) { return Ok(false); }
            }
        }
        let auth = task.lock_task_auth_for_launch()?;
        let blocked = !(auth.is_allowlisted() || self.lock_state().map_err(CallbackFailure::new)?.lock_task.is_empty());
        if blocked && self.lock_task_mode_state() == LockTaskModeState::Pinned {
            self.asynchronous.show_pinning_escape_toast().map_err(CallbackFailure::new)?;
        }
        Ok(blocked)
    }
}

fn recents_option_denied(caller: CallerIdentity, option: &str) -> CallbackFailure {
    let message = format!("Permission Denial: starting (no intent) from null (pid={}, uid={}) with {option}",
        caller.pid, caller.uid);
    native_log_output::warning(native_log_output::SYSTEM, "ActivityTaskManager", &message);
    native_throwable_sdk::security_message(Some(&message.to_utf16_vec()))
}
