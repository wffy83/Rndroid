// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ActivityRecord under the same WMS Task WindowContainer child list.
//!
//! Construction and publication are intentionally separate: the original
//! constructor's Resource, ColorDisplay, DevicePolicy and configuration work
//! must finish before Task adds this child or ActivityClient can use its token.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::display_area::{AreaParent, DisplayAreaObject, DisplayAreaType,
    PendingTransactionLease, TaskDisplayArea, TaskDisplayAreaTask};
use crate::window_manager::constrain_display_apis::ConstrainDisplayApisConfig;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::root_window_container::{RootDisplayChild, RootWindowState};
const STARTING_WINDOW_TYPE_NONE: i32 = 0;
const STARTING_WINDOW_TYPE_SPLASH_SCREEN: i32 = 1;
const STARTING_WINDOW_TYPE_SNAPSHOT: i32 = 2;
use crate::window_manager::task::Task;
use crate::window_manager::task::ActivityWindowStyle;
use crate::window_manager::window_token::WindowTokenState;
use crate::window_manager::letterbox_ui_controller::LetterboxUiController;
use crate::window_manager::activity_record_input_sink::ActivityRecordInputSink;
use crate::window_manager::wms_instance::resources::{CONFIG_DOCKBIGOVERLAYWINDOWS, IC_CORP_BADGE,
    CONFIG_ISCAMERACOMPATCONTROLFORSTRETCHEDISSUESENABLED, CONFIG_CHOOSERACTIVITY};
use crate::window_manager::wms_instance::WindowManagerService;
use crate::window_manager::window_container_sync::{sync_member, ContainerSync};
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::ActivityTaskConfigurationActivity;
use binder::SpIBinder;
use native_device_config_read::DeviceConfigInterface;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskWindowProcessController,
    ActivityTaskStarterRecord, ActivityTaskSyncGroup, ActivityTaskSyncMember};
use native_framework::native_context_impl::NativeContextPackageManager;
use native_framework::native_application_thread_client;
use native_framework::native_protolog_owner;
use crate::display_service::color::{ColorDisplayService, ColorResult,
    ColorTransformController, ColorTransformControllerRef};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use native_framework::native_intent::{ComponentName, Intent, ParcelledIntent};
use native_package_manager_internal_client::ResolvedActivity;
use native_framework::native_window_container_token_client::WindowContainerIdentity;
use native_framework::native_configuration::{Configuration, ConfigurationFieldAccess, ConfigurationReference,
    MergedConfiguration};
use crate::window_manager::root_window_container::configuration_container::{self as configuration_phase,
    ConfigurationContainerMember as ConfigurationMember,
    ConfigurationContainerMemberFields as ConfigurationMemberFields};
use native_framework::native_activity_manager_task_values::TaskDescription;
use native_framework::native_activity_options::ActivityOptionsReference;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use native_framework::native_rect::Rect;
use std::any::Any;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use once_cell::sync::OnceCell;

mod letterbox_configuration;

// AOSP ActivityRecord.sConstrainDisplayApisConfig: one process-static value, initialized
// only when the first actual ActivityRecord constructor reaches its post-affinity slot.
static CONSTRAIN_DISPLAY_APIS_CONFIG: OnceCell<ConstrainDisplayApisConfig> = OnceCell::new();

impl crate::native_activity_task_manager::ActivityTaskTransitionParticipant for ActivityRecord {
    fn transition_identity(&self) -> usize { self as *const Self as usize }
    fn transition_display_id(&self) -> Result<i32, CallbackFailure> {
        self.display_id_for_launch_power()
    }
    fn transition_contains(&self, identity: usize) -> Result<bool, CallbackFailure> {
        crate::window_manager::transition_participants::contains(self, identity)
    }
    fn transient_activity_can_affect_system_ui(&self) -> Result<bool, CallbackFailure> {
        Ok(self.task_for_info().map_err(record_boundary)?
            .is_some_and(|task| task.can_affect_system_ui_flags()))
    }
    fn transition_promotion_parent(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>>, CallbackFailure> {
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(None); };
        let children = task.children_for_ordering()?;
        if children.len() != 1 || Arc::as_ptr(&children[0]).cast::<()>() != self as *const Self as *const () {
            return Ok(None);
        }
        if !self.fills_parent_for_app_transition()? { return Ok(None); }
        Ok(Some(task))
    }
    fn transition_surface_state(&self) -> Result<crate::native_activity_task_manager::TransitionSurfaceState, CallbackFailure> {
        let position = self.with_container_for_removal(crate::window_manager::transition_participants::position)?;
        let mut state = crate::window_manager::transition_participants::surface_state(self, position, self.is_visible_requested())?;
        if self.shows_wallpaper_for_transition()? { state.flags |= 1; }
        if !self.fills_parent_for_app_transition()? { state.flags |= 1 << 2; }
        Ok(state)
    }
    fn transition_sync_member(&self) -> Result<Option<Arc<dyn ActivityTaskSyncMember>>, CallbackFailure> {
        self.retained_sync_member().map(Some)
    }
    fn fixed_rotation_animation_surface(&self, transaction: &mut Transaction)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        let activity = self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::window_manager::window_token::WindowTokenReference::Activity(activity).get_or_create_fixed_rotation_leash(transaction)
    }
    fn fixed_rotation_animation_layout(&self) -> Result<Option<(i32, Rect)>, CallbackFailure> {
        let Some(parent) = self.parent_for_ordering() else { return Ok(None); };
        let config = parent.configuration_source_for_tree(ConfigurationMember::Full)?;
        configuration_phase::read_configuration(&config,
            |fields| Some((fields.window.rotation, fields.window.bounds)))
    }
    fn finish_fixed_rotation_after_transition(&self) -> Result<(), CallbackFailure> {
        let Some(display) = self.display_for_record_nullable()? else { return Ok(()); };
        let activity = self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.finish_fixed_rotation_transition_for_activity(&activity)
    }
    fn commit_transition_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        if self.is_visible_requested() == visible && self.is_visible() != visible {
            let record = self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            record.commit_visibility_for_removal(visible, false, true)?;
        }
        Ok(())
    }
    fn validate_transition_visibility(&self) -> Result<(), CallbackFailure> {
        if !self.is_visible_requested() && self.is_visible() {
            native_framework::native_log_output::error_record(
                native_framework::native_log_output::SYSTEM, "TransitionController",
                &format!("Uncommitted visibility change: {}", self.diagnostic_string()?));
            let record = self.color_controller.record.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            record.commit_visibility_for_removal(false, false, false)?;
        }
        Ok(())
    }
    fn finish_transient_launch(&self) -> Result<bool, CallbackFailure> {
        if !self.is_visible() { return Ok(false); }
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entering_animation = true;
        let display = self.display_for_record_nullable()?;
        let focused_task = display.and_then(|display| display.focused_activity_for_record())
            .map(|activity| activity.task_for_info().map_err(record_boundary)).transpose()?.flatten();
        let focused = focused_task.as_ref().is_some_and(|focused| Arc::ptr_eq(focused, &task)
            || matches!(focused.parent_for_ordering(), Some(AreaParent::Task(parent))
                if parent.upgrade().is_some_and(|parent| Arc::ptr_eq(&parent, &task))));
        if !focused && self.is_top_running_activity()? {
            let record = self.color_controller.record.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?
                .set_last_resumed_activity_unchecked(record, "transitionFinished")?;
        }
        Ok(true)
    }
    fn committed_visibility_after_earlier_transition(&self) -> Result<Option<bool>, CallbackFailure> {
        Ok(Some(self.is_visible()))
    }
    fn legacy_transition_finish_token(&self) -> Option<&SpIBinder> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.visible_requested || state.lifecycle != Some(ActivityRecordLifecycle::Initializing))
            .then_some(&self.token)
    }
    fn finish_transition_input_sink(&self, transaction: &mut Option<Transaction>) -> Result<(), CallbackFailure> {
        if !self.is_visible() || self.parent_for_ordering().is_none() { return Ok(()); }
        let sink = self.input_sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        sink.apply_changes_to_surface_if_changed(transaction.get_or_insert_with(Transaction::new))
    }
    fn record_closing_task_snapshot(&self, sent_at_ns: Option<i64>) -> Result<(), CallbackFailure> {
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(()); };
        if task.visible_requested().map_err(record_boundary)? { return Ok(()); }
        let snapshots = self.service_for_finish()?.snapshot_controller_for_activity()?;
        if sent_at_ns.is_some_and(|sent| snapshots.task.snapshot_capture_time(task.task_id()) >= sent) {
            return Ok(());
        }
        snapshots.task.record_snapshot(&task, false)?;
        Ok(())
    }
    fn commit_transition_start(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(()); };
        if self.is_visible_requested() {
            crate::native_activity_task_manager::ActivityTaskTransitionParticipant::commit_transition_visibility(self, true)?;
            let mut committed = false;
            for child in self.animation_children()?.into_iter().rev() {
                let window = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                committed |= window.retained_window_reference().commit_finish_drawing_for_transition(transaction)?;
            }
            if committed { self.request_update_wallpaper_for_visibility()?; }
        }
        task.set_defer_task_appear_for_drawn(false)
    }
    fn commit_hidden_after_screen_off(&self) -> Result<bool, CallbackFailure> {
        if self.is_visible_requested() { return Ok(false); }
        let Some(display) = self.display_for_record_nullable()? else { return Ok(true); };
        Ok(display.display_info_for_policy().map_err(record_boundary)?.state == 1)
    }
    fn is_activity_for_transition_show(&self) -> bool { true }
}

impl ContainerSync for ActivityRecord {
    fn with_sync_container<T>(&self,
        body: impl FnOnce(&mut crate::window_manager::display_area::WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        self.with_container_for_removal(body)
    }
    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }
    fn sync_parent(&self) -> Option<AreaParent> { self.parent_for_ordering() }
    fn retained_sync_member(&self) -> Result<Arc<dyn ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}

impl ActivityTaskSyncMember for ActivityRecord {
    fn sync_identity(&self) -> *const () { (self as *const Self).cast() }
    fn sync_identity_hash(&self) -> i32 { self.original_identity_hash_code_for_policy() }
    fn sync_object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(self.diagnostic_string()?.encode_utf16().collect())
    }
    fn is_sync_window_state(&self) -> bool { false }
    fn is_sync_visible_requested(&self) -> Result<bool, CallbackFailure> {
        Ok(self.is_visible_requested())
    }
    fn sync_fills_parent(&self) -> Result<bool, CallbackFailure> {
        self.fills_parent_for_app_transition()
    }
    fn own_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        self.container_own_group()
    }
    fn inherited_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        self.container_get_group()
    }
    fn set_sync_group(&self, group: Arc<dyn ActivityTaskSyncGroup>, replace: bool)
        -> Result<(), CallbackFailure> {
        self.set_container_group(group, replace)
    }
    fn prepare_sync(&self) -> Result<bool, CallbackFailure> { self.prepare_container_sync() }
    fn is_sync_finished(&self, group: &dyn ActivityTaskSyncGroup) -> Result<bool, CallbackFailure> {
        if !self.container_sync_finished(group)? { return Ok(false); }
        let display = self.with_container_for_removal(|container| container.display_content())?
            .map_err(record_boundary)?;
        if let Some(display) = &display {
            if display.activity_visibility_unknown(self)? { return Ok(false); }
        }
        if !self.is_visible_requested() { return Ok(true); }
        if self.is_relaunching_for_window() || self.parent_for_ordering().is_none() {
            return Ok(false);
        }
        let Some(display) = display else { return Ok(false); };
        if !display.is_attached()? { return Ok(false); }
        for child in self.sync_children()?.into_iter().rev() {
            if sync_member(child)?.is_sync_visible_requested()? { return Ok(true); }
        }
        Ok(false)
    }
    fn finish_sync(&self, transaction: &mut Transaction, group: &dyn ActivityTaskSyncGroup, cancel: bool)
        -> Result<(), CallbackFailure> {
        self.finish_container_sync(transaction, group, cancel)
    }
    fn wait_for_sync_commit(&self, awaiting: &mut Vec<Arc<dyn ActivityTaskSyncMember>>)
        -> Result<(), CallbackFailure> {
        self.wait_for_container_commit(awaiting)?;
        let data = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(data) = data {
            data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wait_for_sync_transaction_commit = true;
        }
        Ok(())
    }
    fn on_sync_committed(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.finish_container_commit(transaction)?;
        let data = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(data) = data {
            let mut data = data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            data.wait_for_sync_transaction_commit = false;
            if data.remove_after_transaction {
                data.remove_after_transaction = false;
                let prepare = data.prepare_remove_animation;
                drop(data);
                return self.remove_starting_window_animation(prepare);
            }
        }
        Ok(())
    }
}

// Existing String-only hierarchy diagnostics remain opaque; new SDK Throwable
// failures never pass through this legacy diagnostic adapter.
/// Starting-window ProtoLog calls whose arguments include the StartingData or
/// StartingSurface Object diagnostic, which is not paired (see dump).
fn starting_object_diagnostic(_hash: i32) -> Result<(), CallbackFailure> {
    if native_protolog_owner::wm_debug_starting_window_enabled() {
        return Err(record_boundary("ActivityRecord actual StartingData Object diagnostic is not paired"));
    }
    Ok(())
}

fn record_boundary(error: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error.into()))
}

// Preserve the Resources owner's captured Throwable at this ActivityRecord
// boundary. Legacy diagnostics remain opaque Native failures.
fn resource_read_failure(mut error: native_framework::native_system_resources_client::ResourceReadError)
    -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

// Original catch(Exception): Other and unavailable readout are not positive class
// facts. The checked remote Binder fact is obtained from Status before conversion.
pub(in crate::window_manager) fn has_original_exception_fact(failure: &CallbackFailure) -> bool {
    let Some(readout) = native_throwable_sdk::borrowed_readout(failure) else { return false; };
    let facts = readout.operations;
    !facts.java_error && !facts.thread_death && (facts.runtime_exception
        || facts.unknown_host || facts.dead_system
        || matches!(native_throwable_sdk::catch_membership(failure),
            Some(native_throwable_sdk::CatchMembership::Security
                | native_throwable_sdk::CatchMembership::IllegalArgument
                | native_throwable_sdk::CatchMembership::MissingResource
                | native_throwable_sdk::CatchMembership::NullPointer)))
}

#[derive(Clone, Copy)]
enum ActivityTimeoutKind {
    Destroy,
    Stop,
    Pause,
    LaunchTick,
}

// Each original Runnable roots the same record and published WMS and ATMS
// through dispatch or discard. Each keeps its own callback cancellation token.
struct ActivityTimeout {
    kind: ActivityTimeoutKind,
    record: Arc<ActivityRecord>,
    service: Arc<WindowManagerService>,
    atms: Arc<ActivityTaskManagerAuthority>,
}

struct ActivityTimeoutDispatcher;

impl native_framework::native_handler_runtime::TypedEventDispatcher<ActivityTimeout>
    for ActivityTimeoutDispatcher {
    fn dispatch(&self, event: ActivityTimeout) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }

    fn try_dispatch(&self, event: ActivityTimeout) -> Result<(), CallbackFailure> {
        if matches!(event.kind, ActivityTimeoutKind::Pause) {
            // The original pause warning precedes the global monitor, including for a dead app.
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("Activity pause timeout for {:?}", event.record.token));
        }
        event.service.global_lock_for_animator()?.with_lock(|| {
            match event.kind {
                ActivityTimeoutKind::Destroy => {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                        &format!("Activity destroy timeout for {:?}", event.record.token));
                    event.record.activity_destroyed_locked("destroyTimeout")
                }
                ActivityTimeoutKind::Stop => {
                    let message = format!("Activity stop timeout for {}", event.record.diagnostic_string()?);
                    native_framework::native_log_output::warning_nullable(
                        native_framework::native_log_output::SYSTEM,
                        Some(&"ActivityTaskManager".to_utf16_vec()),
                        Some(&message.to_utf16_vec()))?;
                    let in_history = event.record.state.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).in_history;
                    if in_history {
                        event.record.activity_stopped_locked(None, None, None)?;
                    }
                    Ok(())
                }
                ActivityTimeoutKind::Pause => {
                    let Some(process) = event.record.process_for_launch_power() else { return Ok(()); };
                    let pause_time = event.record.state.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).pause_time;
                    let message = format!("pausing {:?}", event.record.token);
                    event.atms.log_app_too_slow(Some(&process), pause_time, &message);
                    event.record.activity_paused_locked(true)
                }
                ActivityTimeoutKind::LaunchTick => {
                    if event.record.continue_launch_ticking()? {
                        let process = event.record.process_for_launch_power();
                        let time = event.record.state.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).launch_tick_time;
                        // Java evaluates toString even when logAppTooSlow returns immediately.
                        let message = format!("launching {}", event.record.diagnostic_string()?);
                        event.atms.log_app_too_slow(process.as_ref(), time, &message);
                    }
                    Ok(())
                }
            }
        })
    }
}

/// ActivityRecord's final ColorTransformController captures its record, while Display's
/// AppSaturationController retains only a weak controller reference. The weak back-reference
/// avoids a Native cycle without moving callback authority out of the record.
struct ActivityRecordColorController {
    record: Weak<ActivityRecord>,
    service: Weak<crate::window_manager::wms_instance::WindowManagerService>,
}

impl ColorTransformController for ActivityRecordColorController {
    fn apply_app_saturation(&self, matrix: &[f32; 9], translation: &[f32; 3])
        -> ColorResult<()> {
        let Some(record) = self.record.upgrade() else { return Ok(()); };
        let Some(service) = self.service.upgrade() else { return Ok(()); };
        let matrix = *matrix;
        let translation = *translation;
        let handler = service.handler_for_display_rotation();
        // The Java lambda posts on WMS.mH and ignores Handler.post(false). It retains the
        // ActivityRecord until that Runnable has either run or been removed with the queue.
        match HandlerExecutor::new(&handler)
            .execute_fallible(move || {
                let global = service.global_lock_for_animator()?;
                global.with_lock(|| record.apply_app_saturation_locked(matrix, translation))
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(Box::new(error)),
        }
    }
}

const PROPERTY_ACTIVITY_EMBEDDING_SPLITS_ENABLED: &str =
    "android.window.PROPERTY_ACTIVITY_EMBEDDING_SPLITS_ENABLED";

/// ActivityRecord constructor's final property query. The Framework WindowManager static
/// field is evaluated first; a disabled field must never contact PackageManager. Only the
/// checked NameNotFound result is false, not Binder or permission failures.
pub(in crate::window_manager) fn activity_embedding_splits_enabled(manager: &NativeContextPackageManager,
    package_name: &str) -> Result<bool, CallbackFailure> {
    if !native_framework::native_window_manager_global_client::has_window_extensions_enabled() {
        return Ok(false);
    }
    manager.application_boolean_property(PROPERTY_ACTIVITY_EMBEDDING_SPLITS_ENABLED,
        package_name).map(|property| property.unwrap_or(false)).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
}

struct ActivityState {
    // Java mState is null before the constructor's explicit setState(INITIALIZING).
    lifecycle: Option<ActivityRecordLifecycle>,
    finishing: bool,
    idle: bool,
    // ActivityRecord owns these same lifecycle fields under ATMS.mGlobalLock.
    launch_tick_time: i64,
    // Original launchCount/launchFailed: state of this exact Record's send/retry attempts.
    launch_count: i32,
    launch_failed: bool,
    top_resumed_state_loss_time: i64,
    app_time_tracker: Option<Arc<dyn std::any::Any + Send + Sync>>,
    voice_session: Option<SpIBinder>,
    // Original lazy ActivityRecord.stringName, distinct from shortComponentName.
    string_name: Option<String>,
    relaunch_reason: i32,
    in_history: bool,
    // WindowContainer.mVisibleRequested and WindowToken.mVisible are independent. The former
    // changes at ActivityRecord.setVisibility; the latter at commitVisibility/window commit.
    visible_requested: bool,
    visible: bool,
    request_force_transition: bool,
    voice_interaction: bool,
    override_task_transition: bool,
    remote_app_animation_definition: Option<Arc<native_framework::RemoteAnimationDefinition>>,
    custom_open_transition: Option<Arc<dyn Any + Send + Sync>>,
    custom_close_transition: Option<Arc<dyn Any + Send + Sync>>,
    visible_for_service_connection: bool,
    visible_ignoring_keyguard: bool,
    // Original mClientVisibilityDeferred, written by makeVisibleIfNeeded and
    // consumed by EnsureActivitiesVisibleHelper on the same record.
    client_visibility_deferred: bool,
    launch_task_behind: bool,
    delayed_resume: bool,
    has_been_launched: bool,
    now_visible: bool,
    reported_drawn: bool,
    first_window_drawn: bool,
    splash_screen_style_solid_color: bool,
    eligible_for_fixed_orientation_letterbox: bool,
    transferring_splash_screen_state: i32,
    last_visible_time: i64,
    all_drawn: bool,
    last_all_drawn: bool,
    last_transaction_sequence: i64,
    num_interesting_windows: i32,
    num_drawn_windows: i32,
    // Original mImeInsetsFrozenUntilStartInput, independent of WindowState's
    // frozen InsetsState copy. Changed visibility/start-input remain its writers.
    ime_insets_frozen_until_start_input: bool,
    reported_visible: bool,
    visible_transferred: bool,
    // Distinct original transferStartingWindow flag; no relation is inferred
    // from visibleTransferred or the presence of a current WindowState.
    visible_set_from_transferred_starting_window: bool,
    waiting_to_show: bool,
    starting_moved: bool,
    entering_animation: bool,
    transition_change_flags: i32,
    wait_for_entering_pinned_mode: bool,
    removing_from_display: bool,
    is_exiting: bool,
    freezing_screen: bool,
    app_stopped: bool,
    // Original mSleeping, distinct from the display's current sleeping state.
    sleeping: bool,
    keys_paused: bool,
    pending_relaunch_count: i32,
    // Original mRelaunchStartTime; its diagnostic dump is not reached here.
    _relaunch_start_time: i64,
    last_contains_dismiss_keyguard_window: bool,
    last_contains_show_when_locked_window: bool,
    last_contains_turn_screen_on_window: bool,
    defer_relaunch_until_paused: bool,
    preserve_window_on_deferred_relaunch: bool,
    frozen_before_destroy: bool,
    pause_time: i64,
    pause_schedule_pending_for_pip: bool,
    auto_entering_pip: bool,
    // Original supportsEnterPipOnTaskSwitch, independent of PiP's auto-enter request.
    #[allow(dead_code)] // The supporting PiP/AppOps true-branch reader remains unpaired.
    supports_enter_pip_on_task_switch: bool,
    will_close_or_enter_pip: bool,
    defer_hiding_client: bool,
    // Original mLastDeferHidingClient, independent of the current requested policy.
    last_defer_hiding_client: bool,
    // Original mLastImeShown. Its hide/relaunch writers require the same live
    // DisplayContent InputTarget/IME window, not a guessed per-Activity value.
    last_ime_shown: bool,
    config_change_flags: i32,
    // Original forceNewConfig is independent of the last reported value and seq.
    force_new_config: bool,
    input_dispatching_timeout_millis: i64,
    current_launch_can_turn_screen_on: bool,
    dismiss_keyguard: bool,
    // Original scalar initializer is zero, not the display copied by Builder.
    last_reported_display_id: i32,
    // ActivityRecord.app retains the selected WPC until detachFromProcess. A weak
    // reference would turn a still-bound record into the Java null-app branch when
    // another owner drops its reference, changing force-stop and launch decisions.
    app: Option<Arc<ActivityTaskWindowProcessController>>,
}

/// The original ActivityRecord state field, shared by configuration, resume and APP callbacks.
/// It is not inferred from app/thread presence or from the client Activity's mFinished field.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(in crate::window_manager) enum ActivityRecordLifecycle {
    Initializing,
    Started,
    Resumed,
    Pausing,
    Paused,
    Stopping,
    Stopped,
    Finishing,
    Destroying,
    Destroyed,
    RestartingProcess,
}

/// Fields initialized in the original constructor before ActivityOptions and ColorDisplay.
/// Later lifecycle consumers read these same retained values, not another Package/Resource
/// snapshot taken when the app attaches.
struct ActivityRecordPrefix {
    activity_component: Arc<ComponentName>,
    letterbox: Arc<LetterboxUiController>,
    camera_compat_control_enabled: bool,
    target_sdk: i32,
    show_for_all_users: bool,
    rotation_animation_hint: i32,
    show_when_locked: bool,
    inherit_shown_when_locked: bool,
    turn_screen_on: bool,
    window_style: ActivityWindowStyle,
}

/// Constructor state established after ColorDisplay attachment and before setActivityType.
/// Home's internal Starter has null result, source, voice session and resolved MIME inputs.
/// Its null thread caller still performs the original realCallingPid lookup before Builder;
/// a returned WPC controls FLAG_MULTIPROCESS rather than a guessed null caller.
#[allow(dead_code)] // Read by the complete Starter/LaunchActivityItem consumer batch.
struct ActivityRecordLaunchCore {
    launched_from_pid: i32,
    launched_from_uid: i32,
    launched_from_package: Option<String>,
    launched_from_feature: Option<String>,
    resolved_type: Option<String>,
    launch_source_type: i32,
    short_component_name: String,
    last_reported_configuration: MergedConfiguration,
    task_affinity: Option<String>,
    // Original constructor inputs; Home's actual Request supplies false/null/0.
    component_specified: bool,
    root_voice_interaction: bool,
    result_who: Option<Vec<u16>>,
    request_code: i32,
    state_not_needed: bool,
    non_localized_label: Option<String>,
    label_resource_id: u32,
    icon_resource_id: u32,
    theme_resource_id: u32,
    process_name: String,
    launch_mode: i32,
    immersive: bool,
}

struct ActivityRecordCaller {
    pid: i32,
    uid: i32,
    package: Option<String>,
    feature: Option<String>,
    resolved_type: Option<String>,
    component_specified: bool,
}

struct ActivityRecordSavedState {
    create_time: i64,
    task_description: Arc<TaskDescription>,
    persistent_state: Option<native_framework::native_persistable_bundle::PersistableBundle>,
}

/// Original ActivityRecord.CompatDisplayInsets value captured once at the size-compat
/// constructor point. Bounds-resolution readers remain separate from its actual writer.
#[allow(dead_code)] // resolveSizeCompatModeConfiguration consumes these retained values.
pub(in crate::window_manager) struct CompatDisplayInsets {
    original_rotation: i32,
    original_requested_orientation: i32,
    width: i32,
    height: i32,
    is_floating: bool,
    is_in_fixed_orientation_letterbox: bool,
    non_decor_insets: [native_framework::native_rect::Rect; 4],
    stable_insets: [native_framework::native_rect::Rect; 4],
}

impl CompatDisplayInsets {
    fn new(display: &DisplayContent, record: &ActivityRecord,
        fixed_bounds: Option<native_framework::native_rect::Rect>) -> Result<Self, CallbackFailure> {
        let original_rotation = display.display_rotation_for_configuration()
            .map_err(record_boundary)?.rotation_for_configuration();
        let is_floating = matches!(record.windowing_mode_for_visibility().map_err(record_boundary)?, 2 | 5);
        let original_requested_orientation = record.requested_orientation_for_letterbox()?;
        let empty = native_framework::native_rect::Rect::default();
        if is_floating {
            let bounds = record.bounds_for_info().map_err(record_boundary)?;
            return Ok(Self {
                original_rotation, original_requested_orientation,
                width: bounds.width(), height: bounds.height(), is_floating,
                is_in_fixed_orientation_letterbox: false,
                non_decor_insets: [empty; 4], stable_insets: [empty; 4],
            });
        }
        let task = record.task_for_info().map_err(record_boundary)?;
        let bounds = if let Some(bounds) = fixed_bounds { bounds }
            else if let Some(task) = task.as_ref() { task.configuration_pair().map_err(record_boundary)?.0.window.bounds }
            else { display.configuration_pair_for_child().map_err(record_boundary)?.0.window.bounds };
        let rotation = if let Some(task) = task.as_ref() {
            task.configuration_pair().map_err(record_boundary)?.0.window.rotation
        } else { display.configuration_pair_for_child().map_err(record_boundary)?.0.window.rotation };
        let (width, height) = if rotation == 1 || rotation == 3 {
            (bounds.height(), bounds.width())
        } else { (bounds.width(), bounds.height()) };
        let unfilled = bounds != display.configuration_pair_for_child().map_err(record_boundary)?.0.window.bounds;
        let policy = display.display_policy_for_insets().map_err(record_boundary)?;
        let mut non_decor_insets = [empty; 4];
        let mut stable_insets = [empty; 4];
        for target in 0..4 {
            let (base_width, base_height) = display.base_display_size_for_policy();
            let (dw, dh) = if target == 1 || target == 3 {
                (base_height, base_width)
            } else { (base_width, base_height) };
            let decor = policy.decor_insets_info(target, dw, dh)
                .map_err(crate::window_manager::root_window_container::PlacementError::into_callback_failure)?;
            let index = target as usize;
            non_decor_insets[index] = decor.non_decor_insets();
            stable_insets[index] = decor.config_insets();
            if unfilled {
                let mut rotated_bounds = bounds;
                display.rotate_bounds_for_compat(rotation, target, &mut rotated_bounds)
                    .map_err(record_boundary)?;
                for insets in [&mut non_decor_insets[index], &mut stable_insets[index]] {
                    insets.left = 0.max(insets.left.wrapping_sub(rotated_bounds.left));
                    insets.top = 0.max(insets.top.wrapping_sub(rotated_bounds.top));
                    insets.right = 0.max(rotated_bounds.right.wrapping_sub(dw).wrapping_add(insets.right));
                    insets.bottom = 0.max(rotated_bounds.bottom.wrapping_sub(dh).wrapping_add(insets.bottom));
                }
            }
        }
        Ok(Self { original_rotation, original_requested_orientation, width, height,
            is_floating, is_in_fixed_orientation_letterbox: fixed_bounds.is_some(),
            non_decor_insets, stable_insets })
    }
}

/// One original ActivityRecord identity retained by its original Task and focused-app members.
pub(in crate::window_manager) struct ActivityRecord {
    object_hash: AtomicI32,
    // The ActivityInfo selected by Package is owned by this Record after Builder. Original
    // setActivityType changes its resizeMode; TaskInfo and Launch readers use this same object.
    pub(in crate::window_manager) info: Arc<Mutex<ResolvedActivity>>,
    // ActivityStarter, metrics and this ActivityRecord retain the same mutable Intent object;
    // constructor FLAG_EXCLUDE_FROM_RECENTS must reach the later LaunchActivityItem.
    pub(in crate::window_manager) intent: Arc<Mutex<ParcelledIntent>>,
    uri_permissions: Mutex<Option<Arc<crate::native_uri_grants::UriPermissionOwner>>>,
    // Original synchronized(this), independent of ATMS.mGlobalLock/AMS.mProcLock.
    service_connections_monitor: Arc<native_monitor_client::Monitor>,
    service_connections: Mutex<Option<Arc<
        crate::window_manager::activity_service_connections_holder::ActivityServiceConnectionsHolder>>>,
    pub(in crate::window_manager) token: SpIBinder,
    pub(in crate::window_manager) assist_token: SpIBinder,
    pub(in crate::window_manager) shareable_activity_token: SpIBinder,
    // Handler message Object and original mLaunchTickRunnable identities, not Binder IDs.
    idle_message_object: native_framework::native_handler_runtime::ObjectToken,
    launch_tick_callback: native_framework::native_handler_runtime::CallbackToken,
    pause_timeout_callback: native_framework::native_handler_runtime::CallbackToken,
    stop_timeout_callback: native_framework::native_handler_runtime::CallbackToken,
    destroy_timeout_callback: native_framework::native_handler_runtime::CallbackToken,
    // ActivityRecord.Builder completes before startActivityUnchecked chooses a Task.
    // The one Task relationship is assigned only when Task.addChild publishes this record.
    task: Mutex<Option<Weak<Task>>>,
    pub(in crate::window_manager) window_token: Mutex<Option<WindowTokenState>>,
    parent: Mutex<Option<AreaParent>>,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    last_surface_showing: AtomicBool,
    enable_recents_screenshot: AtomicBool,
    last_reported_multi_window_mode: AtomicBool,
    last_reported_picture_in_picture_mode: AtomicBool,
    thumbnail: Mutex<Option<Arc<dyn ActivityThumbnail>>>,
    state: Mutex<ActivityState>,
    prefix: Mutex<Option<ActivityRecordPrefix>>,
    launch_core: Mutex<Option<ActivityRecordLaunchCore>>,
    allowed_touch_uid: AtomicI32,
    input_sink: Mutex<Option<Arc<ActivityRecordInputSink>>>,
    color_controller: Arc<ActivityRecordColorController>,
    last_app_saturation: Mutex<Option<([f32; 9], [f32; 3])>>,
    activity_type: AtomicI32,
    requested_vr_component: Mutex<Option<ComponentName>>,
    lock_task_launch_mode: AtomicI32,
    should_dock_big_overlays: AtomicBool,
    app_activity_embedding_splits_enabled: AtomicBool,
    // Original nullable Drawable field. The unique owned handle is Send but not Sync;
    // this field lock protects storage only and is never held during a resource query.
    enterprise_thumbnail_drawable: Mutex<Option<
        native_framework::native_graphics_drawable::DrawableInstanceHandle>>,
    // Original mTaskOverlay initializer and nullable taskDescription constructor field.
    task_overlay: AtomicBool,
    task_description: Mutex<Option<Arc<TaskDescription>>>,
    // Original setOptions retains the same fromBundle object. The handover field is a
    // strong reference in AOSP, not the token's Weak or a lookup through Root's tree.
    pending_options: Mutex<Option<ActivityOptionsReference>>,
    launched_from_bubble: AtomicBool,
    // Original returningOptions is independent of mPendingOptions. The
    // convertToTranslucent producer remains unpaired; null is its actual
    // constructor state, not a getter which forces every future value to null.
    returning_options: Mutex<Option<ActivityOptionsReference>>,
    handover_task_display_area: Mutex<Option<Arc<TaskDisplayArea>>>,
    handover_launch_display_id: AtomicI32,
    // Original field constructors, before ActivityRecord.Builder's options body.
    picture_in_picture_args: Arc<native_framework::native_picture_in_picture_params::PictureInPictureParams>,
    launch_cookie: Mutex<Option<SpIBinder>>,
    // Original nullable fields. Current Home options/Request have no producer for
    // these positive capabilities; a future admission must supply its actual object.
    pending_results:Mutex<Option<Vec<Option<Weak<dyn Any+Send+Sync>>>>>,
    pending_remote_animation: Mutex<Option<Arc<native_framework::RemoteAnimationAdapter>>>,
    pending_remote_transition: Mutex<Option<Arc<native_framework::native_remote_transition::RemoteTransition>>>,
    starting_surface:Mutex<Option<Arc<crate::window_manager::starting_surface_controller::StartingSurface>>>,
    launch_into_pip_host_activity:Mutex<Option<Arc<ActivityRecord>>>,
    launch_root_task: Mutex<Option<SpIBinder>>,
    locus_id: Mutex<Option<Vec<u16>>>,
    last_parent_before_pip: Mutex<Option<Arc<Task>>>,
    requested_launching_task_fragment_token: Mutex<Option<SpIBinder>>,
    // Original nullable mSizeCompatBounds, kept separate from resolved override bounds.
    size_compat_bounds: Mutex<Option<native_framework::native_rect::Rect>>,
    // Original mSizeCompatScale is independent of the nullable bounds. Its later
    // resolveSizeCompatMode producer must update this field, never a window-local copy.
    size_compat_scale: std::sync::atomic::AtomicU32,
    // Original mInSizeCompatModeForBounds, written by resolveSizeCompatMode, not
    // inferred from the presence of a bounds/CompatDisplayInsets allocation.
    in_size_compat_mode_for_bounds: AtomicBool,
    // Original mCameraCompatControlState starts CAMERA_COMPAT_CONTROL_HIDDEN.
    camera_compat_control_state: AtomicI32,
    is_aspect_ratio_applied: AtomicBool,
    // Original mConfigurationSeq; only the Record's override resolver increments it.
    configuration_seq: AtomicI32,
    // Original SplashScreen exit-animation selection on this same Record.
    handle_exit_splash_screen: AtomicBool,
    needs_letterboxed_animation: AtomicBool,
    compat_display_insets: Mutex<Option<Arc<CompatDisplayInsets>>>,
    // Original mInputApplicationHandle, lazy and cached on this same ActivityRecord.
    input_application_handle: Mutex<Option<Arc<native_framework::native_input_application_handle::InputApplicationHandle>>>,
    letterbox_bounds_for_fixed_orientation_and_aspect_ratio:
        Mutex<Option<native_framework::native_rect::Rect>>,
    // Original instance field initializer runs before the default PiP Builder and body.
    create_time: AtomicI64,
    result_to: Mutex<Option<Arc<ActivityRecord>>>,
    results: Mutex<Option<Vec<Option<Arc<native_framework::native_application_thread_client::
        launch_activity_transport::ActivityResultInfo>>>>>,
    new_intents: Mutex<Option<Vec<Option<Arc<native_framework::native_application_thread_client::
        launch_activity_transport::ReferrerIntent>>>>>,
    // Original mLastNewIntent retains the last delivered object; future deliverNewIntent
    // filterEquals consumes it, not the now-cleared newIntents list.
    last_new_intent: Mutex<Option<Arc<native_framework::native_application_thread_client::
        launch_activity_transport::ReferrerIntent>>>,
    saved_state: Mutex<Option<native_framework::native_bundle_object::BundleReference>>,
    // Original nullable mSizeConfigurations: reportSizeConfigurations supplies the
    // same Framework value. Its unpaired transaction must not fabricate empty buckets.
    size_configurations: Mutex<Option<native_framework::native_size_configuration_buckets::SizeConfigurationBuckets>>,
    // Original mHaveState=true initializer is independent of the initial null mIcicle.
    // setSavedState is the only paired writer; lifecycle readers must not infer it from
    // whether a saved Bundle happens to be present.
    have_state: AtomicBool,
    persistent_state: Mutex<Option<native_framework::native_persistable_bundle::PersistableBundle>>,
    starting_data: Mutex<Option<Arc<Mutex<ActivityStartingData>>>>,
    reported_visibility_results: Mutex<UpdateReportedVisibilityResults>,
    starting_window: Mutex<Option<Arc<crate::window_manager::window_state::WindowState>>>,
    // Root Task owns this registry. The non-owning back edge avoids an Arc
    // cycle with its original retained animating ActivityRecords.
    animating_activity_registry: Mutex<Option<Weak<crate::window_manager::animating_activity_registry::AnimatingActivityRegistry>>>,
    window_container_listeners: Mutex<Vec<Arc<dyn crate::window_manager::display_area::WindowContainerRemovalListener>>>,
    // ConfigurationContainer's listener list is an inward binding. Every invocation retains
    // the same WPC outside this field guard; WPC.mConfigActivityRecord retains this Record.
    process_configuration_listeners: Mutex<Vec<Arc<ActivityProcessConfigurationListener>>>,
    last_launch_time: AtomicI64,
}

/// WPC's original ConfigurationContainerListener lives in the same ordered
/// listener list as other listeners. Its inward link remains non-owning; an
/// invocation retains the actual WPC until its synchronous callback returns.
struct ActivityProcessConfigurationListener {
    process: Weak<ActivityTaskWindowProcessController>,
}
impl crate::window_manager::root_window_container::ConfigurationContainerListener for ActivityProcessConfigurationListener {
    fn on_merged_override_configuration_changed(&self, configuration: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        self.process.upgrade()
            .ok_or_else(|| record_boundary("ActivityRecord process configuration listener released"))?
            .on_merged_override_configuration_changed(configuration)
    }
}

// Original StartingData base fields plus SplashScreenStartingData.mTheme. Only the
// splash-screen subclass is produced; SnapshotStartingData is not paired.
#[allow(dead_code)]
pub(in crate::window_manager) struct ActivityStartingData {
    service: Weak<crate::window_manager::wms_instance::WindowManagerService>,
    type_params: i32,
    theme: i32,
    is_transition_forward: bool,
    pub(in crate::window_manager) associated_task: Option<Weak<Task>>,
    is_displayed: bool,
    wait_for_sync_transaction_commit: bool,
    remove_after_transaction: bool,
    prepare_remove_animation: bool,
}

impl ActivityStartingData {
    /// Original SplashScreenStartingData(service, theme, typeParams).
    fn splash(service: Weak<crate::window_manager::wms_instance::WindowManagerService>, theme: i32, type_params: i32) -> Self {
        Self { service, type_params, theme, is_transition_forward: false, associated_task: None,
            is_displayed: false, wait_for_sync_transaction_commit: false,
            remove_after_transaction: false, prepare_remove_animation: false }
    }
}

/// The resident ActivityRecord.mReportedVisibilityResults, reused across the
/// original live child traversal (including callback reentry).
pub(in crate::window_manager) struct UpdateReportedVisibilityResults {
    pub(in crate::window_manager) num_interesting: i32,
    pub(in crate::window_manager) num_visible: i32,
    pub(in crate::window_manager) num_drawn: i32,
    pub(in crate::window_manager) now_gone: bool,
}
impl UpdateReportedVisibilityResults {
    fn reset(&mut self) {
        self.num_interesting = 0; self.num_visible = 0; self.num_drawn = 0; self.now_gone = true;
    }
    fn new() -> Self { Self { num_interesting: 0, num_visible: 0, num_drawn: 0, now_gone: true } }
}

impl WindowContainerIdentity for ActivityRecord {
    fn object_to_string_for_remote_token(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(self.diagnostic_string()?.to_utf16_vec())
    }
}

trait ActivityThumbnail: Send + Sync {
    fn destroy(&self) -> Result<(), CallbackFailure>;
    fn set_showing(&self, transaction: &mut Transaction, showing: bool)
        -> Result<(), CallbackFailure>;
}

#[cfg(target_os = "android")]
impl crate::native_activity_task_manager::ActivityTaskOpaqueActivity for ActivityRecord {
    fn visible_ignoring_keyguard(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .visible_ignoring_keyguard
    }
    fn occludes_parent(&self, including_finishing: bool) -> Result<bool, CallbackFailure> {
        self.occludes_parent_for_visibility(including_finishing)
    }
}

#[cfg(target_os = "android")]
impl crate::native_activity_task_manager::ActivityIdleRecord for ActivityRecord {
    fn set_recents_screenshot_enabled(&self, enabled: bool) {
        self.enable_recents_screenshot.store(enabled, Ordering::Relaxed);
    }
    fn short_component_name_for_orientation(&self) -> Result<String, CallbackFailure> {
        self.short_component_for_pause()
    }
    fn set_requested_orientation(self: Arc<Self>, orientation: i32) -> Result<(), CallbackFailure> {
        self.set_requested_orientation_from_client(orientation)
    }
    fn register_remote_animations(self: Arc<Self>, definition: Option<Arc<
        native_framework::RemoteAnimationDefinition>>) -> Result<(), CallbackFailure> {
        self.register_remote_animations_from_client(definition)
    }
    fn unregister_remote_animations(&self) -> Result<(), CallbackFailure> {
        self.unregister_remote_animations_from_client();
        Ok(())
    }
    fn starter_record(self: Arc<Self>) -> Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> {
        self
    }
    fn service_connections_holder(self: Arc<Self>) -> Result<Arc<dyn
        native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>, CallbackFailure> {
        self.get_or_create_service_connections_holder()
    }
    fn activity_paused(self: Arc<Self>, timeout: bool) -> Result<(), CallbackFailure> {
        self.activity_paused_locked(timeout)
    }
    fn activity_resumed(self: Arc<Self>, handle_splash_screen_exit: bool)
        -> Result<(), CallbackFailure> {
        self.activity_resumed_locked(handle_splash_screen_exit)
    }
    fn activity_stopped(self: Arc<Self>,
        state: Option<native_framework::native_bundle_object::BundleReference>,
        persistent: Option<native_framework::native_persistable_bundle::PersistableBundle>,
        description: Option<native_framework::native_application_abi::Reference>)
        -> Result<(), CallbackFailure> {
        self.activity_stopped_locked(state, persistent, description)
    }
    fn is_stopping_or_restarting(&self) -> bool {
        matches!(self.lifecycle_for_pause(),
            Some(ActivityRecordLifecycle::Stopping | ActivityRecordLifecycle::RestartingProcess))
    }
    fn mark_restarting_for_stop(&self) -> Result<(), CallbackFailure> {
        self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_state_for_finish(ActivityRecordLifecycle::RestartingProcess, "continue-restart")
    }
    fn is_restarting_for_stop(&self) -> bool {
        self.lifecycle_for_pause() == Some(ActivityRecordLifecycle::RestartingProcess)
    }
    fn set_size_configurations(&self,
        sizes: Option<native_framework::native_size_configuration_buckets::SizeConfigurationBuckets>) {
        let previous = std::mem::replace(&mut *self.size_configurations.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), sizes);
        drop(previous);
    }
    fn activity_destroyed(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure> {
        self.activity_destroyed_locked(reason)
    }
    fn start_relaunching(&self) -> Result<(), CallbackFailure> {
        self.start_relaunching_locked()
    }
    fn finish_relaunching(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.finish_relaunching_locked()
    }
    fn in_history_for_finish(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_history
    }
    fn result_target_for_finish(&self)
        -> Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>> {
        self.result_to.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .map(|record| record as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
    }
    fn root_activity_for_finish(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityIdleRecord>>, CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(task.root_activity_for_launch()?.map(|record|
            record as Arc<dyn crate::native_activity_task_manager::ActivityIdleRecord>))
    }
    fn task_lock_auth_for_finish(&self)
        -> Result<crate::native_activity_task_manager::LockTaskAuth, CallbackFailure> {
        self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.lock_task_auth_for_finish()
    }
    fn is_finishing_for_finish(&self) -> bool { self.is_finishing() }
    fn finish_if_possible_with_result(self: Arc<Self>, result_code: i32,
        data: Option<&ParcelledIntent>, grants: Option<&crate::native_uri_grants::NeededUriGrants>,
        reason: &str, oom_adjustment: bool) -> Result<i32, CallbackFailure> {
        ActivityRecord::finish_if_possible_with_result(&self, result_code, data, grants,
            reason, oom_adjustment)
    }
    fn has_root_task(&self) -> Result<bool, CallbackFailure> {
        self.has_root_task_for_token()
    }
    fn is_in_root_task(&self) -> Result<bool, CallbackFailure> {
        self.is_in_root_task_for_token()
    }
    fn root_task_display_id(&self) -> Result<i32, CallbackFailure> {
        self.root_task_display_id_for_token()
    }
    fn activity_token_below_same_uid(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original picks the first nonfinishing Activity, THEN compares uid. It
        // must not skip a different-uid Activity to reveal a lower same-uid token.
        let below = task.nonfinishing_activity_below(self)?;
        Ok(below.filter(|below| below.info_value().uid == self.info_value().uid)
            .map(|below| below.token.clone()))
    }
    fn root_task_will_activity_be_visible(&self, token: Option<&binder::SpIBinder>)
        -> Result<bool, CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        task.root_task_for_launch_ticks().map_err(record_boundary)?
            .will_activity_be_visible(token)
    }
    fn should_be_visible(&self) -> Result<bool, CallbackFailure> {
        self.should_be_visible_for_finish()
    }
    fn activity_record_string(&self) -> Result<String, CallbackFailure> {
        self.diagnostic_string()
    }
    fn set_task_description(&self, description: Option<Arc<TaskDescription>>)
        -> Result<(), CallbackFailure> {
        ActivityRecord::set_task_description(self, description)
    }
    fn message_object_token(&self)
        -> native_framework::native_handler_runtime::ObjectToken {
        self.idle_message_object()
    }
    fn finish_launch_ticking_locked(&self) -> Result<(), CallbackFailure> {
        ActivityRecord::finish_launch_ticking_locked(self)
    }
    fn set_last_reported_global_configuration(&self, configuration: &Configuration)
        -> Result<(), CallbackFailure> {
        ActivityRecord::set_last_reported_global_configuration(self, configuration)
    }
    fn set_idle(&self) { self.mark_idle_from_activity_idle(); }
    fn clear_relaunch_reason(&self) { self.clear_relaunch_reason_after_idle(); }
    fn window_process(&self) -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app.clone()
    }
    fn back_pressed_state(&self) -> Result<crate::native_activity_task_manager::BackPressedState, CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = task.root_activity_for_back()?;
        let is_task_root = root.as_ref().map_or(false, |root| std::ptr::eq(root.as_ref(), self));
        let root_task = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        // Activities are direct Task children here: getTaskFragment() is the Task itself,
        // which has no companion TaskFragment, so isRelativeTaskRootActivity is false.
        let is_relative_root = false;
        let move_task_to_back = match root.as_ref() {
            Some(root) => {
                let last_running = task.top_running_activity_for_launch(false)?
                    .map_or(false, |top| Arc::ptr_eq(&top, root));
                let base = task.real_activity_for_configuration()?
                    == Some(root.activity_component_for_input_sink()?);
                let from_home = root.launch_source_type_for_power()? == 2 /* LAUNCH_SOURCE_TYPE_HOME */;
                let main = {
                    let intent = root.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let intent = &intent.value;
                    intent.action.as_deref() == Some("android.intent.action.MAIN")
                        && intent.categories.contains("android.intent.category.LAUNCHER")
                        && intent.categories.len() == 1 && intent.data_uri.is_none()
                        && intent.mime_type.is_none()
                };
                base && last_running && from_home && main
            }
            None => false,
        };
        Ok(crate::native_activity_task_manager::BackPressedState { is_task_root, is_relative_root,
            root_task: Some(root_task as Arc<dyn crate::native_activity_task_manager::OrganizedTask>),
            move_task_to_back })
    }
    fn move_activity_task_to_back(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        // getTaskForActivityLocked(token, onlyRoot=false) then anyTaskForId: this same Task.
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        let root_task = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        root_task.move_task_to_back(&task)
    }
}

impl crate::native_activity_task_manager::ActivityTaskStarterRecord for ActivityRecord {
    fn mark_launch_behind_dream(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_task_behind = true;
    }

    fn as_any(&self) -> &dyn std::any::Any { self }
    fn move_focusable_to_top_for_focus(self:Arc<Self>,reason:&str)->Result<bool,CallbackFailure>{
        self.move_focusable_activity_to_top(reason)
    }
    fn focusable_for_task_focus(&self)->Result<bool,CallbackFailure>{self.is_activity_focusable()}
    fn embedded_parent_for_task_focus(&self)->Result<bool,CallbackFailure>{
        match self.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?{
            Some(task)=>task.is_embedded_fragment(),None=>Ok(false),
        }
    }

    fn stop_freezing_screen_for_error(&self) -> Result<(),CallbackFailure> {
        self.stop_freezing_screen_after_pause(true)
    }
    fn update_multi_window_mode(&self) -> Result<(), CallbackFailure> {
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(()); };
        task.root_task_for_launch_ticks().map_err(record_boundary)?;
        if !crate::native_activity_task_manager::ActivityTaskStarterRecord::attached_to_process(self)? { return Ok(()); }
        let mode = self.windowing_mode_for_visibility().map_err(record_boundary)?;
        let in_multi = mode != 0 && mode != 1;
        if in_multi != self.last_reported_multi_window_mode.load(Ordering::Relaxed) {
            if !in_multi && self.last_reported_picture_in_picture_mode.load(Ordering::Relaxed) {
                return Err(record_boundary("ActivityRecord positive updatePictureInPictureMode is not paired"));
            }
            self.last_reported_multi_window_mode.store(in_multi, Ordering::Relaxed);
            self.ensure_activity_configuration_for_visibility(0, true, false)?;
        }
        Ok(())
    }
    fn window_process(&self) -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.process_for_launch_power()
    }
    fn make_finishing_for_process_death(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.make_finishing_for_start()
    }
    fn remove_timeouts_for_process_death(&self) -> Result<(), CallbackFailure> {
        self.remove_timeouts_for_finish()
    }
    fn handle_process_death(self: Arc<Self>, process: &Arc<ActivityTaskWindowProcessController>)
        -> Result<bool, CallbackFailure> {
        // WindowProcessController reads visibility before TaskFragment/ActivityRecord cleanup.
        let mut visible = self.is_visible_requested() || self.is_visible();
        if let Some(fragment) = self.task_for_info().map_err(record_boundary)? {
            visible |= fragment.handle_app_died_for_activity(process)?;
        }
        self.handle_app_died_for_finish()?;
        Ok(visible)
    }
    fn app_time_tracker_for_resume(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_time_tracker.clone()
    }
    fn clear_app_time_tracker_for_resume(&self) {
        let retired = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_time_tracker.take();
        drop(retired);
    }
    fn voice_session_for_resume(&self) -> Option<SpIBinder> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).voice_session.clone()
    }
    fn user_id_for_resume(&self) -> i32 { self.user_id_for_task() }
    fn immersive_for_resume(&self) -> bool {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("ActivityRecord launch fields initialized").immersive
    }
    fn is_transient_collect_for_resume(&self) -> Result<bool, CallbackFailure> {
        self.display_for_record()?.transition_controller_for_activity_start()?.is_transient_collect(self)
    }
    fn set_focused_app_for_resume(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        self.display_for_record()?.set_focused_app(Some(self))
    }
    fn update_focused_window_for_resume(&self) -> Result<(), CallbackFailure> {
        self.color_controller.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .update_focused_window_locked(0, true).map(|_| ())
    }
    fn schedule_top_resumed_activity_changed(&self, on_top: bool) -> Result<bool, CallbackFailure> {
        let Some(process) = self.process_for_launch_power() else { return Ok(false); };
        if process.application_thread().map_err(CallbackFailure::new)?.is_none() { return Ok(false); }
        if on_top { process.add_to_pending_top()?; }
        let thread = process.application_thread().map_err(CallbackFailure::new)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match native_application_thread_client::schedule_top_resumed_activity_changed(
            &thread, Some(&self.token), on_top) {
            Ok(()) => Ok(true),
            Err(status) => {
                let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                if remote && status.local_exception().is_none() {
                    // Native IApplicationThread can return a driver status without an attached
                    // Throwable. The original RemoteException path still returns false.
                    log::warn!("Failed to send top-resumed={on_top} to {}: {status}", self.diagnostic_string()?);
                    return Ok(false);
                }
                let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                if !remote { return Err(failure); }
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| failure.clone())?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"ActivityTaskManager".to_utf16_vec(),
                    &format!("Failed to send top-resumed={on_top} to {}",
                        self.diagnostic_string()?).to_utf16_vec(),
                    readout) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(false)
            }
        }
    }
    fn set_top_resumed_state_loss_time(&self, time: i64) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_resumed_state_loss_time = time;
    }
    fn top_resumed_state_loss_time(&self) -> i64 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_resumed_state_loss_time
    }
    fn top_resumed_message_object_raw(&self) -> u64 { self.idle_message_object().as_raw() }
    fn top_resumed_record_string(&self) -> Result<String, CallbackFailure> { self.diagnostic_string() }
    fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>{ActivityRecord::dump_anr(self,writer,prefix,true)}
    fn dump_history_entry_for_anr(self:Arc<Self>,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,options:&crate::native_activity_task_manager::ActivityHistoryDump<'_>)->Result<bool,CallbackFailure>{
        ActivityRecord::dump_history_entry_for_anr(&self,writer,options)
    }
    fn process_for_input_dispatching_timeout(&self) -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.process_for_launch_power()
    }
    fn start_freezing_screen_for_launch(&self, _process: &Arc<ActivityTaskWindowProcessController>,
        _config_changes: i32) -> Result<(), CallbackFailure> {
        // hasProcess is Record.app != null, not the supplied WPC's hasThread. A
        // first cold launch stops here without evaluating crashing/ANR/display.
        if self.process_for_launch_power().is_none() { return Ok(()); }
        Err(record_boundary("ActivityRecord startFreezingScreenLocked process/freeze body is not paired"))
    }
    fn start_launch_ticking(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.start_launch_ticking_locked()
    }
    fn set_last_launch_time_for_launch(&self, time: i64) { self.set_last_launch_time(time); }
    fn set_launch_process(self: Arc<Self>, process: Arc<ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure> {
        self.set_process(process)
    }
    fn can_resume_by_compat_for_launch(&self) -> Result<bool, CallbackFailure> {
        self.can_resume_by_compat()
    }
    fn check_keyguard_visibility_for_launch(&self) -> Result<bool, CallbackFailure> {
        let display = self.display_for_record()?;
        let insecure = display.can_show_with_insecure_keyguard_for_visibility()?;
        self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.check_keyguard_visibility_for_finish(insecure,
                || self.display_id_for_launch_power(), self)
    }
    fn contains_dismiss_keyguard_for_keyguard(&self) -> Result<bool, CallbackFailure> {
        self.contains_dismiss_keyguard_window()
    }
    fn turn_screen_on_flag_for_keyguard(&self) -> Result<bool, CallbackFailure> {
        let flag = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?.turn_screen_on;
        if flag { Ok(true) } else { self.contains_turn_screen_on_window() }
    }
    fn current_launch_can_turn_screen_on_for_keyguard(&self) -> bool {
        self.current_launch_can_turn_screen_on()
    }
    fn set_current_launch_can_turn_screen_on_for_keyguard(&self, value: bool) {
        self.set_current_launch_can_turn_screen_on(value);
    }
    fn dismiss_keyguard_request_for_keyguard(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dismiss_keyguard
    }
    fn clear_dismiss_keyguard_request_for_keyguard(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dismiss_keyguard = false;
    }
    fn can_show_when_locked_for_keyguard(&self) -> Result<bool, CallbackFailure> {
        self.can_show_when_locked_for_finish()
    }
    fn fills_parent_for_keyguard(&self) -> Result<bool, CallbackFailure> {
        self.occludes_parent_for_visibility(true)
    }
    fn allow_move_to_front_for_launch(&self) -> bool {
        !self.pending_options_for_launch().as_ref()
            .map_or(false, ActivityOptionsReference::avoid_move_to_front)
    }
    fn set_visibility_for_launch(self: Arc<Self>, visible: bool) -> Result<(), CallbackFailure> {
        self.set_visibility_for_finish(visible)
    }
    fn token_for_launch(&self) -> SpIBinder { self.token.clone() }
    fn identity_for_launch(&self) -> i32 { self as *const Self as usize as i32 }
    fn prepare_reported_configuration_for_launch(&self, process: &Configuration)
        -> Result<MergedConfiguration, CallbackFailure> {
        ActivityRecord::prepare_reported_configuration_for_launch(self, process)
    }
    fn pending_lists_for_launch(&self, and_resume: bool) -> (
        Option<Vec<Option<Arc<native_framework::native_application_thread_client::
            launch_activity_transport::ActivityResultInfo>>>>,
        Option<Vec<Option<Arc<native_framework::native_application_thread_client::
            launch_activity_transport::ReferrerIntent>>>>) {
        self.pending_launch_lists(and_resume)
    }
    fn saved_state_for_launch(&self) -> Option<native_framework::native_bundle_object::BundleReference> {
        ActivityRecord::saved_state_for_launch(self)
    }
    fn persistent_state_for_launch(&self)
        -> Option<native_framework::native_persistable_bundle::PersistableBundle> {
        ActivityRecord::persistent_state_for_launch(self)
    }
    fn take_options_for_launch(&self) -> Result<Option<ActivityOptionsReference>, CallbackFailure> {
        ActivityRecord::take_options_for_launch(self)
    }
    fn filtered_referrer_for_launch(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        ActivityRecord::filtered_referrer_for_launch(self)
    }
    fn show_starting_window_for_recycle(&self) -> Result<(), CallbackFailure> {
        self.show_starting_window_for_task_switch(true)
    }
    fn deliver_new_intent_for_launch(&self, intent: Arc<Mutex<native_framework::native_intent::ParcelledIntent>>,
        referrer: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        use native_framework::native_application_thread_client::{self, launch_activity_transport::ReferrerIntent};
        let delivered = Arc::new(ReferrerIntent { intent, referrer });
        let lifecycle = self.lifecycle_for_pause();
        let resumed = lifecycle == Some(ActivityRecordLifecycle::Resumed);
        let paused = lifecycle == Some(ActivityRecordLifecycle::Paused);
        let sleep = if self.is_top_running_activity()? {
            match self.task_for_info().map_err(record_boundary)? {
                Some(task) => task.should_sleep_activities_for_info().map_err(record_boundary)?,
                None => self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                    .map_err(CallbackFailure::new)?.is_sleeping(),
            }
        } else { false };
        if (resumed || paused || sleep) && self.attached_to_process()? {
            let result = (|| {
                let Some(process) = self.process_for_launch_power() else { return Ok(false); };
                let thread = process.application_thread().map_err(CallbackFailure::new)?;
                let Some(thread) = thread else { return Ok(false); };
                match native_application_thread_client::schedule_new_intents(&thread, &self.token,
                    &vec![Some(delivered.clone())], resumed) {
                    Ok(()) => Ok(true),
                    Err(status) if status.transaction_error() == binder::StatusCode::DEAD_OBJECT => Ok(false),
                    Err(status) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)),
                }
            })();
            match result {
                Ok(true) => return Ok(()),
                Ok(false) => log::warn!("Activity {} lost its client when sending new intent", self.identity_for_launch()),
                Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                    log::warn!("Exception sending new intent to activity {}: {failure}", self.identity_for_launch());
                }
                Err(failure) => return Err(failure),
            }
        }
        self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(Vec::new).push(Some(delivered));
        Ok(())
    }
    fn is_transition_forward_for_launch(&self) -> Result<bool, CallbackFailure> {
        ActivityRecord::is_transition_forward_for_launch(self)
    }
    fn task_fragment_token_for_launch(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.fragment_token_for_launch()
    }
    fn assist_token_for_launch(&self) -> SpIBinder { self.assist_token.clone() }
    fn shareable_token_for_launch(&self) -> SpIBinder { self.shareable_activity_token.clone() }
    fn launched_from_bubble_for_launch(&self) -> bool {
        ActivityRecord::launched_from_bubble_for_launch(self)
    }
    fn should_send_compat_fake_focus_for_launch(&self) -> Result<bool, CallbackFailure> {
        ActivityRecord::should_send_compat_fake_focus_for_launch(self)
    }
    fn is_top_running_activity(&self) -> Result<bool, CallbackFailure> {
        Ok(self.service_for_finish()?.root_for_animator().map_err(record_boundary)?
            .top_running_activity_for_resume()?.as_ref()
            .map_or(false, |top| std::ptr::eq(top.as_ref(), self)))
    }
    fn animating_for_stopping(&self) -> Result<bool, CallbackFailure> {
        let controller = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.transition_controller();
        // WindowContainer.inTransitionSelfOrParent has different non-shell behavior
        // from InputSink's TransitionController-only query.
        let in_transition = if controller.is_shell_transitions_enabled() {
            controller.is_container_in_transition(self)?
        } else { self.is_animating(1 | 2, 1 | 8)? };
        if !in_transition { return Ok(false); }
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        Ok(!task.force_hidden_for_stopping()?)
    }
    fn display_swapping_for_stopping(&self) -> Result<bool, CallbackFailure> {
        self.display_for_record()?.display_swapping_for_stopping()
    }
    fn is_pausing_for_stopping(&self) -> bool {
        self.lifecycle_for_pause() == Some(ActivityRecordLifecycle::Pausing)
    }
    fn process_stopping_from_idle(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure> {
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_history {
            return Ok(());
        }
        if self.is_finishing() {
            self.destroy_if_possible_for_start(reason)?;
            Ok(())
        } else {
            self.stop_if_possible()
        }
    }
    fn stop_for_task_removal(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.stop_if_possible()
    }
    fn process_finishing_from_idle(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure> {
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_history {
            self.destroy_immediately_for_start(reason)?;
        }
        Ok(())
    }
    fn last_launch_time_for_process(&self) -> i64 {
        self.last_launch_time.load(Ordering::Relaxed)
    }
    fn is_finishing_for_process(&self) -> bool { self.is_finishing() }
    fn display_id_for_process_configuration(&self) -> Result<i32, String> {
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("ActivityRecord WindowToken not assigned")?.container.display_content()?;
        Ok(display.map_or(-1, |display| display.display_id_for_root()))
    }
    fn contains_process_configuration_listener(&self, process: &ActivityTaskWindowProcessController) -> bool {
        self.process_configuration_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|listener| std::ptr::eq(listener.process.as_ptr(), process))
    }
    fn register_process_configuration_listener(&self, process: Arc<ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure> {
        let listener = {
            let mut listeners = self.process_configuration_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|listener| std::ptr::eq(listener.process.as_ptr(), Arc::as_ptr(&process))) {
                return Ok(());
            }
            let listener = Arc::new(ActivityProcessConfigurationListener { process: Arc::downgrade(&process) });
            listeners.push(listener.clone());
            listener
        };
        self.with_container_for_removal(|container| container.add_configuration_listener(listener))?;
        // WPC inherits ConfigurationContainerListener's empty requested-override callback.
        // The second, merged-override callback is synchronous at this registration point.
        let merged = ConfigurationMemberFields::new(self, ConfigurationMember::Merged);
        process.on_merged_override_configuration_changed(&merged)
    }
    fn unregister_process_configuration_listener(&self, process: &ActivityTaskWindowProcessController) {
        let removed = {
            let mut listeners = self.process_configuration_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|listener| std::ptr::eq(listener.process.as_ptr(), process))
                .map(|index| listeners.remove(index))
        };
        if let Some(listener) = removed {
            let retired = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().and_then(|token| token.container.remove_configuration_listener(
                    Arc::as_ptr(&listener).cast::<()>()));
            drop(retired);
        }
    }
    fn is_interesting_to_user_for_anr(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.visible_requested || state.now_visible || matches!(state.lifecycle,
            Some(ActivityRecordLifecycle::Pausing | ActivityRecordLifecycle::Resumed))
    }
    fn process_activity_state(&self)
        -> Result<(bool, bool, bool, bool, bool, bool, Option<i32>), CallbackFailure> {
        // Original WPC samples isVisible, then getTask/layerRank, then requested/state. End
        // every Rust field borrow before following the physical Task or WindowToken owner.
        let visible = self.is_visible_for_metrics();
        let task_rank = self.task_for_info().map_err(record_boundary)?
            .map(|task| task.layer_rank_for_process());
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok((visible, state.visible_requested, state.lifecycle == Some(ActivityRecordLifecycle::Resumed),
            matches!(state.lifecycle, Some(ActivityRecordLifecycle::Pausing | ActivityRecordLifecycle::Paused)),
            state.lifecycle == Some(ActivityRecordLifecycle::Stopping), state.finishing, task_rank))
    }
    fn has_parent_for_start(&self) -> bool {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    fn is_task_overlay(&self) -> bool { ActivityRecord::is_task_overlay(self) }
    fn is_launch_into_pip(&self) -> bool { self.picture_in_picture_args.is_launch_into_pip() }
    fn launched_from_uid(&self) -> Result<i32, CallbackFailure> {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|core| core.launched_from_uid)
            .ok_or_else(|| record_boundary("ActivityRecord launch core not assigned"))
    }
    fn window_container_identity(self: Arc<Self>) -> Arc<dyn WindowContainerIdentity> { self }
    fn transition_participant(self: Arc<Self>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>, CallbackFailure> {
        Ok(self)
    }
    fn is_resumed(&self) -> bool { self.is_resumed_for_info() }
    fn should_update_configuration_for_display_changed(&self) -> Result<bool, CallbackFailure> {
        let last_reported = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).last_reported_display_id;
        Ok(last_reported != self.display_id_for_launch_power()?)
    }
    fn finish_if_possible(self: Arc<Self>, reason: &str, oom_adjustment: bool)
        -> Result<i32, CallbackFailure> {
        self.finish_if_possible_for_start(reason, oom_adjustment)
    }
    fn activity_info(&self) -> ResolvedActivity { self.info_value() }
    fn increment_launch_count_for_launch(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.launch_count = state.launch_count.wrapping_add(1);
    }
    fn launch_failed_for_launch(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_failed
    }
    fn set_launch_failed_for_launch(&self, failed: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_failed = failed;
    }
    fn clear_force_new_config_for_launch(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_new_config = false;
    }
    fn detach_from_process_after_launch_failure(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.detach_from_process()
    }
    fn request_close_transition_for_app_crash(&self) -> Result<(), CallbackFailure> {
        self.display_for_record()?.request_app_crash_transition()
    }
    fn destroy_if_possible_for_app_crash(self: Arc<Self>, reason: &str)
        -> Result<bool, CallbackFailure> {
        self.destroy_if_possible_for_start(reason)
    }
    fn set_paused_after_launch(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.set_state_for_finish(ActivityRecordLifecycle::Paused, "realStartActivityLocked")
    }
    fn log_restart_activity_for_launch(&self,
        task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        let component = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord launch fields not assigned"))?
            .short_component_name.clone();
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        // Original WM_RESTART_ACTIVITY has only these four fields, not WM_CREATE_ACTIVITY's
        // Intent data/action/type/flags. Preserve this same Record's native identity.
        let _ = write_event_array(30006, Some(&[
            EventItem::Int32(self.user_id_for_task()),
            EventItem::Int32(self as *const Self as usize as i32),
            EventItem::Int32(task.launch_task_id()), EventItem::String(&component)]));
        Ok(())
    }
    fn dispatch_pending_task_fragment_info_for_launch(&self) -> Result<(), CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?;
        if let Some(task) = task {
            if task.has_organized_task_fragment_for_visibility()? {
                return Err(record_boundary(
                    "TaskFragmentOrganizerController launch info-changed dispatch is not paired"));
            }
        }
        Ok(())
    }
    fn activity_info_reference(&self) -> Arc<Mutex<ResolvedActivity>> { Arc::clone(&self.info) }
    fn process_name(&self) -> Result<String, CallbackFailure> { self.process_name_for_launch() }
    fn intent_component(&self) -> Result<Option<ComponentName>, CallbackFailure> {
        Ok(self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.component.clone())
    }
    fn intent_reference(&self) -> Arc<Mutex<ParcelledIntent>> { Arc::clone(&self.intent) }
    fn notify_unknown_visibility_launched(self: Arc<Self>) -> Result<(), CallbackFailure> {
        let no_display = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?
            .window_style.no_display;
        if no_display { return Ok(()); }
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.display_content().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.color_controller.service.upgrade()
            .ok_or_else(|| record_boundary("ActivityRecord WMS released"))?
            .activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if !atm.is_keyguard_locked_for_launch(display.display_id_for_root()) { return Ok(()); }
        display.notify_unknown_app_launched(self)
    }
    fn activity_type(&self) -> i32 { self.activity_type_for_task() }
    fn launch_mode(&self) -> Result<i32, CallbackFailure> { self.launch_mode_for_task() }
    fn lock_task_launch_mode(&self) -> i32 { self.lock_task_launch_mode_for_task() }
    fn show_to_current_user(&self) -> Result<bool, CallbackFailure> {
        ActivityRecord::show_to_current_user(self)
    }
    fn set_delayed_resume(&self, delayed: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delayed_resume = delayed;
    }
    fn delayed_resume(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delayed_resume
    }
    fn attached_to_process(&self) -> Result<bool, CallbackFailure> {
        let process = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app.clone();
        match process {
            None => Ok(false),
            Some(process) => process.application_thread().map(|thread| thread.is_some())
                .map_err(CallbackFailure::new),
        }
    }
    fn log_start_activity(&self, event: i32,
        task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        let task = Arc::clone(task).launch_task().into_wms_task().downcast::<crate::window_manager::task::Task>()
            .map_err(|_| record_boundary("ActivityRecord.logStartActivity Task class mismatch"))?;
        let intent = self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.clone();
        let safe_data = intent.data_uri.as_deref().map(|data|
            native_framework::native_uri::Uri::parse(&data.to_utf16_vec()).to_safe_string()).transpose()?;
        let short_component = self.launch_core.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| record_boundary("ActivityRecord launch fields not assigned"))?
            .short_component_name.clone();
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        // Native object identity replaces the VM identityHashCode mechanism. It stays
        // stable for this Record's lifetime and does not manufacture an ART address.
        let native_identity = self as *const Self as usize as i32;
        let _ = write_event_array(event, Some(&[EventItem::Int32(self.user_id_for_task()),
            EventItem::Int32(native_identity), EventItem::Int32(task.task_id_for_launch()),
            EventItem::String(&short_component),
            intent.action.as_deref().map_or(EventItem::Null, EventItem::String),
            intent.mime_type.as_deref().map_or(EventItem::Null, EventItem::String),
            safe_data.as_deref().map_or(EventItem::Null, EventItem::StringUtf16),
            EventItem::Int32(intent.flags as i32)]));
        Ok(())
    }
    fn task(&self) -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
        CallbackFailure> {
        Ok(self.task_for_info().map_err(record_boundary)?
            .map(|task| task as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>))
    }
    fn into_wms_activity_record(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
    fn launch_params_persistence_identity(&self)
        -> Result<(Option<native_framework::native_intent::Utf16ComponentName>, i32,
            Option<Vec<u16>>), CallbackFailure> {
        let component = self.activity_component_for_input_sink()?;
        let affinity = self.info_value().activity_window_layout
            .and_then(|layout| layout.affinity());
        Ok((Some(native_framework::native_intent::Utf16ComponentName::from_utf16(
            component.package_name().to_utf16_vec(),
            component.class_name().to_utf16_vec())), self.user_id_for_task(),
            affinity.map(|value| value.to_utf16_vec())))
    }
    fn has_requested_vr_component(&self) -> bool {
        self.requested_vr_component.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    fn uri_permission_owner(self: Arc<Self>)
        -> Result<crate::native_uri_grants::UriPermissionOwnerReference, CallbackFailure> {
        self.uri_permission_owner_for_launch()
    }
    fn process_for_metrics(&self) -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.process_for_launch_power()
    }
    fn is_reported_drawn(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported_drawn
    }
    fn is_visible_for_metrics(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible
    }
    fn is_visible_requested_for_metrics(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_requested
    }
    fn is_app_stopped_for_metrics(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_stopped
    }
    fn component_for_metrics(&self) -> Result<ComponentName, CallbackFailure> {
        self.component_for_info().map_err(record_boundary)
    }
    fn display_sleeping_for_metrics(&self) -> Result<bool, CallbackFailure> {
        Ok(self.display_for_record()?.sleeping_for_task_info())
    }
    fn metrics_record(self: Arc<Self>) -> Arc<dyn crate::native_activity_task_manager::ActivityMetricsRecord> { self }
}

#[cfg(target_os = "android")]
impl crate::native_activity_task_manager::ActivityMetricsRecord for ActivityRecord {
    fn launched_from_package_for_metrics(&self) -> Result<Option<String>, CallbackFailure> {
        Ok(self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .launched_from_package.clone())
    }
    fn short_component_for_metrics(&self) -> Result<String, CallbackFailure> {
        self.short_component_for_pause()
    }
    fn user_id_for_metrics(&self) -> i32 { self.user_id_for_task() }
    fn style_fills_parent_for_metrics(&self) -> Result<bool, CallbackFailure> {
        Ok(self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_style.style_fills_parent)
    }
    fn starter_record(self: Arc<Self>) -> Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> { self }
    fn is_opening_for_metrics(&self) -> Result<bool, CallbackFailure> {
        self.display_for_record()?.is_opening_activity(self)
    }
    fn is_collecting_for_metrics(&self) -> Result<bool, CallbackFailure> {
        self.with_container_for_removal(|container| container.transition_controller())?
            .is_collecting_container(self)
    }
    fn is_top_running_in_display_area_for_metrics(&self) -> Result<bool, CallbackFailure> {
        let area = self.task_for_info().map_err(record_boundary)?
            .map(|task| task.display_area_for_info()).transpose().map_err(record_boundary)?
            .flatten().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(area.top_running_activity_for_resume()?.as_ref()
            .map_or(false, |top| std::ptr::eq(top.as_ref(), self)))
    }
    fn app_compat_state(&self) -> Result<i32, CallbackFailure> {
        self.app_compat_state_for_configuration(false)
    }
    fn letterbox_position_for_logging(&self) -> Result<i32, CallbackFailure> {
        LetterboxUiController::position_for_logging(self)
    }
    fn can_coalesce_with(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityMetricsRecord>)
        -> Result<bool, CallbackFailure> {
        let activity = activity.clone().starter_record().into_wms_activity_record()
            .downcast::<ActivityRecord>().map_err(|_| record_boundary("Metrics activity is not ActivityRecord"))?;
        if self.display_id_for_launch_power()? != activity.display_id_for_launch_power()?
            || self.windowing_mode_for_visibility().map_err(record_boundary)?
                != activity.windowing_mode_for_visibility().map_err(record_boundary)? { return Ok(false); }
        let last = self.task_for_info().map_err(record_boundary)?;
        let current = activity.task_for_info().map_err(record_boundary)?;
        if let (Some(last), Some(current)) = (last, current) {
            if Arc::ptr_eq(&last, &current) { return Ok(true); }
            return Ok(last.bounds_for_metrics()? == current.bounds_for_metrics()?);
        }
        Ok(self.info_value().uid == crate::native_activity_task_manager::ActivityTaskStarterRecord::launched_from_uid(activity.as_ref())?)
    }
    fn transfer_launch_identity_from(&self, previous: &Arc<dyn crate::native_activity_task_manager::ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        let previous = previous.clone().starter_record().into_wms_activity_record()
            .downcast::<ActivityRecord>().map_err(|_| record_boundary("Metrics previous activity is not ActivityRecord"))?;
        if std::ptr::eq(self, previous.as_ref()) { return Ok(()); }
        // Original setLatest: destination assignment precedes clearing each source.
        let cookie = previous.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let old = std::mem::replace(&mut *self.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner), cookie);
        drop(old);
        let old = previous.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old);
        let root = previous.launch_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let old = std::mem::replace(&mut *self.launch_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner), root);
        drop(old);
        let old = previous.launch_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old);
        Ok(())
    }
}

impl ActivityRecord {
    pub(in crate::window_manager) fn target_sdk_for_gesture_exclusion(&self)->i32{
        self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("original ActivityRecord constructor prefix").target_sdk
    }
    pub(in crate::window_manager) fn wait_for_entering_pinned_mode(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wait_for_entering_pinned_mode
    }
    pub(in crate::window_manager) fn can_affect_system_ui_flags(&self) -> Result<bool, CallbackFailure> {
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        Ok(task.can_affect_system_ui_flags() && self.is_visible()
            && self.window_configuration_for_ordering()?.windowing_mode != 2)
    }
    pub(in crate::window_manager) fn letterbox_details_for_policy(&self)
        -> Result<Option<Arc<native_framework::native_letterbox_details::LetterboxDetails>>, CallbackFailure> {
        self.letterbox_for_layout()?.details_for_policy(self)
    }

    pub(in crate::window_manager) fn is_in_letterbox_animation(&self) -> Result<bool, CallbackFailure> {
        Ok(self.needs_letterboxed_animation.load(Ordering::Relaxed) && self.is_animating(0, -1)?)
    }
    pub(in crate::window_manager) fn layout_letterbox(&self, hint: &crate::window_manager::window_state::WindowState) -> Result<(), CallbackFailure> {
        let letterbox = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| record_boundary("ActivityRecord LetterboxUiController not assigned"))?.letterbox.clone();
        letterbox.layout_letterbox(self, Some(hint))
    }
    pub(in crate::window_manager) fn update_letterbox_surface_for_window(&self, hint: &crate::window_manager::window_state::WindowState)
        -> Result<(), CallbackFailure> {
        // Evaluate getSyncTransaction before the overload's main-window guard.
        // The shared reference is captured now; its private Rust guard is not
        // held across layoutLetterbox (which reads the same sync transaction).
        let transaction = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.sync_transaction_reference();
        let transaction = transaction.owner()?;
        let letterbox = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.letterbox.clone();
        letterbox.update_letterbox_surface(self, hint, transaction)
    }
    pub(in crate::window_manager) fn service_for_window_layout(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.service_for_finish()
    }
    pub(in crate::window_manager) fn rounded_corner_transaction(&self) -> Result<PendingTransactionLease, CallbackFailure> {
        let reference = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.container.sync_transaction_reference();
        PendingTransactionLease::new(reference.owner()?).map_err(record_boundary)
    }

    pub(in crate::window_manager) fn set_frozen_before_destroy(&self, value: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frozen_before_destroy = value;
    }

    pub(in crate::window_manager) fn report_descendant_orientation_change_if_needed(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        let parent = self.parent_for_ordering();
        if let Some(parent) = parent {
            if parent.on_descendant_orientation_changed(Some(self))? {
                // ActivityRecord.task is evaluated after the upward callback, not before it.
                self.task_for_info().map_err(record_boundary)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dispatch_task_info_changed_if_needed(true)?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn fixed_rotation_transform_state(&self)
        -> Result<Option<Arc<Mutex<crate::window_manager::window_token::FixedRotationTransformState>>>, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .fixed_rotation_transform_state.clone())
    }
    pub(in crate::window_manager) fn has_fixed_rotation_transform(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fixed_rotation_transform_state()?.is_some())
    }
    pub(in crate::window_manager) fn fixed_rotation_transform_insets_state(&self)
        -> Result<Option<Arc<Mutex<native_framework::InsetsState>>>, CallbackFailure> {
        let Some(state) = self.fixed_rotation_transform_state()? else { return Ok(None); };
        let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(state.is_transforming.then(|| state.display_frames.insets_state()))
    }
    pub(in crate::window_manager) fn ime_insets_frozen_until_start_input(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_insets_frozen_until_start_input
    }
    /// Original mLastImeShown sampled when this Activity last lost its IME surface.
    pub(in crate::window_manager) fn last_ime_shown(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_ime_shown
    }
    pub(in crate::window_manager) fn clear_ime_insets_frozen_until_start_input(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_insets_frozen_until_start_input = false;
    }
    pub(in crate::window_manager) fn reported_visible_for_animation(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported_visible
    }
    pub(in crate::window_manager) fn is_finishing_fixed_rotation_transform(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fixed_rotation_transform_state()?.map_or(false, |state|
            !state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_transforming))
    }

    pub(in crate::window_manager) fn may_freeze_screen_for_orientation(&self) -> bool {
        let Some(process) = self.process_for_launch_power() else { return false; };
        !process.is_crashing() && !process.is_not_responding()
    }
    pub(in crate::window_manager) fn start_freezing_screen_for_orientation(&self) -> Result<(), CallbackFailure> {
        let controller = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.transition_controller();
        if controller.is_shell_transitions_enabled() { return Ok(()); }
        if !self.is_visible_requested() { return Ok(()); }
        // This is the same nonnull app-freeze suffix already left unpaired by
        // startFreezingScreenLocked; no empty listener/timeout substitutes for it.
        Err(record_boundary("ActivityRecord startFreezingScreen app listener/display freeze is not paired"))
    }

    pub(in crate::window_manager) fn on_cancel_fixed_rotation(self: &Arc<Self>, _original_rotation: i32)
        -> Result<(), CallbackFailure> {
        let Some(display) = self.display_for_record_nullable()? else { return Ok(()); };
        if !display.is_last_orientation_source(self)? { return Ok(()); }
        let requested = self.requested_configuration_orientation_for_launch(false)?;
        if requested != 0 && requested != display.configuration_pair_for_child().map_err(record_boundary)?.0.orientation {
            return Ok(());
        }
        display.pinned_controller_for_activity()?.on_cancel_fixed_rotation();
        self.start_freezing_screen_for_orientation()?;
        self.ensure_activity_configuration_for_visibility(0, false, false)?;
        let controller = display.transition_controller_for_activity_start()?;
        if controller.is_collecting_container(self.as_ref())? {
            let task = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let surface = task.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut sync = PendingTransactionLease::new(task.sync_transaction_for_children()?)
                .map_err(record_boundary)?;
            sync.transaction().set_matrix(&surface, 1.0, 0.0, 0.0, 1.0)?
                .set_crop(&surface, None)?.set_shadow_radius(&surface, 0.0)?.set_corner_radius(&surface, 0.0)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn allowed_touch_uid_for_input_sink(&self) -> i32 {
        self.allowed_touch_uid.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn is_in_transition_for_input_sink(&self) -> Result<bool, CallbackFailure> {
        let controller = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.transition_controller();
        controller.is_container_in_transition(self)
    }
    pub(in crate::window_manager) fn create_input_sink_surface(&self, name: &str) -> Result<Arc<SurfaceControl>, CallbackFailure> {
        let display = self.display_for_record()?;
        let service = self.service_for_finish()?;
        let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut builder = display.make_policy_child_surface_builder(&service)
            .map_err(|error| error.into_callback_failure())?;
        builder.set_container_layer().set_parent(surface).set_name(name).set_hidden(false)
            .set_callsite("ActivityRecordInputSink.createSurface")
            .build().map_err(|error| error.into_callback_failure())
    }
    pub(in crate::window_manager) fn on_parent_changed_for_launch(&self, task: &Arc<Task>, display: &Arc<DisplayContent>)
        -> Result<(), CallbackFailure> {
        // WindowContainer.onParentChanged runs only after inherited configuration.
        // ActivityRecord.showSurfaceOnCreation is false: construction does not show it.
        if self.surface_control().is_none() {
            self.create_window_token_surface(task, display)?;
        }
        let owner = task.sync_transaction_for_children()?;
        let mut transaction = PendingTransactionLease::new(owner).map_err(record_boundary)?;
        task.assign_child_layers(transaction.transaction())?;
        drop(transaction);
        self.service_for_finish()?.schedule_animation_locked()?;
        // Task.addChild rejects a previously-parented Record before this
        // first-attachment receiver, matching the original oldParent==null branch.
        let voice = task.has_voice_session_for_app_transition()?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).voice_interaction = voice;
        let mode = self.windowing_mode_for_visibility().map_err(record_boundary)?;
        self.last_reported_multi_window_mode.store(mode != 0 && mode != 1, Ordering::Relaxed);
        self.last_reported_picture_in_picture_mode.store(mode == 2, Ordering::Relaxed);
        self.update_animating_activity_registry(Some(task))
    }

    /// WindowContainer.createSurfaceControl on this same ActivityRecord/WindowToken.
    /// The parent-changed and forced addWindow receivers share the original body.
    fn create_window_token_surface(&self, task: &Arc<Task>, display: &Arc<DisplayContent>)
        -> Result<(), CallbackFailure> {
        let service = self.service_for_finish()?;
        let parent_surface = task.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut builder = display.make_policy_child_surface_builder(&service)
            .map_err(|error| error.into_callback_failure())?;
        let surface = builder.set_container_layer().set_name_utf16(&self.area_name())
            .set_parent(parent_surface)
            .set_callsite("WindowContainer.setInitialSurfaceControlProperties")
            .build().map_err(|error| error.into_callback_failure())?;
        self.set_surface_control(surface);
        self.update_surface_position_for_launch(task, display)?;
        let spec = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.last_magnification_spec();
        if let Some(spec) = spec {
            let owner = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
                .container.sync_transaction_reference();
            let owner = owner.owner()?;
            let mut transaction = PendingTransactionLease::new(owner).map_err(record_boundary)?;
            crate::window_manager::display_area::MagnificationContainer::apply_magnification_spec(
                self, transaction.transaction(), &spec)?;
        }

        Ok(())
    }

    /// Original ActivityRecord.addWindow -> WindowToken.addWindow. The actual
    /// child list is committed before its parent callbacks; errors do not roll it back.
    pub(in crate::window_manager) fn add_window(self: &Arc<Self>, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        let win = &window.window;
        if !win.is_child_window() {
            if self.surface_control().is_none() {
                let task = self.task_for_info().map_err(record_boundary)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let display = self.display_for_record()?;
                self.create_window_token_surface(&task, &display)?;
                // Original reassignLayer(getSyncTransaction()) dispatches to the
                // same physical parent, rather than the Task's transaction selector.
                let owner = self.with_container_for_removal(|container|
                    container.sync_transaction_reference())?.owner()?;
                let mut transaction = PendingTransactionLease::new(owner).map_err(record_boundary)?;
                if let Some(parent) = self.parent_for_ordering() {
                    match parent {
                        AreaParent::Task(parent) => parent.upgrade()
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .assign_child_layers(transaction.transaction())?,
                        _ => unreachable!("an ActivityRecord's WindowContainer parent is Task"),
                    }
                }
            }
            let contains = self.with_container_for_removal(|container|
                container.children().iter().any(|child|
                    std::ptr::eq(Arc::as_ptr(child).cast::<()>(), Arc::as_ptr(win).cast::<()>())))?;
            if !contains {
                if !win.is_reparenting_for_window() {
                    if let Some(parent) = win.parent_for_ordering() {
                        let mut message = "addChild: container=".to_utf16_vec();
                        message.extend(win.name());
                        message.extend(" is already a child of container=".encode_utf16());
                        match parent {
                            AreaParent::ActivityRecord(parent) => message.extend(parent.upgrade()
                                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                                .area_name()),
                            AreaParent::WindowState(parent) => message.extend(parent.upgrade()
                                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.name()),
                            _ => unreachable!("a WindowState's parent is WindowState or WindowToken"),
                        }
                        message.extend(" can't add to container=".encode_utf16());
                        message.extend(self.area_name());
                        return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
                    }
                }
                let count = self.with_container_for_removal(|container| container.children().len())?;
                let mut position = None;
                for index in 0..count {
                    let child = self.with_container_for_removal(|container|
                        container.children().get(index).cloned())?
                        .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                    let existing = child.as_window_state()
                        .expect("WindowToken children have WindowState type").retained_window_reference();
                    for (candidate, label) in [(win, "newWindow="), (&existing.window, "existingWindow=")] {
                        if !candidate.token.upgrade().and_then(|token| token.as_activity_record().cloned())
                            .as_ref().map_or(false, |token| Arc::ptr_eq(token, self)) {
                            let mut message = label.to_utf16_vec();
                            message.extend(candidate.diagnostic_string());
                            message.extend(" is not a child of token=".encode_utf16());
                            message.extend(self.diagnostic_string()?.encode_utf16());
                            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
                        }
                    }
                    let first = win.window_type();
                    let second = existing.window.window_type();
                    // Preserve the original ordered base/starting-window comparator branches.
                    #[allow(clippy::if_same_then_else, clippy::needless_bool)]
                    let greater = if first == 1 && second != 1 { false }
                        else if first != 1 && second == 1 { true }
                        else if first == 3 && second != 3 { true }
                        else if first != 3 && second == 3 { false }
                        else { true };
                    if !greater { position = Some(index as i32); break; }
                }
                let child: Arc<dyn DisplayAreaObject> = win.clone();
                self.with_container_for_removal(|container| {
                    if let Some(position) = position { container.insert_child(child, position); }
                    else { container.add_child(child); }
                })?;
                win.set_window_parent(Some(AreaParent::ActivityRecord(Arc::downgrade(self))))?;
                self.service_for_finish()?.set_windows_changed_for_token();
            }
        }
        self.check_keyguard_flags_changed()
    }

    pub(in crate::window_manager) fn detach_task_parent_for_finish(self: &Arc<Self>, old: &Arc<Task>)
        -> Result<(), CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(parent);
        let task = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(task);
        if self.layer_state()?.has_animator_leash() {
            return Err(record_boundary("ActivityRecord setParent(null) SurfaceAnimator.cancelAnimation is not paired"));
        }
        let (sync_state, display) = {
            let token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let token = token.as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?;
            (token.container.sync_state(), token.container.display_content().map_err(record_boundary)?)
        };
        if sync_state != crate::window_manager::window_container_sync::SYNC_NONE {
            let own_group = self.container_own_group()?;
            let (group, destination) = if let Some(destination) = old.sync_transaction_for_detaching_child()? {
                let group = match own_group {
                    Some(group) => group,
                    None => old.inherited_sync_group()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
                };
                (group, destination)
            } else {
                let group = own_group.ok_or_else(|| native_throwable_sdk::illegal_state_message(
                    Some(&"This activity is in sync mode without a sync group".to_utf16_vec())))?;
                let destination = group.orphan_transaction();
                (group, destination)
            };
            let mut transaction = PendingTransactionLease::new(destination).map_err(record_boundary)?;
            self.finish_sync(transaction.transaction(), group.as_ref(), true)?;
        }
        if self.is_persistable_for_task() {
            let task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask> = old.clone();
            self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?.notify_task_persister_for_finish(&task)?;
        }
        if let Some(display) = display { display.remove_closing_activity_for_finish(self)?; }
        self.update_animating_activity_registry(None)?;
        // Original null-parent configuration propagation is empty; color/input
        // updates also return immediately after this same surface was removed.
        if self.surface_control().is_some() {
            return Err(record_boundary("ActivityRecord detached live surface color/input updates are not paired"));
        }
        old.cleanup_activity_references_for_finish(self)?;
        let old_token = self.requested_launching_task_fragment_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old_token);
        Ok(())
    }

    pub(in crate::window_manager) fn update_animating_activity_registry(&self, task: Option<&Arc<Task>>) -> Result<(), CallbackFailure> {
        let next = task.map(|task| task.root_task_for_launch_ticks().map_err(record_boundary)
            .map(|root| root.animating_registry())).transpose()?;
        let old = self.animating_activity_registry.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(old) = old {
            let old = old.upgrade().ok_or_else(|| record_boundary("Activity animation registry root released"))?;
            if !next.as_ref().map_or(false, |next| Arc::ptr_eq(&old, next)) { old.notify_finished(self)?; }
        }
        *self.animating_activity_registry.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            next.as_ref().map(Arc::downgrade);
        Ok(())
    }

    fn update_surface_position_for_launch(&self, task: &Task, display: &DisplayContent)
        -> Result<(), CallbackFailure> {
        let Some(surface) = self.surface_control() else { return Ok(()); };
        let (previous, previous_rotation, has_leash, controller, owner, configuration) = {
            let token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let token = token.as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?;
            let (previous, rotation, has_leash) = token.container.surface_position_state();
            (previous, rotation, has_leash, token.container.transition_controller(),
                token.container.sync_transaction_reference(), token.container.full_configuration())
        };
        let owner = owner.owner()?;
        if has_leash { return Ok(()); }
        let parent = task.configuration_pair().map_err(record_boundary)?.0;
        let bounds = display.closing_changing_bounds_for_container(self)?
            .unwrap_or(configuration.window.bounds);
        let x = bounds.left.wrapping_sub(parent.window.bounds.left);
        let y = bounds.top.wrapping_sub(parent.window.bounds.top);
        let rotation = native_framework::delta_rotation(
            configuration.window.display_rotation, parent.window.display_rotation);
        if previous == (x, y) && previous_rotation == rotation { return Ok(()); }
        let mut transaction = PendingTransactionLease::new(owner.clone()).map_err(record_boundary)?;
        transaction.transaction().set_position(&surface, x as f32, y as f32)?;
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.commit_surface_position(x, y);
        if controller.is_shell_transitions_enabled() && !controller.use_shell_transitions_rotation()
            && (rotation != 0 || rotation != previous_rotation) {
            let relative = crate::window_manager::display_area::RelativeSurfaceRotation {
                delta: rotation, display_rotation: configuration.window.display_rotation,
                parent_bounds: parent.window.bounds,
            };
            relative.apply(transaction.transaction(), &surface, (x, y), &owner, || self.pending_transaction())?;
        }
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.commit_delta_rotation(rotation);
        Ok(())
    }

    fn post_activity_usage_event(&self, event: i32) -> Result<(), CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?;
        let (task_root, task_id) = match task {
            Some(task) => (
                task.root_activity_for_launch()?.map(|record| record.component_for_info())
                    .transpose().map_err(record_boundary)?,
                task.task_id_for_launch(),
            ),
            None => (None, -1),
        };
        let component = self.component_for_info().map_err(record_boundary)?;
        let activity_id = native_framework::native_activity_manager_internal_client::ActivityUsageId {
            task_id, token: self.shareable_activity_token.clone(),
        };
        self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.post_activity_usage_stats(
                component, self.user_id_for_task(), event,
                self.token.clone(), task_root, activity_id)
    }

    fn post_battery_activity_usage(&self, resumed: bool) -> Result<(), CallbackFailure> {
        let component = self.component_for_info().map_err(record_boundary)?;
        let uid = self.info_value().uid;
        self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.post_activity_battery_stats(
                component, uid, self.user_id_for_task(), resumed)
    }

    fn finish_activity_results_for_start(&self) -> Result<(), CallbackFailure> {
        self.finish_activity_results_with_result(0, None, None)
    }

    fn finish_activity_results_with_result(&self, _result_code: i32,
        _data: Option<&ParcelledIntent>, _grants: Option<&crate::native_uri_grants::NeededUriGrants>)
        -> Result<(), CallbackFailure> {
        if self.result_to.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(record_boundary("ActivityRecord resultTo cross-user/grant delivery receiver is not paired"));
        }
        // No PendingIntentRecord results can be registered on this pre-client
        // Home constructor path. Its resultTo is explicitly null in Builder.
        let results = self.results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(results);
        let intents = self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(intents);
        self.set_saved_state(None);
        Ok(())
    }

    pub(in crate::window_manager) fn set_state_for_finish(self: &Arc<Self>, lifecycle: ActivityRecordLifecycle, reason: &str)
        -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.lifecycle == Some(lifecycle) { return Ok(()); }
            state.lifecycle = Some(lifecycle);
        }
        if let Some(task) = self.task_for_info().map_err(record_boundary)? {
            task.on_activity_state_changed_for_finish(self, lifecycle, reason)?;
        }
        if lifecycle == ActivityRecordLifecycle::Stopping
            && !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sleeping
            && !self.has_parent_for_start() {
            log::warn!("Attempted to notify stopping on non-existing app token: {:?}", self.token);
            return Ok(());
        }
        // Original updateVisibleForServiceConnection is an unconditional scalar
        // update, including the null-app branch. Process callbacks follow it.
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.visible_for_service_connection = state.visible_requested
                || matches!(lifecycle, ActivityRecordLifecycle::Resumed | ActivityRecordLifecycle::Pausing);
        }
        {
            let process = self.process_for_launch_power();
            if let Some(process) = process.as_ref() {
                self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                    .map_err(CallbackFailure::new)?
                    .on_process_activity_state_changed(Arc::clone(process), false)?;
            }
        }
        // The synchronous Supervisor callback may re-enter this Record. Each switch
        // use below reads app again rather than retaining its preceding callback app.
        match lifecycle {
            ActivityRecordLifecycle::Resumed => {
                self.post_battery_activity_usage(true)?;
                self.post_activity_usage_event(1)?;
                self.on_started_process_and_content_capture()?;
            }
            ActivityRecordLifecycle::Started => {
                self.on_started_process_and_content_capture()?;
            }
            ActivityRecordLifecycle::Paused => {
                self.post_battery_activity_usage(false)?;
                self.post_activity_usage_event(2)?;
            }
            ActivityRecordLifecycle::Stopped => self.post_activity_usage_event(23)?,
            ActivityRecordLifecycle::Destroyed => {
                let visible = {
                    let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.visible || state.visible_requested
                };
                if self.process_for_launch_power().is_some() && visible {
                    self.post_battery_activity_usage(false)?;
                }
                self.post_activity_usage_event(24)?;
                // DESTROYED falls through after the Usage call; read app at this
                // later original point, outside every Record storage borrow.
                if let Some(process) = self.process_for_launch_power()
                    .filter(|process| !process.has_activities()) {
                    process.update_process_info(true, false, true, false)?;
                }
            }
            ActivityRecordLifecycle::Destroying => {
                if let Some(process) = self.process_for_launch_power()
                    .filter(|process| !process.has_activities()) {
                    process.update_process_info(true, false, true, false)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn on_started_process_and_content_capture(&self) -> Result<(), CallbackFailure> {
        if let Some(process) = self.process_for_launch_power() {
            process.update_process_info(false, true, true, true)?;
        }
        if let Some(service) = crate::native_content_capture_internal::get() {
            let component = self.component_for_info().map_err(record_boundary)?;
            let task_id = self.task_for_info().map_err(record_boundary)?
                .map_or(-1, |task| task.task_id_for_launch());
            service.notify_activity_event(self.user_id_for_task(), &component, 10000,
                task_id, &self.shareable_activity_token)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn complete_resume_for_launch(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let was_visible = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).visible_requested;
        self.set_visibility_for_finish(true)?;
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        if !was_visible { atm.set_app_visibilities_changed_since_last_pause(true); }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).idle = false;
        let results = self.results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(results);
        let last = self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(|intents| intents.last().cloned());
        if let Some(last) = last {
            let retired = std::mem::replace(&mut *self.last_new_intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), last);
            drop(retired);
        }
        let intents = self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(intents);
        if self.activity_type_for_task() == 2 {
            let task = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let bottom = crate::native_activity_task_manager::ActivityTaskStarterTask::
                bottom_most_activity_for_launch(task.as_ref())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            atm.update_home_process_for_launch(bottom.window_process())?;
        }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now_visible {
            atm.stop_waiting_for_activity_visible(self.clone())?;
        }
        atm.schedule_idle_timeout_for_finish(self.clone())?;
        atm.report_resumed_activity_for_launch(self.clone())?;
        self.change_key_dispatching(false)?;
        let root = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .root_task_for_launch_ticks().map_err(record_boundary)?;
        atm.clear_no_animation_activities_for_resume();
        let options = self.returning_options.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(options);
        if self.can_turn_screen_on_for_resume()? { atm.wake_up_for_launch("turnScreenOnFlag")?; }
        else { root.check_ready_for_sleep_for_finish()?; }
        Ok(())
    }

    fn destroy_immediately_for_start(self: &Arc<Self>, reason: &str) -> Result<bool, CallbackFailure> {
        if matches!(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle,
            Some(ActivityRecordLifecycle::Destroying | ActivityRecordLifecycle::Destroyed)) { return Ok(false); }
        let task = self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.write_finish_event(30018, &task, reason)?;
        self.cleanup_before_destroy_for_finish(false, false)?;
        let process = self.process_for_launch_power();
        let mut removed = false;
        if let Some(process) = process {
            let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
            process.remove_activity(&projection, true)?;
            if !process.has_activities() {
                self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                    .map_err(CallbackFailure::new)?.clear_heavy_weight_process_if_equals(&process)?;
            }
            let (finishing, config_changes) = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (state.finishing, state.config_change_flags)
            };
            let request = native_application_thread_client::DestroyActivityRequest {
                finished: finishing, config_changes,
            };
            // The nullable thread is dereferenced within the original try, not at hasProcess.
            let scheduled = match process.application_thread().map_err(CallbackFailure::new)? {
                None => {
                    let failure = native_throwable_sdk::null_pointer_failure();
                    let exception = has_original_exception_fact(&failure);
                    Err((failure, exception))
                }
                Some(thread) => native_application_thread_client::schedule_destroy_activity(
                    &thread, Some(&self.token), request).map_err(|status| {
                        let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                        let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                        let exception = remote || has_original_exception_fact(&failure);
                        (failure, exception)
                    }),
            };
            let mut skip_destroy = false;
            if let Err((failure, exception)) = scheduled {
                if !exception { return Err(failure); }
                if finishing {
                    self.remove_from_history_for_start(&format!("{reason} exceptionInScheduleDestroy"))?;
                    removed = true;
                    skip_destroy = true;
                }
                // Exception is ignored for a non-finishing Record; process-death owns cleanup.
                drop(failure);
            }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now_visible = false;
            if finishing && !skip_destroy {
                self.set_state_for_finish(ActivityRecordLifecycle::Destroying,
                    "destroyActivityLocked. finishing and not skipping destroy")?;
                self.schedule_destroy_timeout()?;
            } else {
                self.set_state_for_finish(ActivityRecordLifecycle::Destroyed,
                    "destroyActivityLocked. not finishing or skipping destroy")?;
                self.detach_from_process()?;
            }
        } else if self.is_finishing() {
            self.remove_from_history_for_start(&format!("{reason} hadNoApp"))?;
            removed = true;
        } else {
            self.set_state_for_finish(ActivityRecordLifecycle::Destroyed,
                "destroyActivityLocked. not finishing and had no app")?;
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).config_change_flags = 0;
        Ok(removed)
    }

    fn schedule_destroy_timeout(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.schedule_activity_timeout(ActivityTimeoutKind::Destroy, 10_000, self.destroy_timeout_callback)
    }

    fn schedule_activity_timeout(
        self: &Arc<Self>,
        kind: ActivityTimeoutKind,
        delay_ms: u64,
        callback: native_framework::native_handler_runtime::CallbackToken,
    ) -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::MessageOptions;
        static DISPATCHER: OnceCell<Arc<ActivityTimeoutDispatcher>> = OnceCell::new();
        let service = self.service_for_finish()?;
        let atms = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        let handler = atms.activity_idle_launch_handler();
        let event = ActivityTimeout { kind, record: Arc::clone(self), service, atms };
        let dispatcher = Arc::clone(DISPATCHER.get_or_init(|| Arc::new(ActivityTimeoutDispatcher)));
        match handler.typed(dispatcher).send_delayed(event, delay_ms,
            MessageOptions { callback_token: Some(callback), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn lifecycle_for_pause(&self) -> Option<ActivityRecordLifecycle> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle
    }

    pub(in crate::window_manager) fn set_will_close_or_enter_pip(&self, value: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .will_close_or_enter_pip = value;
    }

    pub(in crate::window_manager) fn will_close_or_enter_pip(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).will_close_or_enter_pip
    }

    pub(in crate::window_manager) fn is_no_history_for_pause(&self) -> bool {
        self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.flags
            & 0x4000_0000 != 0 || self.info_value().flags & 0x80 != 0
    }

    fn log_stop_state(&self, priority: i32, hash: i32) -> Result<(), CallbackFailure> {
        if native_protolog_owner::wm_debug_states_enabled() {
            let record = self.diagnostic_string()?.to_utf16_vec();
            native_protolog_owner::log_wm_debug_states(priority, hash, &[Some(&record)])?;
        }
        Ok(())
    }

    fn schedule_stop_timeout(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.schedule_activity_timeout(ActivityTimeoutKind::Stop, 11_000, self.stop_timeout_callback)
    }

    fn stop_if_possible(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let root_task = self.root_task_for_app_transition()?;
        if self.is_no_history_for_pause() && !self.is_finishing() {
            let root_task = root_task.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !root_task.should_sleep_activities_for_info().map_err(record_boundary)? {
                self.log_stop_state(3, -1_136_139_407)?;
                if self.finish_if_possible_for_start("stop-no-history", false)? != 0 {
                    self.change_key_dispatching(false)?;
                    return Ok(());
                }
            } else { self.log_stop_state(3, 485_170_982)?; }
        }
        if !ActivityTaskStarterRecord::attached_to_process(self.as_ref())? { return Ok(()); }
        self.change_key_dispatching(false)?;
        // Original try covers logging, setState, the event, Binder send and post.
        // A checked remote exception is a fact before Status conversion; an opaque
        // failure or Error never becomes a stopped ACK through this catch.
        let mut remote_exception = false;
        let scheduled: Result<(), CallbackFailure> = (|| {
            self.log_stop_state(2, 189_628_502)?;
            self.set_state_for_finish(ActivityRecordLifecycle::Stopping, "stopIfPossible")?;
            let component = self.short_component_for_pause()?;
            use native_framework::native_event_log_client::{EventItem, write_event_array};
            let _ = write_event_array(30048, Some(&[EventItem::Int32(self.user_id_for_task()),
                EventItem::Int32(self.as_ref() as *const Self as usize as i32),
                EventItem::String(&component)]));
            let process = self.process_for_launch_power().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let thread = process.application_thread().map_err(CallbackFailure::new)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let changes = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).config_change_flags;
            native_application_thread_client::schedule_stop_activity(&thread, Some(&self.token), changes)
                .map_err(|status| {
                    remote_exception = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                    native_framework::native_binder_death::failure::status_to_callback_failure(status)
                })?;
            self.schedule_stop_timeout()
        })();
        if let Err(original) = scheduled {
            if !remote_exception && !native_throwable_sdk::is_exception(&original) { return Err(original); }
            let tag = "ActivityTaskManager".to_utf16_vec();
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&original) {
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &tag,
                    &"Exception thrown during pause".to_utf16_vec(), readout)
                }.map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
            } else {
                native_framework::native_log_output::record_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &tag,
                    &format!("Exception thrown during pause: {original}").to_utf16_vec());
            }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_stopped = true;
            self.log_stop_state(2, 306_524_472)?;
            self.set_state_for_finish(ActivityRecordLifecycle::Stopped, "stopIfPossible")?;
            if self.defer_relaunch_until_paused_for_finish() { self.destroy_immediately_for_start("stop-except")?; }
        }
        Ok(())
    }

    fn activity_stopped_locked(self: &Arc<Self>,
        state: Option<native_framework::native_bundle_object::BundleReference>,
        persistent: Option<native_framework::native_persistable_bundle::PersistableBundle>,
        description: Option<native_framework::native_application_abi::Reference>)
        -> Result<(), CallbackFailure> {
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        atm.activity_idle_launch_handler().remove_callbacks(self.stop_timeout_callback, None);
        let is_stopping = self.lifecycle_for_pause() == Some(ActivityRecordLifecycle::Stopping);
        if !is_stopping && self.lifecycle_for_pause() != Some(ActivityRecordLifecycle::RestartingProcess) {
            let message = format!("Activity reported stop, but no longer stopping: {} {}",
                self.diagnostic_string()?, self.lifecycle_name_for_stop());
            native_framework::native_log_output::info_nullable(native_framework::native_log_output::SYSTEM,
                Some(&"ActivityTaskManager".to_utf16_vec()),
                Some(&message.to_utf16_vec()))?;
            return Ok(());
        }
        if let Some(persistent) = persistent {
            let previous = std::mem::replace(&mut *self.persistent_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), Some(persistent));
            drop(previous);
            let task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask> =
                self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            atm.notify_task_persister_for_finish(&task)?;
        }
        if let Some(state) = state {
            self.set_saved_state(Some(state));
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_count = 0;
            self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set_last_description_for_stop(description)?;
        }
        if native_protolog_owner::wm_debug_states_enabled() {
            let record = self.diagnostic_string()?.to_utf16_vec();
            let icicle = self.saved_state_for_launch().map_or_else(
                || Ok("null".to_utf16_vec()), |state| state.diagnostic_string_utf16())?;
            native_protolog_owner::log_wm_debug_states(4, -172_326_720, &[Some(&record), Some(&icicle)])?;
        }
        if is_stopping {
            self.log_stop_state(2, -1_305_791_032)?;
            self.set_state_for_finish(ActivityRecordLifecycle::Stopped, "activityStopped")?;
        }
        {
            let mut fields = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.app_stopped = true;
            fields.first_window_drawn = false;
        }
        self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .clear_last_recents_transaction_for_stop()?;
        self.display_for_record()?.pinned_controller_for_activity()?
            .on_activity_hidden(&self.component_for_info().map_err(record_boundary)?)?;
        self.display_for_record()?.notify_unknown_app_removed(self)?;
        if self.is_client_visible()? { self.set_client_visibility_for_finish(false)?; }
        self.destroy_surfaces_for_animation()?;
        self.remove_starting_window_after_drawn()?;
        if self.is_finishing() { self.abort_and_clear_options_for_finish()?; }
        else if self.defer_relaunch_until_paused_for_finish() {
            self.destroy_immediately_for_start("stop-config")?;
            self.service_for_finish()?.root_for_animator().map_err(record_boundary)?
                .resume_focused_tasks_for_launch(None, None, None, false)?;
        } else {
            let visible_time = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_visible_time;
            atm.update_previous_process_for_stop(self.process_for_launch_power(), visible_time)?;
        }
        atm.check_ready_for_sleep(true)
    }

    fn lifecycle_name_for_stop(&self) -> &'static str {
        match self.lifecycle_for_pause() {
            None => "null", Some(ActivityRecordLifecycle::Initializing) => "INITIALIZING",
            Some(ActivityRecordLifecycle::Started) => "STARTED", Some(ActivityRecordLifecycle::Resumed) => "RESUMED",
            Some(ActivityRecordLifecycle::Pausing) => "PAUSING", Some(ActivityRecordLifecycle::Paused) => "PAUSED",
            Some(ActivityRecordLifecycle::Stopping) => "STOPPING", Some(ActivityRecordLifecycle::Stopped) => "STOPPED",
            Some(ActivityRecordLifecycle::Finishing) => "FINISHING", Some(ActivityRecordLifecycle::Destroying) => "DESTROYING",
            Some(ActivityRecordLifecycle::Destroyed) => "DESTROYED", Some(ActivityRecordLifecycle::RestartingProcess) => "RESTARTING_PROCESS",
        }
    }

    // The original TaskFragment try encloses the real event, nullable app/thread dereference
    // and synchronous lifecycle Binder send. A checked RemoteException is a positive fact
    // before conversion; arbitrary opaque Native failures are not catch(Exception).
    pub(in crate::window_manager) fn schedule_pause_transaction(&self, user_leaving: bool,
        pause_immediately: bool, auto_entering_pip: bool, reason: &str)
        -> Result<(), (CallbackFailure, bool)> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pause_schedule_pending_for_pip = false;
        let component = self.short_component_for_pause().map_err(|failure| {
            let exception = has_original_exception_fact(&failure); (failure, exception)
        })?;
        let leaving = format!("userLeaving={user_leaving}");
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(30013, Some(&[EventItem::Int32(self.user_id_for_task()),
            EventItem::Int32(self as *const Self as usize as i32), EventItem::String(&component),
            EventItem::String(&leaving), EventItem::String(reason)]));
        self.send_pause_transaction(user_leaving, pause_immediately, auto_entering_pip)
    }

    // ActivityRecord.makeActiveIfNeeded emits its event outside catch(Exception), unlike
    // TaskFragment.schedulePauseActivity. Only the Binder/application dereferences are shared.
    fn send_pause_transaction(&self, user_leaving: bool, pause_immediately: bool,
        auto_entering_pip: bool) -> Result<(), (CallbackFailure, bool)> {
        let process = self.process_for_launch_power().ok_or_else(|| {
            let failure = native_throwable_sdk::null_pointer_failure(); (failure, true)
        })?;
        let thread = process.application_thread().map_err(CallbackFailure::new)
            .map_err(|failure| {
                let exception = has_original_exception_fact(&failure); (failure, exception)
            })?.ok_or_else(|| {
                let failure = native_throwable_sdk::null_pointer_failure(); (failure, true)
            })?;
        let (finished, config_changes) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.finishing, state.config_change_flags)
        };
        native_application_thread_client::schedule_pause_activity(&thread, Some(&self.token),
            native_application_thread_client::PauseActivityRequest { finished, user_leaving,
                config_changes, dont_report: pause_immediately, auto_entering_pip })
            .map_err(|status| {
                let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                let exception = remote || has_original_exception_fact(&failure);
                (failure, exception)
            })
    }

    pub(in crate::window_manager) fn short_component_for_pause(&self) -> Result<String, CallbackFailure> {
        Ok(self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord launch core not assigned"))?
            .short_component_name.clone())
    }

    pub(in crate::window_manager) fn schedule_pause_timeout(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pause_time =
            native_framework::native_handler_runtime::uptime_millis() as i64;
        self.schedule_activity_timeout(ActivityTimeoutKind::Pause, 500, self.pause_timeout_callback)
    }

    pub(in crate::window_manager) fn change_key_dispatching_for_pause(&self, paused: bool) -> Result<(), CallbackFailure> {
        self.change_key_dispatching(paused)
    }

    pub(in crate::window_manager) fn stop_freezing_screen_after_pause(&self, force: bool) -> Result<(), CallbackFailure> {
        let stop = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if force || state.frozen_before_destroy { state.frozen_before_destroy = false; true }
            else { false }
        };
        if !stop || self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            return Ok(());
        }
        self.stop_freezing_screen_for_removal(true, force)
    }

    fn activity_paused_locked(self: &Arc<Self>, _timeout: bool) -> Result<(), CallbackFailure> {
        let wm = self.service_for_finish()?;
        let atm = wm.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if let Some(fragment) = self.task_for_info().map_err(record_boundary)? {
            atm.activity_idle_launch_handler().remove_callbacks(self.pause_timeout_callback, None);
            let pausing = fragment.pausing_activity()?;
            if pausing.as_ref().map_or(false, |record| Arc::ptr_eq(record, self)) {
                atm.defer_window_layout_for_launch()?;
                let result = fragment.complete_pause_for_finish(true, None);
                // Original finally: continuation failure replaces the completePause failure.
                atm.continue_window_layout_for_launch()?;
                return result;
            }
            let component = self.short_component_for_pause()?;
            let pausing_component = match pausing {
                Some(pausing) => pausing.short_component_for_pause()?, None => "(none)".into(),
            };
            use native_framework::native_event_log_client::{EventItem, write_event_array};
            let _ = write_event_array(30012, Some(&[EventItem::Int32(self.user_id_for_task()),
                EventItem::Int32(self.as_ref() as *const Self as usize as i32),
                EventItem::String(&component), EventItem::String(&pausing_component)]));
            if self.lifecycle_for_pause() == Some(ActivityRecordLifecycle::Pausing) {
                self.set_state_for_finish(ActivityRecordLifecycle::Paused, "activityPausedLocked")?;
                if self.is_finishing() { self.complete_finishing_for_finish(true, "activityPausedLocked")?; }
            }
        }
        self.display_for_record()?.handle_activity_size_compat_mode_after_pause(self)?;
        wm.root_for_animator().map_err(record_boundary)?.ensure_activity_visibility_for_finish(true)
    }

    fn activity_destroyed_locked(self: &Arc<Self>, reason: &str) -> Result<(), CallbackFailure> {
        let wm = self.service_for_finish()?;
        let atm = wm.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        // Removal precedes state validation, including invalid ACKs.
        atm.activity_idle_launch_handler().remove_callbacks(self.destroy_timeout_callback, None);
        if !matches!(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle,
            Some(ActivityRecordLifecycle::Destroying | ActivityRecordLifecycle::Destroyed)) {
            let message: Vec<u16> = format!(
                "Reported destroyed for activity that is not destroying: token={:?}", self.token)
                .to_utf16_vec();
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        let task = self.task_for_info().map_err(record_boundary)?;
        let projection = task.as_ref().map(|task|
            task.clone() as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>);
        atm.kill_task_processes_on_destroyed_if_needed(projection.as_ref())?;
        if self.is_in_root_task_for_token()? {
            self.cleanup_before_destroy_for_finish(true, false)?;
            self.remove_from_history_for_start(reason)?;
        }
        wm.root_for_animator().map_err(record_boundary)?
            .resume_focused_tasks_for_launch(None, None, None, false)?;
        Ok(())
    }

    fn cleanup_before_destroy_for_finish(self: &Arc<Self>, clean_services: bool, set_state: bool)
        -> Result<(), CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        task.cleanup_activity_references_for_finish(self)?;
        let parent = self.last_parent_before_pip.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if parent.is_some() {
            return Err(record_boundary("ActivityRecord.clearLastParentBeforePip original Task child slot is not paired"));
        }
        let clean_splash = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.handle_exit_splash_screen.load(Ordering::Relaxed) && !state.starting_moved
                && matches!(state.transferring_splash_screen_state, 0 | 3)
        };
        if clean_splash {
            return Err(record_boundary("ActivityRecord positive cleanUpSplashScreen TaskOrganizer callback is not paired"));
        }
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.defer_relaunch_until_paused = false;
            state.preserve_window_on_deferred_relaunch = false;
            state.frozen_before_destroy = false;
        }
        if set_state {
            self.set_state_for_finish(ActivityRecordLifecycle::Destroyed, "cleanUp")?;
            self.detach_from_process()?;
        }
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
        atm.cleanup_activity_for_finish(&projection)?;
        // cleanUp(true,false) disconnects services before cancelling timeouts and
        // clearRelaunching. A failed disconnect must leave that latter prefix untouched.
        if clean_services { self.clean_up_activity_services()?; }
        self.remove_timeouts_for_finish()?;
        self.clear_relaunching_for_removal()?;
        Ok(())
    }

    /// Original ordinary process-death predicate and same-state cleanUp(true,true). The
    /// retained Record can survive with saved state; finishing/no-state records are removed.
    fn handle_app_died_for_finish(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let remove = if native_framework::native_process_uid::is_sdk_sandbox_uid(self.info_value().uid) {
            true
        } else {
            let (relaunch, launches, finishing, lifecycle, visible) = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (state.relaunch_reason, state.launch_count, state.finishing, state.lifecycle,
                    state.visible_requested)
            };
            if matches!(relaunch, 1 | 2) && launches < 3 && !finishing {
                false
            } else {
                let state_not_needed = self.launch_core.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.state_not_needed;
                if (!self.has_saved_state() && !state_not_needed
                    && lifecycle != Some(ActivityRecordLifecycle::RestartingProcess)) || finishing {
                    true
                } else {
                    !visible && launches > 2 && self.last_launch_time.load(Ordering::Relaxed)
                        > (native_framework::native_handler_runtime::uptime_millis() as i64).wrapping_sub(60_000)
                }
            }
        };
        if remove && (!self.is_finishing()
            || self.process_for_launch_power().as_ref().map_or(false, |app| app.is_removed())) {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "ActivityTaskManager", &format!("Force removing {}: app died, no saved state", self.diagnostic_string()?));
            if let Some(task) = self.task_for_info().map_err(record_boundary)? {
                self.write_finish_event(30001, &task, "proc died without state saved")?;
            } else {
                use native_framework::native_event_log_client::{EventItem, write_event_array};
                let component = self.short_component_for_pause()?;
                let _ = write_event_array(30001, Some(&[EventItem::Int32(self.user_id_for_task()),
                    EventItem::Int32(self.as_ref() as *const Self as usize as i32), EventItem::Int32(-1),
                    EventItem::String(&component), EventItem::String("proc died without state saved")]));
            }
        }
        let task = self.task_for_info().map_err(record_boundary)?;
        let wm = self.service_for_finish()?;
        let transition = wm.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.get_transition_controller();
        if remove && task.as_ref().map(|task| task.children_for_ordering().map(|children| children.len() == 1))
            .transpose()?.unwrap_or(false) {
            transition.request_close_transition_for_start(task.as_ref().expect("same task").clone())?;
        } else { transition.request_close_transition_for_start(self.clone())?; }
        self.cleanup_before_destroy_for_finish(true, true)?;
        if remove {
            if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
                && self.is_visible() {
                if let Some(task) = task.as_ref() {
                    if let Some(top) = task.top_running_activity_for_launch(false)? {
                        if !top.is_visible() && top.should_be_visible_for_finish()? {
                            return Err(record_boundary("ActivityRecord app-death transferStartingWindow receiver is not paired"));
                        }
                    }
                }
            }
            self.remove_from_history_for_start("appDied")?;
        }
        Ok(())
    }

    fn remove_from_history_for_start(self: &Arc<Self>, _reason: &str) -> Result<(), CallbackFailure> {
        self.finish_activity_results_for_start()?;
        self.make_finishing_for_start()?;
        let in_history = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = state.in_history;
            state.in_history = false;
            previous
        };
        if in_history { self.abort_and_clear_options_for_finish()?; }
        self.remove_timeouts_for_finish()?;
        self.set_state_for_finish(ActivityRecordLifecycle::Destroyed, "removeFromHistory")?;
        // Attached records remove their same WPC association before app is cleared.
        self.detach_from_process()?;
        self.change_key_dispatching(false)?;
        self.display_for_record()?.remove_app_token_for_finish(&self.token)?;
        // removeFromHistory repeats the original idempotent holder cleanup at this
        // later point, after token removal but before URI permission revocation.
        self.clean_up_activity_services()?;
        self.remove_uri_permissions_locked()?;
        Ok(())
    }

    pub(in crate::window_manager) fn service_for_finish(&self) -> Result<Arc<crate::window_manager::wms_instance::WindowManagerService>, CallbackFailure> {
        self.color_controller.service.upgrade().ok_or_else(|| record_boundary("ActivityRecord WMS released"))
    }

    fn get_or_create_service_connections_holder(self: &Arc<Self>) -> Result<Arc<dyn
        native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>, CallbackFailure> {
        let _monitor = self.service_connections_monitor.enter();
        let holder = {
            let mut slot = self.service_connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.get_or_insert_with(|| crate::window_manager::activity_service_connections_holder::ActivityServiceConnectionsHolder::new(
                self.service_connections_monitor.clone())).clone()
        };
        let service = self.service_for_finish()?;
        let atms = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        Ok(holder.reference(self.clone(), service, atms))
    }

    fn clean_up_activity_services(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _monitor = self.service_connections_monitor.enter();
        let holder = self.service_connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(holder) = holder else { return Ok(()); };
        let service = self.service_for_finish()?;
        let atms = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        holder.disconnect(self.clone(), service, atms)?;
        // Only a successful original post/early-return clears the member. The posted
        // whole holder reference remains rooted after this inward member is removed.
        let old = self.service_connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old);
        Ok(())
    }

    pub(in crate::window_manager) fn visible_for_service_connection(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_for_service_connection
    }
    pub(in crate::window_manager) fn pid_for_service_connection(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app.clone()
            .map_or(-1, |process| process.pid())
    }

    pub(in crate::window_manager) fn on_removed_from_display(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.removing_from_display { return Ok(()); }
            state.removing_from_display = true;
        }
        crate::window_manager::release_check::removed("ActivityRecord", self, || self.short_component_for_pause().unwrap_or_default());
        let display = self.display_for_record()?;
        let service = self.service_for_finish()?;
        display.remove_opening_activity(self)?;
        display.notify_unknown_app_removed(self)?;
        service.snapshot_controller_for_activity()?.on_app_removed(self)?;
        let atm = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        atm.notify_activity_removed_for_finish(self.clone())?;
        let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
        atm.remove_stopping_activity_for_finish(&projection);
        let cleanup = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord letterbox not assigned"))?.letterbox.cleanup();
        LetterboxUiController::destroy(&cleanup)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).waiting_to_show = false;
        let mut delayed = self.is_animating(1 | 2 | 4, 1 | 16)?;
        if display.is_closing_activity(self)? { delayed = true; }
        else if display.app_transition_is_set_for_record()? {
            display.add_closing_activity(self.clone())?;
            delayed = true;
        } else if display.transition_controller_for_activity_start()?.in_transition() { delayed = true; }
        if delayed { self.set_visible_requested_for_removal(false)?; }
        else { self.commit_visibility_for_removal(false, true, false)?; }
        display.transition_controller_for_activity_start()?.collect_transition_participant(self.clone(), false)?;
        if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            self.remove_starting_window_after_drawn()?;
        }
        if self.is_animating(1 | 2, 1)? { display.add_no_animation_notify_token(&self.token)?; }
        let has_children = !self.animation_children()?.is_empty();
        if delayed && has_children {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_exiting = true;
        } else {
            self.cancel_animation_for_removal()?;
            self.remove_if_possible_for_display()?;
        }
        self.stop_freezing_screen_for_removal(true, true)?;
        if display.focused_activity_for_record().as_ref().map_or(false, |focused| Arc::ptr_eq(focused, self)) {
            display.set_focused_app(None)?;
            service.update_focused_window_locked(0, true)?;
        }
        if !delayed { self.update_reported_visibility_for_removal()?; }
        display.pinned_controller_for_activity()?.on_activity_hidden(&self.component_for_info().map_err(record_boundary)?)?;
        display.on_running_activity_changed_for_removal()?;
        service.embedded_window_controller_for_activity()?.on_activity_removed(self)?;
        // The original method does not reset this guard from a finally block.
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).removing_from_display = false;
        Ok(())
    }

    pub(in crate::window_manager) fn with_container_for_removal<R>(&self, operation: impl FnOnce(&mut crate::window_manager::display_area::WindowContainerState) -> R)
        -> Result<R, CallbackFailure> {
        // Native storage is only a short field loan. Even the absent-superclass
        // error and an uncalled operation's captured roots retire after it ends.
        let mut operation = Some(operation);
        let value = {
            let mut token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            token.as_mut().map(|token| {
                operation.take().expect("one original ActivityRecord container visit")(&mut token.container)
            })
        };
        value.ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))
    }

    fn cancel_animation_for_removal(&self) -> Result<(), CallbackFailure> {
        let owner = self.with_container_for_removal(|container| container.sync_transaction_reference())?.owner()?;
        let mut lease = PendingTransactionLease::new(owner).map_err(record_boundary)?;
        let transaction = lease.transaction();
        let values = self.with_container_for_removal(|container| container.animation_cancel_values())?;
        let service = self.service_for_finish()?;
        service.remove_animation_transfer(values.animation.as_ref());
        let (animation, finished, snapshot) = self.with_container_for_removal(|container|
            container.reset_animation_fields())?;
        // The reset fields are null before a snapshot callback can recurse.
        drop(animation);
        drop(finished);
        if let Some(snapshot) = snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction, true)?;
        }
        let leash = self.with_container_for_removal(|container| container.take_animation_leash())?;
        if let Some(leash) = leash {
            let schedule = self.remove_animation_leash_for_removal(transaction, &leash, false)?;
            self.with_container_for_removal(|container| container.set_animation_finished(false))?;
            if schedule { service.schedule_animation_locked()?; }
        }
        if let Some(animation) = values.animation.as_ref() {
            if !self.with_container_for_removal(|container| container.animation_start_delayed())? {
                animation.on_animation_cancelled(values.leash.as_deref())?;
                if let Some(cancelled) = values.cancelled { cancelled.run()?; }
            }
            // This constructor wires the real WindowContainer static finish callback;
            // its nonnull animation-source/WindowState body is outside the cold producer domain.
            return Err(record_boundary("ActivityRecord nonnull animation finished receiver is not paired"));
        }
        if let Some(snapshot) = values.snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction, false)?;
        }
        if let Some(leash) = values.leash {
            transaction.remove(&leash)?;
            service.schedule_animation_locked()?;
        }
        self.with_container_for_removal(|container| container.set_animation_start_delayed(false))?;
        Ok(())
    }

    fn remove_animation_leash_for_removal(&self, transaction: &mut Transaction,
        leash: &native_framework::native_surface_control_client::SurfaceControl, destroy: bool)
        -> Result<bool, CallbackFailure> {
        let surface = self.surface_control();
        let parent = self.task_for_info().map_err(record_boundary)?.and_then(|parent| parent.surface_control());
        let current = self.with_container_for_removal(|container| container.current_animation_leash())?;
        let reparent = surface.is_some() && current.as_ref().map_or(true, |current|
            std::ptr::eq(current.as_ref(), leash));
        let mut schedule = false;
        if reparent {
            if let (Some(surface), Some(parent)) = (surface, parent) {
                if surface.is_valid() && parent.is_valid() {
                    transaction.reparent(&surface, &parent)?;
                    schedule = true;
                }
            }
        }
        if destroy { transaction.remove(leash)?; schedule = true; }
        if reparent {
            return Err(record_boundary("WindowContainer nonnull animation-leash-lost runner receiver is not paired"));
        }
        Ok(schedule)
    }

    fn unfreeze_container_for_removal(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        let snapshot = self.with_container_for_removal(|container| container.freezer_snapshot())?;
        if let Some(snapshot) = snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction, false)?;
            let removed = self.with_container_for_removal(|container| container.take_freezer_snapshot())?;
            drop(removed);
        }
        let leash = self.with_container_for_removal(|container| container.take_freezer_leash())?;
        if let Some(leash) = leash {
            if self.remove_animation_leash_for_removal(transaction, &leash, true)? {
                self.service_for_finish()?.schedule_animation_locked()?;
            }
        }
        // SurfaceFreezer.unfreeze always invokes onUnfrozen, even without a leash.
        if let Some(display) = self.display_for_record_nullable()? { display.container_unfrozen(self)?; }
        Ok(())
    }

    fn remove_if_possible_for_display(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_exiting = false;
        // WindowToken.removeAllWindowsIfPossible re-reads the live list after
        // each child callback: starting-window removal may also remove siblings.
        let mut index = (self.animation_children()?.len() as i32).wrapping_sub(1);
        while index >= 0 {
            let children = self.animation_children()?;
            let child = children.get(index as usize).cloned().ok_or_else(|| {
                let message: Vec<u16> = format!("Index {index} out of bounds for length {}",
                    children.len()).to_utf16_vec();
                native_throwable_sdk::index_out_of_bounds_message(Some(&message))
            })?;
            drop(children);
            let window = child.as_window_state().expect("ActivityRecord child is a WindowState")
                .retained_window_reference();
            if native_framework::native_protolog_owner::wm_debug_window_movement_enabled() {
                let name = window.window.description_utf16();
                native_framework::native_protolog_owner::warn_wm_debug_window_movement_strings(
                    913_494_177, &[Some(&name)])?;
            }
            window.window.remove_if_possible()?;
            let count = self.animation_children()?.len() as i32;
            if index > count { index = count; }
            index = index.wrapping_sub(1);
        }
        self.remove_immediately_for_display()
    }

    fn remove_immediately_for_display(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle
            != Some(ActivityRecordLifecycle::Destroyed) {
            return Err(record_boundary("ActivityRecord live removeImmediately/destroyed receiver is not paired"));
        }
        self.on_removed_from_display()?;
        crate::window_manager::window_token::WindowTokenReference::Activity(self.clone()).disassociate_fixed_rotation()?;
        let sink = self.input_sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        sink.release_surface_control()?;
        if let Some(display) = self.display_for_record_nullable()? {
            // WindowToken.removeImmediately calls removeWindowToken, not removeAppToken,
            // and does not emit the latter's missing-token warning.
            display.remove_window_token_for_activity(&self.token)?;
            display.remove_closing_changing_container(self.as_ref())?;
            let owner = self.with_container_for_removal(|container| container.sync_transaction_reference())?.owner()?;
            let mut lease = PendingTransactionLease::new(owner).map_err(record_boundary)?;
            self.unfreeze_container_for_removal(lease.transaction())?;
        }
        // A child deferred by removeIfPossible is still removed by the original
        // superclass body. Keep it rooted until its callbacks and conditional
        // parent-list removal finish; never remove it before the virtual call.
        loop {
            let child = self.with_container_for_removal(|container|
                container.children().last().cloned())?;
            let Some(child) = child else { break; };
            let window = child.as_window_state().expect("ActivityRecord child is a WindowState")
                .retained_window_reference();
            window.window.remove_immediately()?;
            let removed = self.with_container_for_removal(|container|
                container.remove_child(child.as_ref()))?;
            if removed.is_some() {
                self.adjust_tree_weight(child.tree_weight()?.wrapping_neg())?;
                self.on_child_visible_requested_changed(None)?;
                // WindowToken inherits the empty onChildPositionChanged callback.
            }
            drop(removed);
        }
        if let Some(surface) = self.surface_control() {
            let owner = self.with_container_for_removal(|container| container.sync_transaction_reference())?.owner()?;
            let mut lease = PendingTransactionLease::new(owner).map_err(record_boundary)?;
            lease.transaction().remove(&surface)?;
            let removed = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(removed);
            self.with_container_for_removal(|container| container.reset_removed_surface_position())?;
            self.service_for_finish()?.schedule_animation_locked()?;
        }
        let overlay = self.with_container_for_removal(|container| container.layer_state().overlay)?;
        if let Some(overlay) = overlay {
            overlay.release()?;
            let removed = self.with_container_for_removal(|container| container.take_overlay())?;
            drop(removed);
        }
        if let Some(parent) = self.task_for_info().map_err(record_boundary)? {
            parent.remove_activity_child_for_finish(self)?;
        }
        self.notify_container_removed_for_finish()
    }

    /// Roll back a reconstructed record whose initial hierarchy attachment failed.
    /// Its process and windows have never been launched, so no APP destroy is due.
    pub(in crate::window_manager) fn discard_failed_restore(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.in_history = false;
            state.lifecycle = Some(ActivityRecordLifecycle::Destroyed);
        }
        self.remove_immediately_for_display()
    }

    /// Original ActivityRecord.takeFromHistory for the detached restored-Task branch.
    /// The caller retains the old containing Task for the immediately following removeChild.
    pub(in crate::window_manager) fn take_from_history_for_task_removal(&self) -> Result<(), CallbackFailure> {
        let in_history = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut state.in_history, false)
        };
        if in_history {
            if !self.is_finishing() {
                let retired = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(retired);
            }
            self.abort_and_clear_options_for_finish()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn was_visible_and_not_stopped_for_removal(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        !state.app_stopped && state.last_visible_time > 0
    }

    fn notify_container_removed_for_finish(&self) -> Result<(), CallbackFailure> {
        let count = self.window_container_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.window_container_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
            listener.on_removed()?;
        }
        Ok(())
    }

    /// Same inherited WindowContainer/ConfigurationContainer registration. The
    /// two trait projections are clones of one concrete listener allocation.
    pub(in crate::window_manager) fn register_window_container_listener<T>(&self, listener: Arc<T>)
        -> Result<(), CallbackFailure>
        where T: crate::window_manager::display_area::WindowContainerRemovalListener + 'static {
        let identity = Arc::as_ptr(&listener).cast::<()>();
        {
            let mut listeners = self.window_container_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|entry| Arc::as_ptr(entry).cast::<()>() == identity) { return Ok(()); }
            listeners.push(listener.clone());
        }
        let inserted = {
            let mut token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(token) = token.as_mut() {
                token.container.add_configuration_listener(listener.clone());
                true
            } else { false }
        };
        if !inserted { return Err(native_throwable_sdk::null_pointer_failure()); }
        let resolved = ConfigurationMemberFields::new(self, ConfigurationMember::Resolved);
        listener.on_requested_override_configuration_changed(&resolved)?;
        let merged = ConfigurationMemberFields::new(self, ConfigurationMember::Merged);
        listener.on_merged_override_configuration_changed(&merged)?;
        let display = self.display_for_record_nullable()?;
        listener.on_display_changed(display.as_ref())
    }
    pub(in crate::window_manager) fn unregister_window_container_listener<T>(&self, listener: &Arc<T>)
        -> Result<(), CallbackFailure>
        where T: crate::window_manager::display_area::WindowContainerRemovalListener + 'static {
        let identity = Arc::as_ptr(listener).cast::<()>();
        let retired = {
            let mut listeners = self.window_container_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry| Arc::as_ptr(entry).cast::<()>() == identity)
                .map(|index| listeners.remove(index))
        };
        let configuration = {
            let mut token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            token.as_mut().map(|token| token.container.remove_configuration_listener(identity))
        }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        drop(retired);
        drop(configuration);
        Ok(())
    }

    fn set_visible_requested_for_removal(self: &Arc<Self>, visible: bool) -> Result<bool, CallbackFailure> {
        let changed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = state.visible_requested != visible;
            state.visible_requested = visible;
            changed
        };
        if !changed { return Ok(false); }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent { parent.on_child_visible_requested_changed(Some(self.as_ref()))?; }
        let count = self.window_container_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.window_container_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            // A parent/listener can re-enter setVisibleRequested. Java passes
            // the then-current field to each listener, not the original argument.
            listener.on_visible_requested_changed(self.is_visible_requested())?;
        }
        self.for_all_windows_top_to_bottom(&mut |window| {
            if window.belongs_to_activity_token(self.as_ref()) {
                if !visible { window.freeze_insets_state()?; }
                else { window.clear_frozen_insets_state()?; }
            }
            Ok(false)
        })?;
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.visible_for_service_connection = state.visible_requested
                || matches!(state.lifecycle,
                    Some(ActivityRecordLifecycle::Resumed | ActivityRecordLifecycle::Pausing));
        }
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        if let Some(process) = self.process_for_launch_power() {
            atm.on_process_activity_state_changed(process, false)?;
        }
        atm.log_activity_app_compat_state(self.clone())?;
        if !visible {
            self.record_last_ime_shown()?;
            self.finish_or_abort_replacing_window_for_removal()?;
        }
        Ok(true)
    }

    fn record_last_ime_shown(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let display = self.display_for_record()?;
        let input = display.ime_input_window();
        let targets_this_activity = input.as_ref().is_some_and(|window|
            window.token.as_activity_record().is_some_and(|activity| Arc::ptr_eq(activity, self)));
        let shown = targets_this_activity && display.input_method_window_for_insets()
            .is_some_and(|window| window.is_visible());
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_ime_shown = shown;
        Ok(())
    }

    fn start_relaunching_locked(&self) -> Result<(), CallbackFailure> {
        let first = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.pending_relaunch_count == 0 {
                state._relaunch_start_time = native_framework::native_system_clock_client::elapsed_realtime();
                true
            } else { false }
        };
        if first && self.is_visible_requested() {
            self.display_for_record()?.display_policy_for_insets().map_err(record_boundary)?
                .add_relaunching_app(self)?;
        }
        self.clear_all_drawn();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_relaunch_count += 1;
        Ok(())
    }

    fn set_orientation_relaunching(&self, relaunching: bool) -> Result<(), CallbackFailure> {
        let prefix = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        prefix.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.letterbox
            .set_relaunching_after_requested_orientation_changed(relaunching);
        Ok(())
    }

    fn finish_relaunching_locked(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.set_orientation_relaunching(false)?;
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        atm.notify_activity_relaunched(self.clone())?;
        let remaining = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.pending_relaunch_count > 0 {
                state.pending_relaunch_count -= 1;
                Some(state.pending_relaunch_count)
            } else { None }
        };
        match remaining {
            Some(0) if !self.is_client_visible()? => self.finish_or_abort_replacing_window_for_removal()?,
            None => self.check_keyguard_flags_changed()?,
            _ => {},
        }
        if let Some(task) = self.task_for_info().map_err(record_boundary)? {
            let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
            if root.should_sleep_or_shut_down_for_finish()? {
                root.ensure_activity_visibility(None, 0, false, true)?;
            }
        }
        Ok(())
    }

    fn clear_relaunching_for_removal(&self) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.pending_relaunch_count == 0 { return Ok(()); }
            state.pending_relaunch_count = 0;
        }
        self.finish_or_abort_replacing_window_for_removal()
    }

    pub(in crate::window_manager) fn relaunch_start_time_for_drawing(&self) -> i64 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._relaunch_start_time
    }
    pub(in crate::window_manager) fn finish_or_abort_replacing_window_for_removal(&self) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            ._relaunch_start_time = 0;
        self.display_for_record()?.display_policy_for_insets().map_err(record_boundary)?
            .remove_relaunching_app(self)
    }

    fn commit_visibility_for_removal(self: &Arc<Self>, visible: bool, perform_layout: bool,
        from_transition: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.visible_set_from_transferred_starting_window = false;
            if visible == state.visible { return Ok(()); }
        }
        let count = self.animation_children()?.len();
        let shell = crate::window_manager::initialize_class().map_err(record_boundary)?.shell_transitions_enabled;
        let running_animation = if shell { visible } else { self.is_animating(2, 1)? };
        for index in 0..count {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.as_window_state().expect("original ActivityRecord WindowState child")
                .retained_window_reference().window.on_app_visibility_changed(visible, running_animation)?;
        }
        self.set_visible_for_window(visible)?;
        self.set_visible_requested_for_removal(visible)?;
        if native_framework::native_protolog_owner::wm_debug_app_transitions_enabled() {
            return Err(record_boundary("ActivityRecord commitVisibility enabled ProtoLog is not paired"));
        }
        if !visible { self.stop_freezing_screen_for_removal(true, true)?; }
        else {
            let starting = self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(starting) = starting {
                if !starting.is_drawn() {
                    let ready = {
                        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        state.first_window_drawn || state.all_drawn
                    };
                    if ready { starting.hide_starting_window_policy_for_visibility()?; }
                }
            }
            let service = self.service_for_finish()?;
            self.for_all_windows_top_to_bottom(&mut |window| {
                service.make_window_freezing_screen_if_needed(&window.retained_window_reference().window)?;
                Ok(false)
            })?;
        }
        let mut task = self.task_for_info().map_err(record_boundary)?
            .map(|task| task.organized_task_for_finish()).transpose()?.flatten();
        while let Some(current) = task {
            current.dispatch_task_info_changed_if_needed(false)?;
            task = match current.parent_for_ordering() {
                Some(AreaParent::Task(parent)) => Some(parent.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?),
                _ => None,
            };
        }
        let display = self.display_for_record()?;
        display.input_monitor_for_activity().map_err(record_boundary)?
            .set_update_input_windows_needed();
        if perform_layout {
            let service = self.service_for_finish()?;
            service.update_focused_window_locked(3, false)?;
            service.perform_surface_placement_locked()?;
        }
        display.input_monitor_for_activity().map_err(record_boundary)?.update_input_windows_lw(false)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transition_change_flags = 0;
        self.post_apply_animation_for_visibility(visible, from_transition)
    }

    fn post_apply_animation_for_visibility(self: &Arc<Self>, visible: bool, from_transition: bool)
        -> Result<(), CallbackFailure> {
        let shell = self.display_for_record()?.transition_controller_for_activity_start()?
            .is_shell_transitions_enabled();
        let delayed = !shell && self.is_animating(2 | 4, 1 | 16 | 8)?;
        if !delayed && !shell {
            self.on_record_animation_finished(1, None)?;
        }
        if visible || shell || !self.is_animating(2, 1 | 8)? {
            self.set_client_visibility_for_finish(visible)?;
        }
        let display = self.display_for_record()?;
        if !visible {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .ime_insets_frozen_until_start_input = true;
            if shell {
                let wallpaper = display.wallpaper_controller_for_window()?;
                if let Some(target) = wallpaper.wallpaper_target_for_surface() {
                    if target.token.as_activity_record().is_some_and(|activity| Arc::ptr_eq(activity, self)) {
                        wallpaper.hide_wallpapers(&target.window)?;
                    }
                }
            }
        }
        if !display.is_closing_activity(self)? && !display.is_opening_activity(self)?
            && !from_transition {
            self.service_for_finish()?.snapshot_controller_for_activity()?
                .notify_app_visibility_changed(self, visible, &display)?;
        }
        if !shell && !self.is_visible() && !delayed && !display.app_transition_for_launch()?.is_transition_set() {
            native_framework::native_surface_control_client::open_transaction();
            let body = self.for_all_windows_top_to_bottom(&mut |window| {
                window.retained_window_reference().window_animator()?.hide_global_for_policy_change()?;
                Ok(false)
            });
            // Original finally: close failure wins; otherwise retain the same body failure.
            native_framework::native_surface_control_client::close_transaction()
                .map_err(|_| native_throwable_sdk::null_pointer_failure())?;
            body?;
        }
        Ok(())
    }

    fn clear_thumbnail_for_animation(&self) -> Result<(), CallbackFailure> {
        let thumbnail = self.thumbnail.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(thumbnail) = thumbnail {
            // destroy can call back into the same record. Java assigns null
            // after successful return, not before invoking the actual object.
            thumbnail.destroy()?;
            let retired = self.thumbnail.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
        }
        Ok(())
    }

    /// Original WindowContainer superclass then ActivityRecord override. Every
    /// storage borrow ends before virtual/Binder callbacks; the global monitor
    /// remains the caller's original reentrant lock.
    fn on_record_animation_finished(&self, kind: i32,
        animation: Option<&dyn crate::window_manager::display_area::SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        self.do_app_animation_finished(kind, animation)?;
        self.on_record_animation_finished_after_sources(kind)
    }

    /// WindowContainer.doAnimationFinished, also used by cancelAnimation before
    /// SurfaceAnimator cancellation. It is not the ActivityRecord override.
    fn do_app_animation_finished(&self, kind: i32,
        animation: Option<&dyn crate::window_manager::display_area::SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let source = self.with_container_for_removal(|container| container.animation_source_at(index))?;
            let Some(source) = source else { break; };
            source.on_animation_finished(kind, animation)?;
            index += 1;
        }
        let sources = self.with_container_for_removal(|container| container.clear_animation_sources())?;
        drop(sources);
        if let Some(display) = self.with_container_for_removal(|container| container.display_content())?
            .map_err(record_boundary)? {
            display.on_container_animation_finished(self, kind)?;
        }
        Ok(())
    }

    // Original type/adapter consumers ran in the superclass stage, not this override suffix.
    fn on_record_animation_finished_after_sources(&self, _kind: i32) -> Result<(), CallbackFailure> {
        self.service_for_finish()?.on_container_animation_finished()?;
        self.with_container_for_removal(|container| container.set_needs_z_boost(false))?;

        native_framework::native_trace_client::trace_begin(1 << 5, Some("AR#onAnimationFinished"));
        self.with_container_for_removal(|container| container.reset_app_transition())?;
        if !self.animation_children()?.is_empty() {
            // DEBUG_LAYOUT_REPEATS is the original compile-time false constant.
            self.display_for_record()?.add_pending_layout_changes(8 | 4);
        }
        self.clear_thumbnail_for_animation()?;
        self.set_client_visibility_for_finish(self.is_visible() || self.is_visible_requested())?;
        self.display_for_record()?.compute_ime_target_if_needed_for_animation(self)?;

        if native_protolog_owner::wm_debug_anim_enabled() {
            let name: Vec<u16> = self.diagnostic_string()?.to_utf16_vec();
            let reported = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported_visible;
            let display = self.display_for_record_nullable()?;
            let displayable = display.map_or(Ok(false), |display| display.ok_to_display_for_launch(false, false))?;
            let animate = self.ok_to_animate_for_window()?;
            let own = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let data = match own {
                Some(data) => Some(data),
                None => self.task_for_info().map_err(record_boundary)?
                    .and_then(|task| task.shared_starting_data_for_animation()),
            };
            let starting = data.map_or(false, |data| data.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_displayed);
            let bools = [reported, displayable, animate, starting].map(|value|
                value.to_string().to_utf16_vec());
            native_protolog_owner::verbose_wm_debug_anim_strings(2010476671,
                &[Some(&name), Some(&bools[0]), Some(&bools[1]), Some(&bools[2]), Some(&bools[3])])?;
        }
        // Original second live thumbnail read follows IME/log callbacks.
        self.clear_thumbnail_for_animation()?;
        let children = self.animation_children()?;
        for child in children {
            child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .retained_window_reference().on_exit_animation_done()?;
        }
        let task = self.task_for_info().map_err(record_boundary)?;
        if let Some(task) = task {
            if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).starting_moved {
                let mut transferred = None;
                task.for_all_windows_top_to_bottom(&mut |window| {
                    let window = window.retained_window_reference();
                    if window.attributes.window_type.load(Ordering::Relaxed) == 3 {
                        transferred = Some(window);
                        return Ok(true);
                    }
                    Ok(false)
                })?;
                if let Some(window) = transferred {
                    if window.is_animating_exit() && !window.is_self_animating(0, 8)? {
                        window.on_exit_animation_done()?;
                    }
                }
            }
        }
        self.display_for_record()?.app_transition_for_launch()?
            .notify_app_transition_finished_locked(&self.token)?;
        self.service_for_finish()?.schedule_animation_locked()?;
        self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.schedule_process_stopping_and_finishing_for_visible()?;
        // Not finally: original callback failure skips this traceEnd.
        native_framework::native_trace_client::trace_end(1 << 5);
        Ok(())
    }

    pub(in crate::window_manager) fn notify_app_transition_finished(&self, service: &WindowManagerService)
        -> Result<(), CallbackFailure> {
        if self.launch_task_behind() && !service.is_recents_animation_target(self)? {
            // Positive launchTaskBehind is not a producer of the selected Home.
            // Keep the original flag committed if scheduling cannot complete.
            return Err(record_boundary("ActivityTaskSupervisor launchTaskBehind completion receiver is not paired"));
        }
        self.update_reported_visibility_for_removal()?;
        let entering = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entering_animation;
        if entering && !service.is_recents_animation_target(self)? {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entering_animation = false;
            let process = self.process_for_launch_power();
            if let Some(process) = process {
                if process.application_thread().map_err(CallbackFailure::new)?.is_some() {
                    let thread = self.process_for_launch_power().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .application_thread().map_err(CallbackFailure::new)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if let Err(status) = native_application_thread_client::schedule_enter_animation_complete(
                        &thread, Some(&self.token)) {
                        let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                        let original = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                        if !remote { return Err(original); }
                    }
                }
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn destroy_surfaces_for_animation(&self) -> Result<(), CallbackFailure> {
        self.destroy_surfaces(false)
    }

    fn destroy_surfaces(&self, cleanup_on_resume: bool) -> Result<(), CallbackFailure> {
        let children = self.animation_children()?;
        let mut destroyed = false;
        for child in children.into_iter().rev() {
            destroyed |= child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .retained_window_reference().destroy_surface(cleanup_on_resume, self.is_app_stopped_for_window())?;
        }
        if destroyed {
            self.display_for_record()?.assign_window_layers(true)?;
            let transaction = self.with_container_for_removal(|container| container.sync_transaction_reference())?
                .owner()?;
            let letterbox = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.letterbox.clone();
            letterbox.update_letterbox_surface_with_hint(self, None, transaction)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn notify_app_resumed(&self, activity_start_in_execution: bool)
        -> Result<(), CallbackFailure> {
        if !self.has_parent_for_start() {
            log::warn!("Attempted to notify resumed of non-existing app token: {:?}", self.token);
            return Ok(());
        }
        let was_stopped = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let was_stopped = std::mem::replace(&mut state.app_stopped, false);
            if activity_start_in_execution { state.current_launch_can_turn_screen_on = true; }
            was_stopped
        };
        if !was_stopped { self.destroy_surfaces(true)?; }
        Ok(())
    }

    pub(in crate::window_manager) fn write_resume_activity_event(&self) -> Result<(), CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = self.short_component_for_pause()?;
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(30007, Some(&[EventItem::Int32(self.user_id_for_task()),
            EventItem::Int32(self.identity_for_launch()), EventItem::Int32(task.task_id_for_launch()),
            EventItem::String(&component)]));
        Ok(())
    }

    fn stop_freezing_screen_for_removal(&self, _unfreeze_now: bool, _force: bool) -> Result<(), CallbackFailure> {
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freezing_screen { return Ok(()); }
        Err(record_boundary("ActivityRecord active screen-freeze release receiver is not paired"))
    }

    pub(in crate::window_manager) fn update_reported_visibility_for_removal(&self) -> Result<(), CallbackFailure> {
        let count = self.animation_children()?.len();
        self.reported_visibility_results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reset();
        for index in 0..count {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().expect("ActivityRecord child has the original WindowState type")
                .retained_window_reference();
            window.update_reported_visibility(&self.reported_visibility_results)?;
        }
        let (interesting, visible, drawn, gone) = {
            let results = self.reported_visibility_results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (results.num_interesting, results.num_visible, results.num_drawn, results.now_gone)
        };
        let mut now_drawn = interesting > 0 && drawn >= interesting;
        let mut now_visible = interesting > 0 && visible >= interesting && self.is_visible();
        if !gone {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !now_drawn { now_drawn = state.reported_drawn; }
            if !now_visible { now_visible = state.reported_visible; }
        }
        let previous_drawn = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported_drawn;
        if now_drawn != previous_drawn {
            if now_drawn { self.on_windows_drawn()?; }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported_drawn = now_drawn;
        }
        let previous_visible = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported_visible;
        if now_visible != previous_visible {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported_visible = now_visible;
            if now_visible { self.on_windows_visible()?; }
            else { self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now_visible = false; }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn waiting_to_show_for_window(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).waiting_to_show
    }
    pub(in crate::window_manager) fn should_apply_app_transition(&self, visible: bool) -> bool {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.visible != visible || state.request_force_transition || (!state.visible && state.is_exiting)
    }
    pub(in crate::window_manager) fn prepare_app_animation_request(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.transition_change_flags & (1 << 3) != 0 { return false; }
        state.request_force_transition = false;
        true
    }
    pub(in crate::window_manager) fn set_app_animation_bounds_layer(&self, needed: bool) -> Result<(), CallbackFailure> {
        self.with_container_for_removal(|state| state.set_app_animation_bounds_layer(needed))
    }
    pub(in crate::window_manager) fn cancel_app_transition_animation(&self) -> Result<(), CallbackFailure> {
        let values = self.with_container_for_removal(|state| state.animation_cancel_values())?;
        self.do_app_animation_finished(values.animation_type, values.animation.as_deref())?;
        self.cancel_animation_for_removal()?;
        self.service_for_finish()?.schedule_animation_locked()?;
        let owner = self.with_container_for_removal(|state| state.sync_transaction_reference())?.owner()?;
        let mut lease = crate::window_manager::display_area::PendingTransactionLease::new(owner).map_err(record_boundary)?;
        self.unfreeze_container_for_removal(lease.transaction())?;
        drop(lease);
        self.clear_thumbnail_for_animation()
    }
    pub(in crate::window_manager) fn app_animation_bounds(&self) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        match self.task_for_info().map_err(record_boundary)? {
            Some(task) => task.bounds_for_metrics(),
            None => self.bounds_for_window(),
        }
    }
    pub(in crate::window_manager) fn app_animation_frames(&self, frame: &mut native_framework::native_rect::Rect,
        insets: &mut native_framework::native_rect::Rect, stable: &mut native_framework::native_rect::Rect,
        surface: &mut native_framework::native_rect::Rect) -> Result<(), CallbackFailure> {
        if let Some(window) = self.find_main_window(true)? {
            window.window.app_animation_frames(frame, insets, stable, surface)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn display_for_app_animation(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        self.display_for_record()
    }
    pub(in crate::window_manager) fn fills_parent_for_app_transition(&self) -> Result<bool, CallbackFailure> {
        self.occludes_parent_for_visibility(true)
    }
    pub(in crate::window_manager) fn letterbox_insets_for_app_transition(&self) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        let controller = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.letterbox.clone();
        controller.insets_for_app_transition()
    }
    pub(in crate::window_manager) fn set_needs_letterboxed_app_animation(&self) {
        self.needs_letterboxed_animation.store(true, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn visible_ignoring_keyguard_for_app_transition(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_ignoring_keyguard
    }
    pub(in crate::window_manager) fn voice_interaction_for_app_transition(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).voice_interaction
    }
    pub(in crate::window_manager) fn has_matching_remote_app_animation(&self, transit: i32, types: &[i32])
        -> Result<bool, CallbackFailure> {
        let definition = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remote_app_animation_definition.clone();
        Ok(definition.map_or(false, |definition| definition.has_transition(transit, types)))
    }

    fn register_remote_animations_from_client(self: &Arc<Self>, definition: Option<Arc<
        native_framework::RemoteAnimationDefinition>>) -> Result<(), CallbackFailure> {
        let previous = std::mem::replace(&mut self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).remote_app_animation_definition,
            definition.clone());
        // Final runner/source release is outside the short Record storage lock.
        drop(previous);
        if let Some(definition) = definition {
            let record = Arc::downgrade(self);
            let recipient = native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
                // Each original runner registration independently roots this same Record.
                let record = record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                record.unregister_remote_animations_from_client();
                Ok(())
            });
            // Native Binder owns the callback and registration root after link returns.
            // Old recipients retain the original ability to clear a later definition.
            definition.link_to_death(&recipient, self)?;
        }
        Ok(())
    }

    fn unregister_remote_animations_from_client(&self) {
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remote_app_animation_definition.take();
        drop(previous);
    }
    pub(in crate::window_manager) fn root_task_for_app_transition(&self) -> Result<Option<Arc<Task>>, CallbackFailure> {
        self.task_for_info().map_err(record_boundary)?
            .map(|task| task.root_task_for_launch_ticks().map_err(record_boundary)).transpose()
    }
    pub(in crate::window_manager) fn clear_animating_flags_for_app_transition(&self) -> Result<(), CallbackFailure> {
        let count = self.animation_children()?.len();
        let mut changed = false;
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            changed |= child.as_window_state().expect("original ActivityRecord WindowState child")
                .retained_window_reference().window.clear_animating_flags_for_app_transition()?;
        }
        if changed { self.request_update_wallpaper_for_visibility()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn commit_app_transition_visibility(self: &Arc<Self>, visible: bool)
        -> Result<(), CallbackFailure> {
        self.commit_visibility_for_removal(visible, false, false)
    }
    pub(in crate::window_manager) fn finish_closing_app_transition(&self) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_drawn = true;
        let starting = self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(starting) = starting {
            if !starting.is_animating_exit() { self.remove_starting_window_after_drawn()?; }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn show_app_transition_windows(&self) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).waiting_to_show = false;
        let service = self.service_for_finish()?;
        service.open_surface_transaction();
        let body = self.for_all_windows_bottom_to_top(&mut |window| {
            let _ = window.retained_window_reference().window.perform_show_locked()?;
            Ok(false)
        });
        // Original close in finally replaces a pending body exception.
        service.close_surface_transaction("handleAppTransitionReady")?;
        body.map(|_| ())
    }
    pub(in crate::window_manager) fn clear_override_task_transition(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).override_task_transition = false;
    }
    /// Custom transitions have no publisher in the current Native Activity
    /// API path. Keep the original source selection (including getActivityAbove)
    /// rather than treating the target as the customization source unconditionally.
    pub(in crate::window_manager) fn app_transition_custom_source(self: &Arc<Self>, above: bool)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        if above {
            self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.activity_above(self)
        } else { Ok(Some(self.clone())) }
    }
    pub(in crate::window_manager) fn has_custom_app_transition(&self, open: bool) -> bool {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if open { state.custom_open_transition.is_some() } else { state.custom_close_transition.is_some() }
    }

    pub(in crate::window_manager) fn eligible_for_letterbox_education(&self) -> Result<bool, CallbackFailure> {
        let configuration = self.service_for_finish()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        if !configuration.is_education_enabled() { return Ok(false); }
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .eligible_for_fixed_orientation_letterbox { return Ok(false); }
        if self.with_container_for_removal(|container| container.full_configuration().window.windowing_mode)? != 1 {
            return Ok(false);
        }
        Ok(self.requested_configuration_orientation_for_launch(false)? == 1
            && self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none())
    }

    /// Original removeStartingWindow: splash transfer check, prepared removal and the
    /// letterbox-education TaskInfo refresh.
    pub(in crate::window_manager) fn remove_starting_window_after_drawn(&self) -> Result<(), CallbackFailure> {
        let eligible_before = self.eligible_for_letterbox_education()?;
        if !self.is_finishing() && self.handle_exit_splash_screen.load(Ordering::Relaxed)
            && self.starting_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
            && self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
            && self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .transferring_splash_screen_state != 3 {
            return Err(record_boundary("ActivityRecord starting-surface splash transfer receiver is not paired"));
        }
        self.remove_starting_window_animation(true)?;
        if eligible_before != self.eligible_for_letterbox_education()? {
            if let Some(task) = self.task_for_info().map_err(record_boundary)? {
                task.dispatch_task_info_changed_if_needed(true)?;
            }
        }
        Ok(())
    }

    /// Original removeStartingWindowAnimation(prepareAnimation).
    pub(in crate::window_manager) fn remove_starting_window_animation(&self, prepare_animation: bool)
        -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transferring_splash_screen_state = 0;
        if let Some(task) = self.task_for_info().map_err(record_boundary)? { task.clear_shared_starting_data(); }
        let starting_window = self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(starting_window) = starting_window else {
            let cleared = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            if cleared.is_some() {
                // The starting window is scheduled but not added: cancel the request.
                if native_protolog_owner::wm_debug_starting_window_enabled() {
                    native_protolog_owner::verbose_wm_debug_starting_window_strings(
                        -2127842445, &[Some(&self.diagnostic_string()?.to_utf16_vec())])?;
                }
                *self.starting_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            }
            return Ok(());
        };
        let data = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(data) = data else {
            if native_protolog_owner::wm_debug_starting_window_enabled() {
                native_protolog_owner::verbose_wm_debug_starting_window_strings(
                    146871307, &[Some(&self.diagnostic_string()?.to_utf16_vec())])?;
            }
            return Ok(());
        };
        let wait = data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wait_for_sync_transaction_commit;
        let controller = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.transition_controller();
        if wait || controller.is_collecting_container(starting_window.as_ref())? {
            let mut data = data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            data.remove_after_transaction = true;
            data.prepare_remove_animation = prepare_animation;
            return Ok(());
        }
        // SplashScreenStartingData.needRevealAnimation() is true.
        let animate = prepare_animation && starting_window.visible_by_policy_for_starting_window();
        if native_protolog_owner::wm_debug_starting_window_enabled() {
            let animate_text = animate.to_string().to_utf16_vec();
            let callers = native_framework::native_debug_callers::get_callers(5)?;
            native_protolog_owner::verbose_wm_debug_starting_window_strings(-1237827119, &[
                Some(&self.diagnostic_string()?.to_utf16_vec()),
                Some(&starting_window.retained_window_reference().diagnostic_string()),
                Some(&animate_text), Some(&callers)])?;
        }
        let surface = self.starting_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        *self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        // FLAG_STARTING_WINDOW_TRANSFER_RECIPIENT.
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transition_change_flags &= !(1 << 3);
        let Some(surface) = surface else {
            if native_protolog_owner::wm_debug_starting_window_enabled() {
                native_protolog_owner::verbose_wm_debug_starting_window_strings(45285419, &[])?;
            }
            return Ok(());
        };
        surface.remove(animate)
    }

    /// Original attachStartingWindow from WMS.addWindow. Snapshot-associated and
    /// embedded TaskFragment attachment are not produced by the splash path.
    pub(in crate::window_manager) fn attach_starting_window(&self, window: &Arc<crate::window_manager::window_state::WindowState>)
        -> Result<(), CallbackFailure> {
        let data = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        window.set_starting_data_for_starting_window(data.clone());
        *self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(window.clone());
        if let Some(data) = data {
            if data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).associated_task.is_some() {
                return Err(record_boundary("ActivityRecord associated-task starting surface attachment is not paired"));
            }
            if self.task_for_info().map_err(record_boundary)?
                .map(|task| task.is_embedded_fragment()).transpose()?.unwrap_or(false) {
                return Err(record_boundary("ActivityRecord embedded starting-window task association is not paired"));
            }
        }
        Ok(())
    }

    /// Original mStartingWindow read by WMS.addWindow's duplicate check.
    pub(in crate::window_manager) fn starting_window_for_add(&self) -> Option<Arc<crate::window_manager::window_state::WindowState>> {
        self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The nullable mStartingData type parameters, for TaskOrganizerController/Task readers.
    pub(in crate::window_manager) fn starting_data_type_params(&self) -> Option<i32> {
        self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|data| data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).type_params)
    }

    /// Whether this activity's window list contains a TYPE_APPLICATION_STARTING window.
    pub(in crate::window_manager) fn has_starting_window_child(&self) -> bool {
        self.animation_children().map_or(false, |children| children.iter().any(|child|
            child.as_window_state().map_or(false, |window| window.window_type() == 3)))
    }

    /// WindowContainer.getConfiguration of this activity.
    pub(in crate::window_manager) fn full_configuration_for_starting_window(&self)
        -> Result<native_framework::native_configuration::Configuration, CallbackFailure> {
        self.with_container_for_removal(|container| container.full_configuration())
    }

    fn self_arc(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn on_first_window_drawn(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.first_window_drawn = true;
            state.splash_screen_style_solid_color = true;
        }
        if self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            window.cancel_animation()?;
        }
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !task.has_shared_starting_data() { self.remove_starting_window_after_drawn()?; }
        else {
            let activities = task.activities_for_layer_rank()?;
            if !activities.iter().any(|activity| activity.is_visible_requested()
                && !activity.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first_window_drawn) {
                if let Some(activity) = activities.into_iter().find(|activity|
                    activity.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()) {
                    activity.remove_starting_window_after_drawn()?;
                }
            }
        }
        self.update_reported_visibility_for_removal()
    }

    pub(in crate::window_manager) fn on_starting_window_drawn(&self) -> Result<(), CallbackFailure> {
        let mut was_task_visible = false;
        if self.task_for_info().map_err(record_boundary)?.is_some() {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).splash_screen_style_solid_color = true;
            was_task_visible = !self.set_task_has_been_visible()?;
        }
        if !was_task_visible
            && self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
            && !self.is_finishing() && !self.launched_from_bubble_for_launch() && self.is_visible_requested() {
            let display = self.display_for_record()?;
            let transition = display.app_transition_for_launch()?;
            if !transition.is_ready() && !transition.is_running() && display.is_next_transition_forward()? {
                // Saved for LaunchActivityItem once the pending transition state is cleared.
                if let Some(data) = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
                    data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_transition_forward = true;
                }
                if !display.is_last_orientation_source(self)? { display.update_orientation_for_window()?; }
                display.execute_app_transition()?;
            }
        }
        Ok(())
    }

    fn set_task_has_been_visible(&self) -> Result<bool, CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if task.has_been_visible_for_drawn() { return Ok(false); }
        if self.is_in_transition_for_input_sink()? { task.set_defer_task_appear_for_drawn(true)?; }
        task.set_has_been_visible_for_drawn(true)?;
        Ok(true)
    }

    fn on_windows_drawn(&self) -> Result<(), CallbackFailure> {
        let this = self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        // `self` is only borrowed; this actual record must survive the callback
        // and all following launch-ticking/task/root updates, including failures.
        #[allow(clippy::redundant_clone)]
        atm.notify_activity_windows_drawn(this.clone())?;
        self.finish_launch_ticking_locked()?;
        if self.task_for_info().map_err(record_boundary)?.is_some() { self.set_task_has_been_visible()?; }
        let previous = self.launch_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
        Ok(())
    }

    pub(in crate::window_manager) fn notify_starting_window_drawn(self: Arc<Self>) -> Result<(), CallbackFailure> {
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        atm.notify_activity_starting_window_drawn(self)
    }

    fn on_windows_visible(&self) -> Result<(), CallbackFailure> {
        let this = self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        atm.stop_waiting_for_activity_visible(this)?;
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now_visible {
            {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.now_visible = true;
                state.last_visible_time = native_framework::native_handler_runtime::uptime_millis() as i64;
            }
            // scheduleAppGcsLocked only triggers the removed VM's GC mechanism;
            // the Android stopping/finishing queue below is retained independently.
            atm.schedule_process_stopping_and_finishing_for_visible()?;
            if self.ime_insets_frozen_until_start_input() {
                let mut has_input_window = false;
                self.for_all_windows_top_to_bottom(&mut |window| {
                    let flags = window.retained_window_reference().attributes.flags.load(Ordering::Relaxed);
                    has_input_window = flags & (0x8 | 0x2_0000) == 0;
                    Ok(has_input_window)
                })?;
                if !has_input_window {
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .ime_insets_frozen_until_start_input = false;
                }
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn remove_timeouts_for_finish(&self) -> Result<(), CallbackFailure> {
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        atm.remove_idle_timeout_for_finish(self.idle_message_object);
        let handler = atm.activity_idle_launch_handler();
        handler.remove_callbacks(self.pause_timeout_callback, None);
        handler.remove_callbacks(self.stop_timeout_callback, None);
        handler.remove_callbacks(self.destroy_timeout_callback, None);
        self.finish_launch_ticking_locked()
    }

    pub(in crate::window_manager) fn can_show_when_locked_for_finish(&self) -> Result<bool, CallbackFailure> {
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        if task.is_embedded_fragment()? {
            return Err(record_boundary("ActivityRecord adjacent embedded canShowWhenLocked receiver is not paired"));
        }
        let (show, inherit) = {
            let prefix = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let prefix = prefix.as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?;
            (prefix.show_when_locked, prefix.inherit_shown_when_locked)
        };
        if task.windowing_mode_for_launch()? != 2 && (show || self.contains_show_when_locked_window()?) {
            return Ok(true);
        }
        if inherit {
            if let Some(below) = task.activity_below(self)? {
                let Some(below_task) = below.task_for_info().map_err(record_boundary)? else { return Ok(false); };
                if below_task.windowing_mode_for_launch()? == 2 { return Ok(false); }
                let show = below.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?.show_when_locked;
                return Ok(show || below.contains_show_when_locked_window()?);
            }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn is_relaunching_for_window(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_relaunch_count > 0
    }

    pub(in crate::window_manager) fn is_last_window(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<bool, CallbackFailure> {
        let count = self.animation_children()?.len();
        if count != 1 { return Ok(false); }
        // Preserve the second, live get(0) after size(), and the original
        // WindowState allocation comparison rather than token/client equality.
        let child = self.animation_children()?.first().cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        Ok(std::ptr::eq(child.as_ref() as *const dyn DisplayAreaObject as *const (),
            window as *const crate::window_manager::window_state::WindowState as *const ()))
    }

    pub(in crate::window_manager) fn remove_child_window(self: &Arc<Self>, child: &Arc<crate::window_manager::window_state::WindowState>)
        -> Result<(), CallbackFailure> {
        let contains = self.with_container_for_removal(|container| container.children().iter().any(|entry|
            std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), Arc::as_ptr(child).cast::<()>())))?;
        if !contains { return Ok(()); }
        let removed = self.with_container_for_removal(|container| container.remove_child(child.as_ref()))?;
        let removed = match removed {
            Some(removed) => removed,
            None => {
            let mut message: Vec<u16> = "removeChild: container=".to_utf16_vec();
            message.extend(child.name());
            message.extend(" is not a child of container=".encode_utf16());
            message.extend(self.diagnostic_string()?.encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        };
        // Original superclass onChildRemoved precedes setParent, then the
        // ActivityRecord override evaluates its two callbacks. Keep the removed
        // allocation rooted through every callback.
        self.adjust_tree_weight(child.tree_weight()?.wrapping_neg())?;
        self.on_child_visible_requested_changed(None)?;
        // WindowToken/ActivityRecord inherit the empty onChildPositionChanged.
        if !child.is_reparenting_for_window() { child.set_window_parent(None)?; }
        self.check_keyguard_flags_changed()?;
        self.update_letterbox_surface_for_window(child)?;
        drop(removed);
        Ok(())
    }

    pub(in crate::window_manager) fn window_token_empty_and_nonpersistent(&self) -> Result<bool, CallbackFailure> {
        let token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let token = token.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(token.container.children().is_empty() && !token.persist_on_empty)
    }
    pub(in crate::window_manager) fn remove_immediately_for_empty_window_token(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        self.remove_immediately_for_display()
    }
    pub(in crate::window_manager) fn post_window_remove_starting_window_cleanup(&self) -> Result<(), CallbackFailure> {
        if !self.with_container_for_removal(|container| container.children().is_empty())? {
            return Ok(());
        }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .visible_set_from_transferred_starting_window {
            self.set_visible_for_window(false)?;
        }
        Ok(())
    }
    /// Original setVisible, separate from setVisibility/visibleRequested and
    /// from the larger commitVisibility transaction. Side effects are normal-only.
    fn set_visible_for_window(&self, visible: bool) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.visible == visible { return Ok(()); }
            state.visible = visible;
        }
        if let Some(process) = self.process_for_launch_power() {
            self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?.on_process_activity_state_changed(process, false)?;
        }
        self.service_for_finish()?.schedule_animation_locked()
    }

    pub(in crate::window_manager) fn check_keyguard_flags_changed(&self) -> Result<(), CallbackFailure> {
        let dismiss = self.contains_dismiss_keyguard_window()?;
        let show = self.contains_show_when_locked_window()?;
        let (last_dismiss, last_show) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.last_contains_dismiss_keyguard_window, state.last_contains_show_when_locked_window)
        };
        if dismiss != last_dismiss || show != last_show {
            self.display_for_record_nullable()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .notify_keyguard_flags_changed_for_window()?;
        }
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.last_contains_dismiss_keyguard_window = dismiss;
            state.last_contains_show_when_locked_window = show;
        }
        let turn = self.contains_turn_screen_on_window()?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_contains_turn_screen_on_window = turn;
        Ok(())
    }

    fn contains_dismiss_keyguard_window(&self) -> Result<bool, CallbackFailure> {
        let (relaunching, cached) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.pending_relaunch_count > 0, state.last_contains_dismiss_keyguard_window)
        };
        if relaunching { return Ok(cached); }
        self.contains_window_layout_flag(0x0040_0000)
    }

    fn contains_show_when_locked_window(&self) -> Result<bool, CallbackFailure> {
        let (relaunching, cached) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.pending_relaunch_count > 0, state.last_contains_show_when_locked_window)
        };
        if relaunching { return Ok(cached); }
        self.contains_window_layout_flag(0x0008_0000)
    }

    fn contains_turn_screen_on_window(&self) -> Result<bool, CallbackFailure> {
        let (relaunching, cached) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.pending_relaunch_count > 0, state.last_contains_turn_screen_on_window)
        };
        if relaunching { return Ok(cached); }
        self.contains_window_layout_flag(0x0020_0000)
    }

    fn contains_window_layout_flag(&self, flag: u32) -> Result<bool, CallbackFailure> {
        let count = self.with_container_for_removal(|container| container.children().len())?;
        for index in (0..count).rev() {
            let child = self.with_container_for_removal(|container| container.children().get(index).cloned())?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().expect("ActivityRecord children are WindowStates")
                .retained_window_reference();
            if window.has_layout_flag_for_keyguard(flag) { return Ok(true); }
        }
        Ok(false)
    }

    fn make_finishing_for_start(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.finishing { return Ok(()); }
            state.finishing = true;
        }
        let task = self.task_for_info().map_err(record_boundary)?;
        let cookie = self.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(cookie) = cookie {
            if !self.is_resumed_for_info() {
                if let Some(task) = task.as_ref() {
                    if !task.in_remove_task()? && !task.is_clearing_to_reuse_task()? {
                        let mut above = false;
                        for target in task.activities_for_layer_rank()?.into_iter().rev() {
                            if Arc::ptr_eq(&target, self) { above = true; continue; }
                            if !above || target.is_finishing() || target.info_value().uid != self.info_value().uid
                                || target.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
                                continue;
                            }
                            let former = target.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                                .replace(cookie);
                            drop(former);
                            let former = self.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                            drop(former);
                            break;
                        }
                    }
                }
            }
        }
        if let Some(task) = task { task.finishing_activity_changed()?; }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_stopped {
            self.abort_and_clear_options_for_finish()?;
        }
        Ok(())
    }

    fn abort_and_clear_options_for_finish(&self) -> Result<(), CallbackFailure> {
        // This receiver's original Home options are makeBasic; no animation-started
        // listener is installed by the admitted producer. Clear only at the abort point.
        self.clear_options_for_resume();
        Ok(())
    }

    fn write_finish_event(&self, tag: i32, task: &Task, reason: &str) -> Result<(), CallbackFailure> {
        let component = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord launch core not assigned"))?
            .short_component_name.clone();
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(tag, Some(&[EventItem::Int32(self.user_id_for_task()),
            EventItem::Int32(self as *const Self as usize as i32), EventItem::Int32(task.task_id_for_launch()),
            EventItem::String(&component), EventItem::String(reason)]));
        Ok(())
    }

    pub(in crate::window_manager) fn finish_if_possible_for_start(self: &Arc<Self>, reason: &str, oom_adjustment: bool)
        -> Result<i32, CallbackFailure> {
        self.finish_if_possible_with_result(0, None, None, reason, oom_adjustment)
    }

    // Observation borrows only the same Record and original failure. No storage loan
    // spans Log/readout; identities are local to this process, never Binder wire IDs.
    fn finish_diagnostic(&self, phase: &str, operation: &str, result: Option<i32>,
        failure: Option<&CallbackFailure>) {
        let finishing = self.is_finishing();
        native_framework::native_log_output::info_record(3, "NativeWindowDiag",
            &format!("DIAG finish owner=ActivityRecord phase={phase} operation={operation} record=0x{:x} ident={} finishing={finishing} result={result:?} current_binder_pid={} current_binder_uid={} {}",
                self as *const Self as usize, self as *const Self as usize as i32,
                binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid(),
                crate::window_manager::window_surface_placer::placement_failure_fields(failure)));
    }

    fn finish_if_possible_with_result(self: &Arc<Self>, result_code: i32,
        data: Option<&ParcelledIntent>, grants: Option<&crate::native_uri_grants::NeededUriGrants>,
        reason: &str, oom_adjustment: bool) -> Result<i32, CallbackFailure> {
        let diagnostics = crate::window_manager::window_surface_placer::placement_diagnostics_enabled();
        // Only a synchronous stack label, not a new lifecycle/trace state owner.
        let operation = std::cell::Cell::new("ActivityRecord.finishIfPossible.precondition");
        if diagnostics { self.finish_diagnostic("enter", operation.get(), None, None); }
        let outcome = (|| {
        if self.is_finishing() || !self.is_in_root_task_for_token()? {
            let message = if self.is_finishing() { "Duplicate finish request" } else { "Finish request when not in root task" };
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "ActivityTaskManager", &format!("{message}: {}", self.info_value().class_name));
            return Ok(0);
        }
        operation.set("ActivityRecord.getTask");
        let task = self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        operation.set("Task.getRootTask");
        let root_task = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        let may_adjust = (self.is_resumed_for_info() || {
            operation.set("Task.getTopResumedActivity");
            root_task.top_resumed_activity()?.is_none()
        }) && {
            operation.set("Task.isFocusedRootTaskOnDisplay");
            root_task.is_focused_root_task_on_display()?
        } && {
            operation.set("Task.isClearingToReuseTask");
            !task.is_clearing_to_reuse_task()?
        };
        operation.set("ActivityRecord.getWindowManager");
        let wm = self.service_for_finish()?;
        operation.set("WindowManager.getRootWindowContainer");
        let root = wm.root_for_animator().map_err(record_boundary)?;
        let global_focus = may_adjust && {
            operation.set("RootWindowContainer.isTopDisplayFocusedRootTask");
            root.top_focused_root_task_for_launch()?.as_ref()
                .map_or(false, |focused| Arc::ptr_eq(focused, &root_task))
        };
        operation.set("WindowManager.getActivityTaskManager");
        let atm = wm.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        operation.set("ActivityTaskManager.deferWindowLayout");
        atm.defer_window_layout_for_launch()?;
        let body = (|| {
            let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
            atm.remove_no_history_activity_for_finish(&projection);
            operation.set("ActivityRecord.makeFinishingLocked");
            self.make_finishing_for_start()?;
            // makeFinishing can detach the record through a synchronous callback;
            // Java captures the actual Task only after that call, not before it.
            operation.set("ActivityRecord.getTask.afterMakeFinishing");
            let task = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            operation.set("EventLog.wm_finish_activity");
            self.write_finish_event(30001, &task, reason)?;
            operation.set("Task.getActivityAbove");
            if let Some(next) = task.activity_above(self)? {
                if self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.flags & 0x0008_0000 != 0 {
                    next.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.add_flags(0x0008_0000);
                }
            }
            operation.set("ActivityRecord.pauseKeyDispatchingLocked");
            self.change_key_dispatching(true)?;
            if may_adjust && {
                operation.set("Task.topRunningActivity.focusable");
                task.top_running_activity_for_launch(true)?.is_none()
            } {
                operation.set("Task.adjustFocusToNextFocusableTask");
                task.adjust_focus_to_next_task("finish-top", false, global_focus)?;
            }
            operation.set("ActivityRecord.finishActivityResults");
            self.finish_activity_results_with_result(result_code, data, grants)?;
            operation.set("Task.getTopNonFinishingActivity");
            let end_task = task.top_non_finishing_activity()?.is_none() && {
                operation.set("Task.isClearingToReuseTask.afterResults");
                !task.is_clearing_to_reuse_task()?
            };
            let transition = atm.get_transition_controller();
            operation.set("TransitionController.requestCloseTransitionIfNeeded");
            let close = if end_task { transition.request_close_transition_for_start(task.clone())? }
                else { transition.request_close_transition_for_start(self.clone())? };
            let lifecycle = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle;
            if lifecycle == Some(ActivityRecordLifecycle::Resumed) {
                if end_task {
                    // getTaskInfo is evaluated even if every listener inherits a no-op.
                    operation.set("Task.getTaskInfo");
                    let info = task.get_task_info()?;
                    operation.set("TaskChangeNotification.notifyTaskRemovalStarted");
                    atm.notify_task_removal_started(info)?;
                }
                {
                    operation.set("ActivityRecord.getDisplayContent");
                    let display = self.display_for_record()?;
                    operation.set("DisplayContent.prepareAppTransition");
                    display.prepare_app_transition(2 /* TRANSIT_CLOSE */, 0)?;
                }
                if !transition.is_shell_transitions_enabled() && {
                    operation.set("Task.isAnimatingByRecents");
                    !task.is_animating_by_recents_for_finish()?
                } {
                    // Original Sets.newArraySet(task): both receivers consume the same
                    // Task before visibility changes; skip is added only after snapshotTasks
                    // returns normally. HOME's original snapshot mode is NONE, not a bitmap.
                    operation.set("TaskSnapshotController.snapshotTasks");
                    wm.snapshot_controller_for_activity()?.task
                        .snapshot_tasks(std::slice::from_ref(&task))?;
                    operation.set("TaskSnapshotController.addSkipClosingAppSnapshotTasks");
                    wm.snapshot_controller_for_activity()?.task
                        .add_skip_closing_app_snapshot_tasks(std::slice::from_ref(&task));
                }
                operation.set("ActivityRecord.setVisibility.false");
                self.set_visibility_for_finish(false)?;
                let last_ime_shown = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).last_ime_shown;
                if last_ime_shown && transition.is_shell_transitions_enabled() {
                    operation.set("Task.topRunningActivity.ime");
                    if let Some(next) = task.top_running_activity_for_launch(false)? {
                        next.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_ime_shown = true;
                    }
                }
                // getTaskFragment is evaluated again after the visibility/IME
                // callbacks, and again for startPausing as in the original body.
                operation.set("ActivityRecord.getTaskFragment");
                let fragment = self.task_for_info().map_err(record_boundary)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                operation.set("TaskFragment.getPausingActivity");
                if fragment.pausing_activity()?.is_none() {
                    operation.set("ActivityRecord.getTaskFragment.beforeStartPausing");
                    let fragment = self.task_for_info().map_err(record_boundary)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    operation.set("TaskFragment.startPausing");
                    fragment.start_pausing(false, false, None, "finish")?;
                }
                if end_task {
                    operation.set("LockTaskController.clearLockedTask");
                    atm.clear_locked_task_for_finish()?;
                    if may_adjust {
                        operation.set("ActivityRecord.setNeedsZBoost");
                        self.with_container_for_removal(|container| container.set_needs_z_boost(true))?;
                        operation.set("DisplayContent.assignWindowLayers");
                        self.display_for_record()?.assign_window_layers(false)?;
                    }
                }
                return Ok(1);
            }
            if lifecycle == Some(ActivityRecordLifecycle::Pausing) { return Ok(1); }
            if self.is_visible_requested() {
                if transition.is_shell_transitions_enabled() {
                    operation.set("Transition.setReady.close");
                    self.set_visibility_for_finish(false)?;
                    if let Some(close) = close { close.mark_close_ready()?; }
                } else {
                    operation.set("ActivityRecord.prepareActivityHideTransitionAnimation");
                    self.prepare_activity_hide_transition()?;
                }
            }
            operation.set("ActivityRecord.completeFinishing");
            let removed = self.complete_finishing_for_start("finishIfPossible")?;
            if oom_adjustment && self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle
                == Some(ActivityRecordLifecycle::Stopping) {
                operation.set("ActivityTaskManager.updateOomAdj");
                atm.schedule_oom_adjustment()?;
            }
            operation.set("Task.onlyHasTaskOverlayActivities");
            if task.only_has_task_overlay_activities(false)? {
                operation.set("Task.prepareHideTransitionForTaskOverlays");
                task.prepare_hide_transition_for_task_overlays()?;
            }
            Ok(if removed { 2 } else { 1 })
        })();
        if diagnostics { self.finish_diagnostic("body_return", operation.get(),
            body.as_ref().ok().copied(), body.as_ref().err()); }
        // Original finally replaces a body failure if continuation itself throws.
        operation.set("ActivityTaskManager.continueWindowLayout");
        if diagnostics { self.finish_diagnostic("finally_enter", operation.get(), None, None); }
        let continuation = atm.continue_window_layout_for_launch();
        if diagnostics { self.finish_diagnostic("finally_return", operation.get(),
            None, continuation.as_ref().err()); }
        continuation?;
        body
        })();
        if diagnostics { self.finish_diagnostic("return", operation.get(),
            outcome.as_ref().ok().copied(), outcome.as_ref().err()); }
        outcome
    }

    fn prepare_activity_hide_transition(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let display = self.display_for_record()?;
        display.prepare_app_transition(2 /* TRANSIT_CLOSE */, 0)?;
        self.set_visibility_for_finish(false)?;
        display.execute_app_transition()
    }

    pub(in crate::window_manager) fn prepare_activity_hide_transition_if_overlay(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        if self.is_task_overlay() { self.prepare_activity_hide_transition()?; }
        Ok(())
    }

    fn add_finishing_and_wait_for_idle(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        self.set_state_for_finish(ActivityRecordLifecycle::Finishing, "addToFinishingAndWaitForIdle")?;
        let wm = self.service_for_finish()?;
        let atm = wm.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        atm.add_finishing_activity_for_finish(self.clone());
        self.change_key_dispatching(false)?;
        wm.root_for_animator().map_err(record_boundary)?
            .resume_focused_tasks_for_launch(None, None, None, false)
    }

    fn complete_finishing_for_start(self: &Arc<Self>, reason: &str) -> Result<bool, CallbackFailure> {
        Ok(self.complete_finishing_for_finish(true, reason)?.is_none())
    }

    pub(in crate::window_manager) fn complete_finishing_for_finish(self: &Arc<Self>, update_visibility: bool,
        reason: &str) -> Result<Option<Arc<Self>>, CallbackFailure> {
        let (finishing, lifecycle, visible) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.finishing, state.lifecycle, state.visible_requested || matches!(state.lifecycle,
                Some(ActivityRecordLifecycle::Paused | ActivityRecordLifecycle::Started)))
        };
        if !finishing || lifecycle == Some(ActivityRecordLifecycle::Resumed) {
            let message: Vec<u16> = "Activity must be finishing and not resumed to complete".to_utf16_vec();
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        if lifecycle == Some(ActivityRecordLifecycle::Pausing) { return Ok(Some(self.clone())); }
        let task = self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if update_visibility && visible && !task.is_clearing_to_reuse_task()? {
            let display = self.display_for_record()?;
            let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?;
            if self.occludes_parent_for_visibility(true)?
                || (atm.is_keyguard_locked_for_launch(display.display_id_for_root())
                    && atm.top_activity_occludes_keyguard_for_finish(display.display_id_for_root(), self.as_ref())) {
                display.ensure_activity_visibility_for_finish(true)?;
            }
        }
        let area = task.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let next = area.top_running_activity_considering_keyguard(true)?;
        if next.is_some() && task.is_embedded_fragment()? {
            return Err(record_boundary("completeFinishing adjacent organized removal delay receiver is not paired"));
        }
        let next_not_yet_visible = next.as_ref().map_or(false, |next|
            !next.now_visible_for_resume() || !next.is_visible_requested());
        if let Some(next) = next.as_ref() {
            if next_not_yet_visible
                && self.display_for_record()?.sleeping_for_task_info() {
                let next_task = next.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                next_task.clear_last_paused_activity_if_same(next)?;
            }
        }
        let removed = if visible {
            if next_not_yet_visible {
                self.add_to_stopping_for_finish(false, false, "completeFinishing")?;
                self.set_state_for_finish(ActivityRecordLifecycle::Stopping, "completeFinishing")?;
                false
            } else if self.add_finishing_and_wait_for_idle()? { false }
            else { self.destroy_if_possible_for_start(reason)? }
        } else {
            self.add_finishing_and_wait_for_idle()?;
            self.destroy_if_possible_for_start(reason)?
        };
        Ok(if removed { None } else { Some(self.clone()) })
    }

    pub(in crate::window_manager) fn defer_relaunch_until_paused_for_finish(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).defer_relaunch_until_paused
    }

    pub(in crate::window_manager) fn set_defer_hiding_client_for_pause(self: &Arc<Self>, value: bool) -> Result<(), CallbackFailure> {
        let update_visibility = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.defer_hiding_client == value { return Ok(()); }
            state.defer_hiding_client = value;
            !value && !state.visible_requested
        };
        if update_visibility {
            self.set_visibility_for_finish(false)?;
        }
        Ok(())
    }

    fn set_client_visibility_for_finish(&self, visible: bool) -> Result<(), CallbackFailure> {
        if !visible && self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .defer_hiding_client { return Ok(()); }
        {
            let mut token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let token = token.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if token.client_visible == visible { return Ok(()); }
            token.set_client_visible(visible);
        }
        // WindowToken commits the field before the reverse child dispatch. The field
        // guard does not survive a client Binder call or any reentrant callback.
        self.send_app_visibility_to_clients()
    }

    fn set_visibility_for_finish(self: &Arc<Self>, visible: bool) -> Result<(), CallbackFailure> {
        if self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "WindowManager",
                &format!("Attempted to set visibility of non-existing app token: {:?}", self.token));
            return Ok(());
        }
        let same_visibility = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            visible == state.visible_requested && visible == state.visible
        };
        if same_visibility {
            let (client_matches, controller) = {
                let token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let token = token.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                (token.client_visible == visible, token.container.transition_controller())
            };
            if client_matches && controller.is_shell_transitions_enabled() { return Ok(()); }
        }
        if visible {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).defer_hiding_client = false;
        }
        let defer = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).defer_hiding_client;
        self.set_visibility_inner_for_finish(visible, defer)?;
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        atm.add_visibility_layout_reason()?;
        atm.notify_activity_visibility_changed(self.clone())?;
        atm.set_app_visibilities_changed_since_last_pause(true);
        Ok(())
    }

    fn set_visibility_inner_for_finish(self: &Arc<Self>, visible: bool, defer: bool)
        -> Result<(), CallbackFailure> {
        // This original dereference occurs even when requested visibility is already false.
        let display = self.display_for_record()?;
        let app_transition = display.app_transition_for_launch()?;
        let requested = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_requested;
        if !visible && !requested {
            let last_defer = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_defer_hiding_client;
            if !defer && last_defer {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_defer_hiding_client = defer;
                self.set_client_visibility_for_finish(false)?;
            }
            return Ok(());
        }
        let controller = display.transition_controller_for_activity_start()?;
        let mut collecting = false;
        let mut finishing = false;
        if controller.is_shell_transitions_enabled() {
            collecting = controller.is_collecting();
            if collecting {
                controller.collect_transition_participant(self.clone(), false)?;
            } else {
                finishing = controller.in_finishing_transition(self.as_ref())?;
            }
            if !collecting && !finishing && !display.sleeping_for_task_info() {
                native_framework::native_log_output::error_record(
                    native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                    &format!("setVisibility={visible} while transition is not collecting or finishing {}",
                        self.diagnostic_string()?));
                if visible {
                    let owner = self.with_container_for_removal(|container| container.sync_transaction_reference())?
                        .owner()?;
                    let mut transaction = PendingTransactionLease::new(owner).map_err(record_boundary)?;
                    let mut parent = self.parent_for_ordering();
                    while let Some(ancestor) = parent {
                        if matches!(&ancestor, AreaParent::DisplayContent(_)) { break; }
                        if let Some(surface) = ancestor.surface_for_child()? {
                            transaction.transaction().show(&surface)?;
                        }
                        parent = ancestor.app_transition_target_parent()?
                            .and_then(|ancestor| ancestor.parent_for_ordering());
                    }
                }
            }
        }
        self.on_child_visibility_requested(visible)?;
        // Each set/remove is a separate original operation. No private field
        // guard survives setVisibleRequested's parent and process callbacks.
        let current_display = self.display_for_record()?;
        current_display.remove_opening_activity(self)?;
        current_display.remove_closing_activity_for_finish(self)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).waiting_to_show = false;
        self.set_visible_requested_for_removal(visible)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_defer_hiding_client = defer;
        if !visible {
            let finishing_or_stopped = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.finishing || state.lifecycle == Some(ActivityRecordLifecycle::Stopped)
            };
            if finishing_or_stopped { current_display.notify_unknown_app_removed(self)?; }
            let moved_without_draw = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.starting_moved && !state.first_window_drawn
            };
            if moved_without_draw && !self.animation_children()?.is_empty() {
                self.set_client_visibility_for_finish(false)?;
            }
        } else {
            if !app_transition.is_transition_set() && app_transition.is_ready() {
                current_display.add_opening_activity(self.clone())?;
            }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).starting_moved = false;
            if !self.is_visible() || self.is_app_stopped_for_window() {
                self.clear_all_drawn();
                if !self.is_visible() {
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).waiting_to_show = true;
                    let client_visible = self.window_token.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.client_visible;
                    if !client_visible {
                        self.for_all_windows_top_to_bottom(&mut |window| {
                            let animator = window.retained_window_reference().window_animator()?;
                            if animator.draw_state() == 4 {
                                animator.reset_draw_state()?;
                                window.retained_window_reference().force_reporting_resized_for_visibility();
                            }
                            Ok(false)
                        })?;
                    }
                }
            }
            self.set_client_visibility_for_finish(true)?;
            self.request_update_wallpaper_for_visibility()?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_stopped = false;
            self.transfer_starting_window_for_visibility()?;
        }
        if collecting || finishing { return Ok(()); }
        if self.defer_commit_visibility_for_start(visible)? { return Ok(()); }
        self.commit_visibility_for_removal(visible, true, false)?;
        self.update_reported_visibility_for_removal()
    }

    pub(in crate::window_manager) fn request_update_wallpaper_for_visibility(&self) -> Result<(), CallbackFailure> {
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.as_window_state().expect("original ActivityRecord WindowState child")
                .retained_window_reference().window.request_update_wallpaper_for_visibility()?;
        }
        Ok(())
    }

    fn transfer_starting_window_for_visibility(&self) -> Result<(), CallbackFailure> {
        if let Some(window) = self.find_main_window(false)? {
            if window.window_animator()?.get_shown()? { return Ok(()); }
        }
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for activity in task.activities_for_starting_window_transfer()? {
            if std::ptr::eq(activity.as_ref(), self) { break; }
            if !activity.is_visible_requested() && (activity.starting_data.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
                || activity.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()) {
                return Err(record_boundary("ActivityRecord nonnull transferStartingWindow receiver is not paired"));
            }
        }
        Ok(())
    }

    fn defer_commit_visibility_for_start(self: &Arc<Self>, visible: bool)
        -> Result<bool, CallbackFailure> {
        let display = self.display_for_record()?;
        if display.transition_controller_for_activity_start()?.is_shell_transitions_enabled() {
            return Ok(false);
        }
        let transition = display.app_transition_for_launch()?;
        if !transition.is_transition_set()
            && (self.activity_type_for_task() == 2 || !self.is_animating(2, 8)?) {
            return Ok(false);
        }
        if self.wait_for_entering_pinned_mode() && self.is_visible() == visible {
            return Ok(false);
        }
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        let ignore_screen_on = self.can_turn_screen_on_for_resume()?
            || atm.keyguard_going_away_for_display(display.display_id_for_root());
        if !display.ok_to_animate_for_activity(true, ignore_screen_on)? { return Ok(false); }
        if visible {
            display.add_opening_activity(self.clone())?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entering_animation = true;
        } else if self.is_visible() {
            display.add_closing_activity(self.clone())?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entering_animation = false;
        }
        if transition.transit_flags() & 0x20 != 0 {
            if let Some(window) = display.find_focused_window()? {
                if let Some(activity) = window.token.as_activity_record() {
                    display.add_opening_activity(Arc::clone(activity))?;
                }
            }
        }
        Ok(true)
    }

    pub(in crate::window_manager) fn make_invisible_for_finish(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if !self.is_visible_requested() { return Ok(()); }
        let result = (|| -> Result<(), CallbackFailure> {
            let can_enter_pip = self.can_enter_picture_in_picture_before_stopping()?;
            let lifecycle = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .lifecycle;
            let defer = can_enter_pip && !matches!(lifecycle,
                Some(ActivityRecordLifecycle::Started | ActivityRecordLifecycle::Stopping
                    | ActivityRecordLifecycle::Stopped | ActivityRecordLifecycle::Paused));
            self.set_defer_hiding_client_for_pause(defer)?;
            self.set_visibility_for_finish(false)?;
            // The state is read again after setVisibility's reentrant callbacks.
            let lifecycle = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .lifecycle;
            match lifecycle {
                Some(ActivityRecordLifecycle::Stopping | ActivityRecordLifecycle::Stopped) => {
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .supports_enter_pip_on_task_switch = false;
                }
                Some(ActivityRecordLifecycle::Resumed | ActivityRecordLifecycle::Initializing
                    | ActivityRecordLifecycle::Pausing | ActivityRecordLifecycle::Paused
                    | ActivityRecordLifecycle::Started) => {
                    self.add_to_stopping_for_finish(true, can_enter_pip, "makeInvisible")?;
                }
                _ => {}
            }
            Ok(())
        })();
        if let Err(failure) = result {
            if !has_original_exception_fact(&failure) { return Err(failure); }
            let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else {
                return Err(failure);
            };
            let component = self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .value.component.clone();
            let component = component.map_or_else(|| "null".to_owned(), |component|
                format!("ComponentInfo{{{}/{}}}", component.package_name(), component.class_name()));
            let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
            let message: Vec<u16> = format!("Exception thrown making hidden: {}", component)
                .to_utf16_vec();
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 5, &tag, &message, readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        }
        Ok(())
    }

    fn can_enter_picture_in_picture_before_stopping(&self) -> Result<bool, CallbackFailure> {
        if !self.supports_picture_in_picture()? { return Ok(false); }
        Err(record_boundary("ActivityRecord checkEnterPictureInPictureState AppOps/VR/display/lock predicates are not paired"))
    }

    pub(in crate::window_manager) fn supports_picture_in_picture(&self) -> Result<bool, CallbackFailure> {
        let supports = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.windowing_capabilities().map_err(CallbackFailure::new)?
            .supports_picture_in_picture;
        // These are the three original supportsPictureInPicture predicates, in order.
        // retrieveSettings remains the producer boundary for the service capability;
        // its constructor value does not establish that PiP is disabled at runtime.
        if !supports { return Ok(false); }
        if !matches!(self.activity_type_for_task(), 0 | 1) { return Ok(false); }
        if self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .flags & 0x0040_0000 == 0 { return Ok(false); }
        Ok(true)
    }

    pub(in crate::window_manager) fn resumes_while_pausing(&self) -> bool {
        const FLAG_RESUME_WHILE_PAUSING: u32 = 0x0000_4000;
        self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .flags & FLAG_RESUME_WHILE_PAUSING != 0
    }

    pub(in crate::window_manager) fn enable_pip_on_task_switch(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .supports_enter_pip_on_task_switch = true;
    }

    pub(in crate::window_manager) fn can_force_resize_non_resizable(&self, windowing_mode: i32,
        task_supports_multi_window: bool) -> Result<bool, CallbackFailure> {
        const WINDOWING_MODE_PINNED: i32 = 2;
        const RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION: i32 = 1;
        const RESIZE_MODE_RESIZEABLE: i32 = 2;
        let info = self.info_value();
        let supports_pip = info.flags & 0x0040_0000 != 0;
        if windowing_mode == WINDOWING_MODE_PINNED && supports_pip {
            return Ok(false);
        }
        let capabilities = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.windowing_capabilities().map_err(CallbackFailure::new)?;
        let supports = task_supports_multi_window || self.supports_multi_window_for_switch(&info,
            capabilities.supports_multi_window, capabilities.force_resizable_activities)?;
        if native_framework::WindowConfiguration::in_multi_window_mode(
            windowing_mode) && supports && !capabilities.force_resizable_activities {
            return Ok(false);
        }
        Ok(!matches!(info.activity_resize_mode, RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION | RESIZE_MODE_RESIZEABLE))
    }

    fn supports_multi_window_for_switch(&self, info: &ResolvedActivity, multi_window_enabled: bool,
        force_resizable: bool) -> Result<bool, CallbackFailure> {
        if self.activity_type_for_task() == 2 || !multi_window_enabled { return Ok(false); }
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        let Some(area) = task.display_area_for_launch()? else { return Ok(false); };
        let resizable = force_resizable
            || native_framework::native_activity_info_config::is_resizeable_mode(info.activity_resize_mode)
            || info.flags & 0x0040_0000 != 0
            || task.is_embedded_fragment()?;
        if !resizable && !area.supports_non_resizable_multi_window()? { return Ok(false); }
        let Some(layout) = info.activity_window_layout.as_ref() else { return Ok(true); };
        let fields = layout.snapshot();
        area.supports_activity_min_width_height_multi_window(fields.min_width, fields.min_height, Some(self))
    }

    pub(in crate::window_manager) fn no_display_for_task_switch(&self) -> Result<bool, CallbackFailure> {
        let prefix = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(prefix.as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?
            .window_style.no_display)
    }

    pub(in crate::window_manager) fn cancel_initializing_for_visibility(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            self.remove_starting_window_animation(false)?;
        }
        let display = self.display_for_record()?;
        if !display.unknown_app_visibilities_resolved()? {
            display.notify_unknown_app_removed(self)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn client_visibility_deferred(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .client_visibility_deferred
    }

    pub(in crate::window_manager) fn set_client_visibility_deferred(&self, deferred: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .client_visibility_deferred = deferred;
    }

    pub(in crate::window_manager) fn configuration_change_flags_for_visibility(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).config_change_flags
    }

    pub(in crate::window_manager) fn handle_already_visible_for_finish(&self) -> Result<(), CallbackFailure> {
        self.stop_freezing_screen_after_pause(false)?;
        let options = self.returning_options.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if options.is_some() {
            // Original scheduleOnNewActivityOptions catches only RemoteException.
            // A missing sender is neither a legitimate null returningOptions nor
            // a RemoteException. Keep this nonnull producer/receiver boundary open.
            return Err(record_boundary("ActivityRecord returning-options client transaction is not paired"));
        }
        Ok(())
    }

    pub(in crate::window_manager) fn make_visible_if_needed_for_finish(self: &Arc<Self>,
        starting: Option<&Arc<ActivityRecord>>, report_to_client: bool)
        -> Result<(), CallbackFailure> {
        if (self.is_resumed_for_info() && self.is_visible_requested())
            || starting.map_or(false, |starting| Arc::ptr_eq(starting, self)) {
            return Ok(());
        }
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The original root-task read is outside try/catch.
        let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        let result = (|| -> Result<(), CallbackFailure> {
            if root.has_translucent_activity_waiting() {
                let options = self.returning_options.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(options) = options {
                    self.abort_and_clear_options_for_finish()?;
                    let old = self.pending_options.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).replace(options);
                    drop(old);
                }
                root.add_undrawn_activity_for_visibility(self.clone());
            }
            self.set_visibility_for_finish(true)?;
            let process = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .app.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            process.post_pending_ui_clean_msg(true)?;
            if report_to_client {
                self.set_client_visibility_deferred(false);
                self.make_active_if_needed_for_resume(starting)?;
            } else {
                self.set_client_visibility_deferred(true);
            }
            let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?;
            let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
            atm.remove_stopping_activity_for_finish(&projection);
            Ok(())
        })();
        if let Err(failure) = result {
            if !has_original_exception_fact(&failure) { return Err(failure); }
            let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else {
                return Err(failure);
            };
            let component = self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .value.component.clone();
            let component = component.map_or_else(|| "null".to_owned(), |component|
                format!("ComponentInfo{{{}/{}}}", component.package_name(), component.class_name()));
            let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
            let message: Vec<u16> = format!("Exception thrown making visible: {}", component)
                .to_utf16_vec();
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 5, &tag, &message, readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        }
        // Even an Exception handled above still executes this original suffix.
        self.handle_already_visible_for_finish()
    }

    pub(in crate::window_manager) fn make_visible_and_restart_for_finish(self: &Arc<Self>,
        starting: Option<&Arc<ActivityRecord>>, config_changes: i32, and_resume: bool)
        -> Result<(), CallbackFailure> {
        let is_starting = starting.map_or(false, |starting| Arc::ptr_eq(starting, self));
        if !is_starting {
            // mayFreezeScreenLocked first reads hasProcess. It does not query
            // crashing/ANR or the display when the original app field is null.
            if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app.is_some() {
                let _ = config_changes;
                return Err(record_boundary("ActivityRecord startFreezingScreenLocked process/freeze body is not paired"));
            }
        }
        if !self.is_visible_requested() || self.launch_task_behind() {
            self.set_visibility_for_finish(true)?;
        }
        if !is_starting {
            let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?;
            let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
            atm.start_specific_activity_for_resume(&projection, and_resume, true)?;
        }
        Ok(())
    }

    // EnsureActivitiesVisibleHelper supplies ignoreVisibility=true. Both global and
    // launch-time changes use these same root, finishing and visibility checks.
    pub(in crate::window_manager) fn ensure_activity_configuration_for_visibility(&self,
        global_changes: i32, preserve_window: bool, ignore_visibility: bool)
        -> Result<bool, CallbackFailure> {
        self.ensure_activity_configuration_for_orientation(global_changes, preserve_window, ignore_visibility, false)
    }

    fn ensure_activity_configuration_for_orientation(&self, global_changes: i32,
        preserve_window: bool, ignore_visibility: bool, is_requested_orientation_changed: bool)
        -> Result<bool, CallbackFailure> {
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        if root.configuration_will_change() { return Ok(true); }
        let (finishing, lifecycle) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.finishing, state.lifecycle)
        };
        if finishing {
            self.stop_freezing_screen_after_pause(false)?;
            return Ok(true);
        }
        if lifecycle == Some(ActivityRecordLifecycle::Destroyed) { return Ok(true); }
        if !ignore_visibility {
            if matches!(lifecycle,
                Some(ActivityRecordLifecycle::Stopping | ActivityRecordLifecycle::Stopped)) {
                return Ok(true);
            }
            if !self.should_be_visible_for_finish()? { return Ok(true); }
        }
        let display_id = self.display_id_for_launch_power()?;
        let display_changed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = state.last_reported_display_id != display_id;
            if changed {
                state.last_reported_display_id = display_id;
            }
            changed
        };
        if self.is_visible_requested() {
            self.update_compat_display_insets()?;
        }
        let last_reported = self.launch_core.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .last_reported_configuration.merged_configuration();
        let current = self.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.full_configuration();
        let force_new_config = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).force_new_config;
        // Java Configuration.equals excludes seq; a diff mask is not equality.
        if current.equals_exact(&last_reported) && !force_new_config && !display_changed {
            return Ok(true);
        }
        // getConfigurationChanges excludes the window-only mask after actual bucket
        // filtering. The nullable field remains independent of any Resource qualifier array.
        let changes = {
            let sizes = self.size_configurations.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            native_framework::native_size_configuration_buckets::SizeConfigurationBuckets::filter_diff(
                last_reported.diff(&current), &last_reported, &current, sizes.as_ref()) & !0x2000_0000
        };
        let merged_override = self.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.merged_override_configuration().clone();
        let process = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app.clone();
        let global = match process.as_ref() {
            Some(process) => process.configuration(),
            None => self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?.global_configuration_for_record()?,
        };
        // Original setConfiguration updates the retained inputs before merged computation;
        // failure is not a rollback to the old object or an off-side replacement.
        let reported = {
            let mut core = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            core.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .last_reported_configuration.set_configuration(&global, &merged_override, true)
        };
        reported.map_err(record_boundary)?;
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle
            == Some(ActivityRecordLifecycle::Initializing) { return Ok(true); }
        let thread = process.as_ref().map(|process| process.application_thread())
            .transpose().map_err(CallbackFailure::new)?.flatten();
        if let Some(thread) = thread.as_ref() {
            if changes != 0 || force_new_config {
                let info = self.info_value();
                let mut handled = info.activity_config_changes as u32;
                if info.target_sdk_version < 13 { handled |= 0x0c00; } // HONEYCOMB_MR2
                const UI_MODE_CHANGED: u32 = 0x0200;
                const UI_MODE_TYPE_MASK: i32 = 0x0f;
                const VR_HEADSET: i32 = 7;
                if info.target_sdk_version < 26 && changes == UI_MODE_CHANGED
                    && self.requested_vr_component.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
                    && ((last_reported.ui_mode & UI_MODE_TYPE_MASK) == VR_HEADSET)
                        != ((current.ui_mode & UI_MODE_TYPE_MASK) == VR_HEADSET) {
                    handled |= UI_MODE_CHANGED;
                }
                if force_new_config || changes & !handled != 0 {
                    let record = self.color_controller.record.upgrade()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    return record.relaunch_for_configuration(thread, &task, changes, handled,
                        global_changes, preserve_window, is_requested_orientation_changed);
                }
            }
            let sent = native_application_thread_client::schedule_activity_configuration(thread, &self.token,
                &merged_override, display_changed.then_some(display_id));
            if let Err(error) = sent {
                if !native_framework::native_binder_death::is_remote_callback_failure(&error) {
                    return Err(error);
                }
            }
        } else if changes != 0 || force_new_config {
            self.stop_freezing_screen_after_pause(false)?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_new_config = false;
            return Ok(true);
        }
        if changes != 0 { self.stop_freezing_screen_after_pause(false)?; }
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    fn relaunch_for_configuration(self: &Arc<Self>, thread: &SpIBinder, task: &Arc<Task>,
        changes: u32, handled: u32, global_changes: i32, preserve_window: bool,
        is_requested_orientation_changed: bool) -> Result<bool, CallbackFailure> {
        const RESIZE_CHANGES: u32 = 0x0d80; // orientation, screen layout, screen size, smallest size
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).config_change_flags |= changes as i32;
        self.freeze_for_relaunch_if_needed(global_changes)?;
        let preserve_window = preserve_window && changes & !RESIZE_CHANGES == 0
            && !self.is_freezing_screen_for_window();
        let reason = if changes & !handled & RESIZE_CHANGES != 0 {
            if task.is_drag_resizing()? { 1 } else { 2 }
        } else { 0 };
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.force_new_config = false;
            state.relaunch_reason = reason;
        }
        if is_requested_orientation_changed { self.set_orientation_relaunching(true)?; }
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.lifecycle == Some(ActivityRecordLifecycle::Pausing) {
                state.defer_relaunch_until_paused = true;
                state.preserve_window_on_deferred_relaunch = preserve_window;
                return Ok(true);
            }
        }
        self.relaunch_activity_locked(thread, task, preserve_window)?;
        Ok(false)
    }

    fn freeze_for_relaunch_if_needed(&self, changes: i32) -> Result<(), CallbackFailure> {
        if self.may_freeze_screen_for_orientation()
            && self.parent_for_ordering().is_some()
            && ((changes & !0x2000_0000) != 0 || !self.display_for_record()?.ok_to_display_for_launch(false, false)?) {
            self.start_freezing_screen_for_orientation()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn relaunch_after_pause(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let preserve_window = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .preserve_window_on_deferred_relaunch;
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let thread = self.process_for_launch_power().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .application_thread().map_err(CallbackFailure::new)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.relaunch_activity_locked(&thread, &task, preserve_window)
    }

    fn relaunch_activity_locked(self: &Arc<Self>, thread: &SpIBinder, task: &Arc<Task>,
        preserve_window: bool) -> Result<(), CallbackFailure> {
        use native_application_thread_client::launch_activity_transport::ActivityRelaunchData;
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        if !preserve_window { self.record_last_ime_shown()?; }
        let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        root.check_translucent_activity_waiting_for_relaunch(self)?;
        let and_resume = self.should_be_resumed(None)?;
        let config_changes = self.configuration_change_flags_for_visibility();
        let component = self.short_component_for_pause()?;
        let mask = format!("{config_changes:x}");
        let _ = write_event_array(if and_resume { 30019 } else { 30020 }, Some(&[
            EventItem::Int32(self.user_id_for_task()), EventItem::Int32(self.original_identity_hash_code_for_policy()),
            EventItem::Int32(task.task_id_for_launch()), EventItem::String(&component), EventItem::String(&mask),
        ]));
        self.freeze_for_relaunch_if_needed(0)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_new_config = false;
        self.start_relaunching_locked()?;

        let global = self.process_for_launch_power().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .configuration();
        let override_config = self.with_container_for_removal(|container|
            container.merged_override_configuration().clone())?;
        let (results, intents) = self.pending_lists_for_launch(and_resume);
        let data = ActivityRelaunchData {
            pending_results: results, pending_new_intents: intents,
            config_changes, preserve_window,
            global_configuration: ConfigurationReference::from_value(global),
            override_configuration: ConfigurationReference::from_value(override_config),
        };
        let forward = and_resume && self.is_transition_forward_for_launch()?;
        let fake_focus = and_resume && self.should_send_compat_fake_focus_for_launch()?;
        if let Err(status) = native_application_thread_client::schedule_relaunch_activity(thread,
            &self.token, &data, and_resume, forward, fake_focus) {
            let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
            if !native_framework::native_binder_death::is_remote_callback_failure(&failure) { return Err(failure); }
        }

        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        let original: Arc<dyn ActivityTaskStarterRecord> = self.clone();
        if and_resume {
            let retired_results = self.results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            let retired_intents = self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired_results);
            drop(retired_intents);
            atm.on_activity_resumed_for_app_warnings(&original)?;
        } else {
            atm.activity_idle_launch_handler().remove_callbacks(self.pause_timeout_callback, None);
            self.set_state_for_finish(ActivityRecordLifecycle::Paused, "relaunchActivityLocked")?;
        }
        atm.remove_stopping_activity_for_finish(&original);
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.config_change_flags = 0;
        state.defer_relaunch_until_paused = false;
        state.preserve_window_on_deferred_relaunch = false;
        Ok(())
    }

    pub(in crate::window_manager) fn should_be_visible_unchecked_for_finish(&self) -> Result<bool, CallbackFailure> {
        let root = self.task_for_info().map_err(record_boundary)?
            .map(|task| task.root_task_for_launch_ticks()).transpose().map_err(record_boundary)?;
        let ignoring_keyguard = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .visible_ignoring_keyguard;
        let Some(root) = root else { return Ok(false); };
        if !ignoring_keyguard { return Ok(false); }
        if self.windowing_mode_for_visibility().map_err(record_boundary)? == 2
            && root.force_hidden_for_stopping()? { return Ok(false); }
        if let Some(task) = self.task_for_info().map_err(record_boundary)? {
            if task.has_organized_task_fragment_for_visibility()? {
                // The actual organizer presence is not interchangeable with isEmbedded.
                return Err(record_boundary("TaskFragment trusted-embedding/overlay permission predicates are not paired"));
            }
        }
        let display = self.display_for_record()?;
        if display.sleeping_for_task_info() {
            return self.can_turn_screen_on_for_resume();
        }
        let can_show_insecure = display.can_show_with_insecure_keyguard_for_visibility()?;
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        atm.check_keyguard_visibility_for_finish(can_show_insecure,
            || self.display_id_for_launch_power(), self)
    }

    pub(in crate::window_manager) fn should_be_visible_for_finish(&self) -> Result<bool, CallbackFailure> {
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        let behind = task.get_visibility(None)? == super::task::TaskFragmentVisibility::Invisible
            || task.occluding_activity_above_for_visibility(self)?.is_some();
        // The original shouldBeVisible(behind,false) updates this same field before the
        // keyguard query; it is not a side-effect-free cached visibility lookup.
        self.update_visibility_ignoring_keyguard(behind)?;
        self.should_be_visible_unchecked_for_finish()
    }

    pub(in crate::window_manager) fn visibility_ignoring_keyguard_for_finish(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_ignoring_keyguard
    }

    pub(in crate::window_manager) fn add_to_stopping_for_finish(self: &Arc<Self>, schedule_idle: bool,
        idle_delayed: bool, reason: &str) -> Result<(), CallbackFailure> {
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
        if !atm.contains_stopping_activity_for_finish(&projection) {
            let component = self.short_component_for_pause()?;
            use native_framework::native_event_log_client::{EventItem, write_event_array};
            let _ = write_event_array(30066, Some(&[EventItem::Int32(self.user_id_for_task()),
                EventItem::Int32(self.as_ref() as *const Self as usize as i32),
                EventItem::String(&component), EventItem::String(reason)]));
            atm.add_stopping_activity_for_finish(projection);
        }
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        let force_idle = atm.stopping_activity_count_for_finish() > 3
            || (task.root_activity_for_stopping()?.as_ref().map_or(false, |record| Arc::ptr_eq(record, self))
                && root.children_for_ordering()?.len() <= 1);
        if schedule_idle || force_idle {
            if idle_delayed { atm.schedule_idle_timeout_for_finish(self.clone())?; }
            else { atm.schedule_idle_for_finish()?; }
        } else { root.check_ready_for_sleep_for_finish()?; }
        Ok(())
    }

    pub(in crate::window_manager) fn destroy_if_possible_for_start(self: &Arc<Self>, reason: &str) -> Result<bool, CallbackFailure> {
        self.set_state_for_finish(ActivityRecordLifecycle::Finishing, "destroyIfPossible")?;
        let wm = self.service_for_finish()?;
        let atm = wm.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
        atm.remove_stopping_activity_for_finish(&projection);
        let task = self.task_for_info().map_err(record_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root_task = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        let area = task.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let next = area.top_running_activity_for_resume()?;
        if next.is_none() && root_task.is_focused_root_task_on_display()?
            && area.get_or_create_root_home_task(&wm, &atm)?.is_some() {
            self.add_finishing_and_wait_for_idle()?;
            return Ok(false);
        }
        self.make_finishing_for_start()?;
        let removed = self.destroy_immediately_for_start(&format!("finish-imm:{reason}"))?;
        if next.is_none() {
            wm.root_for_animator().map_err(record_boundary)?.ensure_visibility_and_config_after_finish(
                None, self.display_id_for_launch_power()?, false, true)?;
        }
        if removed { wm.root_for_animator().map_err(record_boundary)?.resume_focused_tasks_for_launch(None, None, None, false)?; }
        Ok(removed)
    }
    pub(in crate::window_manager) fn set_token_paused_for_input(&self, paused: bool) -> Result<bool, String> {
        let mut token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let token = token.as_mut().ok_or("ActivityRecord WindowToken not assigned")?;
        if token.paused == paused { return Ok(false); }
        token.paused = paused;
        Ok(true)
    }
    pub(in crate::window_manager) fn token_paused_for_input(&self) -> Result<bool, CallbackFailure> {
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.paused).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn window_type_for_context_attachment(&self) -> Result<i32, CallbackFailure> {
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.window_type).ok_or_else(|| record_boundary(
                "ActivityRecord's constructor-issued WindowToken is not attached"))
    }
    pub(in crate::window_manager) fn input_dispatching_timeout_for_window(&self) -> i64 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_dispatching_timeout_millis
    }
    pub(in crate::window_manager) fn letterbox_inner_bounds_for_input(&self) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        let controller = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.letterbox.clone();
        controller.inner_bounds_for_input(self)
    }
    fn change_key_dispatching(&self, pause: bool) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.keys_paused == pause { return Ok(()); }
            state.keys_paused = pause;
        }
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.display_content().map_err(record_boundary)?;
        if let Some(display) = display {
            let monitor = display.input_monitor_for_activity().map_err(record_boundary)?;
            if pause { monitor.pause_dispatching_lw(self) } else { monitor.resume_dispatching_lw(self) }
                ?;
        }
        Ok(())
    }
    fn display_for_record(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        self.display_for_record_nullable()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn move_focusable_activity_to_top(self: &Arc<Self>, reason: &str)
        -> Result<bool, CallbackFailure> {
        if !self.is_activity_focusable()? { return Ok(false); }
        let Some(task) = self.task_for_info().map_err(record_boundary)? else {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "WindowManager",
                &format!("moveFocusableActivityToTop: invalid root task: {}",
                    self.activity_component_for_input_sink()?.flatten_to_short_string()));
            return Ok(false);
        };
        let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        let display = self.display_for_record()?;
        if let Some(focused) = display.focused_activity_for_record() {
            if focused.belongs_to_task(&task) {
                let mut top_focusable = None;
                for candidate in display.leaf_tasks_top_down().map_err(record_boundary)? {
                    if candidate.container_is_focusable()? {
                        top_focusable = Some(candidate); break;
                    }
                }
                if top_focusable.as_ref().map_or(false, |top| Arc::ptr_eq(top, &task)) {
                    if !Arc::ptr_eq(&focused, self) {
                        display.set_focused_app(Some(Arc::clone(self)))?;
                    }
                    return Ok(!self.is_resumed_for_info());
                }
            }
        }
        root.move_to_front_for_launch(reason, Some(&task))?;
        // Root.getTopResumedActivity compares the original resumed slots after movement.
        let wm = self.color_controller.service.upgrade().ok_or_else(|| record_boundary("WMS released"))?;
        if wm.root_for_animator().map_err(record_boundary)?.top_resumed_activity_for_launch()?
            .as_ref().map_or(false, |top| Arc::ptr_eq(top, self)) {
            wm.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .set_last_resumed_activity_unchecked(Arc::clone(self) as Arc<dyn
                    crate::native_activity_task_manager::ActivityTaskStarterRecord>, reason)?;
        }
        Ok(true)
    }
    pub(in crate::window_manager) fn process_for_launch_power(&self) -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app.clone()
    }

    /// Original getInputApplicationHandle: retain the cached actual object until
    /// update observes a changed name or timeout. No replacement process lookup.
    pub(in crate::window_manager) fn input_application_handle(&self, update: bool)
        -> Result<Arc<native_framework::native_input_application_handle::InputApplicationHandle>, CallbackFailure> {
        use native_framework::native_input_application_handle::InputApplicationHandle;
        let present = self.input_application_handle.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if !present {
            let token = self.token.clone();
            let name = self.diagnostic_string()?.to_utf16_vec();
            let timeout = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .input_dispatching_timeout_millis;
            let handle = Arc::new(InputApplicationHandle::new(Some(token), Some(name), timeout));
            let previous = self.input_application_handle.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).replace(handle);
            drop(previous);
        } else if update {
            let name: Vec<u16> = self.diagnostic_string()?.to_utf16_vec();
            let timeout = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .input_dispatching_timeout_millis;
            let current = self.input_application_handle.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if timeout != current.dispatching_timeout_millis || current.name.as_ref() != Some(&name) {
                let handle = Arc::new(InputApplicationHandle::new(Some(self.token.clone()), Some(name), timeout));
                let previous = self.input_application_handle.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).replace(handle);
                drop(previous);
            }
        }
        self.input_application_handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original realStartActivity's lastLaunchTime write occurs before setProcess.
    pub(in crate::window_manager) fn set_last_launch_time(&self, time: i64) {
        self.last_launch_time.store(time, Ordering::Relaxed);
    }

    /// Original Record.setProcess uses this same WPC, Task and listener association.
    pub(in crate::window_manager) fn set_process(self: &Arc<Self>, process: Arc<ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure> {
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app.replace(Arc::clone(&process));
        drop(previous);
        if let Some(task) = self.task_for_info().map_err(record_boundary)? {
            if task.root_activity_for_launch()?.as_ref().map_or(false, |root| Arc::ptr_eq(root, self)) {
                task.set_root_process(Arc::clone(&process))?;
            }
        }
        process.add_activity_if_needed(self.clone())?;
        let timeout = crate::native_activity_task_manager::input_dispatching_timeout_millis_for_record(Some(self.as_ref()))?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_dispatching_timeout_millis = timeout;
        if let Some(task) = self.task_for_info().map_err(record_boundary)? {
            task.send_fragment_info_changed_for_finish()?;
        }
        Ok(())
    }

    /// Original detach commits WPC list removal before clearing Record.app and its timeout.
    fn detach_from_process(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if let Some(process) = self.process_for_launch_power() {
            let record: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = self.clone();
            process.remove_activity(&record, false)?;
        }
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app.take();
        drop(previous);
        let timeout = crate::native_activity_task_manager::default_input_dispatching_timeout_millis()?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_dispatching_timeout_millis = timeout;
        Ok(())
    }

    pub(in crate::window_manager) fn launch_source_type_for_power(&self) -> Result<i32, CallbackFailure> {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|core| core.launch_source_type)
            .ok_or_else(|| record_boundary("ActivityRecord launch fields not assigned"))
    }

    pub(in crate::window_manager) fn display_id_for_launch_power(&self) -> Result<i32, CallbackFailure> {
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.display_content().map_err(record_boundary)?;
        Ok(display.map_or(-1, |display| display.display_id_for_root()))
    }

    pub(in crate::window_manager) fn display_for_record_nullable(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.display_content().map_err(record_boundary)
    }

    pub(in crate::window_manager) fn uri_permission_owner_for_launch(self: &Arc<Self>)
        -> Result<crate::native_uri_grants::UriPermissionOwnerReference, CallbackFailure> {
        if let Some(owner) = self.uri_permissions.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(owner.reference(self.clone()));
        }
        let wm = self.color_controller.service.upgrade()
            .ok_or_else(|| record_boundary("ActivityRecord WMS released"))?;
        let atm = wm.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        let service = atm.uri_grants_internal_for_launch()?
            .map(|service| service.local_service());
        let record: Arc<dyn Any + Send + Sync> = self.clone();
        let owner = crate::native_uri_grants::UriPermissionOwner::new(service, Arc::downgrade(&record));
        let former = self.uri_permissions.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(owner.clone());
        drop(former);
        Ok(owner.reference(record))
    }

    /// Original removeUriPermissionsLocked revokes before clearing the slot. An
    /// exception leaves the same owner installed; Drop is not an implicit revoke.
    pub(in crate::window_manager) fn remove_uri_permissions_locked(&self) -> Result<(), CallbackFailure> {
        let owner = self.uri_permissions.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(owner) = owner {
            owner.remove_uri_permissions()?;
            let previous = self.uri_permissions.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
        Ok(())
    }

    fn has_inherited_letterbox_behavior(&self) -> Result<bool, CallbackFailure> {
        Ok(self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| record_boundary("ActivityRecord letterbox not constructed"))?
            .letterbox.has_inherited_letterbox_behavior())
    }

    fn compat_display_insets(&self) -> Result<Option<Arc<CompatDisplayInsets>>, CallbackFailure> {
        if self.has_inherited_letterbox_behavior()? {
            return Err(record_boundary("Inherited CompatDisplayInsets listener projection is not paired"));
        }
        Ok(self.compat_display_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone())
    }

    /// Original getCameraCompatControlState reads this Record's own mutable field.
    pub(in crate::window_manager) fn camera_compat_control_state_for_info(&self) -> i32 {
        self.camera_compat_control_state.load(Ordering::Relaxed)
    }

    /// Original inSizeCompatMode uses live resolved configuration and independent
    /// bounds-mode state. Initial false is not used to replace any later writer.
    pub(in crate::window_manager) fn in_size_compat_mode(&self) -> Result<bool, CallbackFailure> {
        if self.in_size_compat_mode_for_bounds.load(Ordering::Relaxed) { return Ok(true); }
        if self.compat_display_insets()?.is_none() || !self.should_create_compat_display_insets()? {
            return Ok(false);
        }
        if self.fixed_rotation_transform_state()?.map_or(false, |state|
            state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_transforming) {
            return Ok(false);
        }
        let app_bounds = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.full_configuration().window.app_bounds;
        if app_bounds.is_none() { return Ok(false); }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(parent) = parent else { return Ok(false); };
        let parent_configuration = parent.configuration_pair().map_err(record_boundary)?.0;
        let density = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.full_configuration().density_dpi;
        Ok(parent_configuration.density_dpi != density)
    }

    fn is_resizeable_for_configuration(&self) -> Result<bool, CallbackFailure> {
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        if atm.windowing_capabilities().map_err(CallbackFailure::new)?.force_resizable_activities {
            return Ok(true);
        }
        if native_framework::native_activity_info_config::is_resizeable_mode(
            self.info_value().activity_resize_mode) { return Ok(true); }
        if self.info_value().flags & 0x0040_0000 != 0 { return Ok(true); }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match parent {
            Some(AreaParent::Task(parent)) => parent.upgrade()
                .ok_or_else(|| record_boundary("ActivityRecord TaskFragment parent released"))?
                .is_embedded_fragment(),
            _ => Ok(false),
        }
    }

    pub(in crate::window_manager) fn should_create_compat_display_insets(&self) -> Result<bool, CallbackFailure> {
        let force_non_resize = self.prefix.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| record_boundary("ActivityRecord letterbox not constructed"))?
            .letterbox.should_override_force_non_resize_app();
        if force_non_resize { return Ok(true); }
        if self.info_value().activity_supports_size_changes { return Ok(false); }
        let force_resize = self.prefix.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| record_boundary("ActivityRecord letterbox not constructed"))?
            .letterbox.should_override_force_resize_app();
        if force_resize { return Ok(false); }
        let mode = self.windowing_mode_for_visibility().map_err(record_boundary)?;
        let in_multi_window = mode != 0 && mode != 1;
        let has_caption = if in_multi_window { false } else {
            let guard = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let window = &guard.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .container.full_configuration().window;
            window.activity_type == 1
                && (window.windowing_mode == 5 || window.display_windowing_mode == 5)
        };
        if in_multi_window || has_caption {
            let root = self.task_for_info().map_err(record_boundary)?
                .map(|task| task.root_activity_for_launch()).transpose()?.flatten();
            if let Some(root) = root {
                if !std::ptr::eq(root.as_ref(), self) && !root.should_create_compat_display_insets()? {
                    return Ok(false);
                }
            }
        }
        if self.is_resizeable_for_configuration()? { return Ok(false); }
        let fixed_orientation = matches!(self.info_value().activity_screen_orientation,
            0 | 1 | 6 | 7 | 8 | 9 | 11 | 12 | 5 | 14);
        if !fixed_orientation {
            if self.has_inherited_letterbox_behavior()? {
                return Err(record_boundary("Inherited max aspect ratio projection is not paired"));
            }
            if self.info_value().activity_max_aspect_ratio == 0.0
                && self.min_aspect_ratio()? == 0.0 { return Ok(false); }
        }
        Ok(matches!(self.activity_type_for_task(), 0 | 1))
    }

    pub(in crate::window_manager) fn min_aspect_ratio(&self) -> Result<f32, CallbackFailure> {
        if self.has_inherited_letterbox_behavior()? {
            return Err(record_boundary("Inherited min aspect ratio projection is not paired"));
        }
        let info = self.info_value();
        let overrides = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord letterbox not constructed"))?
            .letterbox.should_override_min_aspect_ratio();
        if !overrides { return Ok(info.activity_min_aspect_ratio); }
        let change = |id| native_framework::native_compat_changes_client::
            is_change_enabled_by_package(id, &info.package_name, info.uid.div_euclid(100_000))
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure);
        if change(203_647_190)? && !matches!(self.override_orientation_for_parent()?, 1 | 7 | 9 | 12) {
            return Ok(info.activity_min_aspect_ratio);
        }
        if change(218_959_984)? {
            let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(parent) = parent {
                let config = parent.configuration_pair().map_err(record_boundary)?.0;
                if config.orientation == 1 && config.window.windowing_mode == 1 {
                    return Ok(info.activity_min_aspect_ratio);
                }
            }
        }
        if change(208_648_326)? {
            return Ok(java_max_float(self.split_screen_aspect_ratio()?, info.activity_min_aspect_ratio));
        }
        if change(180_326_787)? { return Ok(java_max_float(16.0 / 9.0, info.activity_min_aspect_ratio)); }
        if change(180_326_845)? { return Ok(java_max_float(1.5, info.activity_min_aspect_ratio)); }
        Ok(info.activity_min_aspect_ratio)
    }

    pub(in crate::window_manager) fn split_screen_aspect_ratio(&self) -> Result<f32, CallbackFailure> {
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.display_content().map_err(record_boundary)?;
        let service = self.service_for_finish()?;
        let Some(display) = display else {
            let config = service.letterbox_configuration_for_activity().map_err(CallbackFailure::new)?;
            let minimum = config.default_min_aspect_ratio_for_unresizable_apps();
            return Ok(if minimum > 1.0 { minimum } else { config.fixed_orientation_letterbox_aspect_ratio() });
        };
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let width = context.context_dimension_pixel_size(
            crate::window_manager::wms_instance::resources::DOCKED_STACK_DIVIDER_THICKNESS).map_err(resource_read_failure)?;
        let inset = context.context_dimension_pixel_size(
            crate::window_manager::wms_instance::resources::DOCKED_STACK_DIVIDER_INSETS).map_err(resource_read_failure)?;
        let divider = width.wrapping_sub(inset.wrapping_mul(2));
        let mut bounds = display.configuration_pair_for_child().map_err(record_boundary)?.0.window.app_bounds
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if bounds.width() >= bounds.height() {
            let amount = divider / 2;
            bounds.left = bounds.left.wrapping_add(amount);
            bounds.right = bounds.right.wrapping_sub(amount);
            bounds.right = bounds.left.wrapping_add(bounds.right) >> 1;
        } else {
            let amount = divider / 2;
            bounds.top = bounds.top.wrapping_add(amount);
            bounds.bottom = bounds.bottom.wrapping_sub(amount);
            bounds.bottom = bounds.top.wrapping_add(bounds.bottom) >> 1;
        }
        let (width, height) = (bounds.width(), bounds.height());
        Ok(if width == 0 || height == 0 { 0.0 } else {
            width.max(height) as f32 / width.min(height) as f32
        })
    }

    fn update_compat_display_insets(&self) -> Result<(), CallbackFailure> {
        if self.compat_display_insets()?.is_some() || !self.should_create_compat_display_insets()? {
            return Ok(());
        }
        {
            let mut guard = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let container = &mut guard.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.container;
            let full = container.full_configuration();
            let requested = container.requested_override_configuration_mut();
            requested.color_mode = full.color_mode;
            requested.density_dpi = full.density_dpi;
            requested.smallest_screen_width_dp = full.smallest_screen_width_dp;
        }
        if matches!(self.override_orientation_for_parent()?, 0 | 1 | 6 | 7 | 8 | 9 | 11 | 12 | 5 | 14) {
            let mut guard = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let container = &mut guard.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.container;
            let rotation = container.full_configuration().window.rotation;
            container.requested_override_configuration_mut().window.rotation = rotation;
        }
        let display = self.display_for_record()?;
        let bounds = *self.letterbox_bounds_for_fixed_orientation_and_aspect_ratio.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let insets = Arc::new(CompatDisplayInsets::new(&display, self, bounds)?);
        let previous = self.compat_display_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(insets);
        drop(previous);
        Ok(())
    }

    /// Short access to the original ActivityInfo. Immediate readers take a value without
    /// retaining a field guard across a callee; TaskInfo instead retains the Arc above.
    /// The Launch serializer creates its Parcelable copy at the original wire point.
    pub(in crate::window_manager) fn info_value(&self) -> ResolvedActivity {
        self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The Java constructor first runs WindowToken/WindowContainer super, then assigns its
    /// Token's weak ActivityRecord reference. Keep this allocation private until every later
    /// constructor effect succeeds; Task.addChild is the only publication point.
    #[allow(dead_code)] // Called by the complete ActivityRecord.Builder path.
    fn allocate_constructor_shell(service: &Arc<crate::window_manager::wms_instance::WindowManagerService>,
        atm: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        info: Arc<Mutex<ResolvedActivity>>, intent: Arc<Mutex<ParcelledIntent>>)
        -> Result<Arc<Self>, CallbackFailure> {
        const TYPE_APPLICATION: i32 = 2;
        let input_dispatching_timeout_millis = crate::native_activity_task_manager::default_input_dispatching_timeout_millis()?;
        let token = native_framework::native_framework_binder_client::new_binder_token().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                format!("ActivityRecord.Token Binder allocation: {error:?}"))))?;
        let assist_token = native_framework::native_framework_binder_client::new_binder_token()
            .map_err(CallbackFailure::new)?;
        let shareable_activity_token = native_framework::native_framework_binder_client::new_binder_token()
            .map_err(CallbackFailure::new)?;
        let color_service = Arc::downgrade(service);
        let parsed_lock_task_launch_mode = info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).activity_lock_task_launch_mode;
        let create_time = Task::now_wall_millis();
        let record = Arc::new_cyclic(|self_ref| Self {
            object_hash: AtomicI32::new(0),
            info, intent, token: token.clone(), assist_token, shareable_activity_token,
            result_to: Mutex::new(None), results: Mutex::new(None),
            new_intents: Mutex::new(None), last_new_intent: Mutex::new(None), saved_state: Mutex::new(None),
            size_configurations: Mutex::new(None),
            have_state: AtomicBool::new(true),
            // This actual fresh Home Builder supplies original persistentState=null.
            // Restored-Task builders must supply their object at the original ctor slot.
            persistent_state: Mutex::new(None), starting_data: Mutex::new(None), starting_window: Mutex::new(None),
            reported_visibility_results: Mutex::new(UpdateReportedVisibilityResults::new()),
            animating_activity_registry: Mutex::new(None),
            window_container_listeners: Mutex::new(Vec::new()),
            process_configuration_listeners: Mutex::new(Vec::new()),
            last_launch_time: AtomicI64::new(0),
            uri_permissions: Mutex::new(None),
            service_connections_monitor: Arc::new(native_monitor_client::Monitor::new()),
            service_connections: Mutex::new(None),
            idle_message_object: native_framework::native_handler_runtime::ObjectToken::new(),
            launch_tick_callback: native_framework::native_handler_runtime::CallbackToken::new(),
            pause_timeout_callback: native_framework::native_handler_runtime::CallbackToken::new(),
            stop_timeout_callback: native_framework::native_handler_runtime::CallbackToken::new(),
            destroy_timeout_callback: native_framework::native_handler_runtime::CallbackToken::new(),
            task: Mutex::new(None),
            window_token: Mutex::new(None), parent: Mutex::new(None),
            surface_control: Mutex::new(None),
            last_surface_showing: AtomicBool::new(false), enable_recents_screenshot: AtomicBool::new(true),
            thumbnail: Mutex::new(None),
            last_reported_multi_window_mode: AtomicBool::new(false),
            last_reported_picture_in_picture_mode: AtomicBool::new(false),
            state: Mutex::new(ActivityState { lifecycle: None, finishing: false, idle: false,
                last_reported_display_id: 0,
                launch_tick_time: 0, launch_count: 0, launch_failed: false, top_resumed_state_loss_time: 0,
                app_time_tracker: None, voice_session: None,
                string_name: None, relaunch_reason: 0, in_history: false,
                visible_requested: false, visible: false, visible_for_service_connection: false,
                reported_drawn: false, reported_visible: false, all_drawn: false, last_all_drawn: false,
                first_window_drawn: false, splash_screen_style_solid_color: false,
                eligible_for_fixed_orientation_letterbox: false, transferring_splash_screen_state: 0, last_visible_time: 0,
                last_transaction_sequence: i64::MIN, num_interesting_windows: 0, num_drawn_windows: 0,
                ime_insets_frozen_until_start_input: false,
                visible_transferred: false, visible_set_from_transferred_starting_window: false,
                waiting_to_show: false, starting_moved: false, entering_animation: false,
                transition_change_flags: 0,
                wait_for_entering_pinned_mode: false,
                removing_from_display: false, is_exiting: false, freezing_screen: false,
                app_stopped: false, sleeping: false, keys_paused: false,
                pending_relaunch_count: 0, _relaunch_start_time: 0,
                last_contains_dismiss_keyguard_window: false,
                last_contains_show_when_locked_window: false, last_contains_turn_screen_on_window: false,
                defer_relaunch_until_paused: false, preserve_window_on_deferred_relaunch: false,
                frozen_before_destroy: false,
                pause_time: 0, pause_schedule_pending_for_pip: false, auto_entering_pip: false,
                supports_enter_pip_on_task_switch: false,
                will_close_or_enter_pip: false, defer_hiding_client: false, last_defer_hiding_client: false,
                last_ime_shown: false,
                config_change_flags: 0, force_new_config: false,
                input_dispatching_timeout_millis,
                visible_ignoring_keyguard: false, client_visibility_deferred: false,
                request_force_transition: false, voice_interaction: false, override_task_transition: false,
                remote_app_animation_definition: None,
                custom_open_transition: None, custom_close_transition: None,
                launch_task_behind: false, delayed_resume: false,
                has_been_launched: false, now_visible: false, current_launch_can_turn_screen_on: true,
                dismiss_keyguard: false, app: None }),
            prefix: Mutex::new(None), launch_core: Mutex::new(None),
            allowed_touch_uid: AtomicI32::new(0), input_sink: Mutex::new(None),
            color_controller: Arc::new(ActivityRecordColorController {
                record: self_ref.clone(), service: color_service,
            }),
            last_app_saturation: Mutex::new(None),
            activity_type: AtomicI32::new(0),
            requested_vr_component: Mutex::new(None),
            lock_task_launch_mode: AtomicI32::new(parsed_lock_task_launch_mode),
            should_dock_big_overlays: AtomicBool::new(false),
            app_activity_embedding_splits_enabled: AtomicBool::new(false),
            enterprise_thumbnail_drawable: Mutex::new(None),
            task_overlay: AtomicBool::new(false),
            task_description: Mutex::new(None),
            pending_options: Mutex::new(None),
            launched_from_bubble: AtomicBool::new(false),
            returning_options: Mutex::new(None),
            handover_task_display_area: Mutex::new(None),
            handover_launch_display_id: AtomicI32::new(-1),
            picture_in_picture_args: native_framework::native_picture_in_picture_params::Builder::new().build(),
            launch_cookie: Mutex::new(None),
            pending_results:Mutex::new(None),pending_remote_animation:Mutex::new(None),
            pending_remote_transition:Mutex::new(None),starting_surface:Mutex::new(None),
            launch_into_pip_host_activity:Mutex::new(None),
            launch_root_task: Mutex::new(None),
            locus_id: Mutex::new(None),
            last_parent_before_pip: Mutex::new(None),
            requested_launching_task_fragment_token: Mutex::new(None),
            size_compat_bounds: Mutex::new(None),
            size_compat_scale: std::sync::atomic::AtomicU32::new(1.0_f32.to_bits()),
            in_size_compat_mode_for_bounds: AtomicBool::new(false),
            camera_compat_control_state: AtomicI32::new(0),
            is_aspect_ratio_applied: AtomicBool::new(false),
            configuration_seq: AtomicI32::new(0),
            handle_exit_splash_screen: AtomicBool::new(false),
            needs_letterboxed_animation: AtomicBool::new(false),
            compat_display_insets: Mutex::new(None),
            input_application_handle: Mutex::new(None),
            letterbox_bounds_for_fixed_orientation_and_aspect_ratio: Mutex::new(None),
            create_time: AtomicI64::new(create_time),
        });
        let superclass = WindowTokenState::new_activity(&record, service, atm, token,
            TYPE_APPLICATION);
        *record.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(superclass);
        // Token.mActivityRef is assigned after WindowToken super and before publication.
        // This is Weak<the same view>, not a Weak to a separate adapter allocation.
        let view: Arc<dyn crate::native_activity_task_manager::ActivityIdleRecord> = record.clone();
        let weak = Arc::downgrade(&view);
        drop(view);
        use binder::unstable_api::AsNative;
        let initialized = unsafe {
            native_framework::native_framework_binder::init_activity_record_token_weak(
                record.token.as_native().cast_mut().cast(), weak)
        };
        if !initialized {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "ActivityRecord.Token Weak already initialized")));
        }
        Ok(record)
    }

    /// ActivityRecord.Builder's current internal Home request. Every later original
    /// constructor call must succeed before this method returns the record to Starter.
    /// In particular the enterprise resource receiver is not replaced by an empty drawable
    /// or a publication of the earlier constructor prefix.
    #[allow(dead_code)] // Used by the complete Starter/Task/launch publication path.
    #[allow(clippy::too_many_arguments)] // Original Builder's independent caller/configuration inputs.
    pub(in crate::window_manager) fn new_home(
        service: &Arc<crate::window_manager::wms_instance::WindowManagerService>,
        atm: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        info: Arc<Mutex<ResolvedActivity>>,
        intent: Arc<Mutex<ParcelledIntent>>,
        configuration: Configuration,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>,
        launched_from_pid: i32,
        launched_from_uid: i32,
        options: Option<&ActivityOptionsReference>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let record = Self::allocate_constructor_shell(service, atm, info, intent)?;
        record.initialize_constructor(service, atm, configuration, ActivityRecordCaller {
            pid: launched_from_pid, uid: launched_from_uid, package: None, feature: None,
            resolved_type: None, component_specified: false,
        }, caller, options, None, None)?;
        Ok(record)
    }

    pub(in crate::window_manager) fn new_from_app_start(
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
        info: ResolvedActivity,
        intent: Arc<Mutex<ParcelledIntent>>,
        request: &crate::native_activity_task_manager::ActivityInterceptorInfo,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>,
        source: Option<&Arc<Self>>,
        configuration: Configuration,
        options: Option<&ActivityOptionsReference>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let record = Self::allocate_constructor_shell(service, atm, Arc::new(Mutex::new(info)), intent)?;
        record.initialize_constructor(service, atm, configuration, ActivityRecordCaller {
            pid: request.caller.pid,
            uid: request.caller.uid as i32,
            package: request.calling_package.clone(),
            feature: request.calling_feature_id.clone(),
            resolved_type: request.resolved_type.clone(),
            component_specified: true,
        }, caller, options, None, source)?;
        Ok(record)
    }

    pub(in crate::window_manager) fn new_for_recents_preload(service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority, request: crate::native_activity_task_manager::RecentsPreloadStart)
        -> Result<Arc<Self>, CallbackFailure> {
        let configuration = atm.global_configuration_for_record()?;
        let record = Self::allocate_constructor_shell(service, atm, Arc::new(Mutex::new(request.info)), request.intent)?;
        record.initialize_constructor(service, atm, configuration, ActivityRecordCaller {
            pid: -1, uid: request.calling_uid, package: Some(request.calling_package),
            feature: request.calling_feature, resolved_type: None, component_specified: true,
        }, None, Some(&request.options), None, None)?;
        Ok(record)
    }

    pub(in crate::window_manager) fn new_restored(
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
        info: ResolvedActivity,
        saved: crate::window_manager::task::PersistedActivity,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let configuration = atm.global_configuration_for_record()?;
        let record = Self::allocate_constructor_shell(service, atm, Arc::new(Mutex::new(info)),
            Arc::new(Mutex::new(ParcelledIntent::from(saved.intent))))?;
        record.initialize_constructor(service, atm, configuration, ActivityRecordCaller {
            pid: 0, uid: saved.launched_from_uid, package: saved.launched_from_package,
            feature: saved.launched_from_feature, resolved_type: saved.resolved_type,
            component_specified: saved.component_specified,
        }, None, None, Some(ActivityRecordSavedState {
            create_time: saved.create_time, task_description: saved.description,
            persistent_state: saved.state,
        }), None)?;
        Ok(record)
    }

    #[allow(clippy::too_many_arguments)] // Original Builder's configuration, caller, options and saved state.
    fn initialize_constructor(
        self: &Arc<Self>,
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
        configuration: Configuration,
        attribution: ActivityRecordCaller,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>,
        options: Option<&ActivityOptionsReference>,
        saved: Option<ActivityRecordSavedState>,
        source: Option<&Arc<Self>>,
    ) -> Result<(), CallbackFailure> {
        self.initialize_pre_options(service)?;
        // Preserve the original options block after Window style lookup and before
        // ColorDisplay. The same nullable fromBundle object supplies this field.
        if let Some(options) = options {
            let dismiss = options.dismiss_keyguard();
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .dismiss_keyguard = dismiss;
        }
        // Other admitted Home animation/rotation/PiP fields retain their original
        // absent values; this is not a successful general options implementation.
        self.attach_color_transform_controller()?;
        self.initialize_post_color(service, atm, configuration, attribution, caller)?;
        self.initialize_home_options(options)?;
        self.initialize_before_enterprise_policy(service, atm, saved, source)?;
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let manager = context.package_manager().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| record_boundary("ActivityRecord Context PackageManager is null"))?;
        let package_name = self.info_value().package_name;
        let enabled = activity_embedding_splits_enabled(&manager, &package_name)?;
        self.app_activity_embedding_splits_enabled.store(enabled, Ordering::Release);
        Ok(())
    }

    /// Constructor's setOptions -> TDA cast -> display/cookie/root handover section.
    /// The admitted reference is the actual Home fromBundle object, whose animation,
    /// usage-report, cookie, root-task and remote-transition fields have no setters.
    fn initialize_home_options(&self, options: Option<&ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        let Some(options) = options else { return Ok(()); };
        self.launched_from_bubble.store(options.launched_from_bubble(), Ordering::Release);

        // Original mPendingOptions assignment happens before the nullable TDA cast.
        // Failure therefore leaves this prefix intact until the failed record is released.
        let former = self.pending_options.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(options.clone());
        drop(former);
        let values = native_framework::native_activity_options::
            home_options_from_reference(options);
        let area = values.task_display_area.as_ref()
            .map(TaskDisplayArea::from_remote_token).transpose()?.flatten();
        let former = {
            let mut field = self.handover_task_display_area.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *field, area)
        };
        drop(former);
        self.handover_launch_display_id.store(values.launch_display_id, Ordering::Release);
        Ok(())
    }

    pub(in crate::window_manager) fn pending_options_for_launch(&self) -> Option<ActivityOptionsReference> {
        self.pending_options.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn update_options_after_task_reset(&self, options: ActivityOptionsReference) {
        let retired = self.pending_options.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(options);
        drop(retired);
    }

    pub(in crate::window_manager) fn update_options_for_task_switch(&self, options: &ActivityOptionsReference) {
        let previous = self.pending_options.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(options.clone());
        drop(previous);
        if options.animation_type() == native_framework::native_activity_options::ANIM_REMOTE_ANIMATION {
            let old = std::mem::replace(&mut *self.pending_remote_animation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), options.remote_animation_adapter());
            drop(old);
        }
        let old = std::mem::replace(&mut *self.pending_remote_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), options.remote_transition());
        drop(old);
    }

    pub(in crate::window_manager) fn set_app_time_tracker_for_task_switch(
        &self, tracker: &Arc<dyn std::any::Any + Send + Sync>,
    ) {
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_time_tracker.replace(Arc::clone(tracker));
        drop(previous);
    }

    pub(in crate::window_manager) fn update_launch_cookie(&self, cookie: SpIBinder) {
        let previous = self.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(cookie);
        drop(previous);
    }

    /// Original takeOptions commits the null write before ProfilerInfo evaluation.
    /// The adapter and remote are only delivered to the authorized transition owner.
    pub(in crate::window_manager) fn take_options_for_launch(&self) -> Result<Option<ActivityOptionsReference>, CallbackFailure> {
        let options = self.pending_options.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(options) = &options {
            options.strip_remote_endpoints();
        }
        Ok(options)
    }

    /// Original andResume controls list projection, not clearing or fabricating empty lists.
    pub(in crate::window_manager) fn pending_launch_lists(&self, and_resume: bool) -> (
        Option<Vec<Option<Arc<native_framework::native_application_thread_client::
            launch_activity_transport::ActivityResultInfo>>>>,
        Option<Vec<Option<Arc<native_framework::native_application_thread_client::
            launch_activity_transport::ReferrerIntent>>>>) {
        if !and_resume { return (None, None); }
        (self.results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone())
    }

    pub(in crate::window_manager) fn saved_state_for_launch(&self) -> Option<native_framework::native_bundle_object::BundleReference> {
        self.saved_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Original Record.setSavedState commits mIcicle before mHaveState. The caller holds
    /// ATMS.mGlobalLock; the previous Bundle is released only after both field writes and
    /// after the short Rust storage guard has ended.
    pub(in crate::window_manager) fn set_saved_state(&self, state: Option<native_framework::native_bundle_object::BundleReference>) {
        let has_state = state.is_some();
        let previous = std::mem::replace(&mut *self.saved_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), state);
        self.have_state.store(has_state, Ordering::Relaxed);
        drop(previous);
    }

    /// Original activityResumedLocked's already-resolved token allocation. ACC holds
    /// mGlobalLock throughout; each virtual/display read occurs after storage guards end.
    pub(in crate::window_manager) fn activity_resumed_locked(self: &Arc<Self>, handle_splash_screen_exit: bool)
        -> Result<(), CallbackFailure> {
        if self.handle_exit_splash_screen.load(Ordering::Relaxed) != handle_splash_screen_exit {
            self.handle_exit_splash_screen.store(handle_splash_screen_exit, Ordering::Relaxed);
        }
        self.set_saved_state(None);
        self.display_for_record()?.handle_activity_size_compat_mode_if_needed(self)?;
        // Re-read the actual mDisplayContent after the size-compat/task callback. A
        // reentrant task event may move this Record; do not reuse the earlier Display.
        self.display_for_record()?.notify_unknown_app_resumed_finished(self)
    }

    // The retained original boolean is read by lifecycle reclamation, not by getSavedState.
    pub(in crate::window_manager) fn has_saved_state(&self) -> bool { self.have_state.load(Ordering::Relaxed) }

    /// Original ActivityRecord.isDestroyable reads independent lifecycle fields in order.
    /// A fresh Record may have mHaveState=true with a null saved Bundle; neither the APP
    /// thread nor that nullable Bundle can replace the original hasProcess/mHaveState guards.
    #[allow(dead_code)] // The real Root reclamation caller remains in the same live group.
    pub(in crate::window_manager) fn is_destroyable(&self) -> Result<bool, CallbackFailure> {
        if self.is_finishing() || self.process_for_launch_power().is_none() {
            return Ok(false);
        }
        if self.is_resumed_for_info() { return Ok(false); }
        let Some(task) = self.task_for_info().map_err(record_boundary)? else {
            return Ok(false);
        };
        // getRootTask is evaluated before the TaskFragment's own pausing slot. Retain
        // those actual hierarchy objects; top-pausing traversal is a different query.
        let _root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        if task.pausing_activity()?.as_ref()
            .map_or(false, |pausing| std::ptr::eq(Arc::as_ptr(pausing), self)) {
            return Ok(false);
        }
        if !self.has_saved_state() || !self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).app_stopped {
            return Ok(false);
        }
        if self.is_visible_requested() { return Ok(false); }
        Ok(true)
    }

    /// Original safelyDestroy is a lifecycle predicate followed by the same Record's
    /// destroyImmediately; it does not detach or clear state on a rejected candidate.
    #[allow(dead_code)] // Called only once the original Root reclamation traversal is paired.
    pub(in crate::window_manager) fn safely_destroy(self: &Arc<Self>, reason: &str)
        -> Result<bool, CallbackFailure> {
        if self.is_destroyable()? { self.destroy_immediately_for_start(reason) }
        else { Ok(false) }
    }

    pub(in crate::window_manager) fn persistent_state_for_launch(&self)
        -> Option<native_framework::native_persistable_bundle::PersistableBundle> {
        self.persistent_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn launched_from_bubble_for_launch(&self) -> bool {
        self.launched_from_bubble.load(Ordering::Acquire)
    }

    pub(in crate::window_manager) fn is_transition_forward_for_launch(&self) -> Result<bool, CallbackFailure> {
        if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false, |data| data.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_transition_forward) { return Ok(true); }
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.display_content().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.is_next_transition_forward()
    }

    pub(in crate::window_manager) fn should_send_compat_fake_focus_for_launch(&self) -> Result<bool, CallbackFailure> {
        let service = self.service_for_finish()?;
        let configuration = service.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        if !self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .letterbox.should_send_fake_focus(&configuration) { return Ok(false); }
        // Original short-circuit calls the three window-mode predicates separately.
        let mode = self.windowing_mode_for_visibility().map_err(record_boundary)?;
        if mode == 1 || mode == 0 { return Ok(false); }
        if self.windowing_mode_for_visibility().map_err(record_boundary)? == 2 { return Ok(false); }
        Ok(self.windowing_mode_for_visibility().map_err(record_boundary)? != 5)
    }

    /// Original new MergedConfiguration then r.setLastReportedConfiguration before send.
    pub(in crate::window_manager) fn prepare_reported_configuration_for_launch(&self, process: &Configuration)
        -> Result<MergedConfiguration, CallbackFailure> {
        let override_configuration = self.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.merged_override_configuration().clone();
        let configuration = MergedConfiguration::new(process, &override_configuration, true)
            .map_err(record_boundary)?;
        // setTo copies the already merged input rather than querying Configuration again.
        let previous = {
            let mut core = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let core = core.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            std::mem::replace(&mut core.last_reported_configuration, configuration.clone())
        };
        drop(previous);
        Ok(configuration)
    }

    /// Original parameter is r.launchedFromPackage; PM visibility is queried only for
    /// a nonnull different package. The same Record/ApplicationInfo supplies UID/user.
    pub(in crate::window_manager) fn filtered_referrer_for_launch(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let (referrer, package, uid) = {
            let referrer = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| record_boundary("ActivityRecord launch core is not initialized"))?
                .launched_from_package.clone();
            let info = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (referrer, info.package_name.clone(), info.uid)
        };
        let Some(referrer) = referrer else { return Ok(None); };
        if referrer != package {
            let manager = self.color_controller.service.upgrade()
                .ok_or_else(|| record_boundary("same WMS was released during filtered referrer"))?
                .package_manager_internal_for_activity()?;
            if manager.filter_app_access(&referrer, uid, self.user_id_for_task())
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                return Ok(None);
            }
        }
        Ok(Some(referrer.to_utf16_vec()))
    }

    pub(in crate::window_manager) fn apply_options_animation_for_resume(&self) -> Result<(), CallbackFailure> {
        use native_framework::native_activity_options::ANIM_REMOTE_ANIMATION;
        let adapter = self.pending_remote_animation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let options = self.pending_options_for_launch();
        if let Some(adapter) = adapter {
            let display = self.display_for_record()?;
            if display.app_transition_for_launch()?.is_transition_set() {
                return Err(record_boundary("Legacy AppTransition RemoteAnimationController is not paired"));
            }
            display.transition_controller_for_activity_start()?
                .set_status_bar_transition_delay(adapter.status_bar_transition_delay());
        } else if let Some(options) = options {
            match options.animation_type() {
                -1 | 0 => (),
                ANIM_REMOTE_ANIMATION => {
                    native_framework::native_log_output::error_record(
                        native_framework::native_log_output::SYSTEM, "WindowManager",
                        "applyOptionsLocked: Unknown animationType=13");
                }
                _ => return Err(record_boundary("ActivityOptions animation override receiver is not paired")),
            }
        } else {
            return Ok(());
        }
        let task = self.task_for_info().map_err(record_boundary)?;
        if let Some(task) = task {
            for sibling in task.activities_for_layer_rank()? { sibling.clear_options_for_resume(); }
        } else { self.clear_options_for_resume(); }
        Ok(())
    }

    pub(in crate::window_manager) fn clear_options_for_resume(&self) {
        let former = self.pending_options.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(former);
        let adapter = self.pending_remote_animation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let remote = self.pending_remote_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(adapter);
        drop(remote);
    }

    pub(in crate::window_manager) fn can_resume_by_compat(&self) -> Result<bool, CallbackFailure> {
        let process = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app.clone();
        match process {
            None => Ok(true),
            Some(process) => process.update_top_resuming_activity_in_process_if_needed(self),
        }
    }

    pub(in crate::window_manager) fn mark_first_launch_for_resume(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.has_been_launched { return false; }
        state.has_been_launched = true;
        true
    }

    fn process_for_starting_window(&self)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, CallbackFailure> {
        if let Some(process) = self.process_for_launch_power() { return Ok(Some(process)); }
        self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.process_controller_for_starting_window(
                &self.process_name_for_launch()?, self.info_value().uid)
    }

    /// Same nullable mStartingData test used by Task's ordered previous-activity query.
    pub(in crate::window_manager) fn has_starting_data_for_launch(&self) -> bool {
        self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    /// The Home start overload evaluates isProcessRunning before the overlay and
    /// scene-transition exits, then enters the same ActivityRecord body as restart.
    pub(in crate::window_manager) fn show_starting_window_for_home_start(&self, previous: Option<&Arc<Self>>,
        new_task: bool, task_switch: bool, source: Option<&Arc<Self>>)
        -> Result<(), CallbackFailure> {
        let process_running = self.process_for_starting_window()?.map(|process|
            process.application_thread().map(|thread| thread.is_some())
                .map_err(CallbackFailure::new)).transpose()?.unwrap_or(false);
        self.show_starting_window(previous, (new_task, task_switch, process_running, true), source)
    }

    /// Original showStartingWindow(false) restart overload on this same Record.
    pub(in crate::window_manager) fn show_starting_window_for_restart(&self) -> Result<(), CallbackFailure> {
        self.show_starting_window_for_task_switch(false)
    }

    /// Original showStartingWindow(taskSwitch) for unlock and process restart.
    pub(in crate::window_manager) fn show_starting_window_for_task_switch(&self, task_switch: bool) -> Result<(), CallbackFailure> {
        let process_running = self.process_for_starting_window()?.map(|process|
            process.application_thread().map(|thread| thread.is_some())
                .map_err(CallbackFailure::new)).transpose()?.unwrap_or(false);
        self.show_starting_window(None, (false, task_switch, process_running, false), None)
    }

    fn show_starting_window(&self, previous: Option<&Arc<Self>>,
        (new_task, task_switch, process_running, start_activity): (bool, bool, bool, bool),
        source: Option<&Arc<Self>>) -> Result<(), CallbackFailure> {
        if self.is_task_overlay() { return Ok(()); }
        let options = self.pending_options_for_launch();
        if options.as_ref().map_or(false, |options| options.animation_type() == 5) {
            return Ok(()); // Original ANIM_SCENE_TRANSITION.
        }
        let splash_theme = if start_activity { self.splash_theme_for_home_starting_window()? } else { 0 };
        let theme = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord launch fields not assigned"))?
            .theme_resource_id;
        let resolved_theme = if self.validate_starting_window_theme(previous, theme)? {
            if splash_theme != 0 && self.validate_starting_window_theme(previous, splash_theme)? {
                splash_theme
            } else { theme }
        } else { 0 };
        let solid = self.solid_color_splash_for_starting_window(
            options.as_ref(), resolved_theme, source, start_activity)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .splash_screen_style_solid_color = solid;
        let lifecycle = self.lifecycle_for_pause()
            .ok_or_else(|| record_boundary("ActivityRecord lifecycle not initialized"))?;
        let activity_created = matches!(lifecycle,
            ActivityRecordLifecycle::Started | ActivityRecordLifecycle::Resumed
                | ActivityRecordLifecycle::Pausing | ActivityRecordLifecycle::Paused
                | ActivityRecordLifecycle::Stopping | ActivityRecordLifecycle::Stopped);
        let new_single_activity = !new_task && !activity_created && {
            let task = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            !task.has_other_non_finishing_activity_for_starting_window(self)?
        };
        let allow_snapshot = self.allow_task_snapshot_for_starting_window()?;
        let activity_all_drawn = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).all_drawn;
        // Original addStartingWindow(packageName, resolvedTheme, prev, newTask || newSingleActivity, ...).
        let new_task = new_task || new_single_activity;
        let display = self.display_for_record_nullable()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !display.ok_to_display_for_launch(false, false)? { return Ok(()); }
        if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Ok(());
        }
        if let Some(window) = self.find_main_window(true)? {
            if window.window_animator()?.get_shown()? { return Ok(()); }
        }
        let service = self.service_for_finish()?;
        let snapshot = {
            let snapshots = service.snapshot_controller_for_activity()?;
            let task_id = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.task_id_for_launch();
            let user_id = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.user_id_for_ordering()?;
            snapshots.get_snapshot_for_starting_window(task_id, user_id)
        };
        let window_type = self.starting_window_type(new_task, task_switch, process_running,
            allow_snapshot, activity_created, activity_all_drawn, snapshot.is_some())?;
        let package = self.info_value().package_name.clone();
        let use_legacy = window_type == STARTING_WINDOW_TYPE_SPLASH_SCREEN
            && service.starting_surface_controller_for_activity()?
                .is_exception_app(&package, self.target_sdk_for_gesture_exclusion())?;
        let type_parameter = crate::window_manager::starting_surface_controller::make_starting_window_type_parameter(
            (new_task, task_switch, process_running, allow_snapshot, activity_created, solid, use_legacy,
                activity_all_drawn), window_type, &package, self.user_id_for_task())?;
        if window_type == STARTING_WINDOW_TYPE_SNAPSHOT {
            return Err(record_boundary("ActivityRecord SnapshotStartingData producer is not paired"));
        }
        // Original theme can be 0 if no theme was requested; a resolved 0 for a
        // nonzero theme means the package does not want a starting window.
        if resolved_theme == 0 && theme != 0 { return Ok(()); }
        if previous.is_some() {
            return Err(record_boundary(
                "ActivityRecord nonnull transferStartingWindow receiver is not paired"));
        }
        if window_type != STARTING_WINDOW_TYPE_SPLASH_SCREEN { return Ok(()); }
        if native_protolog_owner::wm_debug_starting_window_enabled() {
            native_protolog_owner::verbose_wm_debug_starting_window_strings(2018852077, &[])?;
        }
        *self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(Mutex::new(ActivityStartingData::splash(Arc::downgrade(&service),
                resolved_theme as i32, type_parameter))));
        self.schedule_add_starting_window()
    }

    /// Original getStartingWindowType. The trampoline task-switch case reaches the
    /// snapshot compatibility and rotation readers, which are not paired.
    fn starting_window_type(&self, new_task: bool, task_switch: bool, process_running: bool,
        allow_snapshot: bool, activity_created: bool, all_drawn: bool, has_snapshot: bool)
        -> Result<i32, CallbackFailure> {
        if !new_task && task_switch && process_running && !activity_created {
            return Err(record_boundary(
                "ActivityRecord trampoline task-switch starting-window type receiver is not paired"));
        }
        let home = self.activity_type_for_task() == 2;
        if (new_task || !process_running || (task_switch && !activity_created)) && !home {
            return Ok(STARTING_WINDOW_TYPE_SPLASH_SCREEN);
        }
        if task_switch {
            if allow_snapshot {
                // Local deviation (BACKLOG): the Shell snapshot starting window is not
                // ported, so a cached snapshot is treated as isSnapshotCompatible=false and
                // a warm task switch takes the original splash branch below.
                let _ = has_snapshot;
                if !home { return Ok(STARTING_WINDOW_TYPE_SPLASH_SCREEN); }
            }
            if !all_drawn && !home { return Ok(STARTING_WINDOW_TYPE_SPLASH_SCREEN); }
        }
        Ok(STARTING_WINDOW_TYPE_NONE)
    }

    /// Original AddStartingWindow.run, invoked synchronously by scheduleAddStartingWindow
    /// under the same reentrant global monitor as its caller.
    fn schedule_add_starting_window(&self) -> Result<(), CallbackFailure> {
        let service = self.service_for_finish()?;
        let global = service.global_lock_for_animator()?;
        let Some(data) = global.with_lock(|| self.starting_data.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()) else {
            if native_protolog_owner::wm_debug_starting_window_enabled() {
                native_protolog_owner::verbose_wm_debug_starting_window_strings(
                    1836214582, &[Some(&self.diagnostic_string()?.to_utf16_vec())])?;
            }
            return Ok(());
        };
        // "Add starting %s: startingData=%s" prints the StartingData Object diagnostic.
        starting_object_diagnostic(108170907)?;
        let theme = data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).theme;
        let record = self.self_arc()?;
        let surface = service.starting_surface_controller_for_activity()?
            .create_splash_screen_starting_surface(&record, theme)?;
        let Some(surface) = surface else {
            if native_protolog_owner::wm_debug_starting_window_enabled() {
                native_protolog_owner::verbose_wm_debug_starting_window_strings(
                    1254403969, &[Some(&self.diagnostic_string()?.to_utf16_vec())])?;
            }
            return Ok(());
        };
        let abort = global.with_lock(|| {
            let mut data = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if data.is_none() {
                *self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                *data = None;
                true
            } else {
                *self.starting_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(surface.clone());
                false
            }
        });
        // "Aborted starting"/"Added starting" print StartingData/StartingSurface Objects.
        starting_object_diagnostic(if abort { 1822843721 } else { -1292329638 })?;
        if abort { surface.remove(false)?; }
        Ok(())
    }

    /// Home's actual makeBasic/fromBundle options have a null splash theme name.
    /// The persisted override is still queried before any theme or HOME/NONE exit.
    fn splash_theme_for_home_starting_window(&self) -> Result<u32, CallbackFailure> {
        let queried = (|| {
            let client = native_framework::native_package_client::NativePackageClient::connect()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            client.splash_screen_theme(&self.info_value().package_name, self.user_id_for_task())
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        })();
        let name = match queried {
            Ok(name) => name,
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => None,
            Err(failure) => return Err(failure),
        };
        let Some(name) = name else { return Ok(0); };
        if name.is_empty() { return Ok(0); }
        let read = (|| {
            let parent = self.service_for_finish()?.context_for_display_content()
                .map_err(CallbackFailure::new)?;
            // createPackageContext(package, 0) uses the WMS Context's own user;
            // only the preceding PackageManager theme query uses this Activity user.
            let Some(context) = parent.create_package_context_resource_only(
                &self.info_value().package_name, parent.user_id() as i32)? else {
                return Ok(0); // Existing Context owner projects NameNotFound as None.
            };
            let resources = context.context_resources().map_err(resource_read_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            native_framework::native_system_resources::resource_identifier(&resources, &name)
        })();
        match read {
            Err(failure) if matches!(native_throwable_sdk::catch_membership(&failure),
                Some(native_throwable_sdk::CatchMembership::NameNotFound
                    | native_throwable_sdk::CatchMembership::ResourcesNotFound)) => Ok(0),
            result => result,
        }
    }

    fn validate_starting_window_theme(&self, previous: Option<&Arc<Self>>, theme: u32)
        -> Result<bool, CallbackFailure> {
        use native_framework::native_system_resources_client::styleables;
        if native_protolog_owner::wm_debug_starting_window_enabled() {
            native_protolog_owner::verbose_wm_debug_starting_window_int(-1782453012, theme as i32)?;
        }
        if theme == 0 { return Ok(false); }
        let service = self.service_for_finish()?;
        let user = service.current_user_id_for_starting_window();
        let Some((translucent, floating, wallpaper, disable)) =
            native_framework::native_attribute_cache::get(&self.info_value().package_name, theme,
                &crate::window_manager::task::WINDOW_STYLEABLE, user, |array| Ok((
                    array.get_boolean_classified(styleables::WINDOW_WINDOWISTRANSLUCENT, false)?,
                    array.get_boolean_classified(styleables::WINDOW_WINDOWISFLOATING, false)?,
                    array.get_boolean_classified(styleables::WINDOW_WINDOWSHOWWALLPAPER, false)?,
                    array.get_boolean_classified(styleables::WINDOW_WINDOWDISABLEPREVIEW, false)?)))?
            else { return Ok(false); };
        if native_protolog_owner::wm_debug_starting_window_enabled() {
            let values: Vec<Vec<u16>> = [translucent, floating, wallpaper, disable]
                .into_iter().map(|value| value.to_string().to_utf16_vec()).collect();
            native_protolog_owner::verbose_wm_debug_starting_window_strings(-124316973,
                &values.iter().map(|value| Some(value.as_slice())).collect::<Vec<_>>())?;
        }
        if translucent || floating { return Ok(false); }
        if wallpaper && self.display_for_record_nullable()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .wallpaper_controller_for_window()?.has_wallpaper_target() { return Ok(false); }
        if !disable || matches!(self.launch_source_type_for_power()?, 1..=3) { return Ok(true); }
        let Some(previous) = previous else { return Ok(false); };
        if previous.activity_type_for_task() != 1 || previous.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).transferring_splash_screen_state != 0 {
            return Ok(false);
        }
        if previous.has_starting_data_for_launch() { return Ok(true); }
        if previous.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            return Ok(false);
        }
        Err(record_boundary("ActivityRecord starting-surface validation receiver is not paired"))
    }

    fn icon_style_preferred_for_starting_window(&self, theme: u32)
        -> Result<bool, CallbackFailure> {
        use native_framework::native_system_resources_client::styleables;
        if theme == 0 { return Ok(false); }
        let user = self.service_for_finish()?.current_user_id_for_starting_window();
        Ok(native_framework::native_attribute_cache::get(&self.info_value().package_name, theme,
            &crate::window_manager::task::WINDOW_STYLEABLE, user, |array| {
                if !array.has_value_classified(styleables::WINDOW_WINDOWSPLASHSCREENBEHAVIOR)? {
                    return Ok(false);
                }
                Ok(array.get_int(styleables::WINDOW_WINDOWSPLASHSCREENBEHAVIOR, 0)? == 1)
            })?.unwrap_or(false))
    }

    fn solid_color_splash_for_starting_window(&self,
        options: Option<&ActivityOptionsReference>, theme: u32,
        source: Option<&Arc<Self>>, start_activity: bool) -> Result<bool, CallbackFailure> {
        if source.is_none() && !start_activity {
            let task = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if task.activity_above(self)?.is_some() { return Ok(true); }
        }
        if let Some(options) = options {
            let style = options.splash_screen_style();
            if style == 0 { return Ok(true); }
            if style == 1 || self.icon_style_preferred_for_starting_window(theme)? {
                return Ok(false);
            }
            let core = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let core = core.as_ref().ok_or_else(|| record_boundary("ActivityRecord launch fields not assigned"))?;
            if core.launch_source_type == 2 || core.launched_from_uid == 2000 { return Ok(false); }
            if core.launch_source_type == 3 { return Ok(true); }
        } else if self.icon_style_preferred_for_starting_window(theme)? { return Ok(false); }
        let candidate = if source.is_none() {
            let task = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let below = task.activity_below(self)?;
            drop(task);
            let below = match below {
                Some(below) => Some(below),
                None => self.task_for_info().map_err(record_boundary)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .activity_below_in_parent_for_starting_window(self)?,
            };
            match below {
                Some(below) if below.activity_type_for_task() != 2 => {
                    // Java null==null is a successful same-process comparison.
                    let mine = self.process_for_starting_window()?;
                    let candidate = below.process_for_starting_window()?;
                    let same_process = match (&mine, &candidate) {
                        (Some(mine), Some(candidate)) => Arc::ptr_eq(mine, candidate),
                        (None, None) => true,
                        _ => false,
                    };
                    if same_process || self.info_value().package_name == below.info_value().package_name {
                        Some(below)
                    } else { None }
                }
                _ => None,
            }
        } else { None };
        if let Some(source) = source.or(candidate.as_ref()) {
            if source.activity_type_for_task() != 2 {
                return Ok(source.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .splash_screen_style_solid_color);
            }
        }
        if !start_activity { return Ok(true); }
        let core = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let core = core.as_ref().ok_or_else(|| record_boundary("ActivityRecord launch fields not assigned"))?;
        Ok(!(matches!(core.launch_source_type, 1 | 2) || core.launched_from_uid == 2000))
    }

    fn allow_task_snapshot_for_starting_window(&self) -> Result<bool, CallbackFailure> {
        let count = self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|intents| intents.len());
        let Some(count) = count else { return Ok(true); };
        for index in (0..count).rev() {
            let next = self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().and_then(|intents| intents.get(index)).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let Some(next) = next else { continue; };
            let value = next.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let intent = &value.value;
            if intent.action.as_deref() == Some("android.intent.action.MAIN")
                && intent.categories.contains("android.intent.category.LAUNCHER")
                && intent.categories.len() == 1 && intent.data_uri.is_none() && intent.mime_type.is_none() {
                continue;
            }
            let last = self.last_new_intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let original = match last {
                Some(last) => last.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.clone(),
                None => self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.clone(),
            };
            if !original.filter_equals(intent) || value.extras.is_some() { return Ok(false); }
        }
        Ok(true)
    }

    pub(in crate::window_manager) fn now_visible_for_resume(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now_visible
    }

    pub(in crate::window_manager) fn make_active_if_needed_for_resume(self: &Arc<Self>,
        active: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        // Each predicate is evaluated at its original use point. In particular, the second
        // shouldMakeActive is not cached across canResumeByCompat's synchronous callback.
        if self.should_be_resumed(active)? && !self.is_resumed_for_info() {
            return self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .root_task_for_launch_ticks().map_err(record_boundary)?
                .resume_top_activity_unchecked(active, None, false);
        }
        if self.should_make_active(active)? && !self.is_activity_focusable()?
            && !matches!(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle,
                Some(ActivityRecordLifecycle::Pausing | ActivityRecordLifecycle::Paused))
            && self.results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            self.set_state_for_finish(ActivityRecordLifecycle::Pausing, "makeActiveIfNeeded")?;
            let component = self.short_component_for_pause()?;
            use native_framework::native_event_log_client::{EventItem, write_event_array};
            let _ = write_event_array(30013, Some(&[EventItem::Int32(self.user_id_for_task()),
                EventItem::Int32(self.as_ref() as *const Self as usize as i32),
                EventItem::String(&component), EventItem::String("userLeaving=false"),
                EventItem::String("make-active")]));
            let pip = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .auto_entering_pip;
            if let Err((failure, exception)) = self.send_pause_transaction(false, false, pip) {
                if !exception { return Err(failure); }
                let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
                let message: Vec<u16> = format!("Exception thrown sending pause: {}", component)
                    .to_utf16_vec();
                if let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) {
                    unsafe { native_framework::native_log_output::write_exception_utf16(
                        native_framework::native_log_output::SYSTEM, 5, &tag, &message, readout) }
                        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                } else {
                    native_framework::native_log_output::record_utf16(
                        native_framework::native_log_output::SYSTEM, 5, &tag,
                        &format!("Exception thrown sending pause: {component}: {failure}").to_utf16_vec());
                }
            }
        } else if self.is_visible_requested() && matches!(self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle,
            Some(ActivityRecordLifecycle::Stopped | ActivityRecordLifecycle::Stopping)) {
            self.set_state_for_finish(ActivityRecordLifecycle::Started, "makeActiveIfNeeded")?;
            if let Err(failure) = self.send_start_transaction() {
                let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else { return Err(failure); };
                if !has_original_exception_fact(&failure)
                    && !native_framework::native_binder_death::is_remote_callback_failure(&failure) {
                    return Err(failure);
                }
                let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
                let message: Vec<u16> = format!("Exception thrown sending start: {}",
                    self.short_component_for_pause()?).to_utf16_vec();
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5, &tag, &message, readout) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
            }
            let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?;
            let original: Arc<dyn ActivityTaskStarterRecord> = self.clone();
            atm.remove_stopping_activity_for_finish(&original);
        }
        Ok(false)
    }

    fn send_start_transaction(&self) -> Result<(), CallbackFailure> {
        let process = self.process_for_launch_power().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let thread = process.application_thread().map_err(CallbackFailure::new)?;
        let options = self.take_options_for_launch()?;
        let thread = thread.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_application_thread_client::schedule_start_activity(&thread, &self.token, options.as_ref())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn should_be_resumed(&self, active: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        Ok(self.should_make_active(active)? && self.is_activity_focusable()?
            && self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get_visibility(active.map(Arc::as_ref))? == crate::window_manager::task::TaskFragmentVisibility::Visible
            && self.can_resume_by_compat()?)
    }

    fn should_make_active(&self, active: Option<&Arc<ActivityRecord>>)
        -> Result<bool, CallbackFailure> {
        let lifecycle = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle;
        if !matches!(lifecycle, Some(ActivityRecordLifecycle::Started | ActivityRecordLifecycle::Resumed
            | ActivityRecordLifecycle::Paused | ActivityRecordLifecycle::Stopped | ActivityRecordLifecycle::Stopping)) {
            return Ok(false);
        }
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if task.root_task_for_launch_ticks().map_err(record_boundary)?
            .has_translucent_activity_waiting() { return Ok(false); }
        if active.map_or(false, |active| std::ptr::eq(active.as_ref(), self)) { return Ok(false); }
        if !self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.ready_to_resume_for_launch() { return Ok(false); }
        if self.launch_task_behind() { return Ok(false); }
        if !task.has_activity_child_for_activation(self)? {
            let message: Vec<u16> = "Activity not found in its task".to_utf16_vec();
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        Ok(task.top_running_activity_for_launch(false)?
            .map_or(false, |top| std::ptr::eq(top.as_ref(), self)))
    }

    pub(in crate::window_manager) fn can_turn_screen_on_for_resume(&self) -> Result<bool, CallbackFailure> {
        let turn_screen_on = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?.turn_screen_on;
        if !turn_screen_on && !self.contains_turn_screen_on_window()? { return Ok(false); }
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .current_launch_can_turn_screen_on { return Ok(false); }
        if self.task_for_info().map_err(record_boundary)?.is_none() { return Ok(false); }
        Err(record_boundary("KeyguardController.checkKeyguardVisibility turn-screen-on branch is not paired"))
    }

    pub(in crate::window_manager) fn current_launch_can_turn_screen_on(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_launch_can_turn_screen_on
    }
    pub(in crate::window_manager) fn set_current_launch_can_turn_screen_on(&self, value: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_launch_can_turn_screen_on = value;
    }
    pub(in crate::window_manager) fn is_app_stopped_for_window(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_stopped
    }
    pub(in crate::window_manager) fn starting_window_for_relayout(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .map(|window| window.reference())
    }

    pub(in crate::window_manager) fn is_paused_stopped_stopping_or_finishing(&self) -> bool {
        matches!(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle,
            Some(ActivityRecordLifecycle::Paused | ActivityRecordLifecycle::Stopped
                | ActivityRecordLifecycle::Stopping | ActivityRecordLifecycle::Finishing))
    }

    pub(in crate::window_manager) fn handover_task_display_area(&self) -> Option<Arc<TaskDisplayArea>> {
        self.handover_task_display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn handover_launch_display_id(&self) -> i32 {
        self.handover_launch_display_id.load(Ordering::Acquire)
    }

    /// `TaskFragment.addChild` first associates this completed ActivityRecord with the selected
    /// Task. The constructor itself cannot bind a Task: Starter has not yet run
    /// `startActivityUnchecked` when `ActivityRecord.Builder.build()` returns.
    pub(in crate::window_manager) fn bind_task_on_attachment(&self, task: &Arc<Task>) -> Result<(), String> {
        let mut current = self.task.lock().map_err(|_| "ActivityRecord task field poisoned")?;
        if current.is_some() {
            return Err("ActivityRecord already belongs to a Task".to_owned());
        }
        *current = Some(Arc::downgrade(task));
        Ok(())
    }

    pub(in crate::window_manager) fn belongs_to_task(&self, task: &Task) -> bool {
        self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .map_or(false, |owning| std::ptr::eq(owning.as_ref(), task))
    }

    /// Original ActivityRecord.getTask(), not a lookup by task ID.
    pub(in crate::window_manager) fn task_for_info(&self) -> Result<Option<Arc<Task>>, String> {
        self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|task| task.upgrade().ok_or_else(||
                "ActivityRecord Task released while attached".to_owned())).transpose()
    }

    pub(in crate::window_manager) fn launch_cookie_for_info(&self) -> Option<SpIBinder> {
        self.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn locus_id_for_info(&self) -> Option<Vec<u16>> {
        self.locus_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn last_parent_before_pip_for_info(&self) -> Option<Arc<Task>> {
        self.last_parent_before_pip.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Task's exact empty guard precedes the original parameter copy constructor.
    pub(in crate::window_manager) fn picture_in_picture_params_for_info(&self)
        -> Option<Arc<native_framework::native_picture_in_picture_params::PictureInPictureParams>> {
        let parameters = &self.picture_in_picture_args;
        if parameters.empty() { None } else {
            Some(native_framework::native_picture_in_picture_params::PictureInPictureParams::copy_of(parameters))
        }
    }

    pub(in crate::window_manager) fn component_for_info(&self) -> Result<ComponentName, String> {
        self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|prefix| prefix.activity_component.as_ref().clone())
            .ok_or_else(|| "ActivityRecord constructor component is not assigned".to_owned())
    }

    pub(in crate::window_manager) fn should_dock_big_overlays_for_info(&self) -> bool {
        self.should_dock_big_overlays.load(Ordering::SeqCst)
    }

    pub(in crate::window_manager) fn is_resumed_for_info(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .lifecycle == Some(ActivityRecordLifecycle::Resumed)
    }
    pub(in crate::window_manager) fn is_resumed_or_pausing_for_launch(&self) -> bool {
        matches!(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle,
            Some(ActivityRecordLifecycle::Resumed | ActivityRecordLifecycle::Pausing))
    }

    pub(in crate::window_manager) fn bounds_for_info(&self) -> Result<native_framework::native_rect::Rect, String> {
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.container.full_configuration().window.bounds)
            .ok_or_else(|| "ActivityRecord WindowToken not assigned".to_owned())
    }

    /// Original getBounds virtual read used by WindowState's parent/size-compat
    /// coordinates. Constructor-null fields do not prove the later inheritance
    /// and size-compat producers complete.
    pub(in crate::window_manager) fn bounds_for_window(&self) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        let full = self.bounds_for_info().map_err(record_boundary)?;
        let inherited = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .letterbox.has_inherited_letterbox_behavior();
        if inherited && self.task_for_info().map_err(record_boundary)?.is_some() {
            let opaque = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .letterbox.first_opaque_activity_beneath();
            if let Some(opaque) = opaque { return opaque.bounds_for_window(); }
        }
        Ok(self.size_compat_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .unwrap_or(full))
    }

    /// getAppCompatState(true) has the same ordering as the original metrics
    /// owner, but intentionally omits only its visibility guard.
    pub(in crate::window_manager) fn are_bounds_letterboxed_for_window(&self) -> Result<bool, CallbackFailure> {
        Ok(self.app_compat_state_for_configuration(true)? != 2 /* NOT_LETTERBOXED */)
    }

    /// ActivityRecord.getAppCompatState(boolean): metrics and WindowState consume
    /// the same fields, in the original order, including the inherited state.
    fn app_compat_state_for_configuration(&self, ignore_visibility: bool)
        -> Result<i32, CallbackFailure> {
        if !ignore_visibility && !self.is_visible_requested() { return Ok(1); }
        if self.has_inherited_letterbox_behavior()? {
            return Ok(self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .letterbox.inherited_app_compat_state());
        }
        if self.in_size_compat_mode_for_bounds.load(Ordering::Relaxed) { return Ok(3); }
        if self.letterbox_bounds_for_fixed_orientation_and_aspect_ratio.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some() { return Ok(4); }
        if self.is_aspect_ratio_applied.load(Ordering::Relaxed) { return Ok(5); }
        Ok(2)
    }

    fn log_app_compat_state_for_configuration(&self) -> Result<(), CallbackFailure> {
        let record = self.color_controller.record.upgrade()
            .ok_or_else(|| record_boundary("ActivityRecord released during configuration"))?;
        self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?.log_activity_app_compat_state(record)
    }

    fn should_ignore_orientation_requests(&self) -> Result<bool, CallbackFailure> {
        if !self.app_activity_embedding_splits_enabled.load(Ordering::Acquire)
            || !matches!(self.override_orientation_for_parent()?, 1 | 7 | 9 | 12) {
            return Ok(false);
        }
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !matches!(task.windowing_mode_for_launch()?, 0 | 1) { return Ok(false); }
        Ok(task.configuration_pair().map_err(record_boundary)?.0.smallest_screen_width_dp >= 600)
    }

    /// Original merged-object assignment. Listeners are dispatched later by
    /// ConfigurationContainer, not from onMergedOverrideConfigurationChanged.
    fn merge_override_configuration(&self)
        -> Result<(), CallbackFailure> {
        let parent = self.parent_for_ordering();
        let merged = parent.as_ref().map(|parent|
            parent.configuration_source_for_tree(ConfigurationMember::Merged)).transpose()?;
        configuration_phase::apply_merged_parent(self,
            merged.as_ref().map(|source| source as &dyn ConfigurationFieldAccess))?;
        let count = self.with_container_for_removal(|container| container.children().len())?;
        for index in (0..count).rev() {
            let child = self.with_container_for_removal(|container| container.children().get(index).cloned())?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.on_merged_configuration_for_parent()?;
        }
        Ok(())
    }

    /// Original providesMaxBounds, including the ActivityInfo compat queries and
    /// this process's existing ConstrainDisplayApisConfig instance.
    fn provides_max_bounds_for_configuration(&self) -> Result<bool, CallbackFailure> {
        if self.info_value().uid == 1000 { return Ok(false); }
        if self.display_for_record_nullable()?.as_ref()
            .map_or(false, |display| !display.sandbox_display_apis()) {
            return Ok(false);
        }
        let change = |id| {
            let info = self.info_value();
            native_framework::native_compat_changes_client::is_change_enabled_by_package(
                id, &info.package_name, info.uid.div_euclid(100_000))
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        };
        // Each original ActivityInfo call captures the same static receiver before
        // querying CompatChanges. The configuration package/version arguments are
        // read afterward only when || reaches that configuration lookup.
        let never_config = CONSTRAIN_DISPLAY_APIS_CONFIG.get();
        if change(184_838_306)? || {
            let info = self.info_value();
            never_config.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .never_constrain(&info.package_name, info.application_long_version_code)
        } { return Ok(false); }
        let always_config = CONSTRAIN_DISPLAY_APIS_CONFIG.get();
        if change(185_004_937)? || {
            let info = self.info_value();
            always_config.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .always_constrain(&info.package_name, info.application_long_version_code)
        } { return Ok(true); }
        Ok(self.compat_display_insets()?.is_some() || self.should_create_compat_display_insets()?)
    }

    /// Original ActivityRecord resolver, before ConfigurationContainer commits the full configuration.
    fn resolve_override_configuration(&self, parent: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        let requested = ConfigurationMemberFields::new(self, ConfigurationMember::Requested);
        if configuration_phase::read_configuration(&requested, |fields| fields.assets_seq)? != 0
            && configuration_phase::read_configuration(parent, |fields| fields.assets_seq)?
                > configuration_phase::read_configuration(&requested, |fields| fields.assets_seq)? {
            configuration_phase::read_configuration(&requested, |fields| fields.assets_seq = 0)?;
        }
        configuration_phase::resolve_requested_override(self)?;
        crate::window_manager::window_token::merge_rotated_override(self, self.fixed_rotation_transform_state()?.as_ref())?;
        let full = ConfigurationMemberFields::new(self, ConfigurationMember::Full);
        let task = self.task_for_info().map_err(record_boundary)?;
        let align_locale = match task.as_ref() {
            Some(task) => task.is_embedded_fragment()? || task.aligns_activity_locale()?,
            None => false,
        };
        if align_locale {
            let different_package = task.as_ref().map(|task| task.real_activity_for_configuration())
                .transpose()?.flatten()
                .map_or(false, |component| component.package_name() != self.info_value().package_name);
            if different_package {
                return Err(record_boundary("ActivityRecord embedded package locale persister reader is not paired"));
            }
        }
        let resolved = ConfigurationMemberFields::new(self, ConfigurationMember::Resolved);
        let fixed_display = self.fixed_rotation_configuration_display_info()?;
        let rotated_parent;
        let parent: &dyn ConfigurationFieldAccess = if fixed_display.is_some() {
            use native_framework::native_configuration::{copy_value_from_fields_original, update_from_field_sources_original};
            rotated_parent = ConfigurationReference::from_value(copy_value_from_fields_original(parent)?);
            update_from_field_sources_original(&rotated_parent, &resolved, false)?;
            &rotated_parent
        } else { parent };
        self.is_aspect_ratio_applied.store(false, Ordering::Relaxed);
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .eligible_for_fixed_orientation_letterbox = false;
        let _previous = self.letterbox_bounds_for_fixed_orientation_and_aspect_ratio.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let parent_mode = configuration_phase::read_configuration(parent, |fields| fields.window.windowing_mode)?;
        let fixed_allowed = matches!(parent_mode, 1 | 6) || {
            let waiting = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .wait_for_entering_pinned_mode;
            !waiting && parent_mode == 2
                && self.with_container_for_removal(|container|
                    container.resolved_override_configuration().window.windowing_mode)? == 1
        };
        if fixed_allowed {
            self.resolve_fixed_orientation_configuration(task.as_ref(), &resolved, parent, fixed_display.as_ref())?;
        }
        let compat = self.compat_display_insets()?;
        if compat.is_some() {
            return Err(record_boundary("ActivityRecord size-compat override geometry is not paired"));
        }
        let mode = configuration_phase::read_configuration(&full, |fields| fields.window.windowing_mode)?;
        if mode != 0 && mode != 1 && !fixed_allowed {
            resolved.with_configuration_fields(&mut |fields| fields.orientation = 0)?;
            if !self.match_parent_bounds()? {
                task.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .compute_config_resource_overrides(&resolved, parent, None)?;
            }
        } else if !self.is_letterboxed_for_fixed_orientation_and_aspect_ratio() {
            self.resolve_aspect_ratio_restriction(task.as_ref(), &resolved, parent, fixed_display.as_ref())?;
        }
        if fixed_allowed || mode == 0 || mode == 1 {
            self.update_resolved_bounds_position(task.as_ref(), &resolved, parent)?;
        }
        let ignore_orientation = self.display_for_record_nullable()?
            .map(|display| display.get_ignore_orientation_request()).transpose()?.unwrap_or(false);
        if compat.is_none() && (self.letterbox_bounds_for_fixed_orientation_and_aspect_ratio.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
            || (ignore_orientation && self.is_aspect_ratio_applied.load(Ordering::Relaxed))) {
            self.with_container_for_removal(|container| {
                let resolved = container.resolved_override_configuration_mut();
                resolved.smallest_screen_width_dp = resolved.screen_width_dp.min(resolved.screen_height_dp);
            })?;
        }
        let seq = self.configuration_seq.load(Ordering::Relaxed).wrapping_add(1).max(1);
        self.configuration_seq.store(seq, Ordering::Relaxed);
        self.with_container_for_removal(|container|
            container.resolved_override_configuration_mut().seq = seq)?;
        if self.provides_max_bounds_for_configuration()? {
            let bounds = self.with_container_for_removal(|container|
                container.resolved_override_configuration().window.bounds)?;
            let bounds = if bounds.is_empty() {
                configuration_phase::read_configuration(parent, |fields| fields.window.bounds)?
            } else { bounds };
            self.with_container_for_removal(|container|
                container.resolved_override_configuration_mut().window.max_bounds = bounds)?;
        }
        self.log_app_compat_state_for_configuration()
    }

    pub(in crate::window_manager) fn has_wallpaper_background_for_letterbox(&self) -> bool {
        self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .expect("ActivityRecord LetterboxUiController constructed before window attachment")
            .letterbox.has_wallpaper_background_for_letterbox()
    }

    pub(in crate::window_manager) fn is_fully_transparent_bar_allowed(&self, rect: Rect)
        -> Result<bool, CallbackFailure> {
        let letterbox = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .letterbox.letterbox_for_transparent_bar();
        match letterbox { Some(letterbox) => letterbox.not_intersects_or_fully_contains(rect), None => Ok(true) }
    }

    pub(in crate::window_manager) fn relaunching_after_requested_orientation_changed_for_window(&self)
        -> Result<bool, CallbackFailure> {
        Ok(self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .letterbox.relaunching_after_requested_orientation_changed())
    }

    pub(in crate::window_manager) fn ok_to_animate_for_window(&self) -> Result<bool, CallbackFailure> {
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.display_content().map_err(record_boundary)?;
        display.map_or(Ok(false), |display| display.ok_to_animate_for_activity(false, false))
    }

    /// Original ActivityRecord.matchParentBounds uses this same resolved override
    /// then, when nonempty, the actual parent bounds; not its size-compat rectangle.
    pub(in crate::window_manager) fn match_parent_bounds(&self) -> Result<bool, CallbackFailure> {
        let bounds={let guard=self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_ref().map(|token|token.container.resolved_override_configuration().window.bounds)}
            .ok_or_else(||record_boundary("ActivityRecord WindowToken not assigned"))?;
        if bounds.is_empty(){return Ok(true);}
        // Original override additionally accepts a detached Record or actual
        // equal parent bounds; absence is not forced to false.
        let parent=self.parent_for_ordering();
        match parent {None=>Ok(true),Some(parent)=>Ok(parent.configuration_pair().map_err(record_boundary)?.0.window.bounds==bounds)}
    }

    fn screen_resolved_bounds_for_info(&self)
        -> Result<native_framework::native_rect::Rect, String> {
        let resolved = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.container.resolved_override_configuration().window.bounds)
            .ok_or_else(|| "ActivityRecord WindowToken not assigned".to_owned())?;
        Ok(self.size_compat_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .unwrap_or(resolved))
    }

    fn parent_configuration_for_letterbox(&self) -> Result<Configuration, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(parent.configuration_pair().map_err(record_boundary)?.0)
    }

    fn requested_orientation_for_letterbox(&self) -> Result<i32, CallbackFailure> {
        self.requested_configuration_orientation_for_launch(false)
    }

    pub(in crate::window_manager) fn requested_configuration_orientation_for_launch(&self, for_display: bool)
        -> Result<i32, CallbackFailure> {
        self.requested_configuration_orientation_for_request(for_display, self.override_orientation_for_parent()?)
    }

    fn requested_configuration_orientation_for_request(&self, for_display: bool, mut requested: i32)
        -> Result<i32, CallbackFailure> {
        if self.has_inherited_letterbox_behavior()? && self.override_orientation_for_parent()? != -1 {
            return Err(record_boundary("Inherited requested-configuration orientation projection is not paired"));
        }
        if let Some(task) = self.task_for_info().map_err(record_boundary)? {
            if requested == 3 {
                if let Some(below) = task.orientation_defining_activity_below(self)? {
                    return below.requested_configuration_orientation_for_launch(for_display);
                }
            }
        }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let different = parent.map(|parent| parent.root_orientation_differs_from_display())
            .transpose()?.flatten();
        if for_display && different == Some(true) {
            requested = match requested {
                0 => 1, 1 => 0, 6 => 7, 7 => 6, 8 => 9, 9 => 8, 11 => 12, 12 => 11,
                _ => requested,
            };
        }
        Ok(match requested {
            5 => {
                let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .container.display_content().map_err(record_boundary)?;
                display.map_or(0, |display| display.natural_orientation_for_activity())
            }
            14 => self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .container.full_configuration().orientation,
            0 | 6 | 8 | 11 => 2,
            1 | 7 | 9 | 12 => 1,
            _ => 0,
        })
    }

    pub(in crate::window_manager) fn is_letterboxed_for_fixed_orientation_and_aspect_ratio(&self) -> bool {
        self.letterbox_bounds_for_fixed_orientation_and_aspect_ratio.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    fn clear_size_compat_mode_attributes(&self) -> Result<(), CallbackFailure> {
        self.in_size_compat_mode_for_bounds.store(false, Ordering::Relaxed);
        self.size_compat_scale.store(1.0_f32.to_bits(), Ordering::Relaxed);
        *self.size_compat_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let previous_insets = self.compat_display_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous_insets);
        let letterbox = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.letterbox.clone();
        letterbox.clear_inherited_compat_display_insets();
        Ok(())
    }

    fn set_requested_orientation_from_client(self: &Arc<Self>, requested: i32)
        -> Result<(), CallbackFailure> {
        let letterbox = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.letterbox.clone();
        if letterbox.should_ignore_requested_orientation(self, requested)? { return Ok(()); }
        if self.requested_configuration_orientation_for_request(false, requested)?
            != self.requested_configuration_orientation_for_launch(false)? {
            self.clear_size_compat_mode_attributes()?;
        }
        if native_protolog_owner::wm_debug_orientation_enabled() {
            let orientation = native_framework::native_activity_info_config::screen_orientation_to_string(requested)
                .to_utf16_vec();
            let record = self.diagnostic_string()?.to_utf16_vec();
            native_protolog_owner::verbose_wm_debug_orientation(-1104347731, &[Some(&orientation), Some(&record)])?;
        }
        crate::window_manager::display_area::set_orientation_for_activity(self, requested)?;
        let (_, merged_override) = self.window_configuration_pair().map_err(record_boundary)?;
        let last_reported = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .last_reported_configuration.merged_configuration();
        if !merged_override.equals_exact(&last_reported) {
            self.ensure_activity_configuration_for_orientation(0, false, false, true)?;
            let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?;
            let controller = atm.get_transition_controller();
            if controller.in_playing_transition(self.as_ref())? {
                // Current TransitionController supplies only Ok(false) or its existing
                // nonempty-playing failure; playing_count has no writer. Before it
                // can supply Ok(true), pair Java's mValidateActivityCompat add and
                // finish-time drain together, including this same Record's lifetime.
                unreachable!("current TransitionController cannot supply a playing participant");
            }
        }
        let atm = self.service_for_finish()?.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        let task = self.task_for_info().map_err(record_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        atm.task_change_notifications().notify_activity_requested_orientation_changed(task.task_id_for_launch(), requested)?;
        self.display_for_record()?.display_rotation_if_assigned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_set_requested_orientation()
    }

    /// Original getRequestedOrientation uses WindowContainer's raw value, not the
    /// mapped ActivityRecord override that may be changed by Letterbox/Camera policy.
    pub(in crate::window_manager) fn requested_screen_orientation_for_rotation(&self) -> Result<i32, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.container.override_orientation())
    }

    pub(in crate::window_manager) fn windows_can_be_wallpaper_target(&self) -> Result<bool, CallbackFailure> {
        let count = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.container.children().len();
        for index in (0..count).rev() {
            let child = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.container.children().get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().ok_or_else(|| record_boundary(
                "WindowToken child has no paired concrete WindowState projection"))?;
            if window.has_wallpaper() { return Ok(true); }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn shows_wallpaper_for_transition(&self) -> Result<bool, CallbackFailure> {
        let mode = self.windowing_mode_for_visibility().map_err(record_boundary)?;
        if !self.is_visible_requested()
            || native_framework::WindowConfiguration::in_multi_window_mode(mode) {
            return Ok(false);
        }
        let windows = self.animation_children()?;
        for child in windows.iter().rev() {
            let window = child.as_window_state().ok_or_else(|| record_boundary(
                "WindowToken child has no paired concrete WindowState projection"))?;
            if window.has_wallpaper() && window.retained_window_reference().is_visible_requested() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn window_configuration_pair(&self)
        -> Result<(Configuration, Configuration), String> {
        let token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let token = token.as_ref().ok_or("ActivityRecord WindowToken not assigned")?;
        Ok((token.container.full_configuration(),
            token.container.merged_override_configuration().clone()))
    }
    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.on_descendant_orientation_changed(requesting))
    }
    pub(in crate::window_manager) fn position_window_child(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let (_, parent_position) = {
            let mut token = self.window_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            token.as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
                .container.position_child(&child, position)?
        };
        if including_parents {
            if let (Some(parent), Some(position)) = (self.parent_for_ordering(), parent_position) {
                parent.position_child(self.clone(), position, true)?;
            }
        }
        Ok(())
    }
    /// ActivityRecord owns visibleRequested directly; Java's override does not
    /// infer that state from its WindowState children, even during add/remove.
    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, _child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        Ok(())
    }
    pub(in crate::window_manager) fn has_size_compat_bounds(&self) -> bool {
        self.size_compat_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    /// Same ActivityRecord.getCompatScale override and WindowToken's same-display fallback.
    pub(in crate::window_manager) fn compat_scale_for_window(&self) -> Result<f32, CallbackFailure> {
        if self.has_size_compat_bounds() {
            return Ok(f32::from_bits(self.size_compat_scale.load(Ordering::Relaxed)));
        }
        Ok(self.display_for_record_nullable()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .compatible_screen_scale_for_window())
    }

    pub(in crate::window_manager) fn has_starting_window(&self) -> Result<bool, CallbackFailure> {
        if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Ok(true);
        }
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().ok_or_else(|| record_boundary(
                "WindowToken child has no concrete WindowState projection"))?;
            if window.window_type() == 3 { return Ok(true); }
        }
        Ok(false)
    }

    /// Original findMainWindow iterates this token's immediate, live child list. It
    /// does not flatten sub-windows or substitute an Activity's client Binder.
    pub(in crate::window_manager) fn can_capture_task_snapshot(&self) -> Result<bool, CallbackFailure> {
        if !self.last_surface_showing.load(Ordering::Relaxed) || self.find_main_window(true)?.is_none() {
            return Ok(false);
        }
        self.for_all_windows_top_to_bottom(&mut |window| {
            window.retained_window_reference().window_animator()?.contributes_to_task_snapshot()
        })
    }

    pub(in crate::window_manager) fn should_use_app_theme_snapshot(&self) -> Result<bool, CallbackFailure> {
        if !self.enable_recents_screenshot.load(Ordering::Relaxed) { return Ok(true); }
        self.for_all_windows_top_to_bottom(&mut |window| window.retained_window_reference().is_secure_locked())
    }

    pub(in crate::window_manager) fn top_fullscreen_opaque_window_for_snapshot(&self)
        -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        for child in self.animation_children()?.into_iter().rev() {
            if let Some(window) = child.as_window_state() {
                let window = window.retained_window_reference();
                if window.is_fullscreen_for_snapshot() && !window.is_transparent_for_snapshot() {
                    return Ok(Some(window));
                }
            }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn find_main_window(&self, include_starting: bool)
        -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        let count = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.container.children().len();
        let mut candidate = None;
        for index in (0..count).rev() {
            let child = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .container.children().get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().ok_or_else(|| record_boundary(
                "WindowToken child has no concrete WindowState projection"))?;
            let window_type = window.window_type();
            if window_type == 1 || include_starting && window_type == 3 {
                let reference = window.retained_window_reference();
                if reference.is_animating_exit() { candidate = Some(reference); }
                else { return Ok(Some(reference)); }
            }
        }
        Ok(candidate)
    }

    /// Original horizontal || vertical evaluation, with a separate parent query for each
    /// helper and no bounds/APP call while a Record storage guard is live.
    pub(in crate::window_manager) fn letterbox_double_tap_education_for_info(&self)
        -> Result<bool, CallbackFailure> {
        let parent = self.parent_configuration_for_letterbox()?;
        let service = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.animation_service().map_err(record_boundary)?;
        let config = service.letterbox_configuration_for_activity().map_err(CallbackFailure::new)?;
        if config.horizontal_reachability_enabled() && parent.window.windowing_mode == 1
            && parent.orientation == 2 && self.requested_orientation_for_letterbox()? == 1 {
            let app = parent.window.app_bounds
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let bounds = self.screen_resolved_bounds_for_info().map_err(record_boundary)?;
            if app.bottom.wrapping_sub(app.top) <= bounds.bottom.wrapping_sub(bounds.top) {
                return Ok(true);
            }
        }
        let parent = self.parent_configuration_for_letterbox()?;
        if config.vertical_reachability_enabled() && parent.window.windowing_mode == 1
            && parent.orientation == 1 && self.requested_orientation_for_letterbox()? == 2 {
            let bounds = self.screen_resolved_bounds_for_info().map_err(record_boundary)?;
            return Ok(parent.window.bounds.right.wrapping_sub(parent.window.bounds.left)
                == bounds.right.wrapping_sub(bounds.left));
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn consume_letterbox_double_tap_for_info(&self) -> Result<bool, CallbackFailure> {
        let mut guard = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let prefix = guard.as_mut().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?;
        Ok(prefix.letterbox.is_from_double_tap())
    }

    pub(in crate::window_manager) fn letterbox_horizontal_position_for_info(&self) -> Result<i32, CallbackFailure> {
        let config = self.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        Ok(config.horizontal_reachability_position(false))
    }

    pub(in crate::window_manager) fn letterbox_vertical_position_for_info(&self) -> Result<i32, CallbackFailure> {
        let config = self.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        Ok(config.vertical_reachability_position(false))
    }

    /// Execute the constructor from effective-component selection through Window style lookup
    /// in AOSP order. The returned object remains private to ActivityRecord.Builder until the
    /// later options, ColorDisplay, configuration, InputSink and policy/resource effects finish.
    #[allow(dead_code)] // Called by the complete ActivityRecord.Builder path.
    fn initialize_pre_options(&self,
        service: &Arc<crate::window_manager::wms_instance::WindowManagerService>)
        -> Result<(), CallbackFailure> {
        let info = self.info_value();
        const FLAG_SHOW_FOR_ALL_USERS: u32 = 0x0400;
        const FLAG_SHOW_WHEN_LOCKED: u32 = 0x800000;
        const FLAG_TURN_SCREEN_ON: u32 = 0x1000000;
        const FLAG_INHERIT_SHOW_WHEN_LOCKED: u32 = 1;
        let intent = self.intent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let activity_component = Self::effective_component(&info, &intent.value)
            .map_err(|message| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, message)))?;
        drop(intent);
        let letterbox_config = service.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let package_manager = context.package_manager().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "WMS.mContext PackageManager is null in LetterboxUiController")))?;
        let letterbox = Arc::new(LetterboxUiController::new(&letterbox_config, &package_manager,
            &info.package_name, info.uid)?);
        let camera_compat_control_enabled = context.context_boolean_classified(
            CONFIG_ISCAMERACOMPATCONTROLFORSTRETCHEDISSUESENABLED)
            .map_err(CallbackFailure::new)?;
        let mut token_guard = self.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let token = token_guard.as_mut().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "ActivityRecord WindowToken superclass is null")))?;
        token.set_initial_orientation(info.activity_screen_orientation).map_err(|message|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))?;
        drop(token_guard);
        let window_style = Task::activity_window_style(&info)?;
        *self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(
            ActivityRecordPrefix {
                activity_component: Arc::new(activity_component), letterbox, camera_compat_control_enabled,
                target_sdk: info.target_sdk_version,
                show_for_all_users: info.flags & FLAG_SHOW_FOR_ALL_USERS != 0,
                rotation_animation_hint: info.activity_rotation_animation,
                show_when_locked: info.flags & FLAG_SHOW_WHEN_LOCKED != 0,
                inherit_shown_when_locked:
                    info.activity_private_flags & FLAG_INHERIT_SHOW_WHEN_LOCKED != 0,
                turn_screen_on: info.flags & FLAG_TURN_SCREEN_ON != 0,
                window_style,
            });
        Ok(())
    }

    pub(in crate::window_manager) fn activity_component_for_input_sink(&self)
        -> Result<ComponentName, CallbackFailure> {
        self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.activity_component.as_ref().clone())
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "ActivityRecord effective component is unset before InputSink")))
    }

    /// Original mActivityComponent object for a same-process callback; no value copy.
    pub(in crate::window_manager) fn activity_component_reference_for_insets(&self)
        -> Result<native_framework::native_intent::component_reference::ComponentReference, CallbackFailure> {
        let component = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.activity_component.clone())
            .ok_or_else(|| record_boundary("ActivityRecord effective component is unset before remote insets"))?;
        Ok(native_framework::native_intent::component_reference::ComponentReference::from_component(component))
    }

    pub(in crate::window_manager) fn set_allowed_touch_uid(&self, uid: i32) {
        self.allowed_touch_uid.store(uid, Ordering::Release);
    }

    /// The InputSink is created only after PackageConfigPersister's original configuration
    /// update. The source is the same ActivityRecord selected by Starter, not a UID copy.
    #[allow(dead_code)] // Called by the completed ActivityRecord constructor.
    fn initialize_input_sink(self: &Arc<Self>, source: Option<&Arc<Self>>)
        -> Result<(), CallbackFailure> {
        let sink = ActivityRecordInputSink::new(self, source)?;
        *self.input_sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(sink));
        Ok(())
    }

    /// Activity type for the Home and persisted Builders, followed by the
    /// requested-VR and lock-task assignments. Neither Builder has a source
    /// ActivityRecord or options selecting Assistant or Dream.
    #[allow(dead_code)] // Invoked when the full constructor reaches this original slot.
    fn initialize_launch_fields(&self, atm: &ActivityTaskManagerAuthority,
        component_specified: bool, launched_from_uid: i32)
        -> Result<(), CallbackFailure> {
        let info = self.info_value();
        const SYSTEM_UID: i32 = 1000;
        const ACTIVITY_TYPE_HOME: i32 = 2;
        const ACTIVITY_TYPE_RECENTS: i32 = 3;
        const PRIVATE_FLAG_PRIVILEGED: u32 = 1 << 3;
        let intent = self.intent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let home_intent = intent.value.action.as_deref() == Some("android.intent.action.MAIN")
            && intent.value.categories.len() == 1
            && (intent.value.categories.contains("android.intent.category.HOME")
                || intent.value.categories.contains("android.intent.category.SECONDARY_HOME"))
            && intent.value.data_uri.is_none() && intent.value.mime_type.is_none();
        drop(intent);
        let effective_component = self.activity_component_for_input_sink()?;
        let is_resolver = effective_component.class_name()
            == "com.android.internal.app.ResolverActivity";
        let home = if (!component_specified || matches!(launched_from_uid, 0 | SYSTEM_UID)
            || atm.is_caller_recents(launched_from_uid)
                .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?)
            && home_intent && !is_resolver {
            // isResolverOrDelegateActivity short-circuits Resolver before this lazy
            // Supervisor query. Do not pass a guessed chooser boolean from Starter.
            let chooser = atm.system_chooser_activity(|| atm.context()
                .context_string_classified(CONFIG_CHOOSERACTIVITY)
                .map_err(resource_read_failure))?;
            chooser.as_ref() != Some(&effective_component)
        } else { false };
        if home {
            self.set_activity_type_for_task(ACTIVITY_TYPE_HOME, true)?;
            let mut info = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if matches!(info.activity_resize_mode, 1 | 4) {
                info.activity_resize_mode = 0;
            }
        } else if atm.is_recents_component(&effective_component, info.uid)
            .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)? {
            self.set_activity_type_for_task(ACTIVITY_TYPE_RECENTS, true)?;
        }
        *self.requested_vr_component.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = info
            .activity_requested_vr_component.as_deref().and_then(ComponentName::unflatten);
        let mut lock_mode = info.activity_lock_task_launch_mode;
        if info.application_private_flags & PRIVATE_FLAG_PRIVILEGED == 0
            && matches!(lock_mode, 1 | 2) {
            lock_mode = 0;
        }
        // Basic Home ActivityOptions does not emit KEY_LOCK_TASK_MODE; getLockTaskMode=false.
        self.lock_task_launch_mode.store(lock_mode, Ordering::Release);
        Ok(())
    }

    /// Original post-task-affinity class-static initialization. A failed constructor does not
    /// cache a false success; the next ActivityRecord retries like Java's null static field.
    #[allow(dead_code)] // Called by the complete ActivityRecord constructor at its exact slot.
    fn ensure_constrain_display_apis_config(
        service: &crate::window_manager::wms_instance::WindowManagerService)
        -> Result<(), CallbackFailure> {
        CONSTRAIN_DISPLAY_APIS_CONFIG.get_or_try_init(||
            ConstrainDisplayApisConfig::new(service.device_config_for_activity_record()))?;
        Ok(())
    }

    /// Constructor section after ColorDisplay and before the options handover.
    /// `configuration` is the ATMS global configuration captured by the original Builder, and
    /// `launched_from_*` are Starter request fields (not Binder's later cleared identity).
    #[allow(dead_code)] // Invoked by the complete ActivityRecord.Builder path.
    #[allow(clippy::too_many_arguments)] // Original Builder's independent launch inputs; no proxy owner.
    fn initialize_post_color(&self,
        service: &crate::window_manager::wms_instance::WindowManagerService,
        atm: &ActivityTaskManagerAuthority,
        configuration: Configuration,
        attribution: ActivityRecordCaller,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>) -> Result<(), CallbackFailure> {
        let info = self.info_value();
        const LAUNCH_SOURCE_TYPE_SYSTEM: i32 = 1;
        const LAUNCH_SOURCE_TYPE_HOME: i32 = 2;
        const LAUNCH_SOURCE_TYPE_SYSTEMUI: i32 = 3;
        const LAUNCH_SOURCE_TYPE_APPLICATION: i32 = 4;
        const FLAG_STATE_NOT_NEEDED: u32 = 0x0010;
        const FLAG_EXCLUDE_FROM_RECENTS: u32 = 0x0020;
        const FLAG_IMMERSIVE: u32 = 0x0800;
        const FLAG_MULTIPROCESS: u32 = 0x0001;
        const FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS: u32 = 0x0080_0000;
        let launch_source_type = if matches!(attribution.uid, 0 | 1000) {
            LAUNCH_SOURCE_TYPE_SYSTEM
        } else if let Some(caller) = caller {
            if atm.is_home_process(caller) {
                LAUNCH_SOURCE_TYPE_HOME
            } else if atm.get_sys_ui_service_component_locked()
                .map_err(crate::native_activity_task_manager::ActivityTaskWindowProcessError::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .package_utf16().iter().copied().eq(caller.application_package_name().encode_utf16()) {
                LAUNCH_SOURCE_TYPE_SYSTEMUI
            } else {
                LAUNCH_SOURCE_TYPE_APPLICATION
            }
        } else {
            LAUNCH_SOURCE_TYPE_APPLICATION
        };
        let component = self.activity_component_for_input_sink()?;
        // Alias correction belongs to mActivityComponent, but shortComponentName keeps
        // the original launch Intent's component at this separate constructor statement.
        let short_component_name = self.intent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).value.component.as_ref()
            .ok_or_else(|| record_boundary("ActivityRecord launch Intent has no component"))?
            .flatten_to_short_string();
        // The real constructor marks INITIALIZING and clientVisible before affinity,
        // static configuration, label/theme and process-name reads. The field mutexes
        // never survive any later resource/service call under the original WM monitor.
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .lifecycle = Some(ActivityRecordLifecycle::Initializing);
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken is null"))?
            .set_client_visible(true);
        let task_affinity = Self::compute_task_affinity(
            info.activity_task_affinity.as_deref(), info.uid,
            info.activity_launch_mode, &component);
        let original_window_affinity = info.activity_window_layout.as_ref()
            .and_then(|layout| layout.affinity());
        let window_layout_affinity = Self::compute_window_layout_affinity(
            original_window_affinity.as_deref(), info.uid);
        {
            // These are ActivityInfo's original writes, not only Record-local shadows.
            // TaskInfo reads the same object; Launch copies it at its wire point.
            let mut owned_info = self.info.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            owned_info.activity_task_affinity = task_affinity.clone();
        }
        if let Some(layout) = &info.activity_window_layout {
            layout.set_affinity(window_layout_affinity);
        }
        Self::ensure_constrain_display_apis_config(service)?;
        let (non_localized_label, label_resource_id) =
            if info.activity_non_localized_label.is_none()
                && info.activity_label_resource_id == 0 {
                (info.application_non_localized_label.clone(),
                    info.application_label_resource_id)
            } else {
                (info.activity_non_localized_label.clone(),
                    info.activity_label_resource_id)
            };
        let process_name = if info.flags & FLAG_MULTIPROCESS != 0 {
            caller.filter(|caller| info.uid == 1000 || info.uid == caller.uid())
                .map(|caller| caller.process_name().to_owned())
                .unwrap_or_else(|| info.process_name.clone())
        } else { info.process_name.clone() };
        // The original constructor mutates its retained Intent, which is still the Starter's
        // Intent and later becomes the LaunchActivityItem Intent; a local flag shadow diverges.
        if info.flags & FLAG_EXCLUDE_FROM_RECENTS != 0 {
            self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .value.add_flags(FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS);
        }
        *self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(
            ActivityRecordLaunchCore {
                launched_from_pid: attribution.pid, launched_from_uid: attribution.uid,
                launched_from_package: attribution.package,
                launched_from_feature: attribution.feature, resolved_type: attribution.resolved_type,
                launch_source_type,
                short_component_name,
                last_reported_configuration: MergedConfiguration::from_global(&configuration, true)
                    .map_err(|detail| CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Other, detail)))?, task_affinity,
                component_specified: attribution.component_specified,
                root_voice_interaction:false,result_who:None,request_code:0,
                state_not_needed: info.flags & FLAG_STATE_NOT_NEEDED != 0,
                non_localized_label, label_resource_id,
                icon_resource_id: info.icon_resource_id(),
                theme_resource_id: info.theme_resource_id(),
                process_name,
                launch_mode: info.activity_launch_mode,
                immersive: info.flags & FLAG_IMMERSIVE != 0,
            });
        self.initialize_launch_fields(atm, attribution.component_specified, attribution.uid)
    }

    /// Reached constructor tail after options' TaskDisplayArea handover and task description.
    /// The enterprise drawable query uses the actual ATMS UI Context before the final
    /// Window Extensions property read. No ActivityRecord is published before it returns.
    #[allow(dead_code)] // Called by the complete ActivityRecord.Builder path.
    fn initialize_before_enterprise_policy(self: &Arc<Self>,
        service: &Arc<crate::window_manager::wms_instance::WindowManagerService>,
        atm: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        saved: Option<ActivityRecordSavedState>, source: Option<&Arc<Self>>)
        -> Result<(), CallbackFailure> {
        let mut create_time = 0;
        if let Some(saved) = saved {
            *self.persistent_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                saved.persistent_state;
            *self.task_description.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(saved.task_description);
            create_time = saved.create_time;
        }
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let dock = context.context_boolean_classified(CONFIG_DOCKBIGOVERLAYWINDOWS)
            .map_err(resource_read_failure)?;
        self.should_dock_big_overlays.store(dock, Ordering::Release);
        if create_time > 0 {
            self.create_time.store(create_time, Ordering::Relaxed);
        }
        let info = self.info_value();
        atm.update_package_config_for_activity(info.uid, &info.package_name)
            .map_err(|message| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))?;
        self.initialize_input_sink(source)?;
        self.update_enterprise_thumbnail_drawable(service, atm)
    }

    fn update_enterprise_thumbnail_drawable(&self,
        service: &crate::window_manager::wms_instance::WindowManagerService,
        atm: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<(), CallbackFailure> {
        // ActivityRecord.java589–594/2199: use mAtmService.getUiContext(), not the
        // distinct WMS/System Context. DeviceConfig remains the same shared provider view.
        let context = atm.ui_context();
        let manager = context.device_policy_manager().map_err(
            native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let config = service.device_config_for_activity_record();
        let drawable = manager.resources().get_drawable("WORK_PROFILE_ICON", "OUTLINE",
            "PROFILE_SWITCH_ANIMATION", || config.get_boolean("device_policy_manager",
                "disable_resources_updatability", false)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure),
            |drawable| drawable, || context.context_drawable(IC_CORP_BADGE))?;
        // Java assigns only after successful evaluation. Do not release the former Drawable
        // on failure, or run its final owner destructor under the extra Rust field guard.
        let former = std::mem::replace(&mut *self.enterprise_thumbnail_drawable.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), drawable);
        drop(former);
        Ok(())
    }

    /// Constructor slot after AttributeCache and before launcher fields. Display registers a
    /// weak callback, not a second WMS-owned or process-global saturation map.
    #[allow(dead_code)] // Reached by the complete original ActivityRecord constructor.
    pub(in crate::window_manager) fn attach_color_transform_controller(&self) -> Result<(), CallbackFailure> {
        let display = ColorDisplayService::get_local_service().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::NotFound,
                "ColorDisplayServiceInternal is null at ActivityRecord construction")))?;
        let controller: Arc<dyn ColorTransformController> = self.color_controller.clone();
        let weak = ColorTransformControllerRef::new(&controller);
        let info = self.info_value();
        display.attach_color_transform_controller(&info.package_name,
            info.uid.div_euclid(100_000), &weak).map_err(CallbackFailure::from_boxed)?;
        Ok(())
    }

    fn apply_app_saturation_locked(&self, matrix: [f32; 9], translation: [f32; 3])
        -> Result<(), CallbackFailure> {
        *self.last_app_saturation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((matrix, translation));
        let surface = self.surface_control.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned();
        let Some(surface) = surface else { return Ok(()); };
        let pending = self.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "ActivityRecord WindowToken is null")))?
            .container.pending_transaction_reference();
        let pending = pending.owner()?;
        let mut lease = PendingTransactionLease::new(pending).map_err(|message|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))?;
        lease.transaction().set_color_transform(&surface, &matrix, &translation)?;
        drop(lease);
        let service = self.color_controller.service.upgrade().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "WMS released during ActivityRecord color transform")))?;
        service.schedule_animation_locked()
    }

    /// Constructor's alias correction, before LetterboxUiController queries.
    pub(in crate::window_manager) fn effective_component(info: &ResolvedActivity, intent: &Intent)
        -> Result<ComponentName, String> {
        let component = intent.component.as_ref()
            .ok_or("ActivityRecord constructor requires Starter's explicit component")?;
        match info.activity_target_activity.as_deref() {
            None => Ok(component.clone()),
            Some(target) if target == component.class_name()
                && matches!(info.activity_launch_mode, 0 | 1) => Ok(component.clone()),
            Some(target) => Ok(ComponentName::new(info.package_name.clone(), target.to_owned())),
        }
    }

    /// ActivityRecord.computeTaskAffinity, invoked only at its constructor slot
    /// after the selected ActivityInfo and effective component are known.
    pub(in crate::window_manager) fn compute_task_affinity(affinity: Option<&str>, uid: i32,
        launch_mode: i32, component: &ComponentName) -> Option<String> {
        let uid_string = uid.to_string();
        affinity.map(|affinity| {
            if affinity.starts_with(&uid_string) { return affinity.to_owned(); }
            let mut value = format!("{uid_string}:{affinity}");
            if launch_mode == 3 {
                value.push(':');
                value.push_str(&component.java_hash_code().to_string());
            }
            value
        })
    }

    /// The constructor mutates WindowLayout.windowLayoutAffinity independently
    /// of taskAffinity, using the same UID-prefix rule without launch-mode hash.
    pub(in crate::window_manager) fn compute_window_layout_affinity(affinity: Option<&str>, uid: i32)
        -> Option<String> {
        let uid_string = uid.to_string();
        affinity.map(|affinity| if affinity.starts_with(&uid_string) {
            affinity.to_owned()
        } else {
            format!("{uid_string}:{affinity}")
        })
    }

    pub(in crate::window_manager) fn is_finishing(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finishing
    }

    pub(in crate::window_manager) fn is_exiting_for_window_visibility(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_exiting
    }

    pub(in crate::window_manager) fn is_client_visible(&self) -> Result<bool, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.client_visible)
    }

    pub(in crate::window_manager) fn is_task_overlay(&self) -> bool {
        self.task_overlay.load(Ordering::Acquire)
    }

    pub(in crate::window_manager) fn task_description(&self) -> Option<Arc<TaskDescription>> {
        self.task_description.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// ACC keeps the supplied TaskDescription allocation; nullable is dereferenced only
    /// after the original root-membership check, at getIconFilename's actual call.
    fn set_task_description(&self, description: Option<Arc<TaskDescription>>)
        -> Result<(), CallbackFailure> {
        let description = description.ok_or_else(|| {
            let message: Vec<u16> = "Attempt to invoke virtual method 'java.lang.String android.app.ActivityManager$TaskDescription.getIconFilename()' on a null object reference"
                .to_utf16_vec();
            native_throwable_sdk::null_pointer_message(Some(&message))
        })?;
        let task = || self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| record_boundary(
                "ActivityRecord Task released during task description update"));
        // The filename check precedes getIcon. This branch uses its in-memory result.
        if description.icon_filename().is_none() {
            if let Some(bitmap) = description.in_memory_icon()? {
                let path = task()?.save_activity_icon(self.create_time.load(Ordering::Relaxed), bitmap)?;
                description.set_icon_filename(Some(path));
            }
        }
        let previous = self.task_description.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(description);
        drop(previous);
        task()?.update_task_description()
    }

    pub(in crate::window_manager) fn idle_message_object(&self)
        -> native_framework::native_handler_runtime::ObjectToken {
        self.idle_message_object
    }

    pub(in crate::window_manager) fn is_idle(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).idle
    }

    /// forTokenLocked's second predicate. A detached Task is still its own root; a record
    /// with no Task is null. Do not replace this with Root's attached hierarchy search.
    pub(in crate::window_manager) fn has_root_task_for_token(&self) -> Result<bool, CallbackFailure> {
        let task = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade);
        let Some(task) = task else { return Ok(false); };
        let _root = task.root_task_for_launch_ticks().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        Ok(true)
    }

    fn is_in_root_task_for_token(&self) -> Result<bool, CallbackFailure> {
        let task = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade);
        let Some(task) = task else { return Ok(false); };
        let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        // Read the physical WindowContainer parent, not a Task relation or Root search.
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned();
        match parent {
            Some(AreaParent::Task(parent)) => parent.upgrade()
                .ok_or_else(|| record_boundary("ActivityRecord parent Task released"))?
                .has_task_ancestor(&root).map_err(record_boundary),
            _ => Ok(false),
        }
    }

    fn root_task_display_id_for_token(&self) -> Result<i32, CallbackFailure> {
        let task = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(||
                record_boundary("ActivityRecord root Task absent during display query"))?;
        task.root_task_for_launch_ticks().map_err(record_boundary)?
            .display_id_from_container().map_err(record_boundary)
    }

    /// Only the actual Supervisor.activityIdleInternal record branch writes idle=true.
    pub(in crate::window_manager) fn mark_idle_from_activity_idle(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).idle = true;
    }

    pub(in crate::window_manager) fn clear_relaunch_reason_after_idle(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).relaunch_reason = 0;
    }

    /// A client reports global configuration; an existing override is not discarded.
    pub(in crate::window_manager) fn set_last_reported_global_configuration(&self, configuration: &Configuration)
        -> Result<(), CallbackFailure> {
        let mut fields = self.launch_core.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let core = fields.as_mut().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotFound, "ActivityRecord launch configuration is not initialized")))?;
        core.last_reported_configuration.set_global_configuration(configuration, true)
            .map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))
    }

    /// The original Build.IS_USER guard precedes all tick-field and time reads.
    pub(in crate::window_manager) fn start_launch_ticking_locked(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if native_framework::native_build_time::is_user().map_err(CallbackFailure::new)? {
            return Ok(());
        }
        let first = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .launch_tick_time == 0;
        if first {
            let now = native_framework::native_handler_runtime::uptime_millis() as i64;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .launch_tick_time = now;
            self.continue_launch_ticking()?;
        }
        Ok(())
    }

    fn continue_launch_ticking(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .launch_tick_time == 0 { return Ok(false); }
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
        root.remove_launch_tick_messages()?;
        // Original Handler.postDelayed(false) leaves the tick field committed
        // and continueLaunchTicking still returns true.
        self.schedule_activity_timeout(ActivityTimeoutKind::LaunchTick, 500, self.launch_tick_callback)?;
        Ok(true)
    }

    /// saveANRStateLocked reads the existing nullable stringName field directly;
    /// it must not invoke toString or initialize the lazy cache here.
    pub(in crate::window_manager) fn anr_dump_string_name(&self) -> Vec<u16> {
        let name = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .string_name.clone();
        name.as_deref().unwrap_or("null").to_utf16_vec()
    }

    /// Policy's original Object.hashCode reads this same Record's lazy slot.
    pub(in crate::window_manager) fn original_identity_hash_code_for_policy(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }

    /// Issues an owned resident loan of the actual ActivityRecord allocation.
    /// The sole class constructor allocates Self with Arc::new_cyclic; even the
    /// original remove(&ActivityRecord) caller therefore borrows that same Arc.
    /// No parent lookup, weak upgrade or diagnostic wrapper changes its identity.
    pub(in crate::window_manager) fn resident_reference_for_policy(&self)
        -> native_framework::native_application_abi::Reference {
        let data = self as *const Self;
        // SAFETY: Self has no by-value/public constructor and the caller's live
        // borrow covers this retain of its original Arc allocation.
        unsafe { Arc::increment_strong_count(data); }
        unsafe { native_framework::native_application_abi::Reference::from_class_parts(
            data.cast(), retain_policy_activity_record,
            release_policy_activity_record, POLICY_ACTIVITY_RECORD_REFERENCE_CLASS.identity()) }
    }

    /// Borrows the original class issuer and retains the same allocation.
    /// # Safety
    /// The resident reference must remain live through validation and retain.
    pub(in crate::window_manager) unsafe fn from_policy_resident_reference(
        reference: &native_framework::native_application_abi::Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(POLICY_ACTIVITY_RECORD_REFERENCE_CLASS.identity()) {
            return Err(record_boundary("ActivityRecord policy reference has another constructor issuer"));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }

    /// Original toString caches only its initial prefix; subsequent calls append
    /// the current Task/finishing/exiting suffix. No display/token snapshot replaces it.
    pub(in crate::window_manager) fn diagnostic_string(&self) -> Result<String, CallbackFailure> {
        let cached = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .string_name.clone();
        if let Some(prefix) = cached {
            let task = self.task_for_info().map_err(record_boundary)?;
            let (finishing, exiting) = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (state.finishing, state.is_exiting)
            };
            return Ok(format!("{prefix} t{}{}{}}}", task.map_or(-1, |task| task.task_id()),
                if finishing { " f}" } else { "" }, if exiting { " isExiting" } else { "" }));
        }
        let component = self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.component.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let uid = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid;
        let value = format!("ActivityRecord{{{:x} u{} {}", native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash) as u32,
            uid.div_euclid(100_000), component.flatten_to_short_string());
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .string_name = Some(value.clone());
        Ok(value)
    }

    /// Clears the same tick field before resolving the current root Task, including detachment.
    pub(in crate::window_manager) fn finish_launch_ticking_locked(&self) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_tick_time = 0;
        let task = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade);
        let Some(task) = task else { return Ok(()); };
        let root = task.root_task_for_launch_ticks().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        root.remove_launch_tick_messages()?;
        Ok(())
    }

    pub(in crate::window_manager) fn remove_launch_tick_runnable(&self,
        handler: &native_framework::native_handler_runtime::Handler) {
        handler.remove_callbacks(self.launch_tick_callback, None);
    }

    /// TaskFragment.addChild writes this only after WindowContainer.super.addChild has
    /// published the record and completed the parent/display/configuration callbacks.
    pub(in crate::window_manager) fn mark_in_history_after_attachment(&self) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.in_history { return Err("ActivityRecord is already in history".into()); }
        state.in_history = true;
        Ok(())
    }

    pub(in crate::window_manager) fn activity_type_for_task(&self) -> i32 {
        self.activity_type.load(Ordering::Acquire)
    }

    /// Record the same type in the request and its fast read. For the first
    /// child, Task's configuration change dispatches the pending request.
    pub(in crate::window_manager) fn set_activity_type_for_task(&self, activity_type: i32, first_child: bool)
        -> Result<(), CallbackFailure> {
        let current = if first_child {
            self.activity_type_for_task()
        } else {
            self.with_container_for_removal(|container| container.full_configuration().window.activity_type)?
        };
        if current == activity_type {
            self.activity_type.store(current, Ordering::Release);
            return Ok(());
        }
        if current != 0 {
            let message: Vec<u16> =
                format!("Can't change activity type once set from {current} to {activity_type}")
                    .encode_utf16().collect();
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        {
            let mut guard = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let container = &mut guard.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .container;
            container.requested_override_configuration_mut().window.activity_type = activity_type;
        }
        self.activity_type.store(activity_type, Ordering::Release);
        if !first_child {
            if let Some(parent) = self.parent_for_ordering() {
                self.on_configuration_changed(&parent.configuration_source_for_tree(ConfigurationMember::Full)?)?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn launch_mode_for_task(&self) -> Result<i32, CallbackFailure> {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|core| core.launch_mode)
            .ok_or_else(|| record_boundary("ActivityRecord launch mode not initialized"))
    }

    pub(in crate::window_manager) fn user_id_for_task(&self) -> i32 {
        self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid.div_euclid(100_000)
    }

    pub(in crate::window_manager) fn resize_mode_for_task(&self) -> i32 {
        self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_resize_mode
    }

    pub(in crate::window_manager) fn lock_task_launch_mode_for_task(&self) -> i32 {
        self.lock_task_launch_mode.load(Ordering::Acquire)
    }

    pub(in crate::window_manager) fn task_affinities_for_task(&self)
        -> Result<(Option<String>, Option<String>), String> {
        let task_affinity = self.launch_core.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|core| core.task_affinity.clone())
            .ok_or_else(|| "ActivityRecord canonical affinity is not initialized".to_owned())?;
        // Task.setIntent reads info.windowLayout at its own assignment point. This
        // shared mutable WindowLayout has no Record-local affinity mirror.
        let layout = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_window_layout.clone();
        Ok((task_affinity, layout.and_then(|layout| layout.affinity())))
    }

    pub(in crate::window_manager) fn launch_origin_for_task(&self)
        -> Result<(i32, Option<String>, Option<String>), String> {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|core| (core.launched_from_uid,
                core.launched_from_package.clone(), core.launched_from_feature.clone()))
            .ok_or_else(|| "ActivityRecord launch origin is not initialized".into())
    }

    pub(in crate::window_manager) fn is_persistable_for_task(&self) -> bool {
        const FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS: u32 = 0x0080_0000;
        let mode = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_persistable_mode;
        matches!(mode, 0 | 2)
            && self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .value.flags & FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS == 0
    }

    /// Original Task.saveActivityToXml uses the record's live persistableMode.
    pub(in crate::window_manager) fn is_root_only_persistable(&self) -> bool {
        self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_persistable_mode == 0
    }

    /// Write the original ActivityRecord body, including the Activity's own
    /// launch origin, description, Intent and nullable PersistableBundle.
    pub(in crate::window_manager) fn save_to_task_xml(&self,
        xml: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (uid, package, feature, resolved_type, component_specified) = {
            let core = self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let core = core.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (core.launched_from_uid, core.launched_from_package.clone(), core.launched_from_feature.clone(),
                core.resolved_type.clone(), core.component_specified)
        };
        xml.attribute_long("id", self.create_time.load(Ordering::Relaxed))?;
        xml.attribute_int("launched_from_uid", uid)?;
        for (name, value) in [
            ("launched_from_package", package),
            ("launched_from_feature", feature),
            ("resolved_type", resolved_type),
        ] {
            if let Some(value) = value { xml.attribute(name, &value)?; }
        }
        xml.attribute_boolean("component_specified", component_specified)?;
        xml.attribute_int("user_id", self.info_value().uid.div_euclid(100_000))?;
        let description = self.task_description.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(description) = description {
            description.save_to_xml(xml)?;
        }
        let intent = self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.clone();
        xml.start_tag("intent")?;
        native_framework::native_intent_sdk_owner::save_persisted_xml(&intent, xml)?;
        xml.end_tag("intent")?;
        if self.is_persistable_for_task() {
            if let Some(state) = self.persistent_state_for_launch() {
                xml.start_tag("persistable_bundle")?;
                state.save_to_xml(xml)?;
                xml.end_tag("persistable_bundle")?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn is_visible_requested(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_requested
    }

    pub(in crate::window_manager) fn is_visible(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible
    }

    pub(in crate::window_manager) fn launch_task_behind(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_task_behind
    }

    pub(in crate::window_manager) fn update_visibility_ignoring_keyguard(&self, behind_occluded_container: bool)
        -> Result<(), CallbackFailure> {
        let launched_behind = self.launch_task_behind();
        let visible = (!behind_occluded_container || launched_behind)
            && self.show_to_current_user()?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .visible_ignoring_keyguard = visible;
        Ok(())
    }

    pub(in crate::window_manager) fn occludes_parent_for_visibility(&self, including_finishing: bool)
        -> Result<bool, CallbackFailure> {
        if !including_finishing && self.is_finishing() { return Ok(false); }
        let occludes = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord constructor prefix not assigned"))?
            .window_style.occludes_parent;
        if occludes { return Ok(true); }
        // WindowContainer.showWallpaper first checks requested visibility and multi-window
        // mode, then visits the same WindowToken children. Before APP windows exist the
        // constructor's genuinely empty child list returns false, not a missing-owner default.
        if !self.is_visible_requested() { return Ok(false); }
        let (mode, children) = {
            let guard = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let token = guard.as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?;
            (token.container.full_configuration().window.windowing_mode,
                token.container.children().to_vec())
        };
        if mode != 0 && mode != 1 { return Ok(false); }
        for child in children.into_iter().rev() {
            if child.show_wallpaper().map_err(record_boundary)? { return Ok(true); }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn launched_from_package_for_policy(&self)
        -> Result<Option<String>, CallbackFailure> {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|core| core.launched_from_package.clone())
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ActivityRecord launch origin is not initialized")))
    }

    /// ConfigurationContainer.getName delegates to ActivityRecord.toString. The only reached
    /// policy consumer compares this with ActivityInfo.name; the `ActivityRecord{` prefix
    /// cannot equal a valid Java class name. This value stays owner-local and is not logged.
    pub(in crate::window_manager) fn name_for_notification_policy(&self) -> Result<String, CallbackFailure> {
        let component = self.activity_component_for_input_sink()?;
        let uid = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid;
        Ok(format!("ActivityRecord{{{:x} u{} {}", self as *const _ as usize,
            uid.div_euclid(100_000), component.flatten_to_short_string()))
    }

    /// WindowToken.commitVisibility updates actual visibility after the transition. Keeping
    /// this separate prevents TaskInfo.isVisible from echoing a requested-but-uncommitted value.
    #[allow(dead_code)] // Kept for the original transition/window visibility writer batch.
    pub(in crate::window_manager) fn record_committed_visibility(&self, visible: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible = visible;
    }

    /// ActivityRecord.canBeTopRunning: finishing is tested before the User LocalService read.
    pub(in crate::window_manager) fn can_be_top_running(&self) -> Result<bool, CallbackFailure> {
        if self.is_finishing() { return Ok(false); }
        self.show_to_current_user()
    }

    pub(in crate::window_manager) fn show_to_current_user(&self) -> Result<bool, CallbackFailure> {
        let show_for_all = self.show_for_all_users_for_task()?;
        if show_for_all { return Ok(true); }
        let service = self.color_controller.service.upgrade().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "ActivityRecord WMS owner was released")))?;
        let uid = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid;
        service.is_user_visible(uid.div_euclid(100_000))
    }

    pub(in crate::window_manager) fn show_for_all_users_for_task(&self) -> Result<bool, CallbackFailure> {
        Ok(self.prefix.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "ActivityRecord prefix is not initialized")))?
            .show_for_all_users)
    }

    pub(in crate::window_manager) fn is_activity_focusable(&self) -> Result<bool, CallbackFailure> {
        if !self.container_is_focusable()? { return Ok(false); }
        self.can_receive_keys_or_always_focusable_for_window()
    }

    fn can_receive_keys_or_always_focusable_for_window(&self) -> Result<bool, CallbackFailure> {
        // ActivityRecord.canReceiveKeys tests the Activity WindowConfiguration before
        // reading its task field. A pinned Activity does not dereference that Task.
        // FLAG_ALWAYS_FOCUSABLE is the outer alternative, not a Task default.
        let own_mode = self.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.full_configuration().window.windowing_mode;
        let can_receive_keys = if own_mode == 2 {
            false
        } else {
            match self.task_for_info().map_err(record_boundary)? {
                Some(task) => task.can_receive_keys().map_err(record_boundary)?,
                None => true,
            }
        };
        if can_receive_keys { return Ok(true); }
        Ok(self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags & 0x40000 != 0)
    }

    /// Original windowsAreFocusable differs from Activity.isFocusable: no superclass
    /// focusability read is inserted before canReceiveKeys/ALWAYS_FOCUSABLE/isAttached.
    pub(in crate::window_manager) fn windows_are_focusable_for_window(&self, from_user_touch: bool)
        -> Result<bool, CallbackFailure> {
        let target_sdk = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix is not initialized"))?
            .target_sdk;
        if !from_user_touch && target_sdk < 29 {
            let process = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app.clone();
            // Original ActivityRecord.getPid's null-app return is zero, not -1.
            let pid = process.as_ref().map_or(0, |process| process.pid());
            let top = self.service_for_finish()?.root_for_animator().map_err(record_boundary)?
                .top_focused_activity_for_process(pid);
            if top.as_ref().map_or(false,|top| !std::ptr::eq(top.as_ref(), self)) { return Ok(false); }
        }
        if !self.can_receive_keys_or_always_focusable_for_window()? { return Ok(false); }
        crate::window_manager::display_area::DisplayAreaObject::is_attached(self)
    }

    /// Original canShowWindows evaluates both drawn and animating before the
    /// final short-circuit, then visits actual windows only for an animation.
    pub(in crate::window_manager) fn can_show_windows(&self) -> Result<bool, CallbackFailure> {
        let controller = self.with_container_for_removal(|container|
            container.transition_controller())?;
        let drawn = if controller.is_shell_transitions_enabled() {
            self.with_container_for_removal(|container| container.sync_state())? != 1
        } else {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_drawn
        };
        let animating = if controller.is_shell_transitions_enabled() {
            controller.in_playing_transition(self)?
        } else {
            self.is_animating(2, 1)?
        };
        if !drawn { return Ok(false); }
        if !animating { return Ok(true); }
        let non_default_color = crate::window_manager::display_area::DisplayAreaObject::for_all_windows_top_to_bottom(
            self, &mut |window| Ok(window.color_mode() != 0))?;
        Ok(!non_default_color)
    }

    pub(in crate::window_manager) fn all_drawn_for_app_transition(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_drawn
    }
    /// Original firstWindowDrawn read by WindowState.hasAppShownWindows.
    pub(in crate::window_manager) fn first_window_drawn_for_starting_exit(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first_window_drawn
    }
    pub(in crate::window_manager) fn starting_displayed_for_app_transition(&self) -> bool {
        let starting = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        starting.map_or(false, |starting| starting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_displayed)
    }
    pub(in crate::window_manager) fn starting_moved_for_app_transition(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).starting_moved
    }
    pub(in crate::window_manager) fn clear_all_drawn(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.all_drawn = false;
        state.last_all_drawn = false;
    }

    pub(in crate::window_manager) fn is_freezing_screen_for_window(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freezing_screen
    }
    pub(in crate::window_manager) fn clear_starting_displayed_for_resize(&self) {
        let starting = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(starting) = starting {
            starting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_displayed = false;
        }
    }
    pub(in crate::window_manager) fn update_drawn_window_states(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<bool, CallbackFailure> {
        window.set_drawn_state_evaluated(true);
        {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.all_drawn && !state.freezing_screen { return Ok(false); }
        }
        let sequence = self.service_for_finish()?.transaction_sequence_for_window();
        let reset = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.last_transaction_sequence == sequence { false } else {
                state.last_transaction_sequence = sequence;
                state.num_drawn_windows = 0;
                true
            }
        };
        if reset {
            let interesting = i32::from(self.find_main_window(false)?.is_some());
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).num_interesting_windows = interesting;
        }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_drawn
            || !window.might_affect_all_drawn()? { return Ok(false); }
        let is_starting = self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false, |starting| std::ptr::eq(starting.as_ref(), window));
        if !is_starting {
            if !window.is_interesting_for_all_drawn()? { return Ok(false); }
            let is_main = self.find_main_window(false)?.as_ref()
                .map_or(false, |main| std::ptr::eq(main.window.as_ref(), window));
            if !is_main {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.num_interesting_windows = state.num_interesting_windows.wrapping_add(1);
            }
            if window.is_drawn() {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.num_drawn_windows = state.num_drawn_windows.wrapping_add(1);
                return Ok(true);
            }
        } else if let Some(starting) = self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            if window.is_drawn() {
                starting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_displayed = true;
            }
        }
        Ok(false)
    }
    fn all_drawn_states_considered(&self) -> Result<bool, CallbackFailure> {
        let count = self.with_container_for_removal(|container| container.children().len())?;
        for index in (0..count).rev() {
            let child = self.with_container_for_removal(|container| container.children().get(index).cloned())?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window = window.retained_window_reference();
            if window.might_affect_all_drawn()? && !window.drawn_state_evaluated() { return Ok(false); }
        }
        Ok(true)
    }
    pub(in crate::window_manager) fn update_all_drawn(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let interesting = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.all_drawn { return Ok(()); }
            state.num_interesting_windows
        };
        if interesting <= 0 || !self.all_drawn_states_considered()?
            || self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).num_drawn_windows < interesting
            || self.is_relaunching_for_window() { return Ok(()); }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_drawn = true;
        if let Some(display) = self.with_container_for_removal(|container| container.display_content())?
            .map_err(record_boundary)? { display.set_layout_needed_for_policy(); }
        self.service_for_finish()?.post_notify_activity_drawn(self.clone())
    }

    /// Actual Letterbox override. All immutable facts are borrowed before any
    /// same-display policy or logging callback; the field guard never crosses it.
    pub(in crate::window_manager) fn respects_orientation_request_for_display_area(&self) -> Result<bool, CallbackFailure> {
        let Some(fragment) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        if fragment.windowing_mode_for_launch()? != 1 { return Ok(false); }
        Ok(self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord prefix not assigned"))?
            .letterbox.respects_requested_orientation())
    }

    pub(in crate::window_manager) fn should_use_display_landscape_natural_orientation(&self)
        -> Result<bool, CallbackFailure> {
        let (enabled, property) = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord Letterbox not assigned"))?
            .letterbox.display_landscape_natural_orientation_facts();
        // Original helper evaluates the gating lambda before either captured override/property.
        let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.display_content().map_err(record_boundary)?;
        let Some(display) = display else { return Ok(false); };
        let Some(task) = self.task_for_info().map_err(record_boundary)? else { return Ok(false); };
        if !display.get_ignore_orientation_request()? { return Ok(false); }
        if !matches!(task.windowing_mode_for_launch()?, 0 | 1) { return Ok(false); }
        if display.natural_orientation_for_activity() != 2 { return Ok(false); }
        Ok(property != Some(false) && enabled)
    }

    /// WindowContainer.getOrientation() first virtually reads getOverrideOrientation,
    /// then passes that value as the candidate to the same ActivityRecord receiver.
    pub(in crate::window_manager) fn orientation_without_candidate(&self) -> Result<i32, CallbackFailure> {
        let candidate = self.override_orientation_for_parent()?;
        self.orientation_for_parent(candidate)
    }

    pub(in crate::window_manager) fn override_orientation_for_parent(&self) -> Result<i32, CallbackFailure> {
        let requested = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.override_orientation();
        let service = self.service_for_finish()?;
        let requested = service.map_orientation_request(requested);
        let overrides = self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord Letterbox not assigned"))?
            .letterbox.orientation_overrides();
        overrides.apply(requested, || {
            let display = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
                .container.display_content().map_err(record_boundary)?;
            display.map(|display| display.camera_orientation_override_eligible(self)).transpose()
        }, |_, _| {
            // A positive override must print the original ActivityRecord.toString;
            // the private comparison-only name is deliberately not used as a log.
            Err(record_boundary("Letterbox orientation override original warning/Record string is not paired"))
        })
    }

    pub(in crate::window_manager) fn windowing_mode_for_visibility(&self) -> Result<i32, String> {
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.container.full_configuration().window.windowing_mode)
            .ok_or_else(|| "ActivityRecord WindowToken not assigned".to_owned())
    }

    fn container_is_focusable(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            if !parent.is_focusable()? { return Ok(false); }
        }
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.container.local_is_focusable())
            .ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))
    }

    /// Root.AttachApplicationHelper's exact app/UID/name suffix after its original
    /// finishing, user and visibility guards. In particular finishing is not tested
    /// again after the potentially reentrant showToCurrentUser call.
    pub(in crate::window_manager) fn matches_unattached_process(
        &self, process: &Arc<ActivityTaskWindowProcessController>,
    ) -> Result<bool, CallbackFailure> {
        let unattached = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).app.is_none();
        if !unattached { return Ok(false); }
        let uid = self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid;
        if uid != process.uid() { return Ok(false); }
        // Root compares r.processName, which the constructor has already resolved
        // using FLAG_MULTIPROCESS and its real caller WPC. PM's parsed processName
        // is not the same field and cannot override that constructor decision.
        Ok(self.process_name_for_launch()? == process.process_name())
    }

    pub(in crate::window_manager) fn process_name_for_launch(&self) -> Result<String, CallbackFailure> {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.process_name.clone())
            .ok_or_else(|| record_boundary("ActivityRecord launch constructor is incomplete"))
    }

    pub(in crate::window_manager) fn launched_from_pid_uid_for_launch(&self) -> Result<(i32, i32), CallbackFailure> {
        self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| (state.launched_from_pid, state.launched_from_uid))
            .ok_or_else(|| record_boundary("ActivityRecord launch constructor is incomplete"))
    }

    /// FinishDisabledPackageActivitiesHelper.test for `doit=false` and a null
    /// class filter. Only the selected ActivityInfo and same WPC determine this
    /// result; `onlyRemoveNoProcess` is not tested until the `doit` mutation pass.
    pub(in crate::window_manager) fn matches_force_stop_query(&self, package_name: Option<&str>,
        even_persistent: bool, user_id: i32) -> bool {
        let info = self.info_value();
        let activity_user = info.uid.div_euclid(100_000);
        if user_id != -1 && activity_user != user_id { return false; }
        let same_component = match package_name {
            Some(package_name) => info.package_name == package_name,
            None => activity_user == user_id,
        };
        if !same_component { return false; }
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.finishing { return false; }
        let app = state.app.as_ref().cloned();
        drop(state);
        app.as_ref().map_or(true, |app| even_persistent || !app.is_persistent())
    }

    /// Original helper's mutation predicate, including same-last-Task selection
    /// and already-finishing records. The null class filter is the ATMI input.
    pub(in crate::window_manager) fn matches_force_stop_selection(&self, package_name: Option<&str>,
        even_persistent: bool, user_id: i32, last_task: Option<&Arc<Task>>)
        -> Result<bool, CallbackFailure> {
        let info = self.info_value();
        let activity_user = info.uid.div_euclid(100_000);
        let same_component = match package_name {
            Some(package) => info.package_name == package,
            None => activity_user == user_id,
        };
        let no_process = self.process_for_launch_power().is_none();
        if user_id != -1 && activity_user != user_id { return Ok(false); }
        if !same_component {
            let task = self.task_for_info().map_err(record_boundary)?;
            let same_task = match (task.as_ref(), last_task) {
                (None, None) => true,
                (Some(task), Some(last)) => Arc::ptr_eq(task, last),
                _ => false,
            };
            if !same_task { return Ok(false); }
        }
        if no_process || even_persistent { return Ok(true); }
        Ok(!self.process_for_launch_power()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_persistent())
    }

    /// ATMI's onlyRemoveNoProcess action; the caller re-read app before entering.
    pub(in crate::window_manager) fn force_stop_remove_no_process(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        self.cleanup_before_destroy_for_finish(false, false)?;
        self.remove_from_history_for_start("force-stop")
    }
}

fn java_max_float(left: f32, right: f32) -> f32 {
    if left.is_nan() || right.is_nan() { return f32::NAN; }
    if left == 0.0 && right == 0.0 && left.is_sign_negative() { return right; }
    if left >= right { left } else { right }
}

impl crate::window_manager::display_area::MagnificationContainer for ActivityRecord {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control()
    }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>), CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.magnification_state())
    }
    fn replace_magnification_spec(&self,
        specification: Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>)
        -> Result<Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.replace_magnification_spec(specification))
    }
}

impl DisplayAreaObject for ActivityRecord {
    fn app_transition_visible(&self) -> Result<bool, CallbackFailure> { Ok(self.is_visible()) }
    fn can_create_app_transition_target(&self) -> bool { true }
    fn app_animation_transit(&self) -> Result<(i32, i32), CallbackFailure> {
        self.with_container_for_removal(|state| state.app_animation_transit())
    }
    fn app_transition_animation(&self)
        -> Result<Option<Arc<dyn crate::window_manager::display_area::SurfaceAnimationAdapter>>, CallbackFailure> {
        self.with_container_for_removal(|state| state.animation_for_finished_log())
    }
    fn app_transition_has_source(&self, activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        self.with_container_for_removal(|state| {
            let mut index = 0;
            while let Some(source) = state.animation_source_at(index) {
                if std::ptr::eq(Arc::as_ptr(&source).cast::<()>(), activity as *const _ as *const ()) {
                    return true;
                }
                index += 1;
            }
            false
        })
    }
    fn unfreeze_for_child_visibility(&self) -> Result<(), CallbackFailure> {
        let reference = self.with_container_for_removal(|container| container.sync_transaction_reference())?;
        let mut transaction = PendingTransactionLease::new(reference.owner()?).map_err(record_boundary)?;
        self.unfreeze_container_for_removal(transaction.transaction())
    }
    fn on_animation_finished(&self, kind: i32,
        animation: Option<&dyn crate::window_manager::display_area::SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        self.on_record_animation_finished(kind, animation)
    }
    fn handles_orientation_change(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        if self.should_ignore_orientation_requests()? { return Ok(false); }
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.handles_orientation_change(orientation))
    }
    fn local_insets_sources(&self) -> Result<Option<crate::window_manager::display_area::LocalInsetsSources>, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.local_insets_sources())
    }
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        if self.should_ignore_orientation_requests()? { return Ok(-2); }
        if candidate == 3 { return self.override_orientation_for_parent(); }
        let display = self.display_for_record()?;
        if !display.is_closing_activity(self)?
            && (self.is_visible_requested() || display.is_opening_activity(self)?) {
            return self.override_orientation_for_parent();
        }
        Ok(-2)
    }

    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure> {
        Ok(self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord window style not assigned"))?
            .window_style.style_fills_parent)
    }

    fn last_orientation_source(self: Arc<Self>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let source = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.orientation_source();
        crate::window_manager::display_area::deepest_orientation_source(self, source)
    }

    fn tree_weight(&self) -> Result<i32, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.tree_weight())
    }
    fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.adjust_tree_weight(delta);
        Ok(())
    }
    fn layer_state(&self) -> Result<crate::window_manager::display_area::ContainerLayerState, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.layer_state())
    }
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.commit_layer(layer))
    }
    fn check_app_windows_ready_to_show(&self) -> Result<(), CallbackFailure> {
        let drawn = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.all_drawn == state.last_all_drawn { return Ok(()); }
            state.last_all_drawn = state.all_drawn;
            state.all_drawn
        };
        if !drawn { return Ok(()); }
        let show_all = || -> Result<(), CallbackFailure> {
            self.for_all_windows_bottom_to_top(&mut |window| {
                window.retained_window_reference().perform_show_locked()?;
                Ok(false)
            })?;
            Ok(())
        };
        if self.is_freezing_screen_for_window() {
            show_all()?;
            self.stop_freezing_screen_for_removal(false, true)?;
            self.display_for_record()?.add_pending_layout_changes(4);
        } else {
            self.display_for_record()?.add_pending_layout_changes(8);
            if !self.display_for_record()?.is_opening_activity(self)? && self.can_show_windows()? {
                show_all()?;
            }
        }
        Ok(())
    }

    fn prepare_surfaces(&self) -> Result<(), CallbackFailure> {
        let show = self.is_visible() || self.is_animating(2, 1 | 8)?;
        if let Some(surface) = self.surface_control() {
            if show != self.last_surface_showing.load(Ordering::Relaxed) {
                let sync_owner = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
                    .container.sync_transaction_reference();
                let sync_owner = sync_owner.owner()?;
                let mut transaction = PendingTransactionLease::new(sync_owner).map_err(record_boundary)?;
                if show { transaction.transaction().show(&surface)?; }
                else { transaction.transaction().hide(&surface)?; }
            }
            let sync_state = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
                .container.sync_state();
            if show && sync_state == 0 {
                let sink = self.input_sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut transaction = PendingTransactionLease::new(self.pending_transaction()?).map_err(record_boundary)?;
                sink.apply_changes_to_surface_if_changed(transaction.transaction())?;
            }
        }
        let thumbnail = self.thumbnail.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(thumbnail) = thumbnail {
            let mut transaction = PendingTransactionLease::new(self.pending_transaction()?).map_err(record_boundary)?;
            thumbnail.set_showing(transaction.transaction(), show)?;
        }
        self.last_surface_showing.store(show, Ordering::Relaxed);
        let children = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.prepare_surface_children();
        for child in children { child.prepare_surfaces()?; }
        Ok(())
    }
    fn is_self_animating(&self, flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        let (animating, display) = {
            let token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let token = token.as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?;
            (token.container.is_surface_animating(types), token.container.display_content().map_err(record_boundary)?)
        };
        if animating { return Ok(true); }
        if flags & 1 != 0 {
            if let Some(display) = display { return display.activity_waiting_for_transition_start(self); }
        }
        Ok(false)
    }
    // Original override: the removal onRemovedFromDisplay deferred (mIsExiting) completes
    // once the animator walk reaches this record, then its own children are visited.
    fn handle_complete_deferred_removal(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_exiting {
            self.remove_if_possible_for_display()?;
        }
        crate::window_manager::display_area::complete_children_deferred_removal(&|index| self.animation_child_at(index))
    }
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.children().to_vec())
    }
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure> {
        Ok(crate::window_manager::display_area::child_at(self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))?
            .container.children(), index))
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        let children = self.window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.container.children().to_vec())
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "ActivityRecord WindowToken not assigned"))?;
        crate::window_manager::display_area::visit_windows_top_to_bottom(children, callback)
    }
    fn parent_for_ordering(&self) -> Option<AreaParent> {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn window_configuration_for_ordering(&self)
        -> Result<native_framework::WindowConfiguration, CallbackFailure> {
        self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|token| token.container.full_configuration().window)
            .ok_or_else(|| record_boundary("ActivityRecord WindowToken not assigned"))
    }
    fn is_attached(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map_or(Ok(false), |parent| parent.is_attached())
    }
    fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        self.is_activity_focusable()
    }
    fn visible_requested(&self) -> Result<bool, String> { Ok(self.is_visible_requested()) }
    fn as_activity_record(self: Arc<Self>) -> Option<Arc<ActivityRecord>> { Some(self) }

    fn area_name(&self) -> Vec<u16> {
        let info = self.info_value();
        format!("ActivityRecord{{{}/{}}}", info.package_name, info.class_name).to_utf16_vec()
    }

    fn area_type(&self) -> Result<DisplayAreaType, CallbackFailure> {
        // Type.typeOf excludes ActivityRecord even though it is a WindowToken.
        Err(crate::window_manager::display_area::unknown_display_area_container(
            &self.diagnostic_string()?.to_utf16_vec()))
    }

    fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
    }

    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let reference = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .container.pending_transaction_reference();
        reference.owner()
    }

    fn set_surface_control(&self, surface: Arc<SurfaceControl>) {
        *self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(surface);
    }

    fn has_parent(&self) -> bool {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    fn set_parent(&self, parent: AreaParent) -> Result<(), CallbackFailure> {
        *self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parent);
        Ok(())
    }

    fn on_display_changed(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        let same = self.color_controller.record.upgrade()
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("ActivityRecord released"))?;
        display.reparent_activity_window_token(same)?;
        let pending = {
            let mut guard = self.window_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let token = guard.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "ActivityRecord WindowToken superclass is not assigned"))?;
            token.container.set_display_content(display);
            token.container.pending_transaction()
        };
        display.merge_local_pending_transaction(pending)?;
        Ok(())
    }

    fn update_organizers(&self) -> Result<(), CallbackFailure> { Ok(()) }

    fn on_merged_configuration_for_parent(&self) -> Result<(), CallbackFailure> {
        self.merge_override_configuration()
    }
    fn on_configuration_changed(&self, parent_full: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        let full = ConfigurationMemberFields::new(self, ConfigurationMember::Full);
        let controller = self.with_container_for_removal(|container| container.transition_controller())?;
        if controller.is_shell_transitions_enabled() && self.is_visible() && self.is_visible_requested() {
            let requested = self.with_container_for_removal(|container|
                container.requested_override_configuration().window.windowing_mode)?;
            let projected = if requested == 0 {
                configuration_phase::read_configuration(parent_full, |fields| fields.window.windowing_mode)?
            } else {
                self.with_container_for_removal(|container|
                    container.requested_override_configuration().window.windowing_mode)?
            };
            if configuration_phase::read_configuration(&full, |fields| fields.window.windowing_mode)? != projected {
                let activity = self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                controller.collect_transition_participant(activity, false)?;
            }
        }
        if self.compat_display_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(record_boundary("ActivityRecord size-compat orientation override dispatch is not paired"));
        }
        let was_pinned = configuration_phase::read_configuration(&full, |fields| fields.window.windowing_mode)? == 2;
        let display = self.display_for_record_nullable()?;
        let activity_type = configuration_phase::read_configuration(&full, |fields| fields.window.activity_type)?;
        if was_pinned && self.process_for_launch_power().is_some() && display.is_some() {
            return Err(record_boundary("ActivityRecord pinned process configuration pause/resume is not paired"));
        }
        // Same ConfigurationContainer phases: save old resolved, invoke AR's
        // virtual resolver (including metrics), then mutate the original full
        // ConfigurationReference. No extra storage guard crosses an owner call.
        configuration_phase::save_previous_resolution(self)?;
        self.resolve_override_configuration(parent_full)?;
        configuration_phase::commit_resolved_parent(self, parent_full)?;
        self.merge_override_configuration()?;
        let changed = configuration_phase::resolved_override_changed(self)?;
        if changed {
            let count = self.with_container_for_removal(|container| container.change_listener_count())?;
            for index in (0..count).rev() {
                let listener = self.with_container_for_removal(|container| container.change_listener_at(index))?
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let resolved = ConfigurationMemberFields::new(self, ConfigurationMember::Resolved);
                listener.on_requested_override_configuration_changed(&resolved)?;
            }
        }
        let count = self.with_container_for_removal(|container| container.change_listener_count())?;
        for index in (0..count).rev() {
            let listener = self.with_container_for_removal(|container| container.change_listener_at(index))?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let merged = ConfigurationMemberFields::new(self, ConfigurationMember::Merged);
            listener.on_merged_override_configuration_changed(&merged)?;
        }
        let count = self.with_container_for_removal(|container| container.children().len())?;
        for index in (0..count).rev() {
            let child = self.with_container_for_removal(|container| container.children().get(index).cloned())?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let full = ConfigurationMemberFields::new(self, ConfigurationMember::Full);
            child.on_configuration_changed(&full)?;
        }
        if self.surface_control().is_some() {
            let task = self.task_for_info().map_err(record_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let current_display = self.display_for_record()?;
            self.update_surface_position_for_launch(&task, &current_display)?;
        }
        self.with_container_for_removal(|container| container.animation_service())?
            .map_err(record_boundary)?.schedule_animation_locked()?;
        // WindowContainer's original virtual getConfiguration overlay suffix
        // precedes ActivityRecord's own post-super checks.
        if let Some(overlay) = self.with_container_for_removal(|container| container.configuration_overlay())? {
            overlay.dispatch_configuration_changed(&full)?;
        }
        if activity_type != 0 && activity_type != configuration_phase::read_configuration(&full, |fields| fields.window.activity_type)? {
            return Err(record_boundary("ActivityRecord changed activity-type diagnostic is not paired"));
        }
        let seq_changed = self.with_container_for_removal(|container|
            container.merged_override_configuration().seq != container.resolved_override_configuration().seq)?;
        if seq_changed { self.merge_override_configuration()?; }
        if !was_pinned && configuration_phase::read_configuration(&full, |fields| fields.window.windowing_mode)? == 2
            && self.task_for_info().map_err(record_boundary)?.is_some() {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .wait_for_entering_pinned_mode = false;
            return Err(record_boundary("TaskSupervisor configuration PiP update is not paired"));
        }
        let Some(display) = display else { return Ok(()); };
        if self.is_visible_requested() {
            let record = self.color_controller.record.upgrade()
                .ok_or_else(|| record_boundary("ActivityRecord released during configuration"))?;
            display.handle_activity_size_compat_mode_if_needed(&record)?;
        }
        Ok(())
    }

    fn matches_force_stop_activity(&self, package_name: Option<&str>,
        even_persistent: bool, user_id: i32) -> Result<bool, String> {
        Ok(self.matches_force_stop_query(package_name, even_persistent, user_id))
    }
}

#[cfg(target_os = "android")]
impl ActivityTaskConfigurationActivity for ActivityRecord {
    fn configuration_record_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> { self }
    fn ensure_configuration_for_launch(&self, changes: u32, preserve_window: bool)
        -> Result<bool, CallbackFailure> {
        self.ensure_activity_configuration_for_visibility(changes as i32, preserve_window, false)
    }

}

#[cfg(target_os="android")]
impl ActivityRecord {
    /// Original waiting-history selection; a stopped Activity blames the same
    /// focused Task's resumed/pausing Record, without a PID or package lookup.
    fn waiting_history_record_for_input(self:&Arc<Self>)->Result<Arc<Self>,CallbackFailure>{
        if self.is_app_stopped_for_window() {
            let root=self.service_for_finish()?.root_for_animator().map_err(record_boundary)?;
            if let Some(task)=root.top_focused_root_task_for_launch()? {
                let mut record=task.top_resumed_activity()?;
                if record.is_none(){record=task.top_pausing_activity()?;}
                if let Some(record)=record{return Ok(record);}
            }
        }
        Ok(self.clone())
    }
    pub(in crate::window_manager) fn input_dispatching_timed_out(self:&Arc<Self>,timeout:Arc<native_framework::native_timeout_record::TimeoutRecord>,
        window_pid:i32)->Result<bool,CallbackFailure>{
        native_framework::native_trace_client::trace_begin(1<<6,Some("ActivityRecord#inputDispatchingTimedOut()"));
        
        let result=(||{
            let service=self.service_for_finish()?;
            let atms=service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
            timeout.latency().waiting_on_global_lock_started();
            let (activity,app,blame)=service.global_lock_for_animator()?.with_lock(||{
                timeout.latency().waiting_on_global_lock_ended();
                let activity=self.waiting_history_record_for_input()?;
                let app=self.process_for_launch_power();
                let blame=if self.process_for_launch_power().is_some(){
                    self.process_for_launch_power().ok_or_else(native_throwable_sdk::null_pointer_failure)?.pid()==window_pid
                        ||window_pid == -1
                }else{false};
                Ok::<_,CallbackFailure>((activity,app,blame))
            })?;
            let am=atms.activity_manager_internal_for_input()?;
            if blame{
                let app=app.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let owner=app.owner();
                let activity_name=activity.short_component_for_pause()?;
                let application_info=activity.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .application_info.clone();
                let parent=self.short_component_for_pause()?;
                let parent_process=self.process_for_launch_power().map(|process|process as Arc<dyn std::any::Any+Send+Sync>);
                let metadata=native_framework::native_activity_manager_internal_client::InputDispatchingAnrMetadata{
                    activity_short_component_name:Some(activity_name),application_info:Some(application_info),
                    parent_short_component_name:Some(parent),parent_process};
                am.input_dispatching_timed_out_process(Some(owner.as_any()),metadata,false,timeout)
            }else{
                am.input_dispatching_timed_out_pid(window_pid,false,timeout).map(|timeout|timeout<=0)
            }
        })();
        native_framework::native_trace_client::trace_end(1<<6);
        result
    }
    pub(in crate::window_manager) fn pid_for_input_anr(&self)->i32{
        self.process_for_launch_power().map_or(0,|app|app.pid())
    }
}

impl ActivityRecord {
    /// Original selected ActivityRecord.dump, called under the existing Global monitor.
    /// Private field loans finish before formatting, output, or any original owner call.
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)
        ->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line,line_str,line_prefix_str};
        macro_rules! state {($field:ident)=>{{let value={let fields=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.$field};value}};}
        macro_rules! state_clone {($field:ident)=>{{let value={let fields=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.$field.clone()};value}};}
        macro_rules! core {($field:ident)=>{{let value={let fields=self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.$field)};value.ok_or_else(native_throwable_sdk::null_pointer_failure)?}};}
        macro_rules! core_clone {($field:ident)=>{{let value={let fields=self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.$field.clone())};value.ok_or_else(native_throwable_sdk::null_pointer_failure)?}};}
        macro_rules! info {($field:ident)=>{{let value={let fields=self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.$field};value}};}
        macro_rules! info_clone {($field:ident)=>{{let value={let fields=self.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.$field.clone()};value}};}
        macro_rules! first {($label:expr)=>{{print(writer,prefix)?;print_str(writer,$label)?;}};}
        macro_rules! scalar {($value:expr)=>{print_str(writer,&($value).to_string())?};}
        let now=native_framework::native_handler_runtime::uptime_millis() as i64;
        first!("packageName=");print_str(writer,&info_clone!(package_name))?;print_str(writer," processName=")?;line_str(writer,&core_clone!(process_name))?;
        first!("launchedFromUid=");scalar!(core!(launched_from_uid));print_str(writer," launchedFromPackage=")?;
        print_str(writer,core_clone!(launched_from_package).as_deref().unwrap_or("null"))?;print_str(writer," launchedFromFeature=")?;
        print_str(writer,core_clone!(launched_from_feature).as_deref().unwrap_or("null"))?;print_str(writer," userId=")?;line_str(writer,&self.user_id_for_task().to_string())?;
        first!("app=");let app=state_clone!(app);match app{Some(app)=>line(writer,&app.object_to_string_for_anr())?,None=>line_str(writer,"null")?,}
        print(writer,prefix)?;let intent=self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).to_insecure_string_original();line_str(writer,&intent)?;
        first!("rootOfTask=");let is_root={let task=self.task_for_info().map_err(record_boundary)?;
            let root=match task.as_ref(){Some(task)=>task.root_activity_for_launch()?,None=>None};
            root.as_ref().map_or(false,|root|std::ptr::eq(Arc::as_ptr(root),self))};scalar!(is_root);
        print_str(writer," task=")?;match self.task_for_info().map_err(record_boundary)?{
            Some(task)=>line(writer,&task.original_object_to_string()?)?,None=>line_str(writer,"null")?,}
        first!("taskAffinity=");line_str(writer,core_clone!(task_affinity).as_deref().unwrap_or("null"))?;
        first!("mActivityComponent=");line_str(writer,&self.activity_component_for_input_sink()?.flatten_to_short_string())?;
        // The SAME Package-issued ApplicationInfo Arc, not Process app.info or a new query.
        let application=info_clone!(application_info).downcast::<native_framework::native_application_info_client::ApplicationInfo>()
            .map_err(|_original|native_throwable_sdk::class_cast_message(None))?;
        let resources=application.generated_fields().and_then(|fields|fields.resources.as_ref())
            .ok_or_else(||record_boundary("ActivityRecord same ApplicationInfo path/screen projection is not paired"))?;
        first!("baseDir=");line_str(writer,&resources.baseResourcePath)?;
        // Actual PackageImpl2609/2610 assigns both original base fields from the
        // same mBaseApkPath. No selected post-generation writer separates them.
        first!("dataDir=");line_str(writer,resources.dataDir.as_deref().unwrap_or("null"))?;
        // PackageImpl2613 explicitly maps length zero to null, not an allocated-empty array.
        if !resources.splitResourcePaths.is_empty(){first!("splitDir=");line_str(writer,&format!("[{}]",resources.splitResourcePaths.join(", ")))?;}
        first!("stateNotNeeded=");scalar!(core!(state_not_needed));print_str(writer," componentSpecified=")?;scalar!(core!(component_specified));
        print_str(writer," mActivityType=")?;line_str(writer,&native_framework::WindowConfiguration::activity_type_to_string(self.activity_type_for_task()))?;
        if core!(root_voice_interaction){first!("rootVoiceInteraction=");line_str(writer,&core!(root_voice_interaction).to_string())?;}
        first!("compat=");let atm=self.service_for_finish()?.activity_task_manager_for_display_window_settings().map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let compat=atm.compatibility_info_for_package(&info_clone!(package_name),application.uid(),
            native_framework::native_default_compatibility_info_client::ApplicationScreenInfo{
                target_sdk_version:resources.targetSdkVersion,flags:application.flags() as u32,
                requires_smallest_width_dp:resources.requiresSmallestWidthDp,compatible_width_limit_dp:resources.compatibleWidthLimitDp,
                largest_width_limit_dp:resources.largestWidthLimitDp})?;
        print_str(writer,&compat.to_string_original())?;print_str(writer," labelRes=0x")?;print_str(writer,&format!("{:x}",core!(label_resource_id)))?;
        print_str(writer," icon=0x")?;print_str(writer,&format!("{:x}",core!(icon_resource_id)))?;print_str(writer," theme=0x")?;line_str(writer,&format!("{:x}",core!(theme_resource_id)))?;
        line_prefix_str(writer,prefix,"mLastReportedConfigurations:")?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);
        let global={let fields=self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.last_reported_configuration.global_reference())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut text=inner.clone();text.extend("mGlobalConfig=".encode_utf16());text.extend(global.diagnostic_text()?);line(writer,&text)?;
        let override_config={let fields=self.launch_core.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.last_reported_configuration.override_reference())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut text=inner;text.extend("mOverrideConfig=".encode_utf16());text.extend(override_config.diagnostic_text()?);line(writer,&text)?;
        let configuration={let token=self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            token.as_ref().map(|token|token.container.full_configuration_reference())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut text="CurrentConfiguration=".to_utf16_vec();text.extend(configuration.diagnostic_text()?);
        crate::window_manager::wms_instance::anr_diagnostics::line_prefix(writer,prefix,&text)?;
        let requested=crate::window_manager::window_token::activity_configuration_fields_for_anr(self,crate::window_manager::window_token::AnrConfigurationField::Requested);
        if !native_framework::native_configuration::equals_fields_original(&requested,&native_framework::native_configuration::ConfigurationReference::empty())?{
            let mut text="RequestedOverrideConfiguration=".to_utf16_vec();
            text.extend(native_framework::native_configuration::diagnostic_text_from_fields(&requested)?);
            crate::window_manager::wms_instance::anr_diagnostics::line_prefix(writer,prefix,&text)?;
        }
        let resolved=crate::window_manager::window_token::activity_configuration_fields_for_anr(self,crate::window_manager::window_token::AnrConfigurationField::Resolved);
        if !native_framework::native_configuration::equals_fields_original(&resolved,&requested)?{
            let mut text="ResolvedOverrideConfiguration=".to_utf16_vec();
            text.extend(native_framework::native_configuration::diagnostic_text_from_fields(&resolved)?);
            crate::window_manager::wms_instance::anr_diagnostics::line_prefix(writer,prefix,&text)?;
        }
        if !self.match_parent_bounds()?{line_prefix_str(writer,prefix,&format!("bounds={}",self.bounds_for_window()?.to_string_native()))?;}
        let has_result_to=self.result_to.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if has_result_to||core_clone!(result_who).is_some(){
            first!("resultTo=");let result=self.result_to.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match result{Some(result)=>print_str(writer,&result.diagnostic_string()?)?,None=>print_str(writer,"null")?,}
            print_str(writer," resultWho=")?;match core_clone!(result_who){Some(who)=>print(writer,&who)?,None=>print_str(writer,"null")?,}
            print_str(writer," resultCode=")?;line_str(writer,&core!(request_code).to_string())?;
        }
        self.dump_anr_task_description(writer,prefix)?;
        let results=self.results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(results)=results{first!("results=");
            let mut text=vec![91];for (index,result) in results.iter().enumerate(){if index!=0{text.extend([44,32]);}
                if result.is_some(){return Err(record_boundary("ResultInfo original default Object diagnostic is not paired"));}text.extend("null".encode_utf16());}
            text.push(93);line(writer,&text)?;
        }
        let pending=self.pending_results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map(Vec::len);
        if let Some(count)=pending.filter(|n|*n>0){line_prefix_str(writer,prefix,"Pending Results:")?;
            for index in 0..count{first!("  - ");
                let pending={let fields=self.pending_results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.as_ref().expect("same Global pending result set")[index].as_ref().and_then(Weak::upgrade)};
                if pending.is_some(){return Err(record_boundary("ActivityRecord actual PendingIntentRecord diagnostic is not paired"));}
                line_str(writer,"null")?;
            }
        }
        let count=self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map_or(0,Vec::len);
        if count>0{line_prefix_str(writer,prefix,"Pending New Intents:")?;
            let mut index=0;
            while index<self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map_or(0,Vec::len){
                first!("  - ");let intent=self.new_intents.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().expect("same Global pending Intent list")[index].clone();
                match intent{Some(intent)=>{let text=intent.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_short_string_original();line_str(writer,&text)?;},None=>line_str(writer,"null")?,}
                index+=1;
            }
        }
        let options=self.pending_options.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(options)=options{first!("pendingOptions=");line(writer,&options.to_string_original()?)?;}
        let adapter = self.pending_remote_animation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(adapter) = adapter {
            first!("pendingRemoteAnimationCallingPid=");
            let (pid, uid) = adapter.calling_pid_uid();
            scalar!(pid);
            print_str(writer, " pendingRemoteAnimationCallingUid=")?;
            scalar!(uid);
            line(writer, &[])?;
        }
        if state_clone!(app_time_tracker).is_some(){return Err(record_boundary("ActivityRecord actual AppTimeTracker.dumpWithHeader is not paired"));}
        let uri=self.uri_permissions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();if let Some(uri)=uri{uri.dump_anr(writer,prefix)?;}
        first!("launchFailed=");scalar!(state!(launch_failed));print_str(writer," launchCount=")?;scalar!(state!(launch_count));
        print_str(writer," lastLaunchTime=")?;Self::anr_relative_time(writer,self.last_launch_time.load(Ordering::SeqCst),now)?;line(writer,&[])?;
        let cookie=self.launch_cookie.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(cookie)=cookie{first!("launchCookie=");line(writer,&Self::anr_binder_text(&cookie)?)?;}
        let task=self.launch_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(task)=task{first!("mLaunchRootTask=");line(writer,&Self::anr_binder_text(&task)?)?;}
        first!("mHaveState=");scalar!(self.have_state.load(Ordering::SeqCst));print_str(writer," mIcicle=")?;
        if let Some(state)=self.saved_state_for_launch(){
            line(writer,&state.diagnostic_string_utf16()?)?;
        }else{line_str(writer,"null")?;}
        first!("state=");print_str(writer,self.lifecycle_name_for_stop())?;print_str(writer," delayedResume=")?;scalar!(state!(delayed_resume));
        print_str(writer," finishing=")?;line_str(writer,&state!(finishing).to_string())?;
        first!("keysPaused=");scalar!(state!(keys_paused));print_str(writer," inHistory=")?;scalar!(state!(in_history));print_str(writer," idle=")?;line_str(writer,&state!(idle).to_string())?;
        first!("occludesParent=");scalar!(self.occludes_parent_for_visibility(true)?);print_str(writer," noDisplay=")?;
        let no_display={let fields=self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.window_style.no_display)}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        scalar!(no_display);print_str(writer," immersive=")?;scalar!(core!(immersive));print_str(writer," launchMode=")?;line_str(writer,&core!(launch_mode).to_string())?;
        first!("frozenBeforeDestroy=");scalar!(state!(frozen_before_destroy));print_str(writer," forceNewConfig=")?;line_str(writer,&state!(force_new_config).to_string())?;
        first!("mActivityType=");line_str(writer,&native_framework::WindowConfiguration::activity_type_to_string(self.activity_type_for_task()))?;
        first!("mImeInsetsFrozenUntilStartInput=");line_str(writer,&state!(ime_insets_frozen_until_start_input).to_string())?;
        let vr=self.requested_vr_component.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();if let Some(vr)=vr{first!("requestedVrComponent=");line_str(writer,&vr.to_string())?;}
        // The real superclass field access borrows this original Record directly;
        // no Weak upgrade/map/generation becomes an extra liveness gate.
        crate::window_manager::window_token::dump_activity_token_anr(self,writer,prefix,dump_all)?;
        if state!(voice_interaction){line_prefix_str(writer,prefix,"mVoiceInteraction=true")?;}
        first!("mOccludesParent=");let occludes={let fields=self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.window_style.occludes_parent)}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;line_str(writer,&occludes.to_string())?;
        first!("overrideOrientation=");line_str(writer,&native_framework::native_activity_info_config::screen_orientation_to_string(self.override_orientation_for_parent()?))?;
        first!("requestedOrientation=");let orientation={let token=self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            token.as_ref().map(|token|token.container.override_orientation())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        line_str(writer,&native_framework::native_activity_info_config::screen_orientation_to_string(orientation))?;
        let text=format!("mVisibleRequested={} mVisible={} mClientVisible={}{} reportedDrawn={} reportedVisible={}",state!(visible_requested),state!(visible),self.is_client_visible()?,
            if state!(defer_hiding_client){format!(" mDeferHidingClient={}",state!(defer_hiding_client))}else{String::new()},state!(reported_drawn),state!(reported_visible));
        line_prefix_str(writer,prefix,&text)?;
        let paused=self.token_paused_for_input()?;if paused{first!("paused=");line_str(writer,&self.token_paused_for_input()?.to_string())?;}
        if state!(app_stopped){first!("mAppStopped=");line_str(writer,&state!(app_stopped).to_string())?;}
        if state!(num_interesting_windows)!=0||state!(num_drawn_windows)!=0||state!(all_drawn)||state!(last_all_drawn){
            first!("mNumInterestingWindows=");scalar!(state!(num_interesting_windows));print_str(writer," mNumDrawnWindows=")?;scalar!(state!(num_drawn_windows));
            print_str(writer," allDrawn=")?;scalar!(state!(all_drawn));print_str(writer," lastAllDrawn=")?;scalar!(state!(last_all_drawn));line_str(writer,")")?;
        }
        if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()||state!(first_window_drawn)||state!(is_exiting){
            first!("startingData=");if self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some(){return Err(record_boundary("ActivityRecord actual StartingData Object diagnostic is not paired"));}
            print_str(writer,"null firstWindowDrawn=")?;scalar!(state!(first_window_drawn));print_str(writer," mIsExiting=")?;line_str(writer,&state!(is_exiting).to_string())?;
        }
        if self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
            ||self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
            ||self.starting_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()||state!(starting_moved)||state!(visible_set_from_transferred_starting_window){
            first!("startingWindow=");let window=self.starting_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match window{Some(window)=>print(writer,&window.diagnostic_string())?,None=>print_str(writer,"null")?,}
            print_str(writer," startingSurface=")?;if self.starting_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some(){return Err(record_boundary("ActivityRecord actual StartingSurface Object diagnostic is not paired"));}
            print_str(writer,"null startingDisplayed=")?;let data=self.starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let displayed=data.map_or(false,|data|data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_displayed);scalar!(displayed);
            print_str(writer," startingMoved=")?;scalar!(state!(starting_moved));print_str(writer," mVisibleSetFromTransferredStartingWindow=")?;line_str(writer,&state!(visible_set_from_transferred_starting_window).to_string())?;
        }
        if state!(pending_relaunch_count)!=0{first!("mPendingRelaunchCount=");line_str(writer,&state!(pending_relaunch_count).to_string())?;}
        if f32::from_bits(self.size_compat_scale.load(Ordering::SeqCst))!=1.0||self.size_compat_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some(){
            let scale=f32::from_bits(self.size_compat_scale.load(Ordering::SeqCst));let scale=native_float_client::to_string(scale);
            let bounds=*self.size_compat_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            line_prefix_str(writer,prefix,&format!("mSizeCompatScale={scale} mSizeCompatBounds={}",bounds.as_ref().map_or("null".to_owned(),native_framework::native_rect::Rect::to_string_native)))?;
        }
        if state!(removing_from_display){line_prefix_str(writer,prefix,&format!("mRemovingFromDisplay={}",state!(removing_from_display)))?;}
        if state!(last_visible_time)!=0||state!(now_visible){first!("nowVisible=");scalar!(state!(now_visible));print_str(writer," lastVisibleTime=")?;
            Self::anr_relative_time(writer,state!(last_visible_time),now)?;line(writer,&[])?;}
        if state!(defer_hiding_client){line_prefix_str(writer,prefix,&format!("mDeferHidingClient={}",state!(defer_hiding_client)))?;}
        if state!(defer_relaunch_until_paused)||state!(config_change_flags)!=0{first!("deferRelaunchUntilPaused=");scalar!(state!(defer_relaunch_until_paused));
            print_str(writer," configChangeFlags=")?;line_str(writer,&format!("{:x}",state!(config_change_flags)))?;}
        let connections=self.service_connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(connections)=connections{first!("connections=");line(writer,&connections.anr_object_to_string()?)?;}
        line_prefix_str(writer,prefix,&format!("resizeMode={}",native_framework::native_activity_info_config::resize_mode_to_string(info!(activity_resize_mode))))?;
        line_prefix_str(writer,prefix,&format!("mLastReportedMultiWindowMode={} mLastReportedPictureInPictureMode={}",self.last_reported_multi_window_mode.load(Ordering::SeqCst),self.last_reported_picture_in_picture_mode.load(Ordering::SeqCst)))?;
        if info!(flags)&0x0040_0000!=0{line_prefix_str(writer,prefix,"supportsPictureInPicture=true")?;
            line_prefix_str(writer,prefix,&format!("supportsEnterPipOnTaskSwitch: {}",state!(supports_enter_pip_on_task_switch)))?;}
        if self.anr_max_aspect_ratio()?!=0.0{line_prefix_str(writer,prefix,&format!("maxAspectRatio={}",native_float_client::to_string(self.anr_max_aspect_ratio()?)))?;}
        let minimum=self.min_aspect_ratio()?;if minimum!=0.0{line_prefix_str(writer,prefix,&format!("minAspectRatio={}",native_float_client::to_string(minimum)))?;}
        if minimum!=info!(activity_min_aspect_ratio){line_prefix_str(writer,prefix,&format!("manifestMinAspectRatio={}",native_float_client::to_string(info!(activity_min_aspect_ratio))))?;}
        let letterbox={let fields=self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.letterbox.clone())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let support=if letterbox.should_override_force_non_resize_app(){1}else if info!(activity_supports_size_changes){2}else if letterbox.should_override_force_resize_app(){3}else{0};
        line_prefix_str(writer,prefix,&format!("supportsSizeChanges={}",native_framework::native_activity_info_config::size_changes_support_mode_to_string(support)))?;
        if info!(activity_config_changes)!=0{line_prefix_str(writer,prefix,&format!("configChanges=0x{:x}",info!(activity_config_changes)))?;}
        line_prefix_str(writer,prefix,&format!("neverSandboxDisplayApis={}",self.anr_sandbox_display_apis(false)?))?;
        line_prefix_str(writer,prefix,&format!("alwaysSandboxDisplayApis={}",self.anr_sandbox_display_apis(true)?))?;
        let parent=self.last_parent_before_pip.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent)=parent{line_prefix_str(writer,prefix,&format!("lastParentTaskIdBeforePip={}",parent.task_id()))?;}
        let host=self.launch_into_pip_host_activity.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(host)=host{line_prefix_str(writer,prefix,&format!("launchIntoPipHostActivity={}",host.diagnostic_string()?))?;}
        letterbox.dump_anr(self,writer,prefix)?;
        let camera=native_framework::native_activity_manager_task_values::task_info::camera_compat_control_state_to_string(self.camera_compat_control_state.load(Ordering::SeqCst))?;
        line_prefix_str(writer,prefix,&format!("mCameraCompatControlState={camera}"))?;
        let camera_enabled={let fields=self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.camera_compat_control_enabled)}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        line_prefix_str(writer,prefix,&format!("mCameraCompatControlEnabled={camera_enabled}"))
    }
    fn anr_relative_time(writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,time:i64,now:i64)->Result<(),CallbackFailure>{
        let mut text=Vec::new();if time==0{text.push(48);}else{native_framework::native_time_utils::append_duration(time.wrapping_sub(now),&mut text)?;}
        crate::window_manager::wms_instance::anr_diagnostics::print(writer,&text)
    }
    fn anr_binder_text(binder:&SpIBinder)->Result<Vec<u16>,CallbackFailure>{
        if let Some(text)=native_framework::native_binder_death::binder_proxy_object_to_string_utf16(binder){return Ok(text);}
        if native_framework::native_framework_binder::is_original_plain_binder(binder){
            // SAFETY: this same held Binder's constructor-issued plain_binder
            // fact excludes proxies, generated Stubs and local subclasses.
            return Ok(unsafe{native_framework::native_binder_death::plain_binder_object_to_string_utf16(binder)});
        }
        Err(record_boundary("ActivityRecord actual local Binder virtual Object diagnostic is not paired"))
    }
    fn anr_max_aspect_ratio(&self)->Result<f32,CallbackFailure>{
        if self.has_inherited_letterbox_behavior()?{return Err(record_boundary("Inherited max aspect ratio projection is not paired"));}
        Ok(self.info_value().activity_max_aspect_ratio)
    }
    fn anr_sandbox_display_apis(&self,always:bool)->Result<bool,CallbackFailure>{
        let config=CONSTRAIN_DISPLAY_APIS_CONFIG.get();let info=self.info_value();
        if native_framework::native_compat_changes_client::is_change_enabled_by_package(
            if always{185_004_937}else{184_838_306},&info.package_name,info.uid.div_euclid(100_000))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {return Ok(true);}
        let info=self.info_value();let config=config.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(if always{config.always_constrain(&info.package_name,info.application_long_version_code)}else{config.never_constrain(&info.package_name,info.application_long_version_code)})
    }
    fn dump_anr_task_description(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line_str};
        let description=self.task_description.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();let Some(description)=description else{return Ok(());};
        let filename=description.icon_filename();if filename.is_none()&&description.label().is_none()&&description.primary_color()==0{return Ok(());}
        print(writer,prefix)?;print_str(writer,"taskDescription: label=\"")?;
        match description.label(){Some(label)=>print(writer,&label)?,None=>print_str(writer,"null")?,}print_str(writer,"\" icon=")?;
        // Raw Icon is an actual nullable original field. Non-null concrete Icon/Bitmap
        // capability remains the existing explicit positive boundary, never a null repair.
        if description.raw_icon().is_some(){return Err(record_boundary("TaskDescription actual in-memory Icon/Bitmap diagnostic is not paired"));}
        print_str(writer,"null iconResource=/0 iconFilename=")?;match description.icon_filename(){Some(name)=>print(writer,&name)?,None=>print_str(writer,"null")?,}
        print_str(writer," primaryColor=")?;line_str(writer,&format!("{:x}",description.primary_color()))?;
        print(writer,prefix)?;print_str(writer,"  backgroundColor=")?;print_str(writer,&format!("{:x}",description.background_color()))?;
        print_str(writer," statusBarColor=")?;print_str(writer,&format!("{:x}",description.status_bar_color()))?;
        print_str(writer," navigationBarColor=")?;line_str(writer,&format!("{:x}",description.navigation_bar_color()))?;
        print(writer,prefix)?;print_str(writer," backgroundColorFloating=")?;line_str(writer,&format!("{:x}",description.background_color_floating()))
    }
}

impl ActivityRecord {
    /// Original isAspectRatioApplied, on the same Record scalar.
    pub(in crate::window_manager) fn is_aspect_ratio_applied_for_anr(&self)->bool {
        self.is_aspect_ratio_applied.load(Ordering::SeqCst)
    }
    /// Original getBounds then computeAspectRatio: preserve signed i32 width/
    /// height overflow and max/min conversion/division, including negative values.
    pub(in crate::window_manager) fn compute_aspect_ratio_for_anr(&self)->Result<f32,CallbackFailure>{
        let rect=self.bounds_for_window()?;
        let width=rect.right.wrapping_sub(rect.left);let height=rect.bottom.wrapping_sub(rect.top);
        if width==0||height==0{return Ok(0.0);}
        Ok(width.max(height) as f32 / width.min(height) as f32)
    }
}

impl ActivityRecord {
    /// ActivityRecord.dumpActivity without the original unselected client/TransferPipe branch.
    pub(in crate::window_manager) fn dump_history_entry_for_anr(self:&Arc<Self>,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,options:&crate::native_activity_task_manager::ActivityHistoryDump<'_>)->Result<bool,CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line,line_str};
        let full=!options.brief&&(options.complete||!self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_history);
        if options.need_newline{line(writer,&[])?;}
        if let Some(header)=options.header{line(writer,header)?;}
        let mut inner=options.prefix.to_vec();inner.extend([32,32]);
        let current=self.task_for_info().map_err(record_boundary)?;
        let same=match (&current,options.last_task){
            (None,None)=>true,
            (Some(current),Some(last))=>std::ptr::eq(Arc::as_ptr(current).cast::<()>(),Arc::as_ptr(last).cast::<()>()),
            _=>false,
        };
        if !same{
            // Original assignment re-reads r.getTask after the identity comparison.
            let active_task=self.task_for_info().map_err(record_boundary)?;
            print(writer,options.prefix)?;print_str(writer,if full{"* "}else{"  "})?;
            match active_task.as_ref(){Some(task)=>line(writer,&task.original_object_to_string()?)?,None=>line_str(writer,"null")?,}
            if full{active_task.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.dump_anr_details(writer,&inner)?;
            }else if options.complete{active_task.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.dump_anr_brief_intent(writer,options.prefix)?;}
        }
        print(writer,options.prefix)?;print_str(writer,if full{"* "}else{"    "})?;print(writer,options.label)?;
        print_str(writer," #")?;print_str(writer,&options.index.to_string())?;print_str(writer,": ")?;line_str(writer,&self.diagnostic_string()?)?;
        if full{self.dump_anr(writer,&inner,true)?;
        }else if options.complete{
            print(writer,&inner)?;
            let text=self.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).to_insecure_string_original();
            line_str(writer,&text)?;
            if self.process_for_launch_power().is_some(){print(writer,&inner)?;
                match self.process_for_launch_power(){Some(app)=>line(writer,&app.object_to_string_for_anr())?,None=>line_str(writer,"null")?,}}
        }
        Ok(true)
    }
}


// Original ArraySet element lifetimes for the same resident ActivityRecord.
// Policy add/contains/remove issue this real E loan; clear retires stored E.
// API: M:android.util.ArraySet#add(E), M:android.util.ArraySet#contains(Object), M:android.util.ArraySet#remove(Object), M:android.util.ArraySet#clear()
unsafe extern "C" fn retain_policy_activity_record(value: *const std::ffi::c_void) {
    Arc::increment_strong_count(value.cast::<ActivityRecord>());
}
// Same original ArraySet E loan retirement, including rejected/local operands.
// API: M:android.util.ArraySet#add(E), M:android.util.ArraySet#contains(Object), M:android.util.ArraySet#remove(Object), M:android.util.ArraySet#clear()
unsafe extern "C" fn release_policy_activity_record(value: *const std::ffi::c_void) {
    drop(Arc::from_raw(value.cast::<ActivityRecord>()));
}

impl configuration_phase::ConfigurationContainerFieldAccess for ActivityRecord {
    fn with_configuration_container_fields(&self,
        visit: &mut dyn FnMut(&mut crate::window_manager::root_window_container::ConfigurationContainerState))
        -> Result<(), CallbackFailure> {
        let visited = {
            let mut token = self.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(token) = token.as_mut() {
                visit(token.container.configuration_container_fields());
                true
            } else { false }
        };
        if visited { Ok(()) }
        else { Err(record_boundary("ActivityRecord WindowToken not assigned")) }
    }
}

static POLICY_ACTIVITY_RECORD_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
