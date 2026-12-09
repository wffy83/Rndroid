// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached `startActivityAsUser` caller and target-user checks for original AIDL tx1.
//!
//! These are separate entry steps because Java first constructs `SafeActivityOptions`, then
//! checks package/isolated UID, then checks both SDK-sandbox conditions, and only afterward calls
//! `ActivityStartController.checkTargetUser`. A Binder endpoint must not omit or reorder the
//! intervening gates, or publish this partial preflight as a working ActivityStarter.

use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, CallerIdentity, ROOT_UID, SYSTEM_UID};
use binder::{ExceptionCode, Status};
use native_framework::native_activity_options::Snapshot;
use native_framework::native_intent::ParcelledIntent;

#[cfg(target_os = "android")]
use crate::native_activity_task_manager::{ActivityInterceptorInfo, ActivityInterceptorResolved, ActivityTaskRootWindowManager,
    ActivityTaskStarterRecord, ActivityTaskStarterTask, ActivityTaskSupervisor};
#[cfg(target_os = "android")]
use native_framework::{native_binder_death::failure::status_to_callback_failure,
    native_binder_process::BinderCallingIdentity, native_handler_runtime::CallbackFailure};
#[cfg(target_os = "android")]
use std::sync::{Arc, Mutex};
#[cfg(target_os = "android")]
use crate::native_uri_grants::{GrantClipItem, GrantIntent, NeededUriGrants, ACCESS_MODE_FLAGS,
    FLAG_GRANT_PERSISTABLE_URI_PERMISSION, FLAG_GRANT_PREFIX_URI_PERMISSION};

const PER_USER_RANGE: u32 = 100_000;
const FIRST_APP_ZYGOTE_ISOLATED_APP_ID: u32 = 90_000;
const LAST_APP_ZYGOTE_ISOLATED_APP_ID: u32 = 98_999;
const FIRST_ISOLATED_APP_ID: u32 = 99_000;
const LAST_ISOLATED_APP_ID: u32 = 99_999;
const FIRST_SDK_SANDBOX_APP_ID: u32 = 20_000;
const LAST_SDK_SANDBOX_APP_ID: u32 = 29_999;
const ACTION_START_SANDBOXED_ACTIVITY: &str =
    "android.app.sdksandbox.action.START_SANDBOXED_ACTIVITY";

fn exception(code: ExceptionCode, message: &str) -> Status {
    Status::new_exception_str(code, Some(message))
}

#[cfg(target_os = "android")]
fn activity_start_denied(message: &str) -> CallbackFailure {
    let text: Vec<_> = message.encode_utf16().collect();
    native_throwable_sdk::security_message(Some(&text))
}

#[cfg(target_os = "android")]
fn callback_handler_failure(error: native_framework::native_handler_runtime::HandlerError) -> CallbackFailure {
    match error {
        native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
        other => CallbackFailure::new(other),
    }
}

/// The exact tx1 request remains owned here, including nullable Binder tokens and raw Bundle.
/// The parsed basic options retain the identity captured by SafeActivityOptions.fromBundle.
pub(in crate::native_activity_task_manager) struct PreparedActivityStart {
    pub(in crate::native_activity_task_manager) request: crate::native_activity_task_manager::start_activity_wire::StartActivityWireRequest,
    pub(in crate::native_activity_task_manager) options: Option<CheckedActivityOptions>,
    pub(in crate::native_activity_task_manager) user_id: i32,
}

pub(in crate::native_activity_task_manager) struct CheckedActivityOptions {
    pub(in crate::native_activity_task_manager) original_caller: CallerIdentity,
    pub(in crate::native_activity_task_manager) snapshot: Snapshot,
}

#[cfg(target_os = "android")]
fn grant_request(intent: &ParcelledIntent) -> Result<GrantIntent, CallbackFailure> {
    use native_framework::native_content_runtime::{ContentError, ContentUri};
    let parse = |uri: &str| uri.starts_with("content://").then(|| ContentUri::parse(uri)).transpose()
        .map_err(ContentError::into_callback_failure);
    let data = intent.value.data_uri.as_deref().filter(|_| intent.data_uri_type != 2)
        .map(parse).transpose()?.flatten();
    let mut clip_items = Vec::new();
    if let Some(clip) = &intent.clip_data {
        for item in clip.items() {
            let item = if let Some(uri) = item.uri() {
                if uri.parcel_kind() == 2 || uri.scheme() != Some(&[99, 111, 110, 116, 101, 110, 116]) {
                    GrantClipItem::Neither
                } else {
                    let spelling = String::from_utf16(&uri.spelling()).map_err(CallbackFailure::new)?;
                    parse(&spelling)?.map_or(GrantClipItem::Neither, GrantClipItem::Uri)
                }
            } else if let Some(intent) = item.intent() {
                let nested = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                GrantClipItem::Intent(Box::new(grant_request(&nested)?))
            } else { GrantClipItem::Neither };
            clip_items.push(item);
        }
    }
    Ok(GrantIntent { mode_flags: intent.value.flags, content_user_hint: intent.content_user_hint,
        data, clip_items })
}

impl ActivityTaskManagerAuthority {
    /// Ordinary startActivity request from a foreground launcher Activity into a fullscreen task.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn start_app_activity(&self, caller: CallerIdentity, prepared: PreparedActivityStart)
        -> Result<i32, CallbackFailure> {
        const NEW_TASK: u32 = 0x1000_0000;
        const RESET_TASK_IF_NEEDED: u32 = 0x0020_0000;
        const BROUGHT_TO_FRONT: u32 = 0x0040_0000;
        const NO_USER_ACTION: u32 = 0x0004_0000;
        const LAUNCHED_FROM_HISTORY: u32 = 0x0010_0000;
        const START_INTENT_NOT_RESOLVED: i32 = -91;
        const START_CLASS_NOT_FOUND: i32 = -92;
        let request = prepared.request;
        let mut intent = request.intent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if intent.has_file_descriptors() {
            let message: Vec<_> = "File descriptors passed in Intent".encode_utf16().collect();
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let explicit = intent.value.component.is_some();
        if request.request_code != -1 || request.start_flags != 0
            || intent.selector.is_some()
            || intent.value.flags & !(NEW_TASK | RESET_TASK_IF_NEEDED | BROUGHT_TO_FRONT
                | NO_USER_ACTION | LAUNCHED_FROM_HISTORY | ACCESS_MODE_FLAGS
                | FLAG_GRANT_PERSISTABLE_URI_PERMISSION | FLAG_GRANT_PREFIX_URI_PERMISSION) != 0
            || (intent.value.flags & NEW_TASK != 0
                && (!explicit || request.resolved_type.is_some() || intent.value.data_uri.is_some()
                    || intent.value.action.as_deref() != Some("android.intent.action.MAIN")
                    || !intent.value.categories.contains("android.intent.category.LAUNCHER")))
            || (intent.value.flags & NEW_TASK == 0 && request.result_to.is_none())
        {
            return Err(crate::native_activity_task_manager::recents_activation::unfinished("ActivityStarter request outside ordinary launcher start"));
        }
        let resolved = ActivityTaskSupervisor::resolve_intent_for_start(&intent.value,
            request.resolved_type.as_deref(), prepared.user_id, caller.uid as i32, caller.pid)?;
        let Some(resolved) = resolved else {
            return Ok(if explicit { START_CLASS_NOT_FOUND } else { START_INTENT_NOT_RESOLVED });
        };
        if resolved.uid.div_euclid(100_000) != prepared.user_id {
            return Err(crate::native_activity_task_manager::recents_activation::unfinished("Cross-user activity resolution requires its original user path"));
        }
        let component = intent.value.component.get_or_insert_with(||
            native_framework::native_intent::ComponentName::new(
                resolved.package_name.clone(), resolved.class_name.clone(),
            )).clone();

        let endpoint = request.caller.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let process = self.process_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .process_for_pid(caller.pid);
        let actual = if let Some(process) = process {
            if process.uid() == caller.uid as i32 && process.application_thread().map_err(CallbackFailure::new)?
                .as_ref().is_some_and(|registered| registered == endpoint) { Some(process) } else { None }
        } else { None };
        let process = actual.ok_or_else(|| activity_start_denied("Application thread is not owned by the Binder caller"))?;
        // ActivityStarter.Request resolves grants after Package resolution and before taking
        // the window manager lock. The actual Binder caller supplies the source UID.
        let grants = if intent.value.flags & ACCESS_MODE_FLAGS != 0 {
            let request = grant_request(&intent)?;
            if request.data.is_some() || !request.clip_items.is_empty() {
                self.uri_grants_internal_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .check_grant_from_intent(caller.uid, &resolved.package_name, prepared.user_id, &request)?
            } else { None }
        } else { None };

        let guard = self.global_lock.enter_monitor();
        let source = crate::native_activity_task_manager::activity_record_for_token_locked(request.result_to.as_ref())?
            .ok_or_else(|| activity_start_denied("Activity start source is detached"))?;
        if !source.window_process().as_ref().is_some_and(|owner| Arc::ptr_eq(owner, &process)) {
            return Err(activity_start_denied("Activity start source belongs to a different process"));
        }
        let source = source.starter_record();
        let root = self.current_root_window_container().map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        let area = root.default_launch_task_display_area()?;
        let source_root = source.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.root_task()?;
        let focused = root.focused_root_task_in_area(&area)?;
        let focused_source = focused.as_ref().is_some_and(|task| Arc::ptr_eq(task, &source_root));
        // The current producer starts from a resumed and visible foreground Activity. A background
        // caller must go through the more general BAL exceptions; this path grants none of them.
        if !focused_source || !source.is_resumed() || !source.is_visible_requested_for_metrics()
            || self.is_keyguard_locked_for_launch(area.display_id()?)
            || self.app_switches_state.load(std::sync::atomic::Ordering::Relaxed) == 0
        {
            return Ok(0); // START_ABORTED translates to START_SUCCESS at the external boundary.
        }
        let am = self.activity_manager_internal_for_input()?;
        let uid = caller.uid as i32;
        let privileged = am.check_start_any_activity_permission(caller.pid, uid)?;
        if !privileged && uid != resolved.uid {
            let permitted = if let Some(permission) = resolved.permission.as_deref() {
                self.context.check_permission(Some(permission), caller.pid, uid)
                    .map_err(status_to_callback_failure)? == 0
            } else { true };
            if !resolved.exported || !permitted {
                return Err(activity_start_denied("Activity is not exported to this caller or requires a permission"));
            }
            if resolved.permission.as_deref().is_some() {
                return Err(crate::native_activity_task_manager::recents_activation::unfinished("Permission-to-AppOp activity start policy is unavailable"));
            }
        }
        let _identity = BinderCallingIdentity::clear();
        let firewall = self.intent_firewall.check_start_activity(&component, &intent.value,
            uid, caller.pid, resolved.uid)?;
        let policy = self.permission_policy_internal().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let decision = policy.check_start_activity(intent.value.action.as_deref(), uid,
            request.calling_package.as_deref())?;
        let allowed = Self::apply_start_activity_policy(decision, &mut intent,
            request.calling_package.as_deref())?;
        let callback = ActivityInterceptorInfo {
            caller, real_caller: caller, user_id: prepared.user_id,
            intent: intent.value.clone(), resolved_type: request.resolved_type,
            calling_package: request.calling_package, calling_feature_id: request.calling_feature_id,
            resolved: ActivityInterceptorResolved { package_name: resolved.package_name.clone(),
                activity_name: resolved.class_name.clone(), theme_resource: resolved.theme_resource_id() },
            checked_options_present: prepared.options.is_some(),
        };
        self.activity_start_controller.intercept_resolved_foreground_start(&resolved, &callback, self, &am)?;
        if !firewall || !allowed { return Ok(0); }
        let package = self.package_manager_internal_locked().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if package.is_permissions_review_required(&resolved.package_name, prepared.user_id)? {
            return Err(crate::native_activity_task_manager::recents_activation::unfinished("Activity launch requires the original permissions review"));
        }
        self.resolve_home_heavy_weight_switch(&resolved)?;

        let caller_request = crate::native_activity_task_manager::launch_params::LaunchRequest {
            real_calling_pid: caller.pid, real_calling_uid: uid,
        };
        // A resolved alias uses its ActivityInfo for the real component but retains the base Intent.
        intent.value.flags &= !BROUGHT_TO_FRONT;
        let intent = Arc::new(Mutex::new(intent));
        let metrics = &self.supervisor.metrics_logger;
        let source_metrics = source.clone().metrics_record();
        let launching = metrics.notify_activity_launching(&guard, intent.clone(),
            Some(&source_metrics), uid).map_err(callback_handler_failure)?;
        let options = request.options.as_ref().map(native_framework::native_activity_options::from_launch_bundle).transpose()?;
        let target_uid = resolved.uid;
        let record = root.build_app_activity_record(resolved, intent.clone(), Some(&process),
            Some(&source), &callback, options.as_ref())?;
        // Foreground app launches can restore the original app-switch state. A launch into
        // the Home process cannot cancel Home-button protection for background activities.
        if !self.is_home_process_uid(target_uid) {
            self.resume_app_switches()?;
        }
        let params = self.supervisor.calculate_launch_params(None, Some(&record), options.as_ref(),
            Some(caller_request), crate::native_activity_task_manager::launch_params::Phase::Bounds)?;
        let area = params.preferred_area.as_ref().unwrap_or(&area);
        let display_id = area.display_id()?;
        if display_id != 0 || !matches!(params.windowing_mode, 0 | 1) || record.activity_type() > 1 {
            return Err(crate::native_activity_task_manager::recents_activation::unfinished("External start selects a special activity type or display"));
        }
        // getReusableTask: a standard launch without NEW_TASK from a source Activity starts in
        // the source's Task (computeLaunchingTaskFlags/computeTargetTask), never a reused Task.
        let in_source_task = callback.intent.flags & NEW_TASK == 0;
        let candidate = if in_source_task { None } else { root.find_reusable_task(&record, area)? };
        if !root.can_launch_record_on_display(&record, &callback.intent, display_id,
            candidate.as_ref(), candidate.is_none())? {
            metrics.notify_basic_activity_launched(&guard, &launching, 102, false, None)?;
            return Ok(0);
        }
        let transition = self.get_transition_controller();
        let owned = if candidate.is_none() && transition.is_shell_transitions_enabled() {
            let display = root.display_for_activity_start_transition(display_id)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            transition.begin_home_start(display)?
        } else { None };
        if let Err(failure) = self.defer_window_layout_for_launch() {
            if let Some(owned) = &owned { transition.abort_collected_transition(owned)?; }
            return Err(failure);
        }
        self.supervisor.set_user_leaving(callback.intent.flags & NO_USER_ACTION == 0);
        let launch = (|| {
            if candidate.is_none() && transition.is_collecting() {
                transition.collect_transition_participant(record.clone().transition_participant()?, false)?;
            }
            let (code, started) = if in_source_task {
                self.place_app_activity_in_source_task(&root, &record, &source, focused.as_ref(),
                    &callback, options.as_ref(), grants.as_ref())?
            } else {
                self.place_app_activity(&root, area, &record, candidate,
                    focused.as_ref(), &callback, options.as_ref(), grants.as_ref())?
            };
            if let Some(owned) = &owned {
                if let Some(started) = &started {
                    let task = started.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    transition.start_collected_home(owned, Some(task.task_info()?))?;
                } else { transition.abort_collected_transition(owned)?; }
            }
            Ok((code, started))
        })();
        self.supervisor.set_user_leaving(false);
        let continued = self.continue_window_layout_for_launch();
        if launch.is_err() || continued.is_err() {
            if let Some(owned) = &owned { transition.abort_collected_transition(owned)?; }
        }
        continued?;
        let (result, launched) = launch?;
        if let Some(started) = &launched {
            self.supervisor.report_waiting_activity_launched_for_start(started, result)?;
            if let Some(task) = started.task()? {
                if task.is_attached_for_start()? {
                    let info = task.task_info()?;
                    if result == 2 {
                        self.task_change_notifications().notify_activity_restart_attempt(info.clone(),
                            task.home_task_visible_for_restart()?, false, started.is_visible_for_metrics())?;
                    }
                    self.notify_interceptors_activity_launched(info.as_ref(), &callback)?;
                }
            }
        }
        metrics.notify_basic_activity_launched(&guard, &launching, result,
            result == 0 && launched.is_some(), launched.map(|activity| activity.metrics_record()))?;
        Ok(result)
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    fn place_app_activity(&self, root: &Arc<dyn ActivityTaskRootWindowManager>,
        area: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>,
        record: &Arc<dyn ActivityTaskStarterRecord>, candidate: Option<Arc<dyn ActivityTaskStarterTask>>,
        previous: Option<&Arc<dyn ActivityTaskStarterTask>>, request: &ActivityInterceptorInfo,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        grants: Option<&NeededUriGrants>,
    ) -> Result<(i32, Option<Arc<dyn ActivityTaskStarterRecord>>), CallbackFailure> {
        const START_LOCK_TASK_VIOLATION: i32 = 101;
        let reset = request.intent.flags & 0x0020_0000 != 0;
        if let Some(task) = candidate {
            if self.lock_task_blocks_existing_task(&task)? { return Ok((START_LOCK_TASK_VIOLATION, None)); }
            let same_base = task.intent_for_recents_activation()?.as_ref().is_some_and(|intent|
                intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value
                    .filter_equals(&request.intent));
            if !same_base || !matches!(record.launch_mode()?, 0 | 1) {
                return Err(crate::native_activity_task_manager::recents_activation::unfinished("ActivityStarter task reuse requires new intent or Activity recycling"));
            }
            if reset { root.reset_task_for_app_launch(&task, record)?; }
            let top = task.top_non_finishing_activity()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            root.start_power_mode_launch_if_needed(true, &top)?;
            Arc::clone(&task).move_to_front_from_recents(options)?;
            return Ok((2, Some(top))); // START_TASK_TO_FRONT
        }
        if self.is_new_task_lock_task_mode_violation(record, &request.intent)? {
            return Ok((START_LOCK_TASK_VIOLATION, None));
        }
        let task = root.create_fullscreen_root_task_for_launch(area, record)?;
        let placed = (|| {
            task.collect_existence_change()?;
            Arc::clone(&task).add_activity(Arc::clone(record))?;
            if reset { root.reset_task_for_app_launch(&task, record)?; }
            let uri_grants = self.uri_grants_internal_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            uri_grants.grant_uri_permission_unchecked_from_intent(grants, &Arc::clone(record).uri_permission_owner()?)?;
            Arc::clone(&task).log_create_task(request.user_id)?;
            record.log_start_activity(30005, &task)?;
            task.clear_last_paused_activity()?;
            root.start_power_mode_launch_if_needed(false, record)?;
            Arc::clone(&task).start_home_activity_locked(Arc::clone(record), previous, true, true, options)?;
            root.resume_focused_tasks_top_activities(Some(&task), Some(record), options, false)?;
            root.update_user_root_task_for_start(request.user_id, &task)?;
            self.add_recent_task_for_start(Arc::clone(&task))?;
            Ok(())
        })();
        if let Err(failure) = placed {
            if record.task()?.is_some() {
                Arc::clone(record).finish_if_possible("startActivity", true)?;
            } else {
                root.remove_empty_task_after_start_failure(&task)?;
            }
            return Err(failure);
        }
        Ok((0, Some(Arc::clone(record))))
    }

    /// ActivityStarter.startActivityInner for a standard Activity started without NEW_TASK by an
    /// Activity of the same Task: addOrReparentStartingActivity on the source Task, then the
    /// target root task's startActivityLocked(newTask=false, isTaskSwitch=false) and resume.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    fn place_app_activity_in_source_task(&self, root: &Arc<dyn ActivityTaskRootWindowManager>,
        record: &Arc<dyn ActivityTaskStarterRecord>, source: &Arc<dyn ActivityTaskStarterRecord>,
        previous: Option<&Arc<dyn ActivityTaskStarterTask>>, request: &ActivityInterceptorInfo,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        grants: Option<&NeededUriGrants>,
    ) -> Result<(i32, Option<Arc<dyn ActivityTaskStarterRecord>>), CallbackFailure> {
        const START_LOCK_TASK_VIOLATION: i32 = 101;
        if !matches!(record.launch_mode()?, 0 | 1) {
            return Err(crate::native_activity_task_manager::recents_activation::unfinished("ActivityStarter in-task singleTop/singleTask/singleInstance launch"));
        }
        let task = source.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.lock_task_blocks_existing_task(&task)? { return Ok((START_LOCK_TASK_VIOLATION, None)); }
        let root_task = Arc::clone(&task).root_task()?;
        let placed = (|| {
            Arc::clone(&task).add_activity(Arc::clone(record))?;
            let uri_grants = self.uri_grants_internal_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            uri_grants.grant_uri_permission_unchecked_from_intent(grants, &Arc::clone(record).uri_permission_owner()?)?;
            record.log_start_activity(30005, &task)?;
            root.start_power_mode_launch_if_needed(false, record)?;
            Arc::clone(&root_task).start_home_activity_locked(Arc::clone(record), previous, false, false, options)?;
            root.resume_focused_tasks_top_activities(Some(&root_task), Some(record), options, false)?;
            root.update_user_root_task_for_start(request.user_id, &root_task)?;
            self.add_recent_task_for_start(Arc::clone(&task))?;
            Ok(())
        })();
        if let Err(failure) = placed {
            if record.task()?.is_some() { Arc::clone(record).finish_if_possible("startActivity", true)?; }
            return Err(failure);
        }
        Ok((0, Some(Arc::clone(record))))
    }

    /// Original `startActivity` delegates to `startActivityAsUser` with Binder's calling user.
    /// SafeActivityOptions construction precedes package, isolation, sandbox and target-user
    /// checks. This only prepares ActivityStarter inputs; it does not execute or publish tx1.
    pub(in crate::native_activity_task_manager) fn prepare_start_activity_tx1(
        &self,
        caller: CallerIdentity,
        request: crate::native_activity_task_manager::start_activity_wire::StartActivityWireRequest,
    ) -> binder::Result<PreparedActivityStart> {
        let options = request
            .options
            .as_ref()
            .map(|bundle| -> binder::Result<CheckedActivityOptions> {
                let snapshot = native_framework::native_activity_options::snapshot_from_bundle(bundle)
                    .map_err(|error| {
                        exception(
                            ExceptionCode::UNSUPPORTED_OPERATION,
                            &format!("ActivityOptions.fromBundle value not yet admitted: {error}"),
                        )
                    })?;
                Ok(CheckedActivityOptions {
                    original_caller: caller,
                    snapshot,
                })
            })
            .transpose()?;
        self.check_activity_start_caller_after_options(caller, request.calling_package.as_deref())?;
        self.check_activity_start_sandbox_after_caller(caller, request.intent.as_ref())?;
        let user_id = self
            .activity_start_controller
            .check_target_user_for_tx1(caller, (caller.uid / PER_USER_RANGE) as i32)?;
        Ok(PreparedActivityStart {
            request,
            options,
            user_id,
        })
    }

    /// Runs `assertPackageMatchesCallingUid` and `enforceNotIsolatedCaller` in Java order.
    /// This uses the already-retained ATMS.mPmInternal field; it must not look up a fresh
    /// LocalService or substitute a SystemServer preloaded Package answer at tx1 time.
    pub(in crate::native_activity_task_manager) fn check_activity_start_caller_after_options(
        &self,
        caller: CallerIdentity,
        calling_package: Option<&str>,
    ) -> binder::Result<()> {
        if caller.uid != ROOT_UID && caller.uid != SYSTEM_UID {
            let package_manager = self
                .process_package_cache
                .lock()
                .map_err(|_| {
                    exception(
                        ExceptionCode::ILLEGAL_STATE,
                        "ATMS.mPmInternal lock poisoned",
                    )
                })?
                .pm_internal
                .clone()
                .ok_or_else(|| {
                    exception(ExceptionCode::NULL_POINTER, "ATMS.mPmInternal is null")
                })?;
            let uid = i32::try_from(caller.uid).map_err(|_| {
                exception(
                    ExceptionCode::ILLEGAL_ARGUMENT,
                    "invalid Binder calling UID",
                )
            })?;
            if !package_manager.is_same_app(
                calling_package,
                uid,
                (caller.uid / PER_USER_RANGE) as i32,
            )? {
                let message = format!(
                    "Permission Denial: package={} does not belong to uid={}",
                    calling_package.unwrap_or("null"),
                    caller.uid,
                );
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM,
                    "ActivityTaskManager",
                    &message,
                );
                return Err(exception(ExceptionCode::SECURITY, &message));
            }
        }
        let app_id = caller.uid % PER_USER_RANGE;
        if (FIRST_APP_ZYGOTE_ISOLATED_APP_ID..=LAST_APP_ZYGOTE_ISOLATED_APP_ID).contains(&app_id)
            || (FIRST_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&app_id)
        {
            return Err(exception(
                ExceptionCode::SECURITY,
                "Isolated process not allowed to call startActivityAsUser",
            ));
        }
        Ok(())
    }

    /// Runs both conditional SDK-sandbox checks in their original order. `Intent.isSandboxActivity`
    /// always reads ATMS.mContext's cached ApplicationPackageManager name for a non-null Intent
    /// unless the action is the sandbox action, even when package and component are both null.
    /// The LocalManagerRegistry producer/enforcement methods are not yet attached: a reached
    /// sandbox branch fails explicitly, while an ordinary APP start proceeds without inventing a
    /// sandbox service or moving the PackageManager lookup into SystemServer.
    pub(in crate::native_activity_task_manager) fn check_activity_start_sandbox_after_caller(
        &self,
        caller: CallerIdentity,
        intent: Option<&ParcelledIntent>,
    ) -> binder::Result<()> {
        if let Some(intent) = intent {
            let sandbox_activity =
                if intent.value.action.as_deref() == Some(ACTION_START_SANDBOXED_ACTIVITY) {
                    true
                } else {
                    let manager = self.context.package_manager()?.ok_or_else(|| {
                        exception(
                            ExceptionCode::NULL_POINTER,
                            "ATMS.mContext.getPackageManager() is null",
                        )
                    })?;
                    let sandbox_name = manager.sdk_sandbox_package_name()?;
                    sandbox_name.as_deref().map_or(false, |name| {
                        intent.value.package_name.as_deref() == Some(name)
                            || intent
                                .value
                                .component
                                .as_ref()
                                .map(|component| component.package_name())
                                == Some(name)
                    })
                };
            if sandbox_activity {
                return Err(exception(
                    ExceptionCode::UNSUPPORTED_OPERATION,
                    "SdkSandboxManagerLocal.enforceAllowedToHostSandboxedActivity is unfinished",
                ));
            }
        }
        if (FIRST_SDK_SANDBOX_APP_ID..=LAST_SDK_SANDBOX_APP_ID)
            .contains(&(caller.uid % PER_USER_RANGE))
        {
            return Err(exception(
                ExceptionCode::UNSUPPORTED_OPERATION,
                "SdkSandboxManagerLocal.enforceAllowedToStartActivity is unfinished",
            ));
        }
        Ok(())
    }
}
