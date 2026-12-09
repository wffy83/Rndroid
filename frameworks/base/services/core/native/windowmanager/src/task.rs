// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original default HOME root Task: TaskFragment/WindowContainer superclass,
//! Builder value evaluation, constructor callbacks, and first TDA attachment.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod sync;
#[path="diagnostics/task.rs"] mod anr_diagnostics;
mod configuration;
mod transaction;
#[path="task_root_task_info.rs"] mod root_task_info;
#[path="task_persisted_xml.rs"] mod persisted_xml;
pub(in crate::window_manager) use persisted_xml::PersistedActivity;

use crate::window_manager::activity_record::{ActivityRecord, ActivityRecordLifecycle};
use crate::window_manager::display_area::{
    AreaParent, DisplayAreaObject, DisplayAreaType, PendingTransactionLease, TaskDisplayArea,
    TaskDisplayAreaTask, WindowContainerState,
};
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::root_window_container::{RootDisplayChild as _, RootWindowContainer};
use crate::window_manager::root_window_container::configuration_container::{ConfigurationContainerMember as TreeMember,
    ConfigurationTreeSource};

use crate::window_manager::wms_instance::WindowManagerService;
use binder::SpIBinder;
use native_framework::native_activity_info_config::ActivityInfo;
use native_framework::native_activity_manager_task_values::{PersistedTaskSnapshotData, TaskDescription};
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::{
    ActivityTaskConfigurationActivity, ActivityTaskConfigurationRootTask, ActivityTaskStarterTask,
    NotificationDialogTaskInfo,
};
use crate::native_activity_task_manager::{
    ActivityTaskFragmentOrganizerController, ActivityTaskManagerAuthority, LockTaskAuth,
};
use crate::native_activity_task_manager::ActivityTaskStarterRecord;
use native_framework::native_configuration::Configuration;
use native_framework::native_content_settings_client::WmDisplayObservedSetting;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_handler_runtime::Handler;
use native_framework::native_intent::ComponentName;
#[cfg(target_os = "android")]
use native_framework::native_intent::Intent;
use native_framework::native_intent::ParcelledIntent;
use native_framework::native_surface_control_client::{SurfaceControl, SurfaceControlBuilder, Transaction};
use native_framework::native_system_resources_client::styleables;
use native_framework::native_window_container_token_client::{RemoteToken, WindowContainerIdentity};
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const ACTIVITY_TYPE_HOME: i32 = 2;
const SCREEN_ORIENTATION_UNSET: i32 = -2;
const INVALID_DISPLAY: i32 = -1;
const WM_TASK_CREATED: i32 = 31001;
pub(in crate::window_manager) static WINDOW_STYLEABLE: [u32; styleables::WINDOW.len()] = styleables::WINDOW;

// Existing String-only WMS diagnostics remain opaque. New TaskDescription
// RuntimeException failures never pass through this legacy diagnostic adapter.
fn task_boundary(error: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error.into()))
}

/// Original Builder inputs that distinguish its empty HOME root from organizer roots.
/// These are copied constructor inputs, not a second Task or hierarchy authority.
pub(in crate::window_manager) struct EmptyTaskBuilderInputs {
    pub(in crate::window_manager) created_by_organizer: bool,
    pub(in crate::window_manager) defer_task_appear: bool,
    pub(in crate::window_manager) remove_with_organizer: bool,
    pub(in crate::window_manager) launch_cookie: Option<SpIBinder>,
    pub(in crate::window_manager) intent: Option<Arc<Mutex<ParcelledIntent>>>,
}

/// ActivityRecord constructor's cached Window style facts; no separate WMS style authority.
#[derive(Clone, Copy)]
#[allow(dead_code)] // Read at the same ActivityRecord construction that attaches a Home child.
pub(in crate::window_manager) struct ActivityWindowStyle {
    pub(in crate::window_manager) occludes_parent: bool,
    pub(in crate::window_manager) style_fills_parent: bool,
    pub(in crate::window_manager) no_display: bool,
}

/// TaskFragment's original retained ATMS controller and its one RemoteToken.
struct TaskFragmentState {
    organizer_controller: Arc<ActivityTaskFragmentOrganizerController>,
    remote_token: RemoteToken,
    // Task calls TaskFragment(atm, null, createdByOrganizer, false). This is not
    // mRemoteToken: organized embedded fragments may have a separate caller token.
    fragment_token: Option<SpIBinder>,
    created_by_organizer: bool,
    is_embedded: bool,
    // Original TaskFragment final mLastSurfaceSize Point, shared with Task's
    // crop override rather than a second per-migration size cache.
    last_surface_size: native_framework::native_graphics_point_client::Point,
    // Original TaskFragment.mResumedActivity; resume/pause owns the write.
    resumed_activity: Option<Arc<ActivityRecord>>,
    pausing_activity: Option<Arc<ActivityRecord>>,
    last_paused_activity: Option<Arc<ActivityRecord>>,
    task_fragment_organizer: Option<binder::SpIBinder>,
    cleared_task_for_reuse: bool,
    is_removal_requested: bool,
    cleared_task_for_pip: bool,
    cleared_for_reorder_activity_to_front: bool,
    back_screenshots: std::collections::BTreeMap<String, Arc<dyn std::any::Any + Send + Sync>>,
    visibility_helper: EnsureActivitiesVisibleState,
}

// The original per-TaskFragment helper shares its state across synchronous,
// reentrant visits. The activity references are retired at the end of the outer
// visit, so a detached Task retained by Recents cannot hold obsolete activities.
#[derive(Default)]
#[allow(dead_code)] // Nonempty activity visibility consumes the remaining original helper fields.
struct EnsureActivitiesVisibleState {
    active_passes: u32,
    starting: Option<Arc<ActivityRecord>>,
    top_running_activity: Option<Arc<ActivityRecord>>,
    above_top: bool,
    container_should_be_visible: bool,
    behind_fully_occluded_container: bool,
    config_changes: i32,
    preserve_windows: bool,
    notify_clients: bool,
}

/// Reached Task constructor fields. Nullable Java references remain absent; the
/// two default value objects and new Handler each have their own stable identity.
#[allow(dead_code)]
struct TaskFields {
    id: i32,
    user_id: i32,
    effective_uid: i32,
    current_user: i32,
    calling_uid: i32,
    calling_package: Option<String>,
    calling_feature: Option<String>,
    real_activity: Option<ComponentName>,
    real_activity_suspended: bool,
    // Original mAlignActivityLocaleWithTask; no producer is paired on this path.
    align_activity_locale_with_task: bool,
    orig_activity: Option<ComponentName>,
    affinity: Option<String>,
    root_affinity: Option<String>,
    required_display_category: Option<String>,
    voice_session: Option<SpIBinder>,
    voice_interactor: Option<SpIBinder>,
    window_layout_affinity: Option<String>,
    // Task.intent is the original ActivityRecord Intent object for the Home no-selector path.
    // TaskInfo clones only its filter fields at the query point.
    base_intent: Option<Arc<Mutex<ParcelledIntent>>>,
    affinity_intent: Option<Arc<Mutex<ParcelledIntent>>>,
    launch_cookie: Option<SpIBinder>,
    force_hidden_flags: i32,
    force_show_for_all_users: bool,
    force_translucent: bool,
    reparent_leaf_task_if_relaunch: bool,
    drag_resizing: bool,
    resize_mode: i32,
    supports_picture_in_picture: bool,
    user_setup_complete: bool,
    system_app: bool,
    is_available: bool,
    // Original askedCompatMode; the admitted normal constructors supply false.
    asked_compat_mode: bool,
    never_relinquish_identity: bool,
    auto_remove_recents: bool,
    in_recents: bool,
    is_persistable: bool,
    max_recents: i32,
    lock_task_auth: LockTaskAuth,
    root_was_reset: bool,
    // Original per-Task request cache; update before the TaskChange callback can reenter.
    last_reported_requested_orientation: i32,
    // Original mReuseTask/mInRemoveTask, not inferred from launch flags or child count.
    reuse_task: bool,
    in_remove_task: bool,
    task_affiliation: i32,
    prev_affiliate_task_id: i32,
    next_affiliate_task_id: i32,
    last_time_moved: i64,
    touch_active_time: i64,
    // Original Task member; only removeTask's deferred-kill producer writes true.
    // That separate conditional removeTask path is not replaced by public finishTask=0.
    kill_processes_on_destroyed: bool,
    prev_display_id: i32,
    orientation: i32,
    windowing_mode: i32,
    min_width: i32,
    min_height: i32,
    task_description: Arc<TaskDescription>,
    // Original independent CharSequence field, not TaskDescription.label.
    last_description: Option<native_framework::native_spannable::TextRef>,
    // Original nullable PictureInPictureSurfaceTransaction object. Its positive
    // producer is not yet migrated; never infer absence from unrelated flags.
    last_recents_animation_transaction: Option<native_framework::native_application_abi::SharedReference>,
    snapshot_data: Arc<PersistedTaskSnapshotData>,
    handler: Handler,
}

/// Preserve an original synchronous notification failure through Task construction.
// Synchronous local listener failure retains its original APP Throwable through
// these preexisting diagnostic-returning constructors. Only old native diagnostics
// are captured at their existing WMS caller boundary.
pub(in crate::window_manager) enum TaskConstructionFailure { Native(String), Original(CallbackFailure) }
impl From<String> for TaskConstructionFailure { fn from(value: String) -> Self { Self::Native(value) } }
impl From<&str> for TaskConstructionFailure { fn from(value: &str) -> Self { Self::Native(value.to_owned()) } }
impl From<CallbackFailure> for TaskConstructionFailure { fn from(value: CallbackFailure) -> Self { Self::Original(value) } }
impl TaskConstructionFailure {
    pub(in crate::window_manager) fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Native(value) => task_boundary(value), Self::Original(original) => original }
    }
}
/// One Task allocation retained by both TDA.mChildren and mRootHomeTask.
pub(in crate::window_manager) struct Task {
    self_reference: Weak<Task>,
    service: Weak<WindowManagerService>,
    atm: Weak<ActivityTaskManagerAuthority>,
    root: Weak<RootWindowContainer>,
    superclass: Mutex<Option<WindowContainerState>>,
    fragment: Mutex<Option<TaskFragmentState>>,
    fields: Mutex<Option<TaskFields>>,
    string_name: Mutex<Option<Vec<u16>>>,
    object_hash: AtomicI32,
    #[cfg(target_os = "android")]
    removal_message_object: native_framework::native_handler_runtime::ObjectToken,
    parent: Mutex<Option<AreaParent>>,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    // Original mTaskOrganizer starts null; updateTaskOrganizerState owns later writes.
    task_organizer: Mutex<Option<native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference>>,
    task_appeared_sent: AtomicBool,
    remove_with_task_organizer: AtomicBool,
    adjacent_task_fragment: Mutex<Option<Weak<Task>>>,
    delay_last_activity_removal: AtomicBool,
    last_rotation_display_id: std::sync::atomic::AtomicI32,
    rotation: std::sync::atomic::AtomicI32,
    last_non_fullscreen_bounds: Mutex<Option<native_framework::native_rect::Rect>>,
    config_will_change: AtomicBool,
    layer_rank: std::sync::atomic::AtomicI32,
    in_resume_top_activity: AtomicBool,
    task_dimmer: Mutex<Option<crate::window_manager::dimmer::DimmerState>>,
    last_surface_showing: AtomicBool,
    can_affect_system_ui_flags: AtomicBool,
    animating_activity_registry: Arc<crate::window_manager::animating_activity_registry::AnimatingActivityRegistry>,
    removing: AtomicBool,
    has_been_visible: AtomicBool,
    defer_task_appear: AtomicBool,
    shared_starting_data: Mutex<Option<Arc<Mutex<crate::window_manager::activity_record::ActivityStartingData>>>>,
    child_pip_activity: Mutex<Option<Weak<ActivityRecord>>>,
    #[cfg(target_os = "android")]
    root_process: Mutex<Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>>,
    prev_affiliate: Mutex<Option<Weak<Task>>>,
    next_affiliate: Mutex<Option<Weak<Task>>>,
    container_removal_listeners: Mutex<Vec<Arc<dyn crate::window_manager::display_area::WindowContainerRemovalListener>>>,
    translucent_activity_waiting: Mutex<Option<Arc<ActivityRecord>>>,
    undrawn_activities_below_translucent: Mutex<Vec<Arc<ActivityRecord>>>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(in crate::window_manager) enum TaskFragmentVisibility {
    Visible,
    VisibleBehindTranslucent,
    Invisible,
}

/// Immediate original Task fields read by Root.FindTaskResult. Intent references
/// remain the Task's same objects; this value is not a reusable task authority.
pub(in crate::window_manager) struct TaskFindTaskFields {
    pub(in crate::window_manager) activity_type: i32,
    pub(in crate::window_manager) user_id: i32,
    pub(in crate::window_manager) voice_session: Option<SpIBinder>,
    pub(in crate::window_manager) real_activity: Option<ComponentName>,
    pub(in crate::window_manager) root_affinity: Option<String>,
    pub(in crate::window_manager) intent: Option<Arc<Mutex<ParcelledIntent>>>,
    pub(in crate::window_manager) affinity_intent: Option<Arc<Mutex<ParcelledIntent>>>,
    pub(in crate::window_manager) required_display_category: Option<String>,
}

impl Task {
    /// One original Object header slot for every alias of this same Task.
    pub(in crate::window_manager) fn original_identity_hash_code(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
}

impl WindowContainerIdentity for Task {
    fn object_to_string_for_remote_token(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.original_object_to_string()
    }
}

impl crate::native_activity_task_manager::ActivityTaskTransitionParticipant for Task {
    fn transition_identity(&self) -> usize { self as *const Self as usize }
    fn transition_display_id(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_for_app_animation()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_id_for_root())
    }
    fn transition_contains(&self, identity: usize) -> Result<bool, CallbackFailure> {
        crate::window_manager::transition_participants::contains(self, identity)
    }
    fn transition_promotion_parent(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>>, CallbackFailure> {
        Ok(None)
    }
    fn transition_surface_state(&self) -> Result<crate::native_activity_task_manager::TransitionSurfaceState, CallbackFailure> {
        let (position, clip) = {
            let mut container = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let container = container.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (crate::window_manager::transition_participants::position(container),
                container.resolved_override_configuration().window.bounds)
        };
        let token = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.remote_token.to_window_container_token())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let visible = self.visible_requested().map_err(task_boundary)?;
        let mut state = crate::window_manager::transition_participants::surface_state(self, position, visible)?;
        state.finish_crop = Some(if clip.is_empty() && self.same_organizer_reference().is_some() {
            // The organized Task inherits its parent's crop after Shell releases it.
            [-1, -1]
        } else {
            [clip.width(), clip.height()]
        });
        state.token = Some(token);
        state.task_info = Some(self.get_task_info()?);
        if self.shows_wallpaper_for_transition()? { state.flags |= 1; }
        let translucent = if self.is_translucent_for_transition()? {
            true
        } else if let Some(adjacent) = self.adjacent_fragment_for_visibility()? {
            adjacent.is_translucent_for_transition()?
        } else {
            self.windowing_mode_for_launch()? != 1 && !self.match_parent_bounds()?
        };
        if translucent { state.flags |= 1 << 2; }
        Ok(state)
    }
    fn transition_sync_member(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>>, CallbackFailure> {
        let task = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(task))
    }
    fn commit_transition_visibility(&self, _visible: bool) -> Result<(), CallbackFailure> {
        // Transition commits ActivityRecord and wallpaper visibility, including when
        // the Task becomes their animation target. Task has no commitVisibility call.
        Ok(())
    }
    fn set_transient_task_system_ui_flags(&self, allowed: bool) -> Result<(), CallbackFailure> {
        self.set_can_affect_system_ui_flags(allowed);
        Ok(())
    }
    fn transition_requested_visibility(&self) -> Result<bool, CallbackFailure> {
        self.visible_requested().map_err(task_boundary)
    }
    fn committed_visibility_after_earlier_transition(&self) -> Result<Option<bool>, CallbackFailure> {
        Ok(Some(self.activities_top_to_bottom().map_err(task_boundary)?
            .into_iter().any(|activity| activity.is_visible())))
    }
    fn visit_transient_hide_activities(&self,
        visit: &mut dyn FnMut(usize, Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>)
            -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            let Some(task) = activity.task_for_info().map_err(task_boundary)? else { continue; };
            let identity = crate::native_activity_task_manager::ActivityTaskTransitionParticipant::transition_identity(task.as_ref());
            visit(identity, activity)?;
        }
        Ok(())
    }
}

impl crate::native_activity_task_manager::OrganizedTask for Task {
    fn windowing_mode_for_anr(&self) -> Result<i32,CallbackFailure> {
        self.windowing_mode_for_launch()
    }
    fn object_to_string_for_anr(&self) -> Result<Vec<u16>,CallbackFailure> {
        self.original_object_to_string()
    }

    fn task_id(&self) -> i32 { TaskDisplayAreaTask::task_id(self) }
    fn created_by_organizer(&self) -> bool { self.created_by_organizer_for_registration() }
    fn organizer(&self)
        -> Option<native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference> {
        self.same_organizer_reference()
    }
    fn update_organizer(&self, skip_appeared: bool) -> Result<bool, CallbackFailure> {
        self.update_task_organizer_state(skip_appeared)
    }
    fn appeared_ready(&self) -> bool {
        self.same_organizer_reference().is_some() && !self.defer_task_appear.load(Ordering::Relaxed)
            && (self.created_by_organizer_for_registration()
                || (self.surface_control().is_some() && self.has_been_visible.load(Ordering::Relaxed)))
    }
    fn appeared_sent(&self) -> bool { self.task_appeared_sent.load(Ordering::Relaxed) }
    fn set_appeared_sent(&self, sent: bool) { self.task_appeared_sent.store(sent, Ordering::Relaxed); }
    fn task_info(&self) -> Result<Arc<crate::native_activity_task_manager::TaskDescriptionInfo>, CallbackFailure> {
        self.get_task_info()
    }
    fn prepare_leash(&self, reason: &str) -> Result<Arc<SurfaceControl>, CallbackFailure> {
        let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        SurfaceControl::copy_of(surface.as_ref(), reason)
    }
    fn migrate_surface_if_present(&self) -> Result<(), CallbackFailure> { self.migrate_organizer_surface() }
    fn remove_with_organizer(&self) -> bool { self.remove_with_task_organizer.load(Ordering::Relaxed) }
    fn remove_from_system(&self) -> Result<(), CallbackFailure> {
        // This flag starts false in both represented Task constructors. Its positive original
        // producer belongs to createRootTask, not a fabricated successful numeric-model removal.
        Err(task_boundary("ATMS.removeTask organizer-created/removeWithTaskOrganizer task receiver is not paired"))
    }
    fn remove_immediately(&self) -> Result<(), CallbackFailure> {
        self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .remove_immediately_for_finish(&"removeImmediately".to_utf16_vec())
    }
    fn show_organized_surface_if_present(&self) -> Result<(), CallbackFailure> {
        if self.same_organizer_reference().is_some() {
            if let Some(surface) = self.surface_control() {
                let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_children()?).map_err(task_boundary)?;
                transaction.transaction().show(&surface)?;
            }
        }
        Ok(())
    }
}

impl crate::native_activity_task_manager::launch_params::LaunchTask for Task {
    fn into_wms_task(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> { self }
    fn activity_type(&self) -> i32 { TaskDisplayAreaTask::activity_type(self) }
    fn configuration(&self) -> Result<Configuration, CallbackFailure> {
        self.configuration_pair().map(|(full, _)| full).map_err(task_boundary)
    }
    fn persistence_identity(&self)
        -> Result<(Option<native_framework::native_intent::Utf16ComponentName>, i32,
            Option<Vec<u16>>), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
        let component = fields.real_activity.as_ref().map(|component|
            native_framework::native_intent::Utf16ComponentName::from_utf16(
                component.package_name().to_utf16_vec(),
                component.class_name().to_utf16_vec()));
        Ok((component, fields.user_id, fields.window_layout_affinity.as_ref()
            .map(|value| value.to_utf16_vec())))
    }
}

impl crate::native_activity_task_manager::ActivityTaskStarterTask for Task {
    fn remove_if_over_launch_weight(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        if DisplayAreaObject::tree_weight(self.as_ref())? <= 300 { return Ok(false); }
        log::error!("Removing task {} because it contains too many activities or windows", self.task_id());
        self.remove_immediately_for_finish(&"bulky-task".to_utf16_vec())?;
        Ok(true)
    }
    fn transition_participant(self: Arc<Self>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>, CallbackFailure> {
        Ok(self)
    }
    fn root_activity_for_recents(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterRecord>>, CallbackFailure> {
        Ok(self.root_activity_for_launch()?.map(|record| record as Arc<dyn ActivityTaskStarterRecord>))
    }

    fn intent_for_recents_activation(&self) -> Result<Option<Arc<Mutex<ParcelledIntent>>>, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.base_intent.clone())
    }

    fn origin_for_recents_activation(&self)
        -> Result<crate::native_activity_task_manager::HistoryLaunchOrigin, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
        Ok(crate::native_activity_task_manager::HistoryLaunchOrigin {
            uid: fields.calling_uid, package: fields.calling_package.clone(),
            feature: fields.calling_feature.clone(),
        })
    }

    fn set_intent_for_recents_activation(self: Arc<Self>,
        activity: &Arc<dyn ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        let activity = Arc::clone(activity).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        let info = activity.info_value();
        let (update_identity, user, package) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
            let update_identity = fields.base_intent.is_none() || (!fields.never_relinquish_identity
                && (fields.effective_uid == 1000 || fields.system_app || fields.effective_uid == info.uid));
            let package = fields.real_activity.as_ref().map(|component| component.package_name().to_owned());
            (update_identity, fields.user_id, package)
        };
        if update_identity {
            self.relinquish_identity_from_root_activity(&activity).map_err(task_boundary)?;
        }
        let package = if update_identity { info.package_name } else { package.unwrap_or(info.package_name) };
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let auth = atm.lock_task_auth_for_activity(user, &package, activity.lock_task_launch_mode_for_task())
            .map_err(task_boundary)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.lock_task_auth = auth;
        Ok(())
    }

    fn resolve_placement_for_recents(self: Arc<Self>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        self.check_placement_for_task_switch(options)
    }

    fn move_to_front_from_recents(self: Arc<Self>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        self.move_to_front_for_task_switch(options)
    }

    fn home_task_visible_for_restart(&self) -> Result<bool, CallbackFailure> {
        let area = self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(home) = area.get_root_home_task() else { return Ok(false); };
        let home = home.as_task().ok_or_else(|| task_boundary("HOME Task class mismatch"))?;
        Ok(home.get_visibility(None)? != TaskFragmentVisibility::Invisible)
    }
    fn is_visible_for_snapshot(&self) -> Result<bool, CallbackFailure> {
        self.is_visible_for_system_bars()
    }

    fn take_task_snapshot(&self, update_cache: bool)
        -> Result<Option<Arc<native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot>>, CallbackFailure> {
        let service = self.service_for_app_animation()?;
        let controller = service.snapshot_controller_for_activity()?;
        if update_cache { controller.task.record_snapshot(self, true) }
        else { controller.task.capture_snapshot(self, true) }
    }
    fn lock_task_auth_for_launch(&self) -> Result<LockTaskAuth, CallbackFailure> {
        self.lock_task_auth_for_finish()
    }
    fn bottom_most_activity_for_launch(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        Ok(self.activities_top_to_bottom().map_err(task_boundary)?.pop()
            .map(|record| record as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))
    }
    fn minimal_resume_activity_for_launch(self: Arc<Self>,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let activity = Arc::clone(activity).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        activity.set_state_for_finish(ActivityRecordLifecycle::Resumed, "minimalResumeActivityLocked")?;
        activity.complete_resume_for_launch()
    }
    fn all_resumed_complete_in_display_area_for_launch(&self) -> Result<bool, CallbackFailure> {
        self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .all_resumed_activities_complete_for_launch()
    }
    fn is_activity_type_standard_for_resume(&self) -> bool { self.activity_type() == 1 }
    fn voice_session_for_resume(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fields| fields.voice_session.clone())
            .ok_or_else(|| task_boundary("Task fields not assigned"))
    }
    fn top_resumed_activity(&self) -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        Ok(Task::top_resumed_activity(self)?.map(|record|
            record as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))
    }
    fn voice_interactor_for_launch(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        Task::voice_interactor_for_launch(self)
    }
    fn kill_processes_on_destroyed(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.kill_processes_on_destroyed)
    }

    fn set_kill_processes_on_destroyed(&self, value: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?
            .kill_processes_on_destroyed = value;
        Ok(())
    }

    fn removal_message_object(&self) -> native_framework::native_handler_runtime::ObjectToken {
        self.removal_message_object
    }

    fn wait_for_destroy_before_killing_processes(&self) -> Result<bool, CallbackFailure> {
        Ok(self.top_most_activity_for_ordering()?.is_some_and(|activity|
            activity.is_finishing() && activity.was_visible_and_not_stopped_for_removal()))
    }

    fn request_close_transition_for_removal(&self) -> Result<(), CallbackFailure> {
        let controller = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?.transition_controller();
        let task = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.request_close_transition_for_start(task).map(|_| ())
    }

    fn is_leaf_for_removal(&self) -> Result<bool, CallbackFailure> {
        Ok(self.task_children_top_down().map_err(task_boundary)?.is_empty())
    }

    fn leaf_tasks_for_removal(self: Arc<Self>) -> Result<Vec<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure> {
        let mut leaves: Vec<Arc<dyn ActivityTaskStarterTask>> = Vec::new();
        self.for_each_leaf_task(&mut |task| {
            leaves.push(task);
            Ok(())
        })?;
        Ok(leaves)
    }

    fn has_non_finishing_activity_for_running_tasks(&self) -> Result<bool, CallbackFailure> {
        Ok(Task::top_non_finishing_activity(self)?.is_some())
    }

    fn owner_for_running_tasks(&self) -> Result<(i32, i32), CallbackFailure> {
        let guard = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = guard.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
        Ok((fields.effective_uid, fields.user_id))
    }

    fn visible_for_running_tasks(&self) -> Result<bool, CallbackFailure> {
        self.is_visible_for_system_bars()
    }

    fn running_task_info(&self, keep_intent_extra: bool, allowed: bool, visible_active_time: Option<i64>)
        -> Result<Arc<crate::native_activity_task_manager::TaskDescriptionInfo>, CallbackFailure> {
        let area = self.display_area_for_info().map_err(task_boundary)?;
        let mut info = self.fill_task_info(area.as_ref(), keep_intent_extra)?;
        if let Some(active_time) = visible_active_time.filter(|time| *time > 0) {
            info.last_active_time = active_time;
        }
        info.running_task_id_legacy = info.task_id;
        if !allowed {
            let (uid, _) = self.owner_for_running_tasks()?;
            self.trim_task_info(&mut info, uid)?;
        }
        Ok(Arc::new(info))
    }

    fn in_surface_transaction_for_root_removal(&self, action: &mut dyn FnMut() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.open_surface_transaction();
        let result = action();
        service.close_surface_transaction("inSurfaceTransaction")?;
        result
    }

    fn in_remove_task(&self) -> Result<bool, CallbackFailure> { Task::in_remove_task(self) }

    fn set_in_remove_task(&self, value: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.in_remove_task = value;
        Ok(())
    }

    fn remove_activities_for_recents(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure> {
        let records = self.activities_top_to_bottom().map_err(task_boundary)?;
        if !self.is_attached_for_start()? {
            for record in records.into_iter().filter(|record| !record.is_finishing()) {
                let task = record.task_for_info().map_err(task_boundary)?;
                record.take_from_history_for_task_removal()?;
                if let Some(task) = task { task.remove_activity_child_for_finish(&record)?; }
                else { self.remove_activity_child_for_finish(&record)?; }
            }
            return Ok(());
        }
        let finishing = records.into_iter().filter(|record| !record.is_finishing()).collect::<Vec<_>>();
        for record in finishing.into_iter().rev() {
            if record.is_resumed_for_info() || (record.is_visible() && !self
                .display_content_for_info().map_err(task_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .app_transition_for_launch()?.contains_transit_request(2)) {
                record.finish_if_possible_for_start(reason, false)?;
            } else { record.destroy_if_possible_for_start(reason)?; }
        }
        Ok(())
    }

    fn base_intent_for_removal(&self) -> Result<Option<ParcelledIntent>, CallbackFailure> {
        Ok(self.base_intent_for_info().map_err(task_boundary)?.map(|intent|
            intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()))
    }

    fn child_pinned_task_for_removal(&self) -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure> {
        let child = self.child_pip_activity.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade);
        let Some(child) = child else { return Ok(None); };
        Ok(child.task_for_info().map_err(task_boundary)?.map(|task| task as Arc<dyn ActivityTaskStarterTask>))
    }
    fn clear_root_process(self: Arc<Self>) -> Result<(), CallbackFailure> {
        Task::clear_root_process(&self)
    }
    fn is_top_activity_focusable(&self) -> Result<bool, CallbackFailure> {
        Task::is_top_activity_focusable(self)
    }
    fn is_attached_for_start(&self) -> Result<bool, CallbackFailure> {
        DisplayAreaObject::is_attached(self)
    }
    fn has_activity_for_start(&self) -> Result<bool, CallbackFailure> {
        Ok(!self.activities_top_to_bottom().map_err(task_boundary)?.is_empty())
    }
    fn created_by_organizer_for_start(&self) -> Result<bool, CallbackFailure> {
        self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fragment| fragment.created_by_organizer)
            .ok_or_else(|| task_boundary("TaskFragment not assigned"))
    }
    fn execute_app_transition_for_start(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.display_content_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.execute_app_transition()
    }
    fn ensure_activities_visible_for_start(&self) -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility_for_finish(true)
    }
    fn launch_task_id(&self) -> i32 { self.task_id() }
    fn recent_task_properties(&self)
        -> Result<crate::native_activity_task_manager::RecentTaskProperties, CallbackFailure> {
        let configuration = self.window_configuration_for_ordering()?;
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
        Ok(crate::native_activity_task_manager::RecentTaskProperties {
            id: fields.id, user_id: fields.user_id, has_voice_session: fields.voice_session.is_some(),
            is_affiliated: fields.task_affiliation != fields.id
                || fields.next_affiliate_task_id != -1 || fields.prev_affiliate_task_id != -1,
            affiliated_task_id: fields.task_affiliation,
            prev_affiliate_task_id: fields.prev_affiliate_task_id,
            next_affiliate_task_id: fields.next_affiliate_task_id,
            last_time_moved: fields.last_time_moved,
            in_recents: fields.in_recents, is_persistable: fields.is_persistable,
            affinity: fields.affinity.clone(), intent: fields.base_intent.clone(),
            max_recents: fields.max_recents, real_activity: fields.real_activity.clone(),
            activity_type: configuration.activity_type, windowing_mode: configuration.windowing_mode,
        })
    }
    fn base_intent_flags_for_recents(&self) -> Result<u32, CallbackFailure> {
        let intent = self.base_intent_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let flags = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.flags;
        Ok(flags)
    }

    fn recent_task_eligibility(&self)
        -> Result<crate::native_activity_task_manager::RecentTaskEligibility, CallbackFailure> {
        let guard = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = guard.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
        Ok(crate::native_activity_task_manager::RecentTaskEligibility {
            effective_uid: fields.effective_uid,
            auto_remove: fields.auto_remove_recents,
            available: fields.is_available,
            user_setup_complete: fields.user_setup_complete,
        })
    }

    fn always_on_top_when_visible_for_recents(&self) -> Result<bool, CallbackFailure> {
        Ok(crate::window_manager::display_area::window_always_on_top(&self.window_configuration_for_ordering()?))
    }

    fn can_show_in_host_recents(&self) -> Result<bool, CallbackFailure> {
        match self.display_content_for_info().map_err(task_boundary)? {
            Some(display) => display.can_show_tasks_in_host_device_recents(),
            None => Ok(true),
        }
    }

    fn is_on_home_display_for_recents(&self) -> Result<bool, CallbackFailure> {
        Ok(self.display_id_from_container().map_err(task_boundary)? == 0)
    }

    fn has_child_pip_activity_for_recents(&self) -> Result<bool, CallbackFailure> {
        let child = self.child_pip_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Ok(child.as_ref().and_then(Weak::upgrade).is_some())
    }

    fn inactive_duration_for_recents(&self) -> Result<i64, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let last_active = fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?
            .touch_active_time;
        Ok(native_framework::native_system_clock_client::elapsed_realtime().wrapping_sub(last_active))
    }

    fn is_trimmable_for_recents(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        if !DisplayAreaObject::is_attached(self.as_ref())? {
            return Ok(true);
        }
        if !self.is_on_home_display_for_recents()? {
            return Ok(false);
        }
        let area = self.display_area_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(home) = area.get_root_home_task() else { return Ok(false); };
        Ok(crate::window_manager::display_area::compare_window_containers(self, home)? < 0)
    }

    fn recent_task_info(&self, get_tasks_allowed: bool) -> Result<Arc<
        native_framework::native_activity_task_manager_framework::recent_task_info::RecentTaskInfo>,
        CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::recent_task_info::RecentTaskInfo;

        let area = if DisplayAreaObject::is_attached(self)? {
            self.display_area_for_info().map_err(task_boundary)?
        } else {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = service.root_for_animator().map_err(task_boundary)?;
            let display = root.default_display_content().map_err(task_boundary)?;
            Some(display.default_task_display_area().map_err(task_boundary)?)
        };
        let mut task = self.fill_task_info(area.as_ref(), false)?;
        let (snapshot, effective_uid) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
            (fields.snapshot_data.clone(), fields.effective_uid)
        };
        if !get_tasks_allowed {
            self.trim_task_info(&mut task, effective_uid)?;
        }
        let mut children = Vec::new();
        if self.created_by_organizer()? {
            for child in self.task_children_top_down().map_err(task_boundary)? {
                if child.is_organized_for_input() {
                    let info = child.fill_task_info(area.as_ref(), false)?;
                    children.push(Some(Arc::new(RecentTaskInfo::for_organized_child(Arc::new(info)))));
                }
            }
        }
        Ok(Arc::new(RecentTaskInfo::for_task(Arc::new(task), children, &snapshot)))
    }

    fn has_children_for_recents(&self) -> Result<bool, CallbackFailure> {
        Ok(self.visibility_child_count()? != 0)
    }
    fn set_in_recents(&self, in_recents: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.in_recents = in_recents;
        Ok(())
    }
    fn set_available_for_recents(&self, available: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_available = available;
        Ok(())
    }
    fn set_recent_task_affiliates(&self,
        previous: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
        next: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
    ) -> Result<(), CallbackFailure> {
        let concrete = |task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>|
            task.launch_task().into_wms_task().downcast::<Task>()
                .map_err(|_| native_throwable_sdk::class_cast_message(None));
        let previous = previous.map(concrete).transpose()?;
        let next = next.map(concrete).transpose()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            fields.prev_affiliate_task_id = previous.as_ref().map_or(-1, |task| task.task_id());
            fields.next_affiliate_task_id = next.as_ref().map_or(-1, |task| task.task_id());
        }
        *self.prev_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            previous.as_ref().map(Arc::downgrade);
        *self.next_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            next.as_ref().map(Arc::downgrade);
        Ok(())
    }
    fn serialize_task_for_persister(&self) -> Result<Option<(i32, i32, Vec<u8>)>, CallbackFailure> {
        let (id, user_id) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !fields.in_recents {
                return Ok(None);
            }
            (fields.id, fields.user_id)
        };
        let data = self.serialize_persisted_xml().map_err(|error|
            match error.downcast::<CallbackFailure>() {
                Ok(original) => *original,
                Err(error) => match error.downcast::<std::io::Error>() {
                    Ok(error) => persisted_xml::xml_failure(*error),
                    Err(error) => CallbackFailure::from_boxed(error),
                },
            })?;
        Ok(Some((id, user_id, data)))
    }
    fn removed_from_recents(self: Arc<Self>) -> Result<(), CallbackFailure> {
        let previous = self.prev_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let next = self.next_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(previous) = previous.as_ref() {
            let previous = previous.upgrade().ok_or_else(|| task_boundary("Previous affiliate Task released"))?;
            *previous.next_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = next.clone();
            let next_id = next.as_ref().and_then(Weak::upgrade).map_or(-1, |task| task.task_id());
            previous.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.next_affiliate_task_id = next_id;
        }
        if let Some(next) = next.as_ref() {
            let next = next.upgrade().ok_or_else(|| task_boundary("Next affiliate Task released"))?;
            *next.prev_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = previous.clone();
            let previous_id = previous.as_ref().and_then(Weak::upgrade).map_or(-1, |task| task.task_id());
            next.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.prev_affiliate_task_id = previous_id;
        }
        *self.prev_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self.next_affiliate.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let was_in_recents = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?;
            fields.prev_affiliate_task_id = -1;
            fields.next_affiliate_task_id = -1;
            let was = fields.in_recents;
            if was { fields.in_recents = false; }
            was
        };
        if was_in_recents {
            let task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask> = self.clone();
            self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
                .notify_task_persister_for_finish(&task)?;
        }
        Task::clear_root_process(&self)?;
        self.service.upgrade().ok_or_else(|| task_boundary("Task WMS released"))?
            .snapshot_controller_for_activity()?.notify_task_removed_from_recents(
                self.task_id(), self.user_id_for_ordering()?);
        Ok(())
    }
    fn touch_active_time(&self) -> Result<(), CallbackFailure> {
        let time = native_framework::native_system_clock_client::elapsed_realtime();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.touch_active_time = time;
        Ok(())
    }
    fn top_running_activity_for_result(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        Ok(self.top_running_activity_for_launch(false)?.map(|activity|
            activity as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))
    }
    fn launch_task(self: Arc<Self>) -> Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTask> { self }
    fn root_task(self: Arc<Self>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>, CallbackFailure> {
        Ok(self.root_task_for_launch_ticks().map_err(task_boundary)?)
    }
    fn top_leaf_task(self: Arc<Self>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>, CallbackFailure> {
        Ok(self.top_leaf_task_for_launch()?)
    }
    fn is_uid_present(&self, uid: i32) -> Result<bool, CallbackFailure> {
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            if activity.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid == uid {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn top_non_finishing_activity(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        Ok(self.top_non_finishing_activity_without_overlays()?.map(|activity|
            activity as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))
    }
    fn top_non_finishing_activity_including_overlays(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        Ok(Task::top_non_finishing_activity(self)?.map(|activity|
            activity as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))
    }
    fn top_running_non_delayed_activity(&self,
        not_top: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            let projected: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = activity.clone();
            if !projected.delayed_resume()
                && !not_top.map_or(false, |not_top| std::ptr::eq(Arc::as_ptr(not_top).cast::<()>(), Arc::as_ptr(&projected).cast::<()>()))
                && activity.can_be_top_running()? {
                return Ok(Some(projected));
            }
        }
        Ok(None)
    }
    fn log_create_task(self: Arc<Self>, user_id: i32) -> Result<(), CallbackFailure> {
        let root = self.root_task_for_launch_ticks().map_err(task_boundary)?;
        let display_id = self.display_id_from_container().map_err(task_boundary)?;
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(30004, Some(&[EventItem::Int32(user_id),
            EventItem::Int32(self.task_id()), EventItem::Int32(root.task_id()),
            EventItem::Int32(display_id)]));
        Ok(())
    }
    fn reuse_or_create_home_task(self: Arc<Self>, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>, to_top: bool)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>, CallbackFailure> {
        let activity = Arc::clone(activity).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| task_boundary("Task.reuseOrCreate ActivityRecord class mismatch"))?;
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        let root = self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?;
        let service = self.service.upgrade().ok_or_else(|| task_boundary("Task WMS released"))?;
        if self.activity_type() != ACTIVITY_TYPE_HOME {
            return Err(task_boundary("Task reuse/Builder non-Home placement is not paired"));
        }
        // HOME never satisfies DisplayContent.alwaysCreateRootTask, so even an empty
        // HOME root must create its child Task rather than reuse the root as a leaf.
        let id = atm.next_leaf_task_id_for_user(activity.user_id_for_task()).map_err(task_boundary)?;
        let leaf = Task::new_launch_leaf(&service, &root, &atm, id, &activity,
            activity.intent.clone(), Task::now_wall_millis()).map_err(TaskConstructionFailure::into_callback_failure)?;
        let display = self.display_area_for_launch()?.ok_or_else(|| task_boundary("Task has no TDA"))?
            .display_for_launch()?;
        let position = if to_top { i32::MAX } else { i32::MIN };
        self.attach_home_leaf_child(leaf.clone(), &display, position)?;
        let display_id = display.display_id_for_root();
        let lockscreen = atm.is_keyguard_or_aod_showing(display_id);
        let selected: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = activity;
        let task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask> = leaf.clone();
        if !atm.layout_task_for_launch(&task, &selected, options)? {
            let requested = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?
                .requested_override_configuration().window.bounds;
            if !requested.is_empty() && leaf.is_resizeable_for_info()? && !lockscreen {
                task.set_launch_bounds(requested)?;
            }
        }
        Ok(leaf)
    }
    fn add_activity(self: Arc<Self>, activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let activity = activity.into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| task_boundary("Task.addChild ActivityRecord class mismatch"))?;
        // addOrReparentStartingActivity first evaluates topRunningActivity even
        // for a newly created empty Task. A nonembedded Task is the original
        // parent; an actual embedded candidate requires canEmbedActivity.
        if let Some(top) = self.top_running_activity_for_launch(false)? {
            let candidate = top.task_for_info().map_err(task_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let embedded = candidate.fragment.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or_else(|| task_boundary("TaskFragment superclass not assigned"))?
                .is_embedded;
            if embedded {
                return Err(task_boundary("Starting activity canEmbedActivity is not paired"));
            }
        }
        if let Some(parent) = activity.task_for_info().map_err(task_boundary)? {
            if !Arc::ptr_eq(&parent, &self) {
                return Err(task_boundary("Starting activity reparent from a different Task is not paired"));
            }
        }
        let display = self.display_area_for_launch()?.ok_or_else(|| task_boundary("Task has no TDA"))?
            .display_for_launch()?;
        self.attach_activity_child(activity, &display)
    }
    fn task_info(&self) -> Result<Arc<crate::native_activity_task_manager::TaskDescriptionInfo>, CallbackFailure> {
        self.get_task_info()
    }
    fn is_visible_for_metrics(&self) -> Result<bool, CallbackFailure> {
        Ok(self.get_visibility(None)? != TaskFragmentVisibility::Invisible)
    }
    fn has_activity_to_draw_for_metrics(&self) -> Result<bool, CallbackFailure> {
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            if activity.is_visible_requested_for_metrics() && !activity.is_reported_drawn()
                && !activity.is_finishing() { return Ok(true); }
        }
        Ok(false)
    }
    fn in_multi_window_mode(&self) -> Result<bool, CallbackFailure> {
        let mode = self.windowing_mode_for_launch()?;
        Ok(mode != 0 && mode != 1)
    }
    fn set_launch_bounds(&self, bounds: native_framework::native_rect::Rect) -> Result<(), CallbackFailure> {
        self.request_bounds_original(bounds)
    }
    fn set_last_non_fullscreen_bounds(&self, bounds: native_framework::native_rect::Rect) {
        *self.last_non_fullscreen_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bounds);
    }
    fn move_to_front(self: Arc<Self>, reason: &str,
        selected: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>)
        -> Result<(), CallbackFailure> {
        let selected = selected.map(|task| Arc::clone(task).launch_task()
            .into_wms_task().downcast::<Task>()
            .map_err(|_| task_boundary("Task.moveToFront selected Task class mismatch")))
            .transpose()?;
        self.move_to_front_for_launch(reason, selected.as_ref())
    }
    fn is_top_root_task_in_display_area(&self) -> Result<bool, CallbackFailure> {
        self.is_top_root_task_in_area_for_launch()
    }
    fn collect_existence_change(&self) -> Result<(), CallbackFailure> {
        let transition = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?
            .transition_controller();
        if !transition.is_collecting() { return Ok(()); }
        let task = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transition.collect_transition_participant(task, true)
    }
    fn start_home_activity_locked(self: Arc<Self>, activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        previous_top_root: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
        new_task: bool, is_task_switch: bool,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        let activity = activity.into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| task_boundary("Task.startActivityLocked ActivityRecord class mismatch"))?;
        let previous = previous_top_root.map(|task| Arc::clone(task).launch_task()
            .into_wms_task().downcast::<Task>()
            .map_err(|_| task_boundary("Task.startActivityLocked previous Task class mismatch")))
            .transpose()?;
        self.start_home_activity_locked_for_launch(&activity, previous.as_ref(), new_task,
            is_task_switch, options)
    }
    fn clear_last_paused_activity(&self) -> Result<(), CallbackFailure> {
        Task::clear_last_paused_activity(self)
    }
}

impl Task {
    fn same_organizer_reference(&self)
        -> Option<native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference> {
        self.task_organizer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn created_by_organizer_for_registration(&self) -> bool {
        self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("TaskFragment constructor complete").created_by_organizer
    }
    fn can_be_organized(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent_for_ordering();
        if matches!(parent, Some(AreaParent::TaskDisplayArea(_)))
            || self.created_by_organizer_for_registration() { return Ok(true); }
        match parent {
            Some(AreaParent::Task(parent)) => Ok(parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .created_by_organizer_for_registration()),
            // Java dereferences getParent only after the root/created short circuit.
            None => Err(native_throwable_sdk::null_pointer_failure()),
            _ => Ok(false),
        }
    }
    fn set_task_organizer(&self,
        organizer: Option<native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference>,
        skip_appeared: bool) -> Result<bool, CallbackFailure> {
        let previous = self.same_organizer_reference();
        let equal = match (&previous, &organizer) {
            (None, None) => true,
            (Some(old), Some(new)) => old.binder() == new.binder(),
            _ => false,
        };
        if equal { return Ok(false); }
        let old = std::mem::replace(&mut *self.task_organizer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), organizer);
        drop(old);
        if let Some(previous) = previous {
            let same = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .organized_task_vanished(&previous, same)?;
        }
        // Read the live field after sending vanished: migration/reentrant owner work may
        // have changed it. The new interface was committed before old-surface replacement.
        if self.same_organizer_reference().is_some() {
            if !skip_appeared { self.send_task_appeared_for_drawn()?; }
        } else {
            if let Some(area) = self.display_area_for_info().map_err(task_boundary)? {
                area.remove_launch_root_task(self);
            }
            self.clear_force_hidden_for_organizer()?;
            if self.created_by_organizer_for_registration() {
                self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .remove_immediately_for_finish(&"setTaskOrganizer".to_utf16_vec())?;
            }
        }
        Ok(true)
    }
    fn update_task_organizer_state(&self, skip_appeared: bool) -> Result<bool, CallbackFailure> {
        if self.surface_control().is_none() { return Ok(false); }
        if !self.can_be_organized()? { return self.set_task_organizer(None, false); }
        let organizer = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .task_organizer_reference();
        let current = self.same_organizer_reference();
        if self.created_by_organizer_for_registration() {
            if let (Some(old), Some(new)) = (&current, &organizer) {
                if old.binder() != new.binder() { return Ok(false); }
            }
        }
        self.set_task_organizer(organizer, skip_appeared)
    }
    fn clear_force_hidden_for_organizer(&self) -> Result<(), CallbackFailure> {
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.force_hidden_flags;
        let next = previous & !2;
        if previous == next { return Ok(()); }
        let was_hidden = previous != 0;
        // Original isVisible is evaluated even though clearing this one flag cannot hide.
        let _was_visible = self.get_visibility(None)? != TaskFragmentVisibility::Invisible;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.force_hidden_flags = next;
        let now_hidden = next != 0;
        if was_hidden != now_hidden && self.is_always_on_top_for_ordering()? {
            self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .move_to_front_for_launch("setForceHidden", None)?;
        }
        Ok(())
    }
    fn migrate_organizer_surface(&self) -> Result<(), CallbackFailure> {
        let Some(old) = self.surface_control() else { return Ok(()); };
        // Capture the original getPendingTransaction once. Restore every short lease before
        // setSurfaceControl/sendTaskAppeared/getSyncTransaction can reenter that same owner.
        let pending = self.pending_transaction()?;
        {
            let mut transaction = PendingTransactionLease::new(pending.clone()).map_err(task_boundary)?;
            transaction.transaction().remove(&old)?;
        }
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reset_removed_surface_position();
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut builder = service.make_surface_builder(None).map_err(|error| error.into_callback_failure())?;
        // WindowContainer first requests a container layer; Task's actual
        // setInitialSurfaceControlProperties override changes it to effect
        // and supplies METADATA_TASK_ID before the superclass build.
        let surface = builder.set_container_layer().set_name(&format!("Task={}", self.task_id()))
            .set_effect_layer().set_task_id_metadata(self.task_id())
            .set_callsite("WindowContainer.setInitialSurfaceControlProperties").build()
            .map_err(|error| error.into_callback_failure())?;
        self.set_surface_control(surface.clone());
        // This replacement starts hidden. The visibility recorded for the retired
        // layer cannot suppress the first visibility transaction for the new layer.
        self.last_surface_showing.store(false, Ordering::Relaxed);
        self.send_task_appeared_for_drawn()?;
        // Task.showSurfaceOnCreation is false, before position and optional magnification.
        self.update_organizer_surface_position_non_organized()?;
        let magnification = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.last_magnification_spec();
        if let Some(specification) = magnification {
            let mut sync = PendingTransactionLease::new(self.sync_transaction_for_children()?).map_err(task_boundary)?;
            crate::window_manager::display_area::MagnificationContainer::apply_magnification_spec(
                self, sync.transaction(), &specification)?;
        }
        let parent = self.parent_for_ordering().map(|parent| parent.surface_for_child()).transpose()?.flatten();
        {
            let mut transaction = PendingTransactionLease::new(pending.clone()).map_err(task_boundary)?;
            transaction.transaction().reparent_nullable(&surface, parent.as_deref())?;
        }
        let (relative, layer) = {
            let fields = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fields.last_relative_layer_for_relative(), fields.last_layer_for_relative())
        };
        {
            let mut transaction = PendingTransactionLease::new(pending.clone()).map_err(task_boundary)?;
            if let Some(relative) = relative { transaction.transaction().set_relative_layer(&surface, &relative, layer)?; }
            else { transaction.transaction().set_layer(&surface, layer)?; }
        }
        let mut at = 0;
        loop {
            let children = self.children_for_ordering()?;
            let Some(child) = children.get(at).cloned() else { break; };
            drop(children); at += 1;
            if let Some(child_surface) = child.surface_control() {
                let mut transaction = PendingTransactionLease::new(pending.clone()).map_err(task_boundary)?;
                transaction.transaction().reparent(&child_surface, &surface)?;
            }
        }
        let overlay = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.configuration_overlay();
        if let Some(overlay) = overlay {
            let mut transaction = PendingTransactionLease::new(pending.clone()).map_err(task_boundary)?;
            overlay.set_parent(transaction.transaction(), &surface)?;
        }
        service.schedule_animation_locked()?;
        // Task.migrateToNewSurfaceControl follows the complete superclass
        // migration, including scheduleAnimation, then resets this same Point
        // and updates the crop using the caller's original transaction.
        self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .last_surface_size.set(0, 0);
        self.update_surface_size(pending)
    }
    fn update_surface_size(&self, transaction: Arc<Mutex<Option<Transaction>>>) -> Result<(), CallbackFailure> {
        let Some(surface) = self.surface_control() else { return Ok(()); };
        if self.same_organizer_reference().is_some() { return Ok(()); }
        let (width, height) = if !matches!(self.parent_for_ordering(), Some(AreaParent::Task(_))) {
            let bounds = self.configuration_pair().map_err(task_boundary)?.0.window.bounds;
            (bounds.right.wrapping_sub(bounds.left), bounds.bottom.wrapping_sub(bounds.top))
        } else { (0, 0) };
        let previous = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.last_surface_size;
        if width == previous.x && height == previous.y { return Ok(()); }
        {
            let mut transaction = PendingTransactionLease::new(transaction).map_err(task_boundary)?;
            transaction.transaction().set_window_crop(&surface, width, height)?;
        }
        // Failed setWindowCrop leaves mLastSurfaceSize unchanged.
        self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .last_surface_size.set(width, height);
        Ok(())
    }
    fn update_organizer_surface_position_non_organized(&self) -> Result<(), CallbackFailure> {
        self.update_organizer_surface_position_in(None)
    }
    fn update_organizer_surface_position_in(&self,
        transaction: Option<(&Arc<Mutex<Option<Transaction>>>, &mut Transaction)>) -> Result<(), CallbackFailure> {
        if transaction.is_none() && self.same_organizer_reference().is_some() { return Ok(()); }
        let Some(surface) = self.surface_control() else { return Ok(()); };
        let (previous, previous_rotation, has_leash, controller, configuration, reference) = {
            let fields = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (previous, rotation, leash) = fields.surface_position_state();
            (previous, rotation, leash, fields.transition_controller(), fields.full_configuration(),
                fields.sync_transaction_reference())
        };
        if has_leash { return Ok(()); }
        let display = self.display_content_for_info().map_err(task_boundary)?;
        let bounds = display.as_ref().map(|display| display.closing_changing_bounds_for_container(self))
            .transpose()?.flatten().unwrap_or(configuration.window.bounds);
        let parent = self.parent_for_ordering().map(|parent| parent.configuration_pair())
            .transpose().map_err(task_boundary)?.map(|pair| pair.0);
        let own_rotation = configuration.window.display_rotation;
        let (parent_bounds, rotation) = parent.map_or((native_framework::native_rect::Rect::default(), 0), |parent| {
            let delta = native_framework::delta_rotation(
                own_rotation, parent.window.display_rotation);
            (parent.window.bounds, delta)
        });
        let x = bounds.left.wrapping_sub(parent_bounds.left);
        let y = bounds.top.wrapping_sub(parent_bounds.top);
        if previous == (x, y) && previous_rotation == rotation { return Ok(()); }
        let update = |owner: &Arc<Mutex<Option<Transaction>>>, transaction: &mut Transaction| {
            transaction.set_position(&surface, x as f32, y as f32)?;
            self.with_app_animation_state(|state| state.commit_surface_position(x, y))?;
            if controller.is_shell_transitions_enabled() && !controller.use_shell_transitions_rotation()
                && (rotation != 0 || previous_rotation != 0) {
                let relative = crate::window_manager::display_area::RelativeSurfaceRotation {
                    delta: rotation, display_rotation: own_rotation, parent_bounds,
                };
                relative.apply(transaction, &surface, (x, y), owner, || self.pending_transaction())?;
            }
            self.with_app_animation_state(|state| state.commit_delta_rotation(rotation))
        };
        match transaction {
            Some((owner, transaction)) => update(owner, transaction),
            None => {
                let owner = reference.owner()?;
                let mut transaction = PendingTransactionLease::new(owner.clone()).map_err(task_boundary)?;
                update(&owner, transaction.transaction())
            }
        }
    }
    pub(in crate::window_manager) fn can_affect_system_ui_flags(&self) -> bool {
        self.can_affect_system_ui_flags.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn set_can_affect_system_ui_flags(&self, value: bool) {
        self.can_affect_system_ui_flags.store(value, Ordering::Relaxed);
    }
    /// Original ConfigurationContainer.matchParentBounds: the resolved override
    /// is empty, independently of whether full bounds happen to equal its parent.
    pub(in crate::window_manager) fn match_parent_bounds(&self) -> Result<bool, CallbackFailure> {
        let guard = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = guard.as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?;
        Ok(state.resolved_override_configuration().window.bounds.is_empty())
    }
    /// Original Task query re-reads Token's weak Record after ACC has resolved
    /// its root Task. Visibility and finishing remain live reads on that object.
    pub(in crate::window_manager) fn will_activity_be_visible(&self, token: Option<&binder::SpIBinder>)
        -> Result<bool, CallbackFailure> {
        let Some(record) = crate::native_activity_task_manager::activity_record_for_token_locked(token)?
            else { return Ok(false); };
        if !record.should_be_visible()? { return Ok(false); }
        if record.is_finishing_for_finish() {
            let message = format!("willActivityBeVisible: Returning false, would have returned true for r={}",
                record.activity_record_string()?);
            native_framework::native_log_output::error_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager", &message);
        }
        Ok(!record.is_finishing_for_finish())
    }
    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        let parent = self.parent_for_ordering();
        if let Some(parent) = parent {
            if parent.on_descendant_orientation_changed(requesting)? { return Ok(true); }
        }
        // Re-read getParent after the upward callback; a callback may have reparented this Task.
        let Some(parent) = self.parent_for_ordering() else { return Ok(false); };
        let full = parent.configuration_source_for_tree(TreeMember::Full)?;
        self.on_configuration_changed(&full)?;
        Ok(true)
    }
    pub(in crate::window_manager) fn clear_root_process(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let process = self.root_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(process) = process {
            process.remove_recent_task(self.as_ref());
            let removed = self.root_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(removed);
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_root_process(self: &Arc<Self>, process: Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure> {
        self.clear_root_process()?;
        let intent = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.base_intent.clone();
        if let Some(intent) = intent {
            if intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.flags & 0x0080_0000 == 0 {
                let previous = self.root_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(Arc::clone(&process));
                drop(previous);
                process.add_recent_task(self.clone());
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn remove_activity_child_for_finish(self: &Arc<Self>, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let child: Arc<dyn DisplayAreaObject> = activity.clone();
        if !self.remove_container_child_for_finish(&child)? { return Ok(()); }
        activity.detach_task_parent_for_finish(self)?;
        // TaskFragment.removeChild's screenshot query is dynamic in AOSP.
        if native_framework::native_system_properties::get_int(
            "persist.wm.debug.predictive_back_screenshot", 0).map_err(CallbackFailure::new)? != 0 {
            let key = activity.activity_component_for_input_sink()?.flatten_to_string();
            let removed = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .back_screenshots.remove(&key);
            drop(removed);
        }
        if self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .task_fragment_organizer.is_some() {
            return Err(task_boundary("TaskFragment.getOrganizerProcessIfDifferent removal is not paired"));
        }
        self.after_child_removed_for_finish(&child)
    }

    fn remove_task_child_for_finish(self: &Arc<Self>, task: &Arc<Task>)
        -> Result<(), CallbackFailure> {
        let child: Arc<dyn DisplayAreaObject> = task.clone();
        let created = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.created_by_organizer;
        if created {
            self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .remove_root_task_reference_for_finish(task)?;
        }
        if !self.remove_container_child_for_finish(&child)? { return Ok(()); }
        if !task.is_reparenting_for_task()? {
            task.detach_parent_for_finish(AreaParent::Task(Arc::downgrade(self)))?;
        }
        self.after_child_removed_for_finish(&child)
    }

    fn remove_container_child_for_finish(&self, child: &Arc<dyn DisplayAreaObject>)
        -> Result<bool, CallbackFailure> {
        let removed = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .remove_child(child.as_ref());
        let Some(removed) = removed else {
            let mut message: Vec<u16> = "removeChild: r=".to_utf16_vec();
            message.extend(child.area_name());
            message.extend(" not found in t=".encode_utf16());
            message.extend(self.area_name());
            let _ = native_framework::native_log_output::record_utf16(
                native_framework::native_log_output::SYSTEM, 6,
                crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
            return Ok(false);
        };
        self.adjust_tree_weight(child.tree_weight()?.wrapping_neg())?;
        let children = self.children_for_ordering()?;
        let mut visible = false;
        for child in children.iter().rev() { if child.visible_requested().map_err(task_boundary)? { visible = true; break; } }
        let changed = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.set_visible_requested(visible);
        if changed {
            if let Some(parent) = self.parent_for_ordering() {
                parent.on_child_visible_requested_changed(Some(self))?;
            }
        }
        // Original Task.onChildPositionChanged dispatches even though this child
        // has already been removed, then its contains guard skips layer invalidation.
        self.dispatch_task_info_changed_if_needed(false)?;
        drop(removed);
        Ok(true)
    }

    fn after_child_removed_for_finish(self: &Arc<Self>, child: &Arc<dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        if self.windowing_mode_for_launch()? == 2 {
            return Err(task_boundary("Pinned Task.notifyTaskStackChanged removal is not paired"));
        }
        if !self.children_for_ordering()?.is_empty() {
            if let Some(activity) = self.root_activity_for_stopping()? {
                let never_relinquish = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .never_relinquish_identity;
                let (uid, package, feature) = activity.launch_origin_for_task().map_err(task_boundary)?;
                {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    fields.calling_uid = uid;
                    fields.calling_package = package;
                    fields.calling_feature = feature;
                }
                let no_intent = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.base_intent.is_none();
                if !never_relinquish || no_intent { self.relinquish_identity_from_root_activity(&activity).map_err(task_boundary)?; }
                self.update_task_description()?;
            }
            if self.only_has_task_overlay_activities(true)? {
                return Err(task_boundary("Supervisor positive task-overlay DESTROYING removal is not paired"));
            }
            return Ok(());
        }
        let (reuse, remove_self) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            (fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.reuse_task,
                !fragment.created_by_organizer || fragment.is_removal_requested)
        };
        if !reuse && remove_self {
            let mut reason: Vec<u16> = "removeChild, last child = ".to_utf16_vec();
            reason.extend(child.area_name());
            reason.extend(" in ".encode_utf16());
            reason.extend(self.area_name());
            self.remove_if_possible_for_finish(&reason)?;
        }
        Ok(())
    }

    /// Original TaskFragment.shouldDeferRemoval: a child's exit animation is still running
    /// (legacy isExitAnimationRunningSelfOrChild: TRANSITION|CHILDREN, EXIT_ANIMATING_TYPES).
    fn should_defer_removal(&self) -> Result<bool, CallbackFailure> {
        if self.children_for_ordering()?.is_empty() { return Ok(false); }
        let controller = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?.transition_controller();
        if controller.is_shell_transitions_enabled() {
            return crate::window_manager::transition_participants::has_leaf_in_transition(self, &controller);
        }
        self.is_animating(1 | 4, 1 | 16 | 8)
    }

    pub(in crate::window_manager) fn remove_if_possible_for_finish(self: &Arc<Self>, reason: &[u16])
        -> Result<(), CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        atm.clear_locked_task_for_finish()?;
        if self.should_defer_removal()? { return Ok(()); }
        let children = self.children_for_ordering()?;
        let leaf = !children.iter().any(|child| Arc::clone(child).as_task().is_some());
        self.remove_immediately_for_finish(reason)?;
        if leaf {
            atm.task_change_notifications().notify_task_removed(self.task_id())?;
            // Evaluate after removal: a detached Task has no TaskDisplayArea.
            if let Some(area) = self.display_area_for_launch()? { area.on_leaf_task_removed(self.task_id()); }
        }
        Ok(())
    }

    fn remove_immediately_for_finish(self: &Arc<Self>, reason: &[u16]) -> Result<(), CallbackFailure> {
        if self.removing.swap(true, Ordering::Relaxed) { return Ok(()); }
        crate::window_manager::release_check::removed("Task", self, || format!("#{}", self.task_id()));
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let root_id = self.root_task_for_launch_ticks().map_err(task_boundary)?.task_id();
        let display_id = self.display_id_from_container().map_err(task_boundary)?;
        let _ = write_event_array(31003, Some(&[EventItem::Int32(self.task_id()),
            EventItem::Int32(root_id), EventItem::Int32(display_id), EventItem::StringUtf16(reason)]));
        if self.child_pip_activity.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(task_boundary("Task child-PiP removeRootTask/clearLastParentBeforePip is not paired"));
        }
        self.set_task_organizer(None, false)?;
        let (embedded, organizer, cleared_pip) = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            fragment.is_removal_requested = false;
            (fragment.is_embedded, fragment.task_fragment_organizer.clone(), fragment.cleared_task_for_pip)
        };
        self.reset_adjacent_for_organizer()?;
        if embedded { return Err(task_boundary("WindowOrganizer.cleanUpEmbeddedTaskFragment is not paired")); }
        let execute_transition = cleared_pip && self.visible_requested().map_err(task_boundary)?;
        let display = self.display_content_for_info().map_err(task_boundary)?;
        if let Some(display) = display.as_ref() {
            let identity: Arc<dyn WindowContainerIdentity> = self.clone();
            display.remove_closing_changing_container(identity.as_ref())?;
        }
        let owner = self.sync_transaction_for_children()?;
        let mut transaction = PendingTransactionLease::new(owner).map_err(task_boundary)?;
        let snapshot = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?.freezer_snapshot();
        if let Some(snapshot) = snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction.transaction(), false)?;
            let old = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.take_freezer_snapshot();
            drop(old);
        }
        let leash = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.take_freezer_leash();
        if leash.is_some() { return Err(task_boundary("Task SurfaceFreezer animation-leash loss is not paired")); }
        if let Some(display) = display.as_ref() {
            let identity: Arc<dyn WindowContainerIdentity> = self.clone();
            display.container_unfrozen(identity.as_ref())?;
        }
        while let Some(child) = self.children_for_ordering()?.last().cloned() {
            if let Some(task) = Arc::clone(&child).as_task() {
                task.remove_immediately_for_finish(&"removeTask".to_utf16_vec())?;
            }
            else if let Some(activity) = child.as_activity_record() {
                return Err(task_boundary(format!("Task.removeImmediately live Activity {:?} destroy is not paired", activity.area_name())));
            } else { return Err(task_boundary("Task.removeImmediately unpaired WindowContainer child")); }
        }
        if self.with_dimmer(|dimmer| Ok(dimmer.has_surface()))? {
            let service = self.service_for_app_animation()?;
            self.with_dimmer(|dimmer| dimmer.remove_immediately(&service, transaction.transaction()))?;
        }
        if let Some(surface) = self.surface_control() {
            transaction.transaction().remove(&surface)?;
            let old = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(old);
            self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.reset_removed_surface_position();
            self.service.upgrade().ok_or_else(|| task_boundary("Task WMS released"))?.schedule_animation_locked()?;
        }
        drop(transaction);
        let overlay = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?.layer_state().overlay;
        if let Some(overlay) = overlay {
            overlay.release()?;
            let old = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.take_overlay();
            drop(old);
        }
        if let Some(parent) = self.parent_for_ordering() {
            match parent {
                AreaParent::Task(parent) => parent.upgrade().ok_or_else(|| task_boundary("Task parent released"))?
                    .remove_task_child_for_finish(self)?,
                AreaParent::TaskDisplayArea(parent) => parent.upgrade().ok_or_else(|| task_boundary("TDA parent released"))?
                    .remove_task_child_for_finish(self)?,
                _ => return Err(task_boundary("Task removal parent class is not paired")),
            }
        }
        let count = self.container_removal_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.container_removal_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(|| task_boundary("WindowContainer listener index changed"))?;
            listener.on_removed()?;
        }
        if organizer.is_some() { return Err(task_boundary("TaskFragmentOrganizer.onTaskFragmentVanished is not paired")); }
        if execute_transition {
            if let Some(display) = self.display_content_for_info().map_err(task_boundary)? {
                self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?.add_visibility_layout_reason()?;
                display.execute_app_transition()?;
            }
        }
        if self.parent_for_ordering().is_none() {
            // RecentTasks can still own this detached Task and its launch state.
            self.replace_last_paused_activity(None)?;
            let previous_orientation_source = self.superclass.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?
                .replace_orientation_source(None);
            drop(previous_orientation_source);
        }
        self.removing.store(false, Ordering::Relaxed);
        Ok(())
    }

    pub(in crate::window_manager) fn detach_parent_for_finish(self: &Arc<Self>, old: AreaParent)
        -> Result<(), CallbackFailure> {
        let display = self.display_content_for_info().map_err(task_boundary)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.prev_display_id =
            display.as_ref().map_or(INVALID_DISPLAY, |display| display.display_id_for_root());
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(parent);
        let sync_state = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?.sync_state();
        if self.layer_state()?.has_animator_leash() {
            return Err(task_boundary("Task setParent(null) SurfaceAnimator.cancelAnimation is not paired"));
        }
        if sync_state != 0 {
            self.sync_reparent_for_task(Some(&old), None)?;
        }
        // Original cleanUpResourcesForDestroy sees the already-null parent and
        // reenters removeIfPossible; mRemoving prevents a second immediate removal.
        if self.children_for_ordering()?.is_empty() {
            self.save_launching_state_if_needed_for_finish()?;
            let (voice, auto_remove) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
                (fields.voice_session.clone(), fields.auto_remove_recents)
            };
            if voice.is_some() { return Err(task_boundary("VoiceSession.taskFinished is not paired")); }
            if auto_remove || !self.has_been_visible.load(Ordering::Relaxed) {
                let task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask> = self.clone();
                self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?.remove_recent_task_for_finish(task)?;
            }
            self.remove_if_possible_for_finish(&"cleanUpResourcesForDestroy".to_utf16_vec())?;
        }
        if self.task_organizer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(task_boundary("Task.updateTaskOrganizerState detached organizer is not paired"));
        }
        if display.is_some() {
            self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.clear_display_content();
            self.service.upgrade().ok_or_else(|| task_boundary("Task WMS released"))?.request_traversal_locked()?;
        }
        if let AreaParent::Task(parent) = old {
            let parent = parent.upgrade().ok_or_else(|| task_boundary("Old Task parent released"))?;
            for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
                parent.cleanup_activity_references_for_finish(&activity)?;
            }
            if parent.windowing_mode_for_launch()? == 2 {
                return Err(task_boundary("Root.notifyActivityPipModeChanged task removal is not paired"));
            }
        }
        self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?
            .update_uids_present_on_display().map_err(task_boundary)?;
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            activity.update_animating_activity_registry(Some(self))?;
        }
        Ok(())
    }

    fn save_launching_state_if_needed_for_finish(&self) -> Result<(), CallbackFailure> {
        if !self.task_children_top_down().map_err(task_boundary)?.is_empty() { return Ok(()); }
        if !self.has_been_visible.load(Ordering::Relaxed) { return Ok(()); }
        if !matches!(self.windowing_mode_for_launch()?, 1 | 5) { return Ok(()); }
        // The original null-parent cleanup invokes this after setParent(null), so the
        // actual TDA query is null; a detached Task must not save through its old TDA.
        let Some(area) = self.display_area_for_info().map_err(task_boundary)? else { return Ok(()); };
        if area.configuration_pair().map_err(task_boundary)?.0.window.windowing_mode != 5 {
            return Ok(());
        }
        Err(task_boundary("LaunchParamsPersister.saveTask visible freeform task is not paired"))
    }
    pub(in crate::window_manager) fn animating_registry(&self)
        -> Arc<crate::window_manager::animating_activity_registry::AnimatingActivityRegistry> {
        self.animating_activity_registry.clone()
    }
    pub(in crate::window_manager) fn on_activity_state_changed_for_finish(&self, activity: &Arc<ActivityRecord>,
        state: crate::window_manager::activity_record::ActivityRecordLifecycle, reason: &str) -> Result<(), CallbackFailure> {
        let resumed = {
            let fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            fragment.resumed_activity.as_ref().map_or(false, |row| Arc::ptr_eq(row, activity))
        };
        if resumed && state != crate::window_manager::activity_record::ActivityRecordLifecycle::Resumed {
            self.set_resumed_activity(None, &format!("{reason} - onActivityStateChanged"))?;
        }
        if state == crate::window_manager::activity_record::ActivityRecordLifecycle::Resumed {
            self.set_resumed_activity(Some(activity.clone()),
                &format!("{reason} - onActivityStateChanged"))?;
            // Re-read record.getTask only AFTER the same Supervisor/APP/DWPC
            // callbacks above. Reparenting is not replaced by this old `self`.
            let task = activity.task_for_info().map_err(task_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask> = task;
            self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
                .add_recent_task_for_start(task)?;
        }
        // Original organizer-process selection follows the state/recents
        // callbacks; no early captured organizer or short field guard spans them.
        let organizer = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .task_fragment_organizer.clone();
        if organizer.is_some() {
            return Err(task_boundary("TaskFragment organizer process state update receiver is not paired"));
        }
        Ok(())
    }

    pub(in crate::window_manager) fn clear_last_paused_activity_if_same(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let removed = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            if fragment.last_paused_activity.as_ref().map_or(false, |last| Arc::ptr_eq(last, activity)) {
                fragment.last_paused_activity.take()
            } else { None }
        };
        drop(removed);
        Ok(())
    }
    pub(in crate::window_manager) fn in_remove_task(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.in_remove_task)
    }
    pub(in crate::window_manager) fn task_view_for_app_transition(&self) -> Result<bool, CallbackFailure> {
        if self.remove_with_task_organizer.load(Ordering::Relaxed) { return Ok(true); }
        match self.parent_for_ordering() {
            Some(AreaParent::Task(parent)) => Ok(parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .remove_with_task_organizer.load(Ordering::Relaxed)),
            _ => Ok(false),
        }
    }
    pub(in crate::window_manager) fn remove_with_organizer_for_app_transition(&self) -> bool {
        self.remove_with_task_organizer.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn ready_for_app_transition(&self) -> Result<bool, CallbackFailure> {
        let (organized, removal, embedded, cleared_pip) = {
            let guard = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = guard.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fields.task_fragment_organizer.is_some(), fields.is_removal_requested,
                fields.is_embedded, fields.cleared_task_for_pip)
        };
        if !organized { return Ok(true); }
        if self.top_non_finishing_activity()?.is_some() || removal { return Ok(true); }
        if embedded && self.windowing_mode_for_launch()? == 2 { return Ok(true); }
        if cleared_pip && !self.visible_requested().map_err(task_boundary)? { return Ok(true); }
        Ok(false)
    }
    pub(in crate::window_manager) fn has_voice_session_for_app_transition(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.voice_session.is_some())
    }
    pub(in crate::window_manager) fn app_animation_position(&self) -> Result<(i32, i32), CallbackFailure> {
        let point = self.relative_position_for_info().map_err(task_boundary)?;
        Ok((point.x, point.y))
    }
    pub(in crate::window_manager) fn with_app_animation_state<R>(&self,
        operation: impl FnOnce(&mut crate::window_manager::display_area::WindowContainerState) -> R)
        -> Result<R, CallbackFailure> {
        Ok(operation(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
    pub(in crate::window_manager) fn service_for_app_animation(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn update_position_after_app_leash(&self, owner: &Arc<Mutex<Option<Transaction>>>,
        transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.update_organizer_surface_position_in(Some((owner, transaction)))
    }
    pub(in crate::window_manager) fn app_animation_owner(&self) -> Result<crate::window_manager::surface_animator::AnimationOwner, CallbackFailure> {
        crate::window_manager::surface_animator::AnimationOwner::new(self.self_reference.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    pub(in crate::window_manager) fn launch_task_behind_for_app_animation(&self) -> Result<bool, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.launch_task_behind_for_app_animation())
    }
    pub(in crate::window_manager) fn set_app_animation_bounds_layer(&self, needed: bool) -> Result<(), CallbackFailure> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_app_animation_bounds_layer(needed);
        Ok(())
    }
    pub(in crate::window_manager) fn cancel_app_transition_animation(&self) -> Result<(), CallbackFailure> {
        let values = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.animation_cancel_values();
        let mut index = 0;
        loop {
            let source = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.animation_source_at(index);
            let Some(source) = source else { break; };
            source.on_animation_finished(values.animation_type, values.animation.as_deref())?;
            index += 1;
        }
        let sources = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clear_animation_sources();
        drop(sources);
        if let Some(display) = self.display_for_app_animation()? {
            display.on_container_animation_finished(self, values.animation_type)?;
        }
        let owner = self.with_app_animation_state(|state| state.sync_transaction_reference())?.owner()?;
        self.app_animation_owner()?.cancel(owner, false)?;
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.schedule_animation_locked()?;
        self.unfreeze_for_child_visibility()
    }
    pub(in crate::window_manager) fn display_for_app_animation(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.display_content_for_info().map_err(task_boundary)
    }
    pub(in crate::window_manager) fn app_animation_frames(&self, frame: &mut native_framework::native_rect::Rect,
        insets: &mut native_framework::native_rect::Rect, stable: &mut native_framework::native_rect::Rect,
        surface: &mut native_framework::native_rect::Rect) -> Result<(), CallbackFailure> {
        if self.adjacent_task_for_system_bars()?.is_some() {
            return self.default_app_animation_frames(frame, insets, stable, surface);
        }
        if let Some(activity) = self.top_visible_activity_for_touch()? {
            if let Some(window) = activity.find_main_window(true)? {
                return window.window.app_animation_frames(frame, insets, stable, surface);
            }
        }
        self.default_app_animation_frames(frame, insets, stable, surface)
    }
    fn default_app_animation_frames(&self, frame: &mut native_framework::native_rect::Rect,
        insets: &mut native_framework::native_rect::Rect, stable: &mut native_framework::native_rect::Rect,
        surface: &mut native_framework::native_rect::Rect) -> Result<(), CallbackFailure> {
        let info = self.display_for_app_animation()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_info_for_policy().map_err(task_boundary)?;
        *frame = native_framework::native_rect::Rect { left: 0, top: 0, right: info.app_width, bottom: info.app_height };
        *insets = native_framework::native_rect::Rect::default();
        *stable = native_framework::native_rect::Rect::default();
        *surface = native_framework::native_rect::Rect::default();
        Ok(())
    }
    pub(in crate::window_manager) fn is_embedded_fragment(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.is_embedded)
    }
    pub(in crate::window_manager) fn aligns_activity_locale(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?
            .align_activity_locale_with_task)
    }
    pub(in crate::window_manager) fn real_activity_for_configuration(&self) -> Result<Option<ComponentName>, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.real_activity.clone())
    }
    pub(in crate::window_manager) fn organized_fragment_for_configuration(self: &Arc<Self>)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        if self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .task_fragment_organizer.is_some() { return Ok(Some(self.clone())); }
        match self.parent_for_ordering() {
            Some(AreaParent::Task(parent)) => parent.upgrade()
                .ok_or_else(|| task_boundary("TaskFragment parent released"))?
                .organized_fragment_for_configuration(),
            _ => Ok(None),
        }
    }
    pub(in crate::window_manager) fn fills_parent_for_configuration(&self) -> Result<bool, CallbackFailure> {
        Ok(self.windowing_mode_for_launch()? == 1 || self.match_parent_bounds()?)
    }
    pub(in crate::window_manager) fn has_organized_task_fragment_for_visibility(&self)
        -> Result<bool, CallbackFailure> {
        if self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .task_fragment_organizer.is_some() { return Ok(true); }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match parent {
            Some(AreaParent::Task(parent)) => parent.upgrade()
                .ok_or_else(|| task_boundary("TaskFragment parent released during organizer query"))?
                .has_organized_task_fragment_for_visibility(),
            _ => Ok(false),
        }
    }
    pub(in crate::window_manager) fn activity_below(&self, activity: &ActivityRecord)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let rows = self.activities_top_to_bottom().map_err(task_boundary)?;
        Ok(rows.iter().position(|row| std::ptr::eq(row.as_ref(), activity))
            .and_then(|index| rows.get(index + 1)).cloned())
    }
    /// Original getActivity(!finishing, boundary, false, true). The caller holds
    /// mGlobalLock; this traversal reads the original physical children, not another tree.
    pub(in crate::window_manager) fn nonfinishing_activity_below(&self, activity: &ActivityRecord)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let rows = self.activities_top_to_bottom().map_err(task_boundary)?;
        let Some(index) = rows.iter().position(|row| std::ptr::eq(row.as_ref(), activity))
            else { return Ok(None); };
        Ok(rows.into_iter().skip(index + 1).find(|record| !record.is_finishing()))
    }

    /// Original task.getParent().getActivityBelow(boundary). Read each live child at
    /// its traversal point and retain the same objects, without an alternate Task tree.
    pub(in crate::window_manager) fn activity_below_in_parent_for_starting_window(&self,
        activity: &ActivityRecord) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let parent: Arc<dyn DisplayAreaObject> = match parent {
            AreaParent::Task(parent) => parent.upgrade()
                .ok_or_else(|| task_boundary("Task parent released during starting-window query"))?,
            AreaParent::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| task_boundary("TaskDisplayArea parent released during starting-window query"))?,
            AreaParent::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| task_boundary("DisplayArea parent released during starting-window query"))?,
            _ => return Err(task_boundary("Task starting-window parent class is not paired")),
        };
        fn below(parent: &Arc<dyn DisplayAreaObject>, boundary: &ActivityRecord,
            boundary_found: &mut bool) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
            let count = parent.animation_children()?.len();
            for index in (0..count).rev() {
                let child = parent.animation_children()?.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if let Some(record) = child.clone().as_activity_record() {
                    if *boundary_found { return Ok(Some(record)); }
                    if std::ptr::eq(record.as_ref(), boundary) { *boundary_found = true; }
                } else if let Some(record) = below(&child, boundary, boundary_found)? {
                    return Ok(Some(record));
                }
            }
            Ok(None)
        }
        below(&parent, activity, &mut false)
    }

    pub(in crate::window_manager) fn has_other_non_finishing_activity_for_starting_window(&self,
        activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        Ok(self.find_activity_top_down_for_visibility(&mut |candidate|
            Ok(!candidate.is_finishing() && !std::ptr::eq(candidate.as_ref(), activity)))?.is_some())
    }
    pub(in crate::window_manager) fn finishing_activity_changed(&self) -> Result<(), CallbackFailure> {
        if self.is_clearing_to_reuse_task()? && self.top_non_finishing_activity()?.is_none() {
            self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.cleared_task_for_reuse = true;
        }
        self.send_fragment_info_changed_for_finish()
    }
    pub(in crate::window_manager) fn send_fragment_info_changed_for_finish(&self) -> Result<(), CallbackFailure> {
        let organizer = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.task_fragment_organizer.clone();
        if organizer.is_some() { return Err(task_boundary("TaskFragment organized infoChanged receiver is not paired")); }
        Ok(())
    }
    pub(in crate::window_manager) fn cleanup_activity_references_for_finish(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let (removed, resumed) = {
            let mut fields = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            let removed = if fields.pausing_activity.as_ref().map_or(false, |row| Arc::ptr_eq(row, activity)) {
                fields.pausing_activity.take()
            } else { None };
            (removed, fields.resumed_activity.as_ref().map_or(false, |row| Arc::ptr_eq(row, activity)))
        };
        drop(removed);
        if resumed { self.set_resumed_activity(None, "cleanUpActivityReferences")?; }
        activity.remove_timeouts_for_finish()
    }

    // TaskFragment's member is changed before Supervisor/DWPC callbacks. The additional
    // Rust field borrow never covers those callbacks or the old Record's final release.
    fn set_resumed_activity(&self, activity: Option<Arc<ActivityRecord>>, reason: &str)
        -> Result<(), CallbackFailure> {
        let (unchanged, was_inactive) = {
            let fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            (match (&fragment.resumed_activity, &activity) {
                (None, None) => true,
                (Some(previous), Some(next)) => Arc::ptr_eq(previous, next),
                _ => false,
            }, fragment.resumed_activity.is_none())
        };
        if unchanged { return Ok(()); }
        if activity.is_some() && was_inactive {
            crate::native_activity_task_manager::ActivityTaskStarterTask::touch_active_time(self)?;
        }
        let previous = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            std::mem::replace(&mut fragment.resumed_activity, activity.clone())
        };
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        atm.update_top_resumed_activity_if_needed(reason)?;
        match activity {
            None => {
                // Unchanged(null,null) has already returned, hence prevR is non-null here.
                if let Some(previous) = previous.as_ref() {
                    if let Some(display) = previous.display_for_record_nullable()? {
                        if display.focused_root_task_for_launch()?.is_none() {
                            display.on_running_activity_changed_for_removal()?;
                        }
                    }
                }
            }
            Some(activity) => activity.display_for_record_nullable()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .on_running_activity_changed_for_removal()?,
        }
        drop(previous);
        Ok(())
    }

    pub(in crate::window_manager) fn pausing_activity(&self) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        Ok(self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.pausing_activity.clone())
    }

    pub(in crate::window_manager) fn awake_from_sleeping(&self) -> Result<(), CallbackFailure> {
        if let Some(pausing) = self.pausing_activity()? {
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM,
                "ActivityTaskManager", "awakeFromSleeping: previously pausing activity didn't pause");
            crate::native_activity_task_manager::ActivityIdleRecord::activity_paused(pausing, true)?;
        }
        Ok(())
    }

    // Task.java3023: descendants' actual SurfaceAnimator state, then this same
    // Task's transient-hide membership. Player absence is not substituted for
    // the first predicate, nor does a process-wide Recents flag identify a Task.
    pub(in crate::window_manager) fn is_animating_by_recents_for_finish(&self) -> Result<bool, CallbackFailure> {
        if self.is_animating(4 /* CHILDREN */, 8 /* ANIMATION_TYPE_RECENTS */)? {
            return Ok(true);
        }
        self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
            .get_transition_controller().is_task_in_transient_hide(self).map_err(task_boundary)
    }

    fn replace_pausing_activity(&self, activity: Option<Arc<ActivityRecord>>)
        -> Result<(), CallbackFailure> {
        let previous = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            std::mem::replace(&mut fragment.pausing_activity, activity)
        };
        drop(previous);
        Ok(())
    }

    fn replace_last_paused_activity(&self, activity: Option<Arc<ActivityRecord>>)
        -> Result<(), CallbackFailure> {
        let previous = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            std::mem::replace(&mut fragment.last_paused_activity, activity)
        };
        drop(previous);
        Ok(())
    }

    pub(in crate::window_manager) fn resumed_activity_for_pause(&self) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fragment.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .resumed_activity.clone())
    }

    pub(in crate::window_manager) fn start_pausing(&self, user_leaving: bool, ui_sleeping: bool,
        resuming: Option<&Arc<ActivityRecord>>, reason: &str) -> Result<bool, CallbackFailure> {
        // hasDirectChildActivities precedes even the pending-pause warning.
        if !self.children_for_ordering()?.iter().any(|child| Arc::clone(child).as_activity_record().is_some()) {
            return Ok(false);
        }
        let root = self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?;
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        if let Some(pausing) = self.pausing_activity()? {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_output::SYSTEM,
                "ActivityTaskManager", &format!("Going to pause when pause is already pending for {:?}",
                    pausing.token)).map_err(|failure| failure.into_callback_failure())?;
            if !self.should_sleep_activities_for_info().map_err(task_boundary)? {
                self.complete_pause_for_finish(false, resuming)?;
            }
        }
        let Some(previous) = self.resumed_activity_for_pause()? else {
            if resuming.is_none() {
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_output::SYSTEM,
                    "ActivityTaskManager", "Trying to pause when nothing is resumed")
                    .map_err(|failure| failure.into_callback_failure())?;
                root.resume_focused_tasks_for_launch(None, None, None, false)?;
            }
            return Ok(false);
        };
        if resuming.map_or(false, |resuming| Arc::ptr_eq(&previous, resuming)) {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_output::SYSTEM,
                "ActivityTaskManager", "Trying to pause activity that is in process of being resumed")
                .map_err(|failure| failure.into_callback_failure())?;
            return Ok(false);
        }
        // The phone fullscreen path has no auto-PiP producer. Keep the existing
        // explicit boundary for a PiP-capable outgoing activity before changing its state.
        if resuming.is_some() && previous.supports_picture_in_picture()? {
            return Err(task_boundary("TaskFragment startPausing PiP entry policy is not paired"));
        }
        self.replace_pausing_activity(Some(previous.clone()))?;
        self.replace_last_paused_activity(Some(previous.clone()))?;
        if !previous.is_finishing() && previous.is_no_history_for_pause() {
            atm.add_no_history_activity_for_pause(previous.clone());
        }
        previous.set_state_for_finish(crate::window_manager::activity_record::ActivityRecordLifecycle::Pausing,
            "startPausingLocked")?;
        let task = previous.task_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_activity_task_manager::ActivityTaskStarterTask::touch_active_time(task.as_ref())?;
        atm.update_cpu_stats_for_pause()?;
        let pause_immediately = if let Some(resuming) = resuming {
            resuming.occludes_parent_for_visibility(false)?;
            resuming.resumes_while_pausing()
        } else { false };
        if previous.attached_to_process()? {
            if let Err((failure, exception)) = previous.schedule_pause_transaction(user_leaving,
                pause_immediately, false, reason) {
                if !exception { return Err(failure); }
                let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
                let message: Vec<u16> = "Exception thrown during pause".to_utf16_vec();
                if let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) {
                    unsafe { native_framework::native_log_output::write_exception_utf16(
                        native_framework::native_log_output::SYSTEM, 5, &tag, &message, readout) }
                        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                } else {
                    let fallback: Vec<u16> = format!("Exception thrown during pause: {failure}").to_utf16_vec();
                    native_framework::native_log_output::record_utf16(
                        native_framework::native_log_output::SYSTEM, 5, &tag, &fallback);
                }
                self.replace_pausing_activity(None)?;
                self.replace_last_paused_activity(None)?;
                let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = previous.clone();
                atm.remove_no_history_activity_for_finish(&projection);
            }
        } else {
            self.replace_pausing_activity(None)?;
            self.replace_last_paused_activity(None)?;
            let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = previous.clone();
            atm.remove_no_history_activity_for_finish(&projection);
        }
        if !(ui_sleeping || atm.is_sleeping() || atm.is_shutting_down_for_resume()?) {
            atm.acquire_launch_wake_lock_for_pause()?;
        }
        if self.pausing_activity()?.is_some() {
            if !ui_sleeping { previous.change_key_dispatching_for_pause(true)?; }
            if pause_immediately {
                self.complete_pause_for_finish(false, resuming)?;
                return Ok(false);
            }
            previous.schedule_pause_timeout()?;
            if !ui_sleeping { atm.get_transition_controller().set_activity_start_ready(self, false)?; }
            Ok(true)
        } else {
            if resuming.is_none() { root.resume_focused_tasks_for_launch(None, None, None, false)?; }
            Ok(false)
        }
    }

    pub(in crate::window_manager) fn should_sleep_or_shut_down_for_finish(&self) -> Result<bool, CallbackFailure> {
        Ok(self.should_sleep_activities_for_info().map_err(task_boundary)?
            || self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
                .is_shutting_down_for_resume()?)
    }

    pub(in crate::window_manager) fn configuration_will_change(&self) -> bool {
        self.config_will_change.load(Ordering::Acquire)
    }

    /// TaskFragment.handleAppDied uses the actual app of each live pausing/last-paused Record.
    pub(in crate::window_manager) fn handle_app_died_for_activity(&self,
        process: &Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>)
        -> Result<bool, CallbackFailure> {
        let mut pausing_died = false;
        if self.pausing_activity()?.as_ref().and_then(|record| record.process_for_launch_power())
            .as_ref().map_or(false, |app| Arc::ptr_eq(app, process)) {
            self.replace_pausing_activity(None)?;
            pausing_died = true;
        }
        let last = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment fields not assigned"))?
            .last_paused_activity.clone();
        if last.as_ref().and_then(|record| record.process_for_launch_power())
            .as_ref().map_or(false, |app| Arc::ptr_eq(app, process)) {
            self.replace_last_paused_activity(None)?;
        }
        Ok(pausing_died)
    }

    pub(in crate::window_manager) fn complete_pause_for_finish(&self, resume_next: bool,
        resuming: Option<&Arc<ActivityRecord>>) -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?;
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        let mut previous = self.pausing_activity()?;
        if let Some(record) = previous.as_ref() {
            record.set_will_close_or_enter_pip(false);
            let was_stopping = record.lifecycle_for_pause() == Some(ActivityRecordLifecycle::Stopping);
            record.set_state_for_finish(ActivityRecordLifecycle::Paused, "completePausedLocked")?;
            if record.is_finishing() {
                previous = record.complete_finishing_for_finish(false, "completePausedLocked")?;
            } else if record.attached_to_process()? {
                if record.defer_relaunch_until_paused_for_finish() {
                    record.relaunch_after_pause()?;
                } else if was_stopping {
                    record.set_state_for_finish(ActivityRecordLifecycle::Stopping, "completePausedLocked")?;
                } else if !record.is_visible_requested() || self.should_sleep_or_shut_down_for_finish()? {
                    record.set_defer_hiding_client_for_pause(false)?;
                    record.add_to_stopping_for_finish(true, false, "completePauseLocked")?;
                }
            } else { previous = None; }
            if let Some(record) = previous.as_ref() { record.stop_freezing_screen_after_pause(true)?; }
            self.replace_pausing_activity(None)?;
        }
        if resume_next {
            let top = root.top_focused_root_task_for_launch()?;
            if let Some(top) = top.as_ref() {
                if !top.should_sleep_or_shut_down_for_finish()? {
                    root.resume_focused_tasks_for_launch(Some(top), previous.as_ref(), None, false)?;
                } else {
                    let running = top.top_running_activity_for_launch(false)?;
                    if running.is_none() || previous.as_ref().map_or(false, |previous|
                        running.as_ref().map_or(false, |running| !Arc::ptr_eq(previous, running))) {
                        root.resume_focused_tasks_for_launch(None, None, None, false)?;
                    }
                }
            } else { root.resume_focused_tasks_for_launch(None, None, None, false)?; }
        }
        if let Some(record) = previous.as_ref() { record.change_key_dispatching_for_pause(false)?; }
        root.ensure_activity_visibility(resuming, 0, false, true)?;
        if atm.app_visibilities_changed_since_last_pause()
            || self.display_area_for_launch()?.as_ref().map_or(false, |area| area.has_pinned_task()) {
            atm.notify_task_stack_changed_for_pause()?;
            atm.set_app_visibilities_changed_since_last_pause(false);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn is_focused_root_task_on_display(&self) -> Result<bool, CallbackFailure> {
        let Some(display) = self.display_content_for_info().map_err(task_boundary)? else { return Ok(false); };
        Ok(display.focused_root_task_for_launch()?.as_ref()
            .map_or(false, |root| std::ptr::eq(root.as_ref(), self)))
    }
    /// Original Task.shouldIgnoreInput's TV/PiP/focus short-circuit sequence.
    pub(in crate::window_manager) fn should_ignore_input_for_window(&self) -> Result<bool, CallbackFailure> {
        if !self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
            .has_leanback_feature_for_window()? {
            return Ok(false);
        }
        if self.current_windowing_mode_for_info().map_err(task_boundary)? != 2 { return Ok(false); }
        Ok(!self.is_focused_root_task_on_display()?)
    }
    pub(in crate::window_manager) fn is_clearing_to_reuse_task(&self) -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fields| fields.reuse_task).ok_or_else(|| task_boundary("Task fields not assigned"))
    }

    pub(in crate::window_manager) fn top_non_finishing_activity(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        Ok(self.activities_top_to_bottom().map_err(task_boundary)?.into_iter()
            .find(|activity| !activity.is_finishing()))
    }

    pub(in crate::window_manager) fn activity_above(&self, activity: &ActivityRecord)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let rows = self.activities_top_to_bottom().map_err(task_boundary)?;
        let Some(index) = rows.iter().position(|row| std::ptr::eq(row.as_ref(), activity)) else {
            return Ok(None);
        };
        Ok(index.checked_sub(1).map(|index| Arc::clone(&rows[index])))
    }

    pub(in crate::window_manager) fn only_has_task_overlay_activities(&self, include_finishing: bool)
        -> Result<bool, CallbackFailure> {
        let mut count = 0;
        for child in self.children_for_ordering()?.into_iter().rev() {
            let Some(activity) = child.as_activity_record() else { return Ok(false); };
            if !include_finishing && activity.is_finishing() { continue; }
            if !activity.is_task_overlay() { return Ok(false); }
            count += 1;
        }
        Ok(count > 0)
    }

    /// Original forAllActivities traversal used after finishIfPossible. A child
    /// visibility callback may detach or reorder later children; re-read each
    /// index on the same list instead of visiting a pre-call Activity snapshot.
    pub(in crate::window_manager) fn prepare_hide_transition_for_task_overlays(&self)
        -> Result<(), CallbackFailure> {
        let count = self.children_for_ordering()?.len();
        for index in (0..count).rev() {
            let child = self.children_for_ordering()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if let Some(activity) = Arc::clone(&child).as_activity_record() {
                activity.prepare_activity_hide_transition_if_overlay()?;
            } else if let Some(task) = child.as_task() {
                task.prepare_hide_transition_for_task_overlays()?;
            } else {
                return Err(task_boundary("TaskFragment activity traversal reached an unpaired child"));
            }
        }
        Ok(())
    }

    fn next_focusable_task(self: &Arc<Self>, allow_self: bool)
        -> Result<Option<Arc<Task>>, CallbackFailure> {
        // WindowContainer.getTask traverses children top-to-bottom and Task then tests itself.
        fn find(children: Vec<Arc<dyn DisplayAreaObject>>, current: &Task, allow_self: bool)
            -> Result<Option<Arc<Task>>, CallbackFailure> {
            for child in children.into_iter().rev() {
                if let Some(task) = Arc::clone(&child).as_task() {
                    if let Some(found) = find(task.children_for_ordering()?, current, allow_self)? {
                        return Ok(Some(found));
                    }
                    if (allow_self || !std::ptr::eq(task.as_ref(), current))
                        && task.is_focusable_and_visible_for_launch()? { return Ok(Some(task)); }
                } else if let Some(area) = child.as_task_display_area() {
                    if let Some(found) = find(area.child_snapshot(), current, allow_self)? {
                        return Ok(Some(found));
                    }
                }
            }
            Ok(None)
        }
        let Some(parent) = self.parent_for_ordering() else { return Ok(None); };
        let (children, parent_task) = match parent {
            AreaParent::Task(parent) => {
                let parent = parent.upgrade().ok_or_else(|| task_boundary("Task parent released"))?;
                (parent.children_for_ordering()?, Some(parent))
            }
            AreaParent::TaskDisplayArea(parent) => (parent.upgrade()
                .ok_or_else(|| task_boundary("TaskDisplayArea parent released"))?.child_snapshot(), None),
            _ => return Err(task_boundary("Task focus parent class is not paired")),
        };
        if let Some(found) = find(children, self, allow_self)? { return Ok(Some(found)); }
        if let Some(parent) = parent_task {
            if (allow_self || !Arc::ptr_eq(&parent, self)) && parent.is_focusable_and_visible_for_launch()? {
                return Ok(Some(parent));
            }
            return parent.next_focusable_task(allow_self);
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn adjust_focus_to_next_task(self: &Arc<Self>, reason: &str,
        allow_self: bool, move_display_to_top: bool) -> Result<Option<Arc<Task>>, CallbackFailure> {
        let root = self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?;
        let next = match self.next_focusable_task(allow_self)? {
            Some(next) => Some(next),
            None => root.next_focusable_root_task(self, !allow_self)?,
        };
        let Some(next) = next else {
            if let Some(area) = self.display_area_for_launch()? { area.clear_preferred_focusable_task(); }
            return Ok(None);
        };
        let next_root = next.root_task_for_launch_ticks().map_err(task_boundary)?;
        if !move_display_to_top {
            let mut current = next;
            while let Some(parent) = current.parent_for_ordering() {
                parent.position_child(current.clone(), i32::MAX, false)?;
                match parent {
                    AreaParent::Task(parent) => current = parent.upgrade()
                        .ok_or_else(|| task_boundary("Focus parent Task released"))?,
                    _ => break,
                }
            }
            return Ok(Some(next_root));
        }
        let my_reason = format!("{reason} adjustFocusToNextFocusableTask");
        let top = next.top_running_activity_for_launch(false)?;
        if next.activity_type() == ACTIVITY_TYPE_HOME
            && top.as_ref().map_or(true, |top| !top.is_visible_requested()) {
            let area = next.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            area.move_home_activity_to_top(&my_reason)?;
            return Ok(Some(next_root));
        }
        next.move_to_front_for_launch(&my_reason, None)?;
        if next_root.top_resumed_activity()?.is_some() {
            self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
                .update_top_resumed_activity_if_needed(reason)?;
        }
        Ok(Some(next_root))
    }
    pub(in crate::window_manager) fn bounds_for_metrics(&self) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        Ok(self.configuration_pair().map_err(task_boundary)?.0.window.bounds)
    }
    pub(in crate::window_manager) fn previous_display_id_for_focus(&self) -> Result<i32, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fields| fields.prev_display_id).ok_or_else(|| task_boundary("Task fields not assigned"))
    }
    pub(in crate::window_manager) fn is_in_resume_top_activity(&self) -> bool {
        self.in_resume_top_activity.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn task_id_for_launch(&self) -> i32 { self.task_id() }

    pub(in crate::window_manager) fn save_activity_icon(&self, create_time: i64,
        bitmap: Arc<native_framework::native_bitmap::Bitmap>) -> Result<Vec<u16>, CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        atm.save_task_description_icon(self.task_id(), self.user_id_for_ordering()?, create_time, bitmap)
    }
    pub(in crate::window_manager) fn user_for_snapshot(&self) -> Result<i32, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fields| fields.user_id).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn on_task_snapshot_changed(&self,
        snapshot: Arc<native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot>)
        -> Result<(), CallbackFailure> {
        use native_framework::native_graphics_point_client::Point;
        let task_size = snapshot.task_size.map(|[x, y]| Arc::new(Mutex::new(Point::new(x, y))));
        let content_insets = snapshot.content_insets.map(|insets| Arc::new(Mutex::new(insets)));
        let buffer_size = match snapshot.buffer.as_ref() {
            Some(buffer) => Some(Arc::new(Mutex::new(Point::new(buffer.width()?, buffer.height()?)))),
            None => None,
        };
        let data = Arc::new(PersistedTaskSnapshotData { task_size, content_insets, buffer_size });
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            std::mem::replace(&mut fields.snapshot_data, data)
        };
        drop(retired);
        self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS retired"))?
            .task_change_notifications().notify_task_snapshot_changed(self.task_id(), snapshot)
    }
    pub(in crate::window_manager) fn description_for_snapshot(&self) -> Result<Arc<TaskDescription>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.task_description.clone())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn notify_requested_orientation_if_changed(&self, orientation: i32)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?;
            if fields.last_reported_requested_orientation == orientation { return Ok(()); }
            fields.last_reported_requested_orientation = orientation;
        }
        self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS retired"))?
            .task_change_notifications().notify_task_requested_orientation_changed(self.task_id(), orientation)
    }

    /// Task's original recursion guard covers the complete inner call and sleep check.
    /// A Rust storage guard is never held while entering a Record, TDA or ATMS callback.
    pub(in crate::window_manager) fn resume_top_activity_unchecked(self: &Arc<Self>,
        previous: Option<&Arc<ActivityRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        defer_pause: bool) -> Result<bool, CallbackFailure> {
        if self.in_resume_top_activity.swap(true, Ordering::Relaxed) { return Ok(false); }
        let result = (|| {
            let mut resumed = false;
            let has_task_child = self.children_for_ordering()?.iter()
                .any(|child| Arc::clone(child).as_task().is_some());
            if !has_task_child {
                if self.is_focusable_and_visible_for_launch()? {
                    resumed = self.resume_top_activity_inner(previous, options, defer_pause)?;
                }
            } else {
                let mut index = self.children_for_ordering()?.len() as isize - 1;
                while index >= 0 {
                    let children = self.children_for_ordering()?;
                    let child = children.get(index as usize).cloned()
                        .ok_or_else(|| task_boundary("Task child disappeared before resume read"))?;
                    index -= 1;
                    let task = child.as_task().ok_or_else(||
                        task_boundary("Non-leaf Task resume child is not a Task"))?;
                    if !task.is_top_activity_focusable()? { continue; }
                    if task.get_visibility(None)? != TaskFragmentVisibility::Visible {
                        if task.top_running_activity_for_launch(false)?.is_none() { continue; }
                        break;
                    }
                    resumed |= task.resume_top_activity_unchecked(previous, options, defer_pause)?;
                    // The actual hierarchy may have changed during synchronous callbacks.
                    let size = self.children_for_ordering()?.len() as isize;
                    if index >= size { index = size - 1; }
                }
            }
            let next = self.top_running_activity_for_launch(true)?;
            if match next { Some(next) => !next.can_turn_screen_on_for_resume()?, None => true } {
                self.check_ready_for_sleep_after_resume()?;
            }
            Ok(resumed)
        })();
        self.in_resume_top_activity.store(false, Ordering::Relaxed);
        result
    }

    fn check_ready_for_sleep_after_resume(&self) -> Result<(), CallbackFailure> {
        if !self.should_sleep_activities_for_info().map_err(task_boundary)? { return Ok(()); }
        if self.go_to_sleep_if_possible(false)? {
            self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?.check_ready_for_sleep(true)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn go_to_sleep_if_possible(&self, shutting_down: bool) -> Result<bool, CallbackFailure> {
        let mut has_task_child = false;
        let mut all_children_asleep = true;
        let count = self.visibility_child_count()?;
        for index in (0..count).rev() {
            if let Some(child) = self.visibility_child_at(index)?.as_task() {
                has_task_child = true;
                // As in forAllLeafTasks, keep walking after a false result. A
                // short-circuiting all()/&& would fail to pause later children.
                all_children_asleep &= child.go_to_sleep_if_possible(shutting_down)?;
            }
        }
        if has_task_child { return Ok(all_children_asleep); }
        let mut should_sleep = true;
        let has_resumed = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .resumed_activity.is_some();
        if has_resumed {
            // The original call may synchronously complete the pause. It still
            // returns false from this invocation of sleepIfPossible; its boolean
            // result is not a substitute for shouldSleep's original assignment.
            self.start_pausing(false, true, None, "sleep")?;
            should_sleep = false;
        } else if self.pausing_activity()?.is_some() {
            should_sleep = false;
        }
        if !shutting_down {
            let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
            if atm.contains_stopping_activity_for_sleep(self)? {
                atm.schedule_idle_for_finish()?;
                should_sleep = false;
            }
        }
        if should_sleep {
            self.update_activity_visibilities_after_finish(true)?;
        }
        Ok(should_sleep)
    }

    /// Task.ensureActivitiesVisible(null, 0, false, false), used after the failed
    /// cold Record is removed. Empty leaves still run the original retained helper.
    pub(in crate::window_manager) fn ensure_activity_visibility_after_finish(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility_for_finish(false)
    }

    // The lifecycle caller passes the original notifyClients=true, unlike the
    // pre-client failed-start caller. They share this Task's retained helper.
    pub(in crate::window_manager) fn ensure_activity_visibility_for_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility(None, 0, false, notify_clients)
    }

    pub(in crate::window_manager) fn ensure_activity_visibility(&self, starting: Option<&Arc<ActivityRecord>>,
        changes: i32, preserve_windows: bool, notify_clients: bool) -> Result<(), CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        atm.begin_activity_visibility_update()?;
        let result = (|| -> Result<(), CallbackFailure> {
            self.update_leaf_activity_visibilities(starting, changes, preserve_windows, notify_clients)?;
            let waiting = self.translucent_activity_waiting.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
            if waiting && self.undrawn_activities_below_translucent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
                return Err(task_boundary("Task.notifyActivityDrawnLocked translucent client callback is not paired"));
            }
            Ok(())
        })();
        atm.end_activity_visibility_update()?;
        result
    }

    fn update_leaf_activity_visibilities(&self, starting: Option<&Arc<ActivityRecord>>,
        changes: i32, preserve_windows: bool, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        let count = self.visibility_child_count()?;
        let mut is_leaf_fragment = true;
        for index in (0..count).rev() {
            // Re-read the original child list at each Java getChildAt point.
            // A callback may reparent/reorder the next fragment; its retained
            // local Arc roots only this call, not a second hierarchy snapshot.
            let child = self.visibility_child_at(index)?;
            if let Some(fragment) = child.as_task() {
                is_leaf_fragment = false;
                fragment.update_leaf_activity_visibilities(starting, changes, preserve_windows, notify_clients)?;
            }
        }
        if is_leaf_fragment {
            self.update_activity_visibilities(starting, changes, preserve_windows, notify_clients)?;
        }
        Ok(())
    }

    fn update_activity_visibilities_after_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        self.update_activity_visibilities(None, 0, false, notify_clients)
    }

    fn update_activity_visibilities(&self, starting: Option<&Arc<ActivityRecord>>,
        changes: i32, preserve_windows: bool, notify_clients: bool) -> Result<(), CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        atm.begin_activity_visibility_update()?;
        let result = self.process_activity_visibility(starting, changes, preserve_windows, notify_clients);
        // As in TaskFragment's finally, a failure here supersedes the helper error.
        atm.end_activity_visibility_update()?;
        result
    }

    fn process_activity_visibility(&self, starting: Option<&Arc<ActivityRecord>>,
        changes: i32, preserve_windows: bool, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        let old_starting = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let helper = &mut fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper;
            helper.active_passes += 1;
            std::mem::replace(&mut helper.starting, starting.cloned())
        };
        drop(old_starting);
        let result = self.visit_activity_visibility(starting, changes, preserve_windows, notify_clients);
        let retired = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let helper = &mut fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper;
            helper.active_passes -= 1;
            if helper.active_passes == 0 {
                (helper.starting.take(), helper.top_running_activity.take())
            } else {
                (None, None)
            }
        };
        drop(retired);
        result
    }

    fn visit_activity_visibility(&self, starting: Option<&Arc<ActivityRecord>>,
        changes: i32, preserve_windows: bool, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        let top = self.top_running_activity_for_launch(false)?;
        let old_top = {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let helper = &mut fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper;
            let old = std::mem::replace(&mut helper.top_running_activity, top.clone());
            helper.above_top = top.is_some();
            old
        };
        drop(old_top);
        // reset() queries the actual container after storing the starting/top fields.
        let helper_starting = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .visibility_helper.starting.clone();
        let visible = self.get_visibility(helper_starting.as_deref())? != TaskFragmentVisibility::Invisible;
        {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let helper = &mut fragment.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper;
            helper.container_should_be_visible = visible;
            helper.behind_fully_occluded_container = !visible;
            helper.config_changes = changes;
            helper.preserve_windows = preserve_windows;
            helper.notify_clients = notify_clients;
        }
        if top.is_some() { self.check_translucent_activity_waiting(top.as_ref())?; }
        let resume_top_activity = match top.as_ref() {
            Some(top) => !top.launch_task_behind() && self.can_be_resumed(starting.map(Arc::as_ref))?
                && !starting.map(|starting| self.contains_activity_identity(starting)).transpose()?.unwrap_or(false),
            None => false,
        };
        let mut adjacent_fragments: Vec<Arc<Task>> = Vec::new();
        let count = self.visibility_child_count()?;
        for index in (0..count).rev() {
            let child = self.visibility_child_at(index)?;
            if let Some(task) = Arc::clone(&child).as_task() {
                if task.top_non_finishing_activity()?.is_some() {
                    task.update_activity_visibilities(starting, changes, preserve_windows, notify_clients)?;
                    let was_behind = self.fragment.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper.behind_fully_occluded_container;
                    let occludes = task.bounds_for_metrics()? == self.bounds_for_metrics()?
                        && !task.is_translucent(starting.map(Arc::as_ref))?;
                    self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper.behind_fully_occluded_container = was_behind | occludes;
                    let above_top = self.fragment.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper.above_top;
                    if above_top {
                        let top = self.fragment.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                            .visibility_helper.top_running_activity.clone()
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if top.task_for_info().map_err(task_boundary)?.as_ref()
                            .map_or(false, |parent| Arc::ptr_eq(parent, &task)) {
                            self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                                .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                                .visibility_helper.above_top = false;
                        }
                    }
                    if self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper.behind_fully_occluded_container {
                        continue;
                    }
                    if adjacent_fragments.iter().any(|fragment| Arc::ptr_eq(fragment, &task)) {
                        if !task.is_translucent(starting.map(Arc::as_ref))? {
                            let adjacent = task.adjacent_fragment_for_visibility()?
                                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            if !adjacent.is_translucent(starting.map(Arc::as_ref))? {
                                self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                                    .visibility_helper.behind_fully_occluded_container = true;
                            }
                        }
                        continue;
                    }
                    if let Some(adjacent) = task.adjacent_fragment_for_visibility()? {
                        adjacent_fragments.push(adjacent);
                    }
                }
            } else if let Some(activity) = child.as_activity_record() {
                // The caller argument is distinct from the helper's retained mStarting
                // if a synchronous callback resets that helper during this traversal.
                self.set_activity_visibility_state_for_finish(&activity, starting, resume_top_activity)?;
            }
        }
        Ok(())
    }

    fn visibility_child_count(&self) -> Result<usize, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?
            .children().len())
    }

    fn visibility_child_at(&self, index: usize)
        -> Result<Arc<dyn DisplayAreaObject>, CallbackFailure> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?
            .children().get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }

    fn set_activity_visibility_state_for_finish(&self, activity: &Arc<ActivityRecord>,
        starting: Option<&Arc<ActivityRecord>>, resume_top_activity: bool)
        -> Result<(), CallbackFailure> {
        let (is_top, above_top) = {
            let fields = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let helper = &fields.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper;
            (helper.top_running_activity.as_ref().map_or(false, |top| Arc::ptr_eq(top, activity)),
                helper.above_top)
        };
        if above_top && !is_top {
            return activity.make_invisible_for_finish();
        }
        let behind = {
            let mut fields = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let helper = &mut fields.as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper;
            helper.above_top = false;
            helper.behind_fully_occluded_container
        };
        activity.update_visibility_ignoring_keyguard(behind)?;
        let really_visible = activity.should_be_visible_unchecked_for_finish()?;
        if activity.visibility_ignoring_keyguard_for_finish() {
            let occludes = activity.occludes_parent_for_visibility(false)?;
            self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper.behind_fully_occluded_container = occludes;
        } else if activity.lifecycle_for_pause() == Some(crate::window_manager::activity_record::ActivityRecordLifecycle::Initializing) {
            activity.cancel_initializing_for_visibility()?;
        }
        if really_visible {
            if activity.is_finishing() { return Ok(()); }
            let (helper_starting, notify, preserve_windows) = {
                let fields = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let helper = &fields.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                    .visibility_helper;
                (helper.starting.clone(), helper.notify_clients, helper.preserve_windows)
            };
            let is_starting = helper_starting.as_ref().map_or(false, |starting| Arc::ptr_eq(starting, activity));
            if !is_starting && notify {
                activity.ensure_activity_configuration_for_visibility(0, preserve_windows, true)?;
            }
            if !crate::native_activity_task_manager::ActivityTaskStarterRecord::attached_to_process(activity.as_ref())? {
                // mConfigChanges is read only here, after ensureConfiguration may
                // have reentered this retained helper and changed its fields.
                let (helper_starting, changes) = {
                    let fields = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let helper = &fields.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper;
                    (helper.starting.clone(), helper.config_changes)
                };
                activity.make_visible_and_restart_for_finish(helper_starting.as_ref(), changes,
                    resume_top_activity && is_top)?;
            } else if activity.is_visible_requested() {
                if activity.client_visibility_deferred()
                    && self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper.notify_clients {
                    // The original conditional argument re-reads the field at
                    // its call site. The field is cleared only after activation.
                    let active = if activity.client_visibility_deferred() { None }
                        else { starting };
                    activity.make_active_if_needed_for_resume(active)?;
                    activity.set_client_visibility_deferred(false);
                }
                activity.handle_already_visible_for_finish()?;
                let notify = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                    .visibility_helper.notify_clients;
                if notify {
                    let starting = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper.starting.clone();
                    activity.make_active_if_needed_for_resume(starting.as_ref())?;
                }
            } else {
                let (helper_starting, notify) = {
                    let fields = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let helper = &fields.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                        .visibility_helper;
                    (helper.starting.clone(), helper.notify_clients)
                };
                activity.make_visible_if_needed_for_finish(helper_starting.as_ref(), notify)?;
            }
            let changes = activity.configuration_change_flags_for_visibility();
            self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                .visibility_helper.config_changes |= changes;
        } else {
            activity.make_invisible_for_finish()?;
        }
        let behind = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .visibility_helper.behind_fully_occluded_container;
        if !behind && self.activity_type() == ACTIVITY_TYPE_HOME {
            let is_root = activity.task_for_info().map_err(task_boundary)?
                .map(|task| task.root_activity_for_stopping()).transpose()?
                .flatten().as_ref().map_or(false, |root| Arc::ptr_eq(root, activity));
            if is_root {
                self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
                    .visibility_helper.behind_fully_occluded_container = true;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn add_undrawn_activity_for_visibility(&self, activity: Arc<ActivityRecord>) {
        // Original ArrayList.add keeps the exact Record and does not deduplicate.
        self.undrawn_activities_below_translucent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).push(activity);
    }

    fn adjacent_fragment_for_visibility(&self) -> Result<Option<Arc<Task>>, CallbackFailure> {
        let binding = self.adjacent_task_fragment.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        binding.map(|binding| binding.upgrade()
            .ok_or_else(|| task_boundary("Adjacent TaskFragment released"))).transpose()
    }

    fn resume_top_activity_inner(self: &Arc<Self>, previous: Option<&Arc<ActivityRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        defer_pause: bool) -> Result<bool, CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        let (booting, booted) = atm.boot_flags_for_activity_resume()?;
        if !booting && !booted { return Ok(false); }
        let Some(top) = self.top_running_activity_for_launch(true)? else {
            if self.activity_type() != ACTIVITY_TYPE_HOME {
                if let Some(next) = self.adjust_focus_to_next_task("noMoreActivities", false, true)? {
                    return self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?
                        .resume_focused_tasks_for_launch(Some(&next), previous, None, false);
                }
            }
            // The internal Home/basic producer has no animation listener to abort here.
            let area = self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?
                .resume_home_activity(previous, "noMoreActivities", &area);
        };
        let top_fragment = top.task_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut resumed = top_fragment.resume_top_activity_fragment(previous, options, defer_pause)?;
        for fragment in self.leaf_task_fragments_top_down().map_err(task_boundary)? {
            if Arc::ptr_eq(&top_fragment, &fragment) || !fragment.can_be_resumed(None)? { continue; }
            resumed |= fragment.resume_top_activity_fragment(previous, options, defer_pause)?;
        }
        Ok(resumed)
    }

    /// TaskFragment resumes the top record after the outgoing Activity has acknowledged pause.
    fn resume_top_activity_fragment(self: &Arc<Self>, previous: Option<&Arc<ActivityRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        defer_pause: bool) -> Result<bool, CallbackFailure> {
        let Some(next) = self.top_running_activity_for_launch(true)? else { return Ok(false); };
        if !next.can_resume_by_compat()? { return Ok(false); }
        next.set_delayed_resume(false);
        let root = self.root.upgrade().ok_or_else(|| task_boundary("Task Root released"))?;
        if !root.all_paused_activities_complete_for_resume()? { return Ok(false); }
        let area = self.display_area_for_launch()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (resumed, last_paused) = {
            let guard = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = guard.as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?;
            (fragment.resumed_activity.clone(), fragment.last_paused_activity.clone())
        };
        if resumed.as_ref().map_or(false, |resumed| Arc::ptr_eq(resumed, &next))
            && next.is_resumed_for_info()
            && area.all_resumed_activities_complete_for_launch()? {
            area.ensure_activities_visible_for_resumed_launch()?;
            let display = area.display_for_launch()?;
            display.execute_app_transition()?;
            if let Some(options) = options { options.abort()?; }
            let mode = area.configuration_pair().map_err(task_boundary)?.0.window.windowing_mode;
            if mode != 0 && mode != 1
                && !display.focused_activity_for_record().as_ref()
                    .map_or(false, |focused| Arc::ptr_eq(focused, &next)) {
                // Preserve the caller's same-record root across focus callbacks.
                #[allow(clippy::redundant_clone)]
                display.set_focused_app(Some(next.clone()))?;
            }
            return Ok(false);
        }
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        if last_paused.as_ref().map_or(false, |paused| Arc::ptr_eq(paused, &next))
            && (self.should_sleep_activities_for_info().map_err(task_boundary)?
                || atm.is_shutting_down_for_resume()?) {
            area.display_for_launch()?.execute_app_transition()?;
            return Ok(false);
        }
        if !atm.has_started_user_state_for_resume(next.user_id_for_task())? {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("Skipping resume of top activity {}: user {} is stopped",
                    next.component_for_info().map_err(task_boundary)?, next.user_id_for_task()));
            return Ok(false);
        }
        let next_projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = next.clone();
        atm.prepare_activity_resume(&next_projection)?;
        let task_root = self.root_task_for_launch_ticks().map_err(task_boundary)?;
        let last_focused = area.last_focused_root_task_for_resume();
        let last_resumed = match last_focused.as_ref() {
            Some(last) if !Arc::ptr_eq(last, &task_root) => last.top_resumed_activity()?,
            _ => None,
        };
        let user_leaving = atm.user_leaving_for_activity_pause();
        let mut pausing = !defer_pause && area.pause_back_tasks_for_resume(&next, user_leaving)?;
        if self.resumed_activity_for_pause()?.is_some() {
            pausing |= self.start_pausing(user_leaving, false, Some(&next), "resumeTopActivity")?;
        }
        if pausing {
            let is_top = area.focused_root_task()?.is_some_and(|task| Arc::ptr_eq(self, &task));
            atm.prepare_process_for_pending_resume(&next_projection, is_top)?;
            if let Some(last) = last_resumed { last.set_will_close_or_enter_pip(true); }
            return Ok(true);
        }
        if self.resumed_activity_for_pause()?.as_ref().is_some_and(|resumed| Arc::ptr_eq(resumed, &next))
            && next.is_resumed_for_info() && area.all_resumed_activities_complete_for_launch()? {
            area.display_for_launch()?.execute_app_transition()?;
            return Ok(true);
        }
        if self.should_sleep_activities_for_info().map_err(task_boundary)? {
            atm.finish_no_history_activities_for_resume(&next_projection)?;
        }
        if let Some(previous) = previous {
            if !Arc::ptr_eq(previous, &next) && next.now_visible_for_resume() && previous.is_finishing() {
                crate::native_activity_task_manager::ActivityTaskStarterRecord::set_visibility_for_launch(
                    Arc::clone(previous), false)?;
            }
        }
        let package = next.info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).package_name.clone();
        atm.unstop_package_for_activity_resume(&package, next.user_id_for_task())?;
        let display = area.display_for_launch()?;
        // Original prev.finishing chooses the branch before prepareAppTransition;
        // keep that same receiver through its callbacks, without re-testing finishing.
        let closing = previous.filter(|previous| previous.is_finishing());
        let no_anim_record: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> =
            closing.cloned().unwrap_or_else(|| next.clone());
        let animate = !atm.is_no_animation_activity_for_resume(&no_anim_record);
        let transit = if !animate { 0 } else if closing.is_some() { 2 } else { 1 };
        let flags = if animate && previous.is_some() && closing.is_none()
            && next.launch_task_behind() { 0x20 } else { 0 };
        display.prepare_app_transition(transit, flags)?;
        if let Some(previous) = closing {
            crate::native_activity_task_manager::ActivityTaskStarterRecord::set_visibility_for_launch(
                Arc::clone(previous), false)?;
        }
        if animate { next.apply_options_animation_for_resume()?; }
        else { next.clear_options_for_resume(); } // Home basic has no animationStartedListener.
        atm.clear_no_animation_activities_for_resume();
        if next.attached_to_process()? {
            self.resume_attached_activity(&next, &next_projection, &display,
                last_focused.as_ref(), &atm, &root)?;
            return Ok(true);
        }
        if !next.mark_first_launch_for_resume() {
            // Original TaskFragment's cold restart passes taskSwitch=false.
            next.show_starting_window_for_restart()?;
        }
        atm.start_specific_activity_for_resume(&next_projection, true, true)?;
        let _ = options; // Original cold restart reads r.pendingOptions in realStart, not this argument.
        Ok(true)
    }

    /// The resumed Activity already has a client in the APP process. Keep its existing
    /// ActivityRecord and send a lifecycle item with the current transition and process facts.
    fn resume_attached_activity(&self, next: &Arc<ActivityRecord>,
        next_projection: &Arc<dyn ActivityTaskStarterRecord>, display: &Arc<DisplayContent>,
        last_focused: Option<&Arc<Self>>, atm: &Arc<ActivityTaskManagerAuthority>,
        root: &Arc<RootWindowContainer>) -> Result<(), CallbackFailure> {
        let (results, intents) = next.pending_launch_lists(true);
        if !next.is_finishing() && results.as_ref().is_some_and(|list| !list.is_empty()) {
            return Err(task_boundary("Resume with pending ActivityResultItem is not paired"));
        }
        let last_paused = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.last_paused_activity.clone();
        let translucent = ActivityTaskStarterTask::in_multi_window_mode(self)? ||
            last_paused.as_ref().map(|paused| paused.occludes_parent_for_visibility(false))
                .transpose()?.is_some_and(|occludes| !occludes);
        let process = next.process_for_launch_power().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !next.is_visible_requested() || next.is_app_stopped_for_window() || translucent {
            process.add_to_pending_top()?;
            Arc::clone(next_projection).set_visibility_for_launch(true)?;
        }
        next.start_launch_ticking_locked()?;
        let last_resumed = last_focused.map(|task| task.top_resumed_activity()).transpose()?.flatten();
        let last_state = next.lifecycle_for_pause().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        atm.update_cpu_stats_for_pause()?;
        next.set_state_for_finish(ActivityRecordLifecycle::Resumed, "resumeTopActivity")?;
        let kept = self.get_visibility(Some(next))? != TaskFragmentVisibility::Invisible
            && root.ensure_visibility_and_config_after_finish(Some(next), display.display_id_for_root(), true, false)?;
        if !kept {
            let top = self.top_running_activity_for_launch(false)?;
            if !top.as_ref().is_some_and(|top| Arc::ptr_eq(top, next)) {
                atm.schedule_resume_top_activities()?;
            }
            if !next.is_visible_requested() || next.is_app_stopped_for_window() {
                Arc::clone(next_projection).set_visibility_for_launch(true)?;
            }
            return next.complete_resume_for_launch();
        }

        let transaction = (|| {
            let thread = process.application_thread().map_err(CallbackFailure::new)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            next.notify_app_resumed(atm.activity_start_in_execution())?;
            next.write_resume_activity_event()?;
            atm.on_activity_resumed_for_app_warnings(next_projection)?;
            process.set_pending_ui_clean_and_force_process_state_up_to(atm.top_process_state()
                .map_err(CallbackFailure::new)?)?;
            next.clear_options_for_resume();
            native_framework::native_application_thread_client::schedule_resume_activity(&thread,
                &next.token, process.reported_proc_state_for_launch(), display.is_next_transition_forward()?,
                next_projection.should_send_compat_fake_focus_for_launch()?, intents.as_ref())
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        })();
        if let Err(failure) = transaction {
            let exception = crate::window_manager::activity_record::has_original_exception_fact(&failure)
                || native_framework::native_binder_death::is_remote_callback_failure(&failure);
            next.set_state_for_finish(last_state, "resumeTopActivityInnerLocked")?;
            if let Some(last) = last_resumed {
                last.set_state_for_finish(ActivityRecordLifecycle::Resumed, "resumeTopActivityInnerLocked")?;
            }
            if !exception { return Err(failure); }
            log::info!("Restarting because process died: {}", next.component_for_info().map_err(task_boundary)?);
            if !next.mark_first_launch_for_resume() {
                if let Some(last) = last_focused {
                    if last.is_top_root_task_in_display_area()? { next.show_starting_window_for_restart()?; }
                }
            }
            return atm.start_specific_activity_for_resume(next_projection, true, false);
        }
        if let Err(failure) = next.complete_resume_for_launch() {
            if !crate::window_manager::activity_record::has_original_exception_fact(&failure) { return Err(failure); }
            log::warn!("Exception thrown during resume of {}: {failure}",
                next.component_for_info().map_err(task_boundary)?);
            next.finish_if_possible_for_start("resume-exception", true)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn top_pausing_activity(&self) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let pausing = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.pausing_activity.clone();
        for child in self.children_for_ordering()?.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() {
                if let Some(pausing) = task.top_pausing_activity()? { return Ok(Some(pausing)); }
            } else if let Some(activity) = child.as_activity_record() {
                if pausing.as_ref().map_or(false, |pausing| Arc::ptr_eq(pausing, &activity)) {
                    return Ok(Some(activity));
                }
            }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn start_home_activity_locked_for_launch(self: &Arc<Self>, activity: &Arc<ActivityRecord>,
        previous_top_root: Option<&Arc<Task>>, new_task: bool, is_task_switch: bool,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        // findEnterPipOnTaskSwitchCandidate is evaluated before moving rTask.
        // A constructor INITIALIZING record fails its original state short-circuit.
        if let Some(previous) = previous_top_root {
            for fragment in previous.leaf_task_fragments_top_down().map_err(task_boundary)? {
                if let Some(top) = fragment.top_non_finishing_activity_without_overlays()? {
                    if top.is_resumed_or_pausing_for_launch() && top.supports_picture_in_picture()? {
                        return Err(task_boundary("Live PiP candidate supportsPictureInPicture query is not paired"));
                    }
                }
            }
        }
        let r_task = activity.task_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let is_or_has_task = Arc::ptr_eq(&r_task, self)
            || self.children_for_ordering()?.iter().any(|child| std::ptr::eq(
                Arc::as_ptr(child) as *const (), Arc::as_ptr(&r_task) as *const ()));
        let allow_move_to_front = !options.is_some_and(|options| options.avoid_move_to_front());
        if allow_move_to_front && !Arc::ptr_eq(&r_task, self)
            && !activity.launch_task_behind() && (!is_or_has_task || new_task) {
            let child: Arc<dyn DisplayAreaObject> = r_task;
            self.position_child_for_launch(child, i32::MAX, false)?;
        }
        if !new_task && is_or_has_task && !activity.should_be_visible_for_finish()? {
            if let Some(options) = options { options.abort()?; }
            return Ok(());
        }
        if matches!(self.activity_type(), 2 | 3) {
            let activities = self.activities_top_to_bottom().map_err(task_boundary)?;
            let below = activities.iter().position(|row| Arc::ptr_eq(row, activity))
                .and_then(|position| activities.get(position + 1));
            if below.is_none() {
                if let Some(options) = options { options.abort()?; }
                return Ok(());
            }
        }
        if !allow_move_to_front { return Ok(()); }
        let display = self.display_content_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let flags = activity.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.flags;
        if flags & 0x0001_0000 != 0 {
            return Err(task_boundary("Home FLAG_ACTIVITY_NO_ANIMATION transition receiver is not paired"));
        }
        display.prepare_app_transition(1, 0)?; // TRANSIT_OPEN.
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        let projected: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = activity.clone();
        atm.remove_no_animation_activity_for_start(&projected);
        drop(projected);
        // The original PiP candidate search above has no candidate on this cold
        // Home path: the previous Home is paused/finishing and the new one is
        // INITIALIZING. Do not substitute a candidate or suppress a live one.
        if new_task {
            let flags = activity.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .value.flags;
            if flags & 0x0020_0000 != 0 && self.activity_type() == ACTIVITY_TYPE_HOME {
                return Err(task_boundary("Home resetTaskIfNeeded receiver is not paired"));
            }
        }
        if activity.launch_task_behind() {
            return Err(task_boundary("Home launch-behind visibility receiver is not paired"));
        }
        // This original Home request uses makeBasic/fromBundle options, whose
        // disableStartingWindow is false; no external animation options enter it.
        let base_task = activity.task_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let previous = base_task.find_activity_top_down_for_visibility(&mut |candidate| {
            Ok(candidate.has_starting_data_for_launch() && candidate.show_to_current_user()?)
        })?;
        if options.is_some_and(|options| options.disable_starting_window()) { return Ok(()); }
        self.service.upgrade().ok_or_else(|| task_boundary("Task WMS released"))?
            .starting_surface_controller_for_activity()?.show_starting_window(
                activity, previous.as_ref(), new_task, is_task_switch, None)
    }

    fn returns_to_home_root_task(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        const FLAG_ACTIVITY_NEW_TASK: u32 = 0x1000_0000;
        const FLAG_ACTIVITY_TASK_ON_HOME: u32 = 0x0000_4000;
        let mode = self.windowing_mode_for_launch()?;
        let children = self.children_for_ordering()?;
        if !matches!(mode, 0 | 1) || children.is_empty() { return Ok(false); }
        if let Some(intent) = self.intent_for_recents_activation()? {
            let flags = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.flags;
            let required = FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_TASK_ON_HOME;
            if flags & required != required { return Ok(false); }
            let home = self.display_area_for_launch()?.and_then(|area| area.get_root_home_task());
            if let Some(home) = home {
                let home: Arc<dyn ActivityTaskStarterTask> = home.as_task()
                    .ok_or_else(|| task_boundary("HOME Task class mismatch"))?;
                let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                return Ok(!atm.lock_task_blocks_existing_task(&home)?);
            }
            return Ok(true);
        }
        // getBottomMostTask only follows Task children. A leaf with no intent
        // has itself as bottom-most, ending the original recursive search.
        if let Some(bottom) = children.into_iter().find_map(|child| child.as_task()) {
            return bottom.returns_to_home_root_task();
        }
        Ok(false)
    }

    fn check_placement_for_task_switch(self: &Arc<Self>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        let root = self.root_task_for_launch_ticks().map_err(task_boundary)?;
        let area = root.display_area_for_launch()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(options) = options {
            if let Some(token) = options.launch_root_task() {
                use native_framework::native_window_container_token_client::RemoteToken;
                let target = RemoteToken::from_binder::<Task>(&token).map_err(|error|
                    task_boundary(format!("Could not read launch root task token: {error:?}")))?;
                let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if target.is_attached()? {
                    let already_placed = Arc::ptr_eq(&root, &target) || matches!(
                        self.parent_for_ordering(), Some(AreaParent::Task(parent))
                            if std::ptr::eq(parent.as_ptr(), Arc::as_ptr(&target)));
                    if !already_placed {
                        return Err(task_boundary("Task reparent to requested launch root is pending"));
                    }
                    return Ok(());
                }
            }
            let placement = native_framework::native_activity_options::home_options_from_reference(options);
            let requested = placement.task_display_area.as_ref()
                .map(TaskDisplayArea::from_remote_token).transpose()?.flatten();
            if requested.as_ref().map_or(false, |requested| !Arc::ptr_eq(&area, requested))
                || !matches!(placement.launch_display_id, -1) && placement.launch_display_id != area.display_id_for_options()?
                || placement.launch_windowing_mode != 0 && placement.launch_windowing_mode != root.windowing_mode_for_launch()?
                || placement.launch_activity_type != 0 && placement.launch_activity_type != root.activity_type() {
                return Err(task_boundary("RootWindowContainer task switch reparenting is pending"));
            }
        }
        Ok(())
    }

    fn move_to_front_for_task_switch(self: &Arc<Self>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        let display = self.display_content_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controller = atm.get_transition_controller();
        let transition = controller.begin_task_to_front(display, self.clone())?;
        let remote = options.and_then(|options| options.remote_transition());
        let moved = self.move_to_front_for_task_switch_body(options);
        if let Some(transition) = transition {
            if moved.is_ok() {
                controller.start_collected_task_to_front(&transition, self.clone(), remote)?;
            } else {
                controller.abort_collected_transition(&transition)?;
            }
        }
        moved
    }

    fn move_to_front_for_task_switch_body(self: &Arc<Self>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        const TRANSIT_TO_FRONT: i32 = 3;
        const REASON: &str = "moveTaskToFront findTaskToMoveToFront";
        let root = self.root_task_for_launch_ticks().map_err(task_boundary)?;
        let area = root.display_area_for_launch()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(focused) = area.focused_root_task()? {
            if focused.activity_type() == 3 {
                area.move_home_root_task_to_front(&format!("{REASON} returnToHome"))?;
            }
        }
        let display = area.display_for_launch()?;
        let pip = Self::find_pip_task_switch_candidate(area.top_root_task_for_ordering()?.as_ref())?;
        let top = self.top_non_finishing_activity()?;
        if let Some(tracker) = top.as_ref().and_then(|activity| activity.app_time_tracker_for_resume()) {
            for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
                activity.set_app_time_tracker_for_task_switch(&tracker);
            }
        }
        display.defer_update_ime_target();
        let result = (|| {
            let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let visible_to_user = top.as_ref().map(|activity| activity.show_to_current_user())
                .transpose()?.unwrap_or(false);
            if !visible_to_user {
                if !Arc::ptr_eq(&root, self) {
                    let child: Arc<dyn DisplayAreaObject> = self.clone();
                    self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .position_child(child, i32::MAX, false)?;
                }
                if top.is_some() {
                    let task: Arc<dyn ActivityTaskStarterTask> = self.clone();
                    atm.add_recent_task_for_start(task)?;
                }
                return Ok(());
            }
            let top = top.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            top.move_focusable_activity_to_top(REASON)?;
            display.prepare_app_transition(TRANSIT_TO_FRONT, 0)?;
            if let Some(options) = options {
                top.update_options_for_task_switch(options);
            }
            if let Some(pip) = pip {
                let pip_task = pip.task_for_info().map_err(task_boundary)?;
                let mode = pip_task.as_ref().map(|task| task.windowing_mode_for_launch())
                    .transpose()?.unwrap_or(0);
                if root.activity_type() != 4 && mode != 2
                    && !options.map_or(false, |options|
                        options.disallow_enter_picture_in_picture_while_launching()) {
                    pip.enable_pip_on_task_switch();
                }
            }
            let window_root = area.root_for_launch()?;
            window_root.resume_focused_tasks_for_launch(None, None, None, false)?;
            Ok(())
        })();
        let continued = display.continue_update_ime_target();
        continued?;
        result?;
        self.notify_forced_resizable_after_task_switch(&area)?;
        if let Some(top) = top {
            // This is the original TaskSupervisor's reshow starting window after
            // Task.moveTaskToFront has continued IME target updates and resumed.
            if !options.map_or(false, |options| options.disable_starting_window()) {
                top.show_starting_window_for_task_switch(true)?;
            }
            top.apply_options_animation_for_resume()?;
            if let Some(cookie) = options.and_then(|options| options.launch_cookie()) {
                top.update_launch_cookie(cookie);
            }
        }
        Ok(())
    }

    fn notify_forced_resizable_after_task_switch(&self, area: &TaskDisplayArea)
        -> Result<(), CallbackFailure> {
        const FORCED_RESIZEABLE_REASON_SPLIT_SCREEN: i32 = 1;
        if !matches!(self.activity_type(), 0 | 1) { return Ok(()); }
        let Some(top) = self.top_non_finishing_activity()? else { return Ok(()); };
        if top.no_display_for_task_switch()? { return Ok(()); }
        let supports_multi_window = self.supports_multi_window_for_info(Some(area))?;
        let mode = self.windowing_mode_for_launch()?;
        if top.can_force_resize_non_resizable(mode, supports_multi_window)? {
            let package = top.info_value().package_name.to_utf16_vec();
            let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            atm.task_change_notifications().notify_activity_forced_resizable(package,
                self.task_id(), FORCED_RESIZEABLE_REASON_SPLIT_SCREEN)?;
        }
        Ok(())
    }

    fn find_pip_task_switch_candidate(previous: Option<&Arc<Task>>)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let Some(previous) = previous else { return Ok(None); };
        for fragment in previous.leaf_task_fragments_top_down().map_err(task_boundary)? {
            if let Some(top) = fragment.top_non_finishing_activity()? {
                if top.is_resumed_or_pausing_for_launch() && top.supports_picture_in_picture()? {
                    return Ok(Some(top));
                }
            }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn move_to_front_for_launch(self: &Arc<Self>, reason: &str,
        selected: Option<&Arc<Task>>) -> Result<(), CallbackFailure> {
        if !self.is_attached()? { return Ok(()); }
        let transition = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?
            .transition_controller();
        transition.record_task_order(self.as_ref())?;
        let area = self.display_area_for_launch()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.activity_type() != ACTIVITY_TYPE_HOME && self.returns_to_home_root_task()? {
            area.move_home_root_task_to_front(&format!("{reason} returnToHome"))?;
        }
        let is_root = !matches!(self.parent_for_ordering(), Some(AreaParent::Task(_)));
        let last_focused = if is_root { area.focused_root_task()? } else { None };
        let task = selected.unwrap_or(self);
        let parent = task.parent_for_ordering()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let identity: Arc<dyn DisplayAreaObject> = task.clone();
        parent.position_child(identity, i32::MAX, true)?;
        area.update_last_focused_root_task(last_focused, reason)
    }

    /// Original Task.moveTaskToBack on this root task, for its descendant `task`.
    pub(in crate::window_manager) fn move_task_to_back(self: &Arc<Self>, task: &Arc<Task>) -> Result<bool, CallbackFailure> {
        use crate::native_activity_task_manager::OrganizedTask as _;
        native_framework::native_log_output::info_record(
            native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
            &format!("moveTaskToBack: {}", String::from_utf16_lossy(&task.object_to_string_for_anr()?)));
        if !self.can_move_task_to_back()? { return Ok(false); }
        let display = self.display_content_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controller = atm.get_transition_controller();
        if !controller.is_shell_transitions_enabled() {
            return Err(task_boundary("Task.moveTaskToBack legacy prepareAppTransition is not paired"));
        }
        // startCollectOrQueue: a queued or parallel collection is not paired.
        let transition = controller.begin_task_to_back(display, task.clone())?
            .ok_or_else(|| task_boundary("TransitionController queued TO_BACK collection is not paired"))?;
        if !self.is_attached()? {
            native_framework::native_log_output::error_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("Failed to move task to back after saying we could: {}", TaskDisplayAreaTask::task_id(task.as_ref())));
            controller.abort_collected_transition(&transition)?;
            return Ok(true);
        }
        match self.move_task_to_back_inner(task) {
            Ok(()) => controller.start_collected_task_to_front(&transition, task.clone(), None)?,
            Err(failure) => {
                controller.abort_collected_transition(&transition)?;
                return Err(failure);
            }
        }
        Ok(true)
    }

    /// Original canMoveTaskToBack: LockTask and IActivityController preflight.
    fn can_move_task_to_back(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        atm.can_move_task_to_back(self.is_top_root_task_in_area_for_launch()?)
    }

    fn move_task_to_back_inner(self: &Arc<Self>, task: &Arc<Task>) -> Result<(), CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        atm.defer_window_layout_for_launch()?;
        let body = (|| {
            self.move_to_back("moveTaskToBackInner", Some(task))?;
            if self.windowing_mode_for_launch()? == 2 /* WINDOWING_MODE_PINNED */ {
                return Err(task_boundary("Task.moveTaskToBackInner pinned removeRootTask is not paired"));
            }
            let area = self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let display_id = area.display_id_for_options()?;
            area.root_for_launch()?.ensure_visibility_and_config_after_finish(None, display_id, false, false)?;
            Ok(())
        })();
        let continued = atm.continue_window_layout_for_launch();
        body?;
        continued?;
        let area = self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let top = area.top_running_activity_for_resume()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let top_root = top.task_for_info().map_err(task_boundary)?
            .map(|task| task.root_task_for_launch_ticks().map_err(task_boundary)).transpose()?;
        let other_root = top_root.as_ref().map_or(false, |root| !Arc::ptr_eq(root, self));
        if other_root && top.lifecycle_for_pause() == Some(crate::window_manager::activity_record::ActivityRecordLifecycle::Resumed) {
            // Nothing is resumed here, so the next app transition is executed explicitly.
            let display = area.display_for_launch()?;
            display.execute_app_transition()?;
            display.set_focused_app(Some(top))?;
        } else {
            area.root_for_launch()?.resume_focused_tasks_for_launch(None, None, None, false)?;
        }
        Ok(())
    }

    /// Original Task.moveToBack(reason, task).
    fn move_to_back(self: &Arc<Self>, reason: &str, task: Option<&Arc<Task>>) -> Result<(), CallbackFailure> {
        if !self.is_attached()? { return Ok(()); }
        let area = self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let other = task.filter(|task| !Arc::ptr_eq(task, self));
        if !self.created_by_organizer_for_registration() {
            if let Some(AreaParent::Task(parent)) = self.parent_for_ordering() {
                let parent = parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                parent.move_to_back(reason, Some(self))?;
            } else {
                let last_focused = area.focused_root_task()?;
                area.position_child_for_launch(self.clone(), i32::MIN /* POSITION_BOTTOM */, false)?;
                area.update_last_focused_root_task(last_focused, reason)?;
            }
            if other.is_some() {
                return Err(task_boundary("Task.moveToBack positionChildAtBottom of a child Task is not paired"));
            }
            return Ok(());
        }
        if other.is_none() { return Ok(()); }
        Err(task_boundary("TaskDisplayArea.positionTaskBehindHome is not paired"))
    }

    pub(in crate::window_manager) fn is_top_root_task_in_area_for_launch(&self) -> Result<bool, CallbackFailure> {
        let Some(area) = self.display_area_for_launch()? else { return Ok(false); };
        // It does not skip an empty, hidden or non-focusable root task, but a
        // nested TaskDisplayArea is traversed rather than mistaken for no Task.
        Ok(area.top_root_task_for_ordering()?.as_ref()
            .map_or(false, |task| std::ptr::eq(task.as_ref(), self)))
    }

    pub(in crate::window_manager) fn replace_layer_rank(&self, rank: i32) -> i32 {
        self.layer_rank.swap(rank, Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn layer_rank_for_process(&self) -> i32 { self.layer_rank.load(Ordering::Relaxed) }
    pub(in crate::window_manager) fn lock_task_auth_for_finish(&self)
        -> Result<LockTaskAuth, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.lock_task_auth)
            .ok_or_else(|| task_boundary("Task constructor fields not assigned"))
    }
    pub(in crate::window_manager) fn activities_for_layer_rank(&self) -> Result<Vec<Arc<ActivityRecord>>, CallbackFailure> {
        self.activities_top_to_bottom().map_err(task_boundary)
    }
    pub(in crate::window_manager) fn activities_for_starting_window_transfer(&self)
        -> Result<Vec<Arc<ActivityRecord>>, CallbackFailure> {
        self.activities_top_to_bottom().map_err(task_boundary)
    }
    /// Original getTopVisibleActivity uses requested and client visibility, not
    /// committed visibility or topRunningActivity's finishing predicate.
    pub(in crate::window_manager) fn top_visible_activity_for_touch(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            if !activity.is_exiting_for_window_visibility() && activity.is_client_visible()?
                && activity.is_visible_requested() { return Ok(Some(activity)); }
        }
        Ok(None)
    }
    pub(in crate::window_manager) fn has_shared_starting_data(&self) -> bool {
        self.shared_starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    pub(in crate::window_manager) fn shared_starting_data_for_animation(&self)
        -> Option<Arc<Mutex<crate::window_manager::activity_record::ActivityStartingData>>> {
        self.shared_starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn clear_shared_starting_data(&self) {
        let previous = self.shared_starting_data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
    }
    pub(in crate::window_manager) fn has_been_visible_for_drawn(&self) -> bool {
        self.has_been_visible.load(Ordering::Relaxed)
    }
    fn send_task_appeared_for_drawn(&self) -> Result<(), CallbackFailure> {
        let organizer = self.task_organizer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(organizer) = organizer {
            let same = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .organized_task_appeared(&organizer, same);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn set_defer_task_appear_for_drawn(&self, defer: bool) -> Result<(), CallbackFailure> {
        let previous = self.defer_task_appear.swap(defer, Ordering::Relaxed);
        if previous && !defer { self.send_task_appeared_for_drawn()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn set_has_been_visible_for_drawn(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.has_been_visible.store(visible, Ordering::Relaxed);
        if !visible || self.defer_task_appear.load(Ordering::Relaxed) { return Ok(()); }
        self.send_task_appeared_for_drawn()?;
        let mut parent = self.parent_for_ordering();
        while let Some(AreaParent::Task(task)) = parent {
            let task = task.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            task.set_has_been_visible_for_drawn(true)?;
            parent = task.parent_for_ordering();
        }
        Ok(())
    }
    pub(in crate::window_manager) fn children_for_ordering(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.children_snapshot().map_err(task_boundary)
    }
    /// WindowContainer.isVisible, not TaskFragment's requested visibility test.
    pub(in crate::window_manager) fn is_visible_for_system_bars(&self) -> Result<bool, CallbackFailure> {
        for child in self.children_for_ordering()?.into_iter().rev() {
            if let Some(task) = child.clone().as_task() {
                if task.is_visible_for_system_bars()? { return Ok(true); }
            } else if let Some(activity) = child.as_activity_record() {
                if activity.is_visible() { return Ok(true); }
            } else { return Err(task_boundary("Task visible child class is not paired")); }
        }
        Ok(false)
    }
    pub(in crate::window_manager) fn adjacent_task_for_system_bars(&self) -> Result<Option<Arc<Task>>, CallbackFailure> {
        self.adjacent_fragment_for_visibility()
    }

    pub(in crate::window_manager) fn top_leaf_task_for_launch(self: Arc<Self>) -> Result<Arc<Self>, CallbackFailure> {
        for child in self.children_for_ordering()?.into_iter().rev() {
            if let Some(task) = child.as_task() { return task.top_leaf_task_for_launch(); }
        }
        Ok(self)
    }

    pub(in crate::window_manager) fn top_most_activity_for_ordering(&self) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        Ok(self.activities_top_to_bottom().map_err(task_boundary)?.into_iter().next())
    }

    pub(in crate::window_manager) fn is_always_on_top_for_ordering(&self) -> Result<bool, CallbackFailure> {
        if self.visibility_flags().map_err(task_boundary)?.0 { return Ok(false); }
        let window = self.window_configuration_for_ordering()?;
        Ok(crate::window_manager::display_area::window_always_on_top(&window))
    }

    /// Task's user predicate is distinct from ActivityRecord.showToCurrentUser:
    /// force, then the top non-finishing Activity's flag, then the top-most Task user.
    pub(in crate::window_manager) fn show_to_current_user_for_ordering(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        let force = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?
            .force_show_for_all_users;
        if force { return Ok(true); }
        if !self.children_for_ordering()?.is_empty() {
            if let Some(activity) = self.top_non_finishing_activity_without_overlays()? {
                if activity.show_for_all_users_for_task()? { return Ok(true); }
            }
        }
        let top = Arc::clone(self).top_leaf_task_for_launch()?;
        let user = top.user_id_for_ordering()?;
        self.service.upgrade().ok_or_else(|| task_boundary("Task WMS released"))?
            .is_user_visible(user)
    }

    pub(in crate::window_manager) fn user_id_for_ordering(&self) -> Result<i32, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.user_id).ok_or_else(|| task_boundary("Task fields not assigned"))
    }

    /// getAdjustedChildPosition performs each original query even for an empty Task.
    fn adjusted_child_position(&self, child: &Arc<dyn DisplayAreaObject>, suggested: i32)
        -> Result<i32, CallbackFailure> {
        fn show(child: &Arc<dyn DisplayAreaObject>) -> Result<bool, CallbackFailure> {
            if let Some(task) = Arc::clone(child).as_task() { task.show_to_current_user_for_ordering() }
            else if let Some(activity) = Arc::clone(child).as_activity_record() { activity.show_to_current_user() }
            else { Ok(true) } // Original WindowContainer default; TaskFragment subclasses override above.
        }
        let can_show = show(child)?;
        let children = self.children_for_ordering()?;
        let size = children.len() as i32;
        let mut min = 0;
        if can_show {
            while min < size {
                if show(&children[min as usize])? { break; }
                min += 1;
            }
        }
        let mut max = min;
        if size > 0 {
            max = size - 1;
            if !can_show {
                while max > 0 {
                    if !show(&children[max as usize])? { break; }
                    max -= 1;
                }
            }
        }
        if !crate::window_manager::display_area::container_always_on_top(child)? {
            while max > min {
                if !crate::window_manager::display_area::container_always_on_top(&children[max as usize])? { break; }
                max -= 1;
            }
        }
        if suggested == i32::MIN && min == 0 { return Ok(i32::MIN); }
        if suggested == i32::MAX && max >= size - 1 { return Ok(i32::MAX); }
        if !children.iter().any(|entry| crate::window_manager::display_area::same_container(entry, child)) { max += 1; }
        Ok(suggested.max(min).min(max))
    }

    pub(in crate::window_manager) fn position_child_for_launch(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let to_top = position >= self.children_for_ordering()?.len() as i32 - 1;
        let adjusted = self.adjusted_child_position(&child, position)?;
        let (_, parent_position) = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?
            .position_child(&child, adjusted)?;
        // WindowContainer.onChildPositionChanged is empty for Task itself.
        if including_parents {
            if let (Some(parent), Some(position)) = (self.parent_for_ordering(), parent_position) {
                parent.position_child(self.clone(), position, true)?;
            }
        }
        if let Some(task) = child.as_task() {
            task.update_task_movement(to_top, adjusted == i32::MIN, adjusted)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn update_task_movement(self: &Arc<Self>, to_top: bool, to_bottom: bool, position: i32)
        -> Result<(), CallbackFailure> {
        let root_id = self.root_task_for_launch_ticks().map_err(task_boundary)?.task_id();
        let display_id = self.display_id_from_container().map_err(task_boundary)?;
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(31002, Some(&[EventItem::Int32(self.task_id()),
            EventItem::Int32(root_id), EventItem::Int32(display_id),
            EventItem::Int32(i32::from(to_top)), EventItem::Int32(position)]));
        if let Some(area) = self.display_area_for_launch()? {
            if !self.children_for_ordering()?.iter().any(|child| Arc::clone(child).as_task().is_some()) {
                area.on_leaf_task_moved(self, to_top, to_bottom)?;
            }
        }
        let persistable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.is_persistable;
        if persistable {
            let now = Self::now_wall_millis();
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.last_time_moved = now;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn clear_last_paused_activity(&self) -> Result<(), CallbackFailure> {
        // forAllTaskFragments is child-first, with the same original fragment slot.
        for child in self.children_for_ordering()?.into_iter().rev() {
            if let Some(task) = child.as_task() { task.clear_last_paused_activity()?; }
        }
        let old = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("TaskFragment not assigned"))?
            .last_paused_activity.take();
        drop(old);
        Ok(())
    }
    pub(in crate::window_manager) fn activity_type_for_launch(&self) -> i32 {
        TaskDisplayAreaTask::activity_type(self)
    }

    pub(in crate::window_manager) fn child_bounds_for_launch(&self)
        -> Result<Vec<native_framework::native_rect::Rect>, CallbackFailure> {
        self.children_snapshot().map_err(task_boundary)?.into_iter().map(|child| {
            if let Some(task) = Arc::clone(&child).as_task() {
                task.configuration_pair().map(|pair| pair.0.window.bounds).map_err(task_boundary)
            } else if let Some(record) = child.as_activity_record() {
                record.bounds_for_info().map_err(task_boundary)
            } else { Err(task_boundary("Task launch bounds reached an unpaired child class")) }
        }).collect()
    }

    pub(in crate::window_manager) fn root_activity_for_launch(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        // getRootActivity(): ignoreRelinquishIdentity=true, setToBottomIfNone=false.
        Ok(self.activities_top_to_bottom().map_err(task_boundary)?.into_iter().rev()
            .find(|record| !record.is_finishing()))
    }

    /// Original getRootActivity(ignoreRelinquishIdentity=false, setToBottomIfNone=true).
    pub(in crate::window_manager) fn root_activity_for_back(&self) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let bottom_up: Vec<_> = self.activities_top_to_bottom().map_err(task_boundary)?.into_iter().rev().collect();
        let Some(root) = bottom_up.iter().find(|record| !record.is_finishing()) else {
            return Ok(bottom_up.first().cloned());
        };
        if root.info_value().flags & 0x1000 /* FLAG_RELINQUISH_TASK_IDENTITY */ != 0 {
            return Err(task_boundary("Task.getRootActivity relinquished task identity is not paired"));
        }
        Ok(Some(root.clone()))
    }

    pub(in crate::window_manager) fn affinity_for_task_reset(&self) -> Result<Option<String>, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.affinity.clone())
    }

    pub(in crate::window_manager) fn has_reparentable_activity_for_reset(&self, affinity: Option<&str>)
        -> Result<bool, CallbackFailure> {
        let Some(root) = self.root_activity_for_stopping()? else { return Ok(false); };
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            if Arc::ptr_eq(&activity, &root) { break; }
            if activity.info_value().flags & 0x0040 != 0
                && crate::native_activity_task_manager::ActivityIdleRecord::result_target_for_finish(activity.as_ref()).is_none()
                && activity.task_affinities_for_task().map_err(task_boundary)?.0.as_deref() == affinity {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn reset_for_app_launch(&self, new_activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        const FINISH_ON_TASK_LAUNCH: u32 = 0x0002;
        const CLEAR_TASK_ON_LAUNCH: u32 = 0x0004;
        const ALLOW_TASK_REPARENTING: u32 = 0x0040;
        const CLEAR_WHEN_TASK_RESET: u32 = 0x0008_0000;
        let Some(root) = self.root_activity_for_stopping()? else { return Ok(()); };
        let force_reset = new_activity.info_value().flags & CLEAR_TASK_ON_LAUNCH != 0;
        let affinity = self.affinity_for_task_reset()?;
        let mut above = Vec::new();
        let mut results = Vec::new();
        let mut finish = Vec::new();
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            if Arc::ptr_eq(&activity, &root) { break; }
            let flags = activity.info_value().flags;
            let clears_above = activity.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .value.flags & CLEAR_WHEN_TASK_RESET != 0;
            above.push(activity.clone());
            if flags & FINISH_ON_TASK_LAUNCH == 0 && !clears_above {
                if crate::native_activity_task_manager::ActivityIdleRecord::result_target_for_finish(activity.as_ref()).is_some() {
                    results.push(activity);
                    continue;
                }
                if flags & ALLOW_TASK_REPARENTING != 0 {
                    let activity_affinity = activity.task_affinities_for_task().map_err(task_boundary)?.0;
                    if activity_affinity.is_some() && activity_affinity != affinity {
                        return Err(task_boundary("ResetTargetTaskHelper outgoing affinity reparent is not paired"));
                    }
                }
            }
            if clears_above {
                finish.extend(above.iter().rev().map(|activity| (activity.clone(), "clearWhenTaskReset")));
            } else if force_reset || flags & FINISH_ON_TASK_LAUNCH != 0 {
                results.push(activity);
                finish.extend(results.iter().rev().map(|activity| (activity.clone(), "reset-task")));
            }
            results.clear();
        }
        if finish.is_empty() { return Ok(()); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reuse_task = true;
        let reset = (|| {
            let mut top_options = None;
            let mut can_move_options = true;
            for (activity, reason) in finish {
                if activity.is_finishing() { continue; }
                if can_move_options {
                    top_options = activity.take_options_for_launch()?;
                    can_move_options = false;
                }
                activity.finish_if_possible_for_start(reason, false)?;
            }
            if let Some(options) = top_options {
                if let Some(task_top) = self.top_non_finishing_activity()? {
                    task_top.update_options_after_task_reset(options);
                }
            }
            Ok(())
        })();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reuse_task = false;
        reset
    }

    pub(in crate::window_manager) fn orientation_defining_activity_below(&self, boundary: &ActivityRecord)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        crate::window_manager::display_area::orientation_defining_activity_from_boundary(
            &|| self.children_for_ordering(), boundary, &mut false)
    }

    // getRootActivity(true) uses FindRootHelper's relinquish identity semantics, not
    // the no-argument launch getter. The finishing bottom remains the fallback candidate.
    pub(in crate::window_manager) fn root_activity_for_stopping(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let effective_uid = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.effective_uid;
        let mut root: Option<Arc<ActivityRecord>> = None;
        for activity in self.activities_top_to_bottom().map_err(task_boundary)?.into_iter().rev() {
            if root.is_none() { root = Some(activity.clone()); }
            if activity.is_finishing() { continue; }
            if root.as_ref().expect("bottom candidate assigned").is_finishing() { root = Some(activity.clone()); }
            let selected = root.as_ref().expect("non-finishing root assigned");
            let info = selected.info_value();
            let uid = if Arc::ptr_eq(selected, &activity) { effective_uid } else { activity.info_value().uid };
            if info.flags & 0x1000 == 0
                || (info.uid != 1000 && info.application_flags & 1 == 0 && info.uid != uid) { break; }
            root = Some(activity);
        }
        Ok(root)
    }

    pub(in crate::window_manager) fn check_ready_for_sleep_for_finish(&self) -> Result<(), CallbackFailure> {
        self.check_ready_for_sleep_after_resume()
    }

    /// Original task.lastDescription assignment preserves the actual nullable
    /// CharSequence object. Release retired sources outside the storage loan.
    pub(in crate::window_manager) fn set_last_description_for_stop(&self,
        description: Option<native_framework::native_application_abi::Reference>)
        -> Result<(), CallbackFailure> {
        let description = description.as_ref()
            .map(native_framework::native_spannable::sdk::resident_from_reference).transpose()?;
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            std::mem::replace(&mut fields.last_description, description)
        };
        drop(previous);
        Ok(())
    }

    /// Original activityStopped tests this same Task's nullable transaction.
    /// A real positive PiP/overlay cleanup remains explicit P1, not a fake null
    /// or successful transform reset. No current admitted issuer writes it.
    pub(in crate::window_manager) fn clear_last_recents_transaction_for_stop(&self) -> Result<(), CallbackFailure> {
        let present = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .last_recents_animation_transaction.is_some();
        if !present { return Ok(()); }
        Err(task_boundary("Task positive recents PiP transaction/overlay reset is not paired"))
    }

    pub(in crate::window_manager) fn display_area_for_launch(&self)
        -> Result<Option<Arc<TaskDisplayArea>>, CallbackFailure> {
        self.display_area_for_info().map_err(task_boundary)
    }

    pub(in crate::window_manager) fn windowing_mode_for_launch(&self) -> Result<i32, CallbackFailure> {
        self.current_windowing_mode_for_info().map_err(task_boundary)
    }

    pub(in crate::window_manager) fn reparent_leaf_task_if_relaunch(&self) -> Result<bool, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.as_ref().map(|fields| fields.reparent_leaf_task_if_relaunch)
            .ok_or_else(|| task_boundary("Task fields not assigned"))
    }
    pub(in crate::window_manager) fn find_task_fields(&self) -> Result<TaskFindTaskFields, CallbackFailure> {
        let activity_type = self.window_configuration_for_ordering()?.activity_type;
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| task_boundary("Task constructor fields not assigned"))?;
        Ok(TaskFindTaskFields { activity_type, user_id: fields.user_id,
            voice_session: fields.voice_session.clone(), real_activity: fields.real_activity.clone(),
            root_affinity: fields.root_affinity.clone(), intent: fields.base_intent.clone(),
            affinity_intent: fields.affinity_intent.clone(),
            required_display_category: fields.required_display_category.clone() })
    }

    /// Task.getTopNonFinishingActivity(false), not topRunningActivity: a reuse query
    /// does not invoke UserManager visibility or exclude an otherwise non-running top.
    pub(in crate::window_manager) fn top_non_finishing_activity_without_overlays(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        Ok(self.activities_top_to_bottom().map_err(task_boundary)?.into_iter()
            .find(|activity| !activity.is_finishing() && !activity.is_task_overlay()))
    }

    pub(in crate::window_manager) fn get_visibility(&self, starting: Option<&ActivityRecord>)
        -> Result<TaskFragmentVisibility, CallbackFailure> {
        if !self.is_attached()? {
            return Ok(TaskFragmentVisibility::Invisible);
        }
        let (force_hidden, _) = self.visibility_flags().map_err(task_boundary)?;
        if force_hidden {
            return Ok(TaskFragmentVisibility::Invisible);
        }
        if let Some(top) = self.top_running_activity_for_launch(false)? {
            if top.launch_task_behind() { return Ok(TaskFragmentVisibility::Visible); }
        }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(|| task_boundary("Attached Task has no WindowContainer parent"))?;
        if !matches!(parent, AreaParent::Task(_)) {
            let controller = self.superclass.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?
                .transition_controller();
            if controller.is_task_in_transient_hide(self).map_err(task_boundary)? {
                return Ok(TaskFragmentVisibility::Visible);
            }
        }
        let mut behind_translucent = false;
        let siblings = match parent {
            AreaParent::Task(parent) => {
                let parent = parent.upgrade().ok_or_else(|| task_boundary("Task parent released"))?;
                match parent.get_visibility(starting)? {
                    TaskFragmentVisibility::Invisible => return Ok(TaskFragmentVisibility::Invisible),
                    TaskFragmentVisibility::VisibleBehindTranslucent => behind_translucent = true,
                    TaskFragmentVisibility::Visible => {}
                }
                parent.children_snapshot().map_err(task_boundary)?
            }
            AreaParent::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| task_boundary("TaskDisplayArea parent released"))?.child_snapshot(),
            _ => return Err(task_boundary("Task visibility parent is not the paired Task/TDA hierarchy")),
        };
        let mut adjacent: Vec<Arc<Task>> = Vec::new();
        let mut got_translucent_adjacent = false;
        let mut should_be_visible = true;
        for sibling in siblings.into_iter().rev() {
            let other_task = Arc::clone(&sibling).as_task();
            let other_activity = Arc::clone(&sibling).as_activity_record();
            let has_running = if let Some(task) = &other_task {
                task.top_running_activity_for_launch(false)?.is_some()
            } else if let Some(activity) = &other_activity {
                !activity.is_finishing()
            } else {
                false
            };
            if other_task.as_ref().map_or(false, |task| std::ptr::eq(task.as_ref(), self)) {
                if !adjacent.is_empty() && !got_translucent_adjacent {
                    return Err(task_boundary("Adjacent TaskFragment bounds/intersection receiver is not paired"));
                }
                should_be_visible = if has_running {
                    true
                } else if let Some(starting) = starting {
                    self.contains_activity_identity(starting)?
                        || self.activity_type() == ACTIVITY_TYPE_HOME
                } else { self.activity_type() == ACTIVITY_TYPE_HOME };
                break;
            }
            if !has_running { continue; }
            let mode = if let Some(task) = &other_task {
                task.current_windowing_mode_for_info().map_err(task_boundary)?
            } else {
                other_activity.as_ref().expect("running sibling is Task or ActivityRecord")
                    .windowing_mode_for_visibility().map_err(task_boundary)?
            };
            let fills_parent = if mode == 6 {
                if let Some(task) = &other_task {
                    task.match_parent_bounds()?
                } else {
                    other_activity.as_ref().expect("running sibling is Task or ActivityRecord")
                        .match_parent_bounds()?
                }
            } else { false };
            if mode == 1 || (mode == 6 && fills_parent) {
                let translucent = if let Some(task) = &other_task {
                    task.is_translucent(starting)?
                } else {
                    !other_activity.as_ref().expect("running sibling is Task or ActivityRecord")
                        .occludes_parent_for_visibility(false)?
                };
                if translucent { behind_translucent = true; continue; }
                return Ok(TaskFragmentVisibility::Invisible);
            }
            if let Some(task) = other_task {
                let counterpart = task.adjacent_task_fragment.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(counterpart) = counterpart {
                    let counterpart = counterpart.upgrade()
                        .ok_or_else(|| task_boundary("Adjacent TaskFragment released"))?;
                    if adjacent.iter().any(|candidate| Arc::ptr_eq(candidate, &counterpart)) {
                        if task.is_translucent(starting)? || counterpart.is_translucent(starting)? {
                            behind_translucent = true;
                            got_translucent_adjacent = true;
                            continue;
                        }
                        return Ok(TaskFragmentVisibility::Invisible);
                    }
                    adjacent.push(task);
                }
            }
        }
        if !should_be_visible { return Ok(TaskFragmentVisibility::Invisible); }
        Ok(if behind_translucent { TaskFragmentVisibility::VisibleBehindTranslucent }
            else { TaskFragmentVisibility::Visible })
    }

    pub(in crate::window_manager) fn can_be_resumed(&self, starting: Option<&ActivityRecord>)
        -> Result<bool, CallbackFailure> {
        Ok(self.is_top_activity_focusable()?
            && self.get_visibility(starting)? == TaskFragmentVisibility::Visible)
    }

    fn visibility_flags(&self) -> Result<(bool, bool), String> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| (fields.force_hidden_flags != 0, fields.force_translucent))
            .ok_or_else(|| "Task constructor fields not assigned".to_owned())
    }

    pub(in crate::window_manager) fn force_hidden_for_stopping(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task constructor fields not assigned"))?
            .force_hidden_flags != 0)
    }

    pub(in crate::window_manager) fn has_translucent_activity_waiting(&self) -> bool {
        self.translucent_activity_waiting.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    pub(in crate::window_manager) fn check_translucent_activity_waiting_for_relaunch(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let waiting = self.translucent_activity_waiting.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if waiting.as_ref().is_some_and(|waiting| Arc::ptr_eq(waiting, activity)) {
            self.check_translucent_activity_waiting(None)?;
        }
        Ok(())
    }

    fn check_translucent_activity_waiting(&self, top: Option<&Arc<ActivityRecord>>)
        -> Result<(), CallbackFailure> {
        let waiting = self.translucent_activity_waiting.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if match (waiting.as_ref(), top) {
            (Some(waiting), Some(top)) => Arc::ptr_eq(waiting, top),
            (None, None) => true,
            _ => false,
        } { return Ok(()); }
        let old = std::mem::take(&mut *self.undrawn_activities_below_translucent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(old);
        if waiting.is_some() {
            return Err(task_boundary("Task.checkTranslucentActivityWaiting nonnull callback is not paired"));
        }
        let handler = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.handler.clone();
        handler.remove_messages(101);
        Ok(())
    }

    pub(in crate::window_manager) fn notify_activity_drawn_for_window(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let mut undrawn = self.undrawn_activities_below_translucent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(index) = undrawn.iter().position(|entry| Arc::ptr_eq(entry, activity)) else { return Ok(()); };
        // Original ArrayList.remove precedes the empty-list test. Retire this
        // inward record after ending the Rust list borrow, under the same global lock.
        let retired = undrawn.remove(index);
        let completed = undrawn.is_empty();
        drop(undrawn);
        drop(retired);
        if completed {
            return Err(task_boundary("Task translucent conversion completion/timeout and client receiver are not paired"));
        }
        Ok(())
    }

    pub(in crate::window_manager) fn has_activity_child_for_activation(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        // WindowContainer.hasChild is a reverse recursive child-list walk, not a
        // direct-child test or an inference from ActivityRecord's cached task member.
        for child in self.children_for_ordering()?.into_iter().rev() {
            if let Some(child) = Arc::clone(&child).as_activity_record() {
                if std::ptr::eq(child.as_ref(), activity) { return Ok(true); }
                // ActivityRecord's WindowState descendants cannot contain an ActivityRecord.
            } else if let Some(child) = child.as_task() {
                if child.has_activity_child_for_activation(activity)? { return Ok(true); }
            } else {
                return Err(task_boundary("TaskFragment activation child type is not paired"));
            }
        }
        Ok(false)
    }

    fn children_snapshot(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, String> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.children().to_vec())
            .ok_or_else(|| "Task WindowContainer not assigned".to_owned())
    }

    pub(in crate::window_manager) fn occluding_activity_above_for_visibility(&self, activity: &ActivityRecord)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let found = self.find_activity_top_down_for_visibility(&mut |candidate| {
            if std::ptr::eq(candidate.as_ref(), activity) { return Ok(true); }
            if !candidate.occludes_parent_for_visibility(false)? { return Ok(false); }
            let parent = candidate.task_for_info().map_err(task_boundary)?;
            let activity_parent = activity.task_for_info().map_err(task_boundary)?;
            let same_parent = match (&parent, &activity_parent) {
                (Some(parent), Some(activity_parent)) => Arc::ptr_eq(parent, activity_parent),
                (None, None) => true,
                _ => false,
            };
            if same_parent { return Ok(true); }
            // Task is the actual selected TaskFragment type, not a substitute for an
            // embedded fragment. Every non-null parent supplied here is an asTask()!=null
            // result; the unpaired embedded class cannot enter via DisplayAreaObject.
            if parent.is_some() { return Ok(true); }
            Err(native_throwable_sdk::null_pointer_failure())
        })?;
        Ok(found.filter(|found| !std::ptr::eq(found.as_ref(), activity)))
    }

    fn find_activity_top_down_for_visibility(&self,
        predicate: &mut impl FnMut(&Arc<ActivityRecord>) -> Result<bool, CallbackFailure>)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let count = self.visibility_child_count()?;
        for index in (0..count).rev() {
            let child = self.visibility_child_at(index)?;
            if let Some(activity) = Arc::clone(&child).as_activity_record() {
                if predicate(&activity)? { return Ok(Some(activity)); }
            } else if let Some(task) = child.as_task() {
                if let Some(found) = task.find_activity_top_down_for_visibility(predicate)? {
                    return Ok(Some(found));
                }
            } else {
                return Err(task_boundary("Task getActivity visibility child type is not paired"));
            }
        }
        Ok(None)
    }

    fn contains_activity_identity(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        let mut task = activity.task_for_info().map_err(task_boundary)?;
        while let Some(current) = task {
            if std::ptr::eq(current.as_ref(), self) { return Ok(true); }
            let parent = current.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            task = match parent {
                Some(AreaParent::Task(parent)) => Some(parent.upgrade()
                    .ok_or_else(|| task_boundary("Task ancestor released during descendant query"))?),
                _ => None,
            };
        }
        Ok(false)
    }

    fn is_translucent(&self, starting: Option<&ActivityRecord>)
        -> Result<bool, CallbackFailure> {
        if !self.is_attached()? { return Ok(true); }
        let (force_hidden, force_translucent) = self.visibility_flags().map_err(task_boundary)?;
        if force_hidden || force_translucent { return Ok(true); }
        let activities: Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskOpaqueActivity>> =
            self.activities_top_to_bottom().map_err(task_boundary)?.into_iter()
                .map(|activity| activity as Arc<dyn crate::native_activity_task_manager::ActivityTaskOpaqueActivity>)
                .collect();
        let starting = starting.map(|activity|
            activity as &dyn crate::native_activity_task_manager::ActivityTaskOpaqueActivity);
        self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
            .get_visible_opaque_activity(&activities, starting)
            .map(|opaque| opaque.is_none())
    }

    fn is_translucent_for_transition(&self) -> Result<bool, CallbackFailure> {
        if !self.is_attached()? { return Ok(true); }
        let (force_hidden, force_translucent) = self.visibility_flags().map_err(task_boundary)?;
        if force_hidden || force_translucent { return Ok(true); }
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            if activity.occludes_parent_for_visibility(true)? { return Ok(false); }
        }
        Ok(true)
    }

    fn shows_wallpaper_for_transition(&self) -> Result<bool, CallbackFailure> {
        let mode = self.windowing_mode_for_launch()?;
        if !self.visible_requested().map_err(task_boundary)?
            || native_framework::WindowConfiguration::in_multi_window_mode(mode) {
            return Ok(false);
        }
        for child in self.animation_children()?.into_iter().rev() {
            if let Some(task) = child.clone().as_task() {
                if task.shows_wallpaper_for_transition()? { return Ok(true); }
            } else if let Some(activity) = child.as_activity_record() {
                if activity.shows_wallpaper_for_transition()? { return Ok(true); }
            }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn container_is_focusable(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            if !parent.is_focusable()? { return Ok(false); }
        }
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(WindowContainerState::local_is_focusable)
            .ok_or_else(|| task_boundary("Task WindowContainer not assigned"))
    }

    pub(in crate::window_manager) fn can_receive_keys(&self) -> Result<bool, String> {
        Ok(self.current_windowing_mode_for_info()? != 2)
    }

    pub(in crate::window_manager) fn top_running_activity_for_launch(&self, focusable_only: bool)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            if activity.can_be_top_running()?
                && (!focusable_only || activity.is_activity_focusable()?) {
                return Ok(Some(activity));
            }
        }
        Ok(None)
    }

    /// Original Task.finishTopCrashedActivityLocked, on the same live hierarchy.
    pub(in crate::window_manager) fn finish_top_crashed_activity(&self,
        app: &Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>, reason: &str)
        -> Result<Option<Arc<Task>>, CallbackFailure> {
        let Some(activity) = self.top_running_activity_for_launch(false)? else { return Ok(None); };
        if !activity.process_for_launch_power().as_ref()
            .map_or(false, |process| Arc::ptr_eq(process, app)) { return Ok(None); }
        if activity.activity_type_for_task() == ACTIVITY_TYPE_HOME
            && self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
                .is_home_process(app) {
            let component = activity.intent_component()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("  Not force finishing home activity {}", component.flatten_to_short_string()));
            return Ok(None);
        }
        let component = activity.intent_component()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_framework::native_log_output::warning_record(
            native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
            &format!("  Force finishing activity {}", component.flatten_to_short_string()));
        let finished_task = activity.task_for_info().map_err(task_boundary)?;
        self.display_for_app_animation()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .request_app_crash_transition()?;
        activity.clone().finish_if_possible(reason, false)?;

        // The first finish can reenter and mutate the hierarchy. Read below only now.
        if let Some(below) = self.activity_below(&activity)? {
            if matches!(below.lifecycle_for_pause(), Some(ActivityRecordLifecycle::Started
                | ActivityRecordLifecycle::Resumed | ActivityRecordLifecycle::Pausing
                | ActivityRecordLifecycle::Paused)) {
                let finish_below = if below.activity_type_for_task() != ACTIVITY_TYPE_HOME { true }
                else {
                    // Java evaluates nullable mHomeProcess before activityBelow.app.
                    let home = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?
                        .home_process_for_crash();
                    let process = below.process_for_launch_power();
                    match (home.as_ref(), process.as_ref()) {
                        (None, None) => false,
                        (Some(home), Some(process)) => !Arc::ptr_eq(home, process),
                        _ => true,
                    }
                };
                if finish_below {
                    let component = below.intent_component()?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                        &format!("  Force finishing activity {}", component.flatten_to_short_string()));
                    below.finish_if_possible(reason, false)?;
                }
            }
        }
        Ok(finished_task)
    }

    pub(in crate::window_manager) fn is_top_activity_focusable(&self) -> Result<bool, CallbackFailure> {
        if let Some(activity) = self.top_running_activity_for_launch(false)? {
            return activity.is_activity_focusable();
        }
        Ok(self.container_is_focusable()?
            && self.can_receive_keys().map_err(task_boundary)?)
    }

    pub(in crate::window_manager) fn is_focusable_and_visible_for_launch(&self) -> Result<bool, CallbackFailure> {
        Ok(self.is_top_activity_focusable()?
            && self.get_visibility(None)? != TaskFragmentVisibility::Invisible)
    }

    /// Task.getTopResumedActivity reads the same child fragments and resumed slot.
    /// It does not infer a resumed identity from topRunningActivity or a task ID.
    pub(in crate::window_manager) fn top_resumed_activity(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let children = self.children_snapshot().map_err(task_boundary)?;
        let resumed = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment superclass not assigned"))?
            .resumed_activity.clone();
        for child in children.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() {
                if let Some(activity) = task.top_resumed_activity()? { return Ok(Some(activity)); }
            } else if let Some(activity) = child.as_activity_record() {
                if resumed.as_ref().map_or(false, |resumed| Arc::ptr_eq(resumed, &activity)) {
                    return Ok(Some(activity));
                }
            }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn has_activity_below_for_letterbox(&self, activity: &ActivityRecord)
        -> Result<bool, String> {
        let mut below = false;
        for candidate in self.activities_top_to_bottom()? {
            if below && !candidate.is_finishing() { return Ok(true); }
            if std::ptr::eq(candidate.as_ref(), activity) { below = true; }
        }
        Ok(false)
    }

    fn current_windowing_mode_for_info(&self) -> Result<i32, String> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.full_configuration().window.windowing_mode)
            .ok_or_else(|| "Task WindowContainer not assigned".to_owned())
    }

    fn display_content_for_info(&self) -> Result<Option<Arc<DisplayContent>>, String> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Task WindowContainer not assigned")?.display_content()
    }

    pub(in crate::window_manager) fn display_area_for_info(&self) -> Result<Option<Arc<TaskDisplayArea>>, String> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match parent {
            Some(AreaParent::Task(parent)) => parent.upgrade()
                .ok_or("Task parent released")?.display_area_for_info(),
            Some(AreaParent::TaskDisplayArea(parent)) => parent.upgrade()
                .map(Some).ok_or_else(|| "TaskDisplayArea parent released".to_owned()),
            None => Ok(None),
            _ => Err("Task parent outside the paired Task/TaskDisplayArea hierarchy".into()),
        }
    }

    pub(in crate::window_manager) fn for_each_leaf_task(self: Arc<Self>,
        visit: &mut dyn FnMut(Arc<Task>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let mut stack = vec![self];
        while let Some(task) = stack.pop() {
            let children = task.task_children_top_down().map_err(task_boundary)?;
            if children.is_empty() {
                visit(task)?;
            } else {
                stack.extend(children.into_iter().rev());
            }
        }
        Ok(())
    }

    fn task_children_top_down(&self) -> Result<Vec<Arc<Task>>, String> {
        let children = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Task WindowContainer not assigned")?.children().to_vec();
        let mut tasks = Vec::new();
        for child in children.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() { tasks.push(task); }
            else if child.as_activity_record().is_none() {
                return Err("TaskInfo TaskFragment child type is not paired".into());
            }
        }
        Ok(tasks)
    }

    /// Original intent, then affinityIntent, then the physical topmost descendant Task.
    fn base_intent_for_info(&self) -> Result<Option<Arc<Mutex<ParcelledIntent>>>, String> {
        let own = {
            let guard = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = guard.as_ref().ok_or("Task constructor fields not assigned")?;
            fields.base_intent.as_ref().or(fields.affinity_intent.as_ref()).cloned()
        };
        if own.is_some() { return Ok(own); }
        if let Some(top) = self.task_children_top_down()?.into_iter().next() {
            return top.base_intent_for_info();
        }
        Ok(None)
    }

    /// Task.getOrganizedTask checks this original organizer field before its immediate parent.
    pub(in crate::window_manager) fn organized_task_for_finish(self: &Arc<Self>) -> Result<Option<Arc<Task>>, CallbackFailure> {
        let mut task = Some(self.clone());
        while let Some(current) = task {
            if current.task_organizer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
                return Ok(Some(current));
            }
            let parent = current.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            task = match parent {
                Some(AreaParent::Task(parent)) => Some(parent.upgrade()
                    .ok_or_else(|| task_boundary("Task parent released"))?),
                _ => None,
            };
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn on_size_compat_activity_changed(&self) -> Result<(), CallbackFailure> {
        self.dispatch_task_info_changed_if_needed(true)
    }

    fn is_organized_task_for_activity(&self, activity: &ActivityRecord) -> Result<bool, String> {
        let mut task = activity.task_for_info()?;
        while let Some(current) = task {
            let organized = current.task_organizer.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
            if organized { return Ok(std::ptr::eq(current.as_ref(), self)); }
            let parent = current.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            task = match parent {
                Some(AreaParent::Task(parent)) => Some(parent.upgrade().ok_or("Task parent released")?),
                _ => None,
            };
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn is_resizeable_for_info(&self) -> Result<bool, CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        let force = atm.windowing_capabilities().map_err(CallbackFailure::new)?
            .force_resizable_activities && self.activity_type() == 1;
        if force { return Ok(true); }
        let guard = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = guard.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
        Ok(native_framework::native_activity_info_config::is_resizeable_mode(fields.resize_mode)
            || fields.supports_picture_in_picture)
    }

    pub(in crate::window_manager) fn supports_multi_window_for_info(&self, tda: Option<&TaskDisplayArea>)
        -> Result<bool, CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| task_boundary("Task ATMS released"))?;
        if !atm.windowing_capabilities().map_err(CallbackFailure::new)?.supports_multi_window {
            return Ok(false);
        }
        let Some(tda) = tda else { return Ok(false); };
        // This is Task itself (TaskFragment.getTask returns this same object).
        if !self.is_resizeable_for_info()? && !tda.supports_non_resizable_multi_window()? {
            return Ok(false);
        }
        let root = self.root_activity_for_launch()?;
        let (min_width, min_height) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fields.min_width, fields.min_height)
        };
        tda.supports_activity_min_width_height_multi_window(min_width, min_height, root.as_deref())
    }

    fn display_cutout_insets_for_info(&self)
        -> Result<Option<native_framework::native_rect::Rect>, CallbackFailure> {
        let Some(display) = self.display_content_for_info().map_err(task_boundary)? else { return Ok(None); };
        let Some(cutout) = display.display_info_for_policy().map_err(task_boundary)?.cutout else { return Ok(None); };
        if let Some(activity) = self.top_visible_activity_for_touch()? {
            if let Some(window) = activity.find_main_window(true)? {
                const SHORT_EDGES: i32 = 1;
                const ALWAYS: i32 = 3;
                if matches!(window.layout_in_display_cutout_mode(), SHORT_EDGES | ALWAYS) {
                    return Ok(None);
                }
            }
        }
        let [left, top, right, bottom] = cutout.0.safe_insets();
        Ok(Some(native_framework::native_rect::Rect { left, top, right, bottom }))
    }

    fn relative_position_for_info(&self)
        -> Result<native_framework::native_graphics_point_client::Point, String> {
        let bounds = self.configuration_pair()?.0.window.bounds;
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut position = native_framework::native_graphics_point_client::Point::new(bounds.left, bounds.top);
        if let Some(parent) = parent {
            let parent_bounds = parent.configuration_pair()?.0.window.bounds;
            position.x = position.x.wrapping_sub(parent_bounds.left);
            position.y = position.y.wrapping_sub(parent_bounds.top);
        }
        Ok(position)
    }

    pub(in crate::window_manager) fn should_sleep_activities_for_info(&self) -> Result<bool, String> {
        let display = self.display_content_for_info()?;
        let keyguard_display = match &display {
            Some(display) => Arc::clone(display),
            None => self.root.upgrade().ok_or("Task Root released")?.default_display_content()?,
        };
        let atm = self.atm.upgrade().ok_or("Task ATMS released")?;
        if atm.keyguard_going_away_for_display(keyguard_display.display_id_for_root())
            && self.is_focused_root_task_on_display().map_err(|failure| failure.to_string())?
            && keyguard_display.is_default_display_for_policy() {
            return Ok(false);
        }
        Ok(display.map_or_else(|| atm.is_sleeping(), |display| display.sleeping_for_task_info()))
    }

    /// Original getTaskInfo -> fillTaskInfo, under the same ATMS/WMS global monitor. It is
    /// unconditionally evaluated by updateTaskDescription before inspecting any listener.
    /// No Default snapshot, task-ID-only substitute or second Package resolution is used.
    pub(in crate::window_manager) fn get_task_info(&self)
        -> Result<Arc<crate::native_activity_task_manager::TaskDescriptionInfo>, CallbackFailure> {
        let area = self.display_area_for_info().map_err(task_boundary)?;
        self.fill_task_info(area.as_ref(), false).map(Arc::new)
    }

    /// Original getStartingWindowInfo(activity), under the global lock held by the
    /// TaskOrganizerController caller. Created-activity main-window layout params and a
    /// top fullscreen opaque window's insets/params are not paired.
    fn starting_window_info(&self, activity: &ActivityRecord)
        -> Result<native_framework::native_activity_task_manager_framework::starting_window_info::StartingWindowInfo,
            CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::starting_window_info::*;
        let area = self.display_area_for_info().map_err(task_boundary)?;
        let mut task_info = self.fill_task_info(area.as_ref(), false)?;
        let target_activity_info = match &task_info.top_activity_info {
            Some(top) if !Arc::ptr_eq(top, &activity.info) => Some(Arc::clone(&activity.info)),
            _ => None,
        };
        let is_keyguard_occluded = self.service_for_app_animation()?
            .activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
            .is_display_occluded_for_starting_window(0);
        let starting_window_type_parameter = activity.starting_data_type_params()
            .unwrap_or(TYPE_PARAMETER_ACTIVITY_CREATED | TYPE_PARAMETER_WINDOWLESS);
        // Local deviation (BACKLOG, snapshot starting window): mainWindowLayoutParams,
        // requestedVisibleTypes and the top opaque window's InsetsState/LayoutParams are
        // read only by Shell's TaskSnapshotWindow, which is not ported; they stay unset.
        task_info.configuration = native_framework::native_configuration::ConfigurationReference::from_value(
            activity.full_configuration_for_starting_window()?);
        let mut info = StartingWindowInfo::new(Arc::new(task_info));
        info.target_activity_info = target_activity_info;
        info.is_keyguard_occluded = is_keyguard_occluded;
        info.starting_window_type_parameter = starting_window_type_parameter;
        Ok(info)
    }

    /// Original TaskOrganizerController.addStartingWindow(task, activity, theme, null).
    /// getRootTask is never null; the StartingData test precedes the organizer peek.
    pub(in crate::window_manager) fn add_starting_window_for_organizer(&self, activity: &Arc<ActivityRecord>, theme: i32)
        -> Result<bool, CallbackFailure> {
        if activity.starting_data_type_params().is_none() { return Ok(false); }
        let atm = self.service_for_app_animation()?
            .activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        atm.add_starting_window_for_organizer(&mut || self.starting_window_info(activity),
            theme, activity.token.clone())
    }

    /// Original TaskOrganizerController.removeStartingWindow(task, prepareAnimation).
    /// A starting-window activity with a live main window reaches the IME defer and
    /// reveal-leash producers, which are not paired.
    pub(in crate::window_manager) fn remove_starting_window_for_organizer(&self, prepare_animation: bool)
        -> Result<(), CallbackFailure> {
        let atm = self.service_for_app_animation()?
            .activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        atm.remove_starting_window_for_organizer(&mut || {
            use native_framework::native_activity_task_manager_framework::task_organizer::StartingWindowRemovalInfo;
            let mut info = StartingWindowRemovalInfo { task_id: self.task_id_for_launch(), ..Default::default() };
            let display = self.display_content_for_info().map_err(task_boundary)?;
            info.play_reveal_animation = prepare_animation && match display {
                Some(display) => display.display_info_for_policy().map_err(task_boundary)?.state == 2,
                None => false,
            };
            let _play_shift_up = !crate::native_activity_task_manager::ActivityTaskStarterTask::in_multi_window_mode(self)?;
            if !self.has_parent() { return Ok(info); }
            let top = self.activities_top_to_bottom().map_err(task_boundary)?.into_iter()
                .find(|activity| activity.has_starting_window_child());
            if let Some(top) = top {
                // Set defer remove mode for IME.
                let dc = top.display_for_app_animation()?;
                let ime_window = dc.input_method_window_for_insets();
                info.defer_remove_for_ime_mode = if top.is_visible_requested() && ime_window.is_some()
                    && dc.may_ime_show_on_launching_activity(&top)?
                    && dc.is_fixed_rotation_launching_app(&top) {
                    2 // DEFER_MODE_ROTATION
                } else if dc.may_ime_show_on_launching_activity(&top)? {
                    1 // DEFER_MODE_NORMAL
                } else {
                    0 // DEFER_MODE_NONE
                };
                // No app window (the app may have crashed): remove without reveal, as original.
                // Local deviation (BACKLOG) for a live main window: the original
                // applyStartingWindowAnimation leash, mainFrame and letterbox corner radius
                // (shift-up case) and the leash-less fade (multi-window case) only feed
                // Shell's SplashScreenExitAnimation, which is not ported. The splash is
                // removed through Shell's non-reveal branch (hide root view, then
                // removeView); the app window itself is unaffected.
                info.play_reveal_animation = false;
            }
            Ok(info)
        })
    }

    fn trim_task_info(&self, info: &mut crate::native_activity_task_manager::TaskDescriptionInfo,
        effective_uid: i32) -> Result<(), CallbackFailure> {
        let base_uid = self.activities_top_to_bottom().map_err(task_boundary)?
            .into_iter().rev().find(|activity| !activity.is_finishing())
            .map_or(effective_uid, |activity| activity.info_value().uid);
        native_framework::native_activity_task_manager_framework::recent_task_info::RecentTaskInfo::
            trim_ineffective_info(info, effective_uid, base_uid)
    }

    fn fill_task_info(&self, tda: Option<&Arc<TaskDisplayArea>>, keep_intent_extra: bool)
        -> Result<crate::native_activity_task_manager::TaskDescriptionInfo, CallbackFailure> {
        let activities = self.activities_top_to_bottom().map_err(task_boundary)?;
        let mut launch_cookies = Vec::new();
        let own_cookie = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.launch_cookie.clone();
        let (top, base_activity, num_activities) = {
            let mut add_cookie = |cookie: Option<SpIBinder>| {
                if let Some(cookie) = cookie {
                    if !launch_cookies.iter().any(|old| old == &cookie) { launch_cookies.push(cookie); }
                }
            };
            add_cookie(own_cookie);
            let mut top: Option<Arc<ActivityRecord>> = None;
            let mut base_activity = None;
            let mut num_activities: i32 = 0;
            // TaskInfoHelper adds even a finishing activity's cookie before testing finishing.
            for activity in &activities {
                add_cookie(activity.launch_cookie_for_info());
                if activity.is_finishing() { continue; }
                num_activities = num_activities.wrapping_add(1);
                base_activity = Some(activity.component_for_info().map_err(task_boundary)?);
                if top.is_none() { top = Some(Arc::clone(activity)); }
            }
            (top, base_activity, num_activities)
        };
        let leaf = self.task_children_top_down().map_err(task_boundary)?.is_empty();
        let (user_id, task_id, orig_activity, real_activity, last_active_time, source_description) = {
            let guard = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = guard.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
            (if leaf { fields.user_id } else { fields.current_user }, fields.id,
                fields.orig_activity.clone(), fields.real_activity.clone(), fields.touch_active_time,
                Arc::clone(&fields.task_description))
        };
        let display_id = self.display_id_from_container().map_err(task_boundary)?;
        let display_area_feature_id = tda.map(|tda| tda.feature_id())
            .transpose().map_err(task_boundary)?.unwrap_or(-1);
        let source_intent = self.base_intent_for_info().map_err(task_boundary)?;
        let base_intent = match source_intent {
            None => ParcelledIntent::default(),
            Some(intent) => {
                let mut snapshot = {
                    let source = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if keep_intent_extra {
                        source.clone()
                    } else {
                        let mut value = source.value.clone_filter();
                        value.flags = source.value.flags;
                        let mut filtered = ParcelledIntent::from(value);
                        filtered.data_uri_type = source.data_uri_type;
                        filtered
                    }
                };
                if keep_intent_extra {
                    let mut child = Some(&mut snapshot);
                    while let Some(node) = child {
                        node.extras = node.extras.as_ref().map(|extras| extras.shallow_copy())
                            .transpose().map_err(|status|
                                native_framework::native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
                        child = node.selector.as_deref_mut();
                    }
                }
                snapshot
            }
        };
        let is_running = top.is_some();
        let top_activity = top.as_ref().map(|top| top.component_for_info())
            .transpose().map_err(task_boundary)?;
        let task_description = TaskDescription::new_default();
        task_description.copy_from(&source_description);
        drop(source_description);
        let supports_multi_window = self.supports_multi_window_for_info(tda.map(Arc::as_ref))?;
        let mut configuration = self.configuration_pair().map_err(task_boundary)?.0;
        configuration.window.activity_type = self.activity_type();
        configuration.window.windowing_mode = self.current_windowing_mode_for_info().map_err(task_boundary)?;
        let token = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment fields not assigned"))?
            .remote_token.to_window_container_token();
        let top_task = top.as_ref().map(|top| top.task_for_info())
            .transpose().map_err(task_boundary)?.flatten();
        let description_task = top_task.as_deref().unwrap_or(self);
        let resize_mode = description_task.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Top Task fields not assigned"))?.resize_mode;
        let top_activity_type = description_task.activity_type();
        let display_cutout_insets = description_task.display_cutout_insets_for_info()?;
        let is_resizeable = self.is_resizeable_for_info()?;
        let (min_width, min_height) = {
            let guard = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = guard.as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?;
            (fields.min_width, fields.min_height)
        };
        let display = self.display_content_for_info().map_err(task_boundary)?;
        let default_min_size = display.as_ref().map(|display| display.min_task_size_for_info())
            .transpose().map_err(task_boundary)?.unwrap_or(220);
        let position_in_parent = self.relative_position_for_info().map_err(task_boundary)?;
        let top_activity_info = top.as_ref().map(|top| Arc::clone(&top.info));
        let picture_in_picture_params = top.as_ref().and_then(|top| top.picture_in_picture_params_for_info());
        let launch_into_pip_host_task_id = if picture_in_picture_params.as_ref()
            .map_or(false, |params| params.is_launch_into_pip()) {
            top.as_ref().and_then(|top| top.last_parent_before_pip_for_info())
                .map_or(-1, |task| task.task_id())
        } else { -1 };
        let last_parent_task_id_before_pip = top.as_ref()
            .and_then(|top| top.last_parent_before_pip_for_info()).map_or(-1, |task| task.task_id());
        let should_dock_big_overlays = top.as_ref().map_or(false, |top| top.should_dock_big_overlays_for_info());
        let top_activity_locus_id = top.as_ref().and_then(|top| top.locus_id_for_info());
        let is_top_resumed = match &top {
            Some(top) => self.is_organized_task_for_activity(top).map_err(task_boundary)?
                && top.is_resumed_for_info(),
            None => false,
        };
        let is_top_visible = match &top {
            Some(top) => self.is_organized_task_for_activity(top).map_err(task_boundary)? && top.is_visible(),
            None => false,
        };
        let mut top_activity_in_size_compat = is_top_visible
            && top.as_ref().expect("visible top").in_size_compat_mode()?;
        if top_activity_in_size_compat && self.service.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .letterbox_configuration_for_activity().map_err(CallbackFailure::new)?
            .is_translucent_letterboxing_enabled() {
            top_activity_in_size_compat = top.as_ref().expect("size compat top")
                .occludes_parent_for_visibility(true)?;
        }
        let top_activity_eligible_for_letterbox_education = is_top_resumed
            && top.as_ref().expect("resumed top").eligible_for_letterbox_education()?;
        let camera_compat_control_state = if is_top_resumed {
            top.as_ref().expect("resumed top").camera_compat_control_state_for_info()
        } else { 0 };
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let parent_task_id = match parent {
            Some(AreaParent::Task(parent)) => {
                let parent = parent.upgrade().ok_or_else(|| task_boundary("Task parent released"))?;
                let created = parent.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(|| task_boundary("Parent TaskFragment not assigned"))?
                    .created_by_organizer;
                if created { parent.task_id() } else { -1 }
            }
            _ => -1,
        };
        let is_focused = display.as_ref().map(|display| display.is_task_focused(self))
            .transpose().map_err(task_boundary)?.unwrap_or(false);
        let force_hidden = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.force_hidden_flags != 0;
        let is_visible = self.has_parent() && !force_hidden && activities.iter().any(|activity| activity.is_visible());
        let is_visible_requested = self.visible_requested().map_err(task_boundary)?;
        let is_sleeping = self.should_sleep_activities_for_info().map_err(task_boundary)?;
        let is_letterbox_double_tap_enabled = top.as_ref()
            .map(|top| top.letterbox_double_tap_education_for_info()).transpose()?.unwrap_or(false);
        let mut top_activity_letterbox_vertical_position = -1;
        let mut top_activity_letterbox_horizontal_position = -1;
        let mut top_activity_letterbox_width = -1;
        let mut top_activity_letterbox_height = -1;
        let is_from_letterbox_double_tap = top.as_ref()
            .map(|top| top.consume_letterbox_double_tap_for_info()).transpose()?.unwrap_or(false);
        if is_letterbox_double_tap_enabled {
            let top = top.as_ref().expect("education requires a top ActivityRecord");
            let bounds = top.bounds_for_info().map_err(task_boundary)?;
            top_activity_letterbox_width = bounds.right.wrapping_sub(bounds.left);
            top_activity_letterbox_height = bounds.bottom.wrapping_sub(bounds.top);
            if top_activity_letterbox_width < top_activity_letterbox_height {
                top_activity_letterbox_horizontal_position = top.letterbox_horizontal_position_for_info()?;
            } else {
                top_activity_letterbox_vertical_position = top.letterbox_vertical_position_for_info()?;
            }
        }
        // Final mutable/child objects are allocated once at this real snapshot constructor,
        // then retained unchanged by SDK getters and local callbacks (not recopied per read).
        let base_intent = Arc::new(base_intent);
        let configuration = native_framework::native_configuration::ConfigurationReference::from_value(configuration);
        let position_in_parent = Arc::new(Mutex::new(position_in_parent));
        Ok(crate::native_activity_task_manager::TaskDescriptionInfo {
            object_token: native_framework::native_handler_runtime::ObjectToken::new(),
            running_task_id_legacy: 0,
            user_id, task_id, is_running, base_intent, base_activity, top_activity,
            orig_activity, real_activity, num_activities, last_active_time, display_id,
            display_area_feature_id, task_description, top_activity_locus_id, supports_multi_window,
            resize_mode, configuration, token, picture_in_picture_params, should_dock_big_overlays,
            launch_into_pip_host_task_id, last_parent_task_id_before_pip, display_cutout_insets,
            top_activity_type, top_activity_info, top_activity_in_size_compat,
            top_activity_eligible_for_letterbox_education, is_letterbox_double_tap_enabled,
            is_from_letterbox_double_tap, top_activity_letterbox_vertical_position,
            top_activity_letterbox_horizontal_position, top_activity_letterbox_width,
            top_activity_letterbox_height, is_resizeable, min_width, min_height,
            default_min_size, position_in_parent, launch_cookies, parent_task_id,
            is_focused, is_visible, is_visible_requested, is_sleeping, camera_compat_control_state,
        })
    }

    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        let visible = crate::window_manager::display_area::visibility_after_child_change(child, |read| {
            let guard = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = guard.as_ref().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?;
            read(state);
            Ok(())
        })?;
        let changed = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task WindowContainer not assigned"))?.set_visible_requested(visible);
        if changed {
            let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(parent) = parent { parent.on_child_visible_requested_changed(Some(self))?; }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn has_immediate_task_parent(&self, task: &Task) -> bool {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match parent {
            Some(AreaParent::Task(parent)) => parent.upgrade()
                .map_or(false, |parent| std::ptr::eq(parent.as_ref(), task)),
            _ => false,
        }
    }

    /// WindowContainer.isDescendantOf walks the original physical Task parents.
    pub(in crate::window_manager) fn has_task_ancestor(self: &Arc<Self>, ancestor: &Task)
        -> Result<bool, String> {
        let mut current = Arc::clone(self);
        loop {
            if std::ptr::eq(current.as_ref(), ancestor) { return Ok(true); }
            let parent = current.parent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned();
            match parent {
                Some(AreaParent::Task(parent)) => {
                    current = parent.upgrade().ok_or("Task physical parent released")?;
                }
                _ => return Ok(false),
            }
        }
    }

    /// Original WindowContainer.getDisplayId, not a search for a matching Task ID.
    pub(in crate::window_manager) fn display_id_from_container(&self) -> Result<i32, String> {
        let display = self.superclass.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Task WindowContainer superclass is not assigned")?
            .display_content()?;
        Ok(display.map_or(INVALID_DISPLAY, |display| display.display_id_for_root()))
    }
    /// TaskFragment.getRootTaskFragment follows Task parents; a detached Task is its own root.
    pub(in crate::window_manager) fn root_task_for_launch_ticks(self: &Arc<Self>)
        -> Result<Arc<Self>, String> {
        let mut task = Arc::clone(self);
        loop {
            let parent = task.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned();
            match parent {
                Some(AreaParent::Task(parent)) => {
                    task = parent.upgrade().ok_or("Task parent released during getRootTask")?;
                }
                // A non-Task parent ends TaskFragment recursion, even before display attachment.
                _ => return Ok(task),
            }
        }
    }

    pub(in crate::window_manager) fn created_by_organizer(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.created_by_organizer)
    }

    pub(in crate::window_manager) fn is_organized_for_input(&self) -> bool {
        self.task_organizer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    fn top_most_task_for_input(self: &Arc<Self>) -> Result<Arc<Self>, CallbackFailure> {
        match self.task_children_top_down().map_err(task_boundary)?.first() {
            Some(task) => task.top_most_task_for_input(),
            None => Ok(self.clone()),
        }
    }
    pub(in crate::window_manager) fn crop_windows_to_root_task_bounds(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        if matches!(self.activity_type(), 2 | 3) {
            let root = self.root_task_for_launch_ticks().map_err(task_boundary)?;
            let top_non_organized = if root.created_by_organizer()? { root.top_most_task_for_input()? } else { root };
            if Arc::ptr_eq(self, &top_non_organized) || self.has_task_ancestor(&top_non_organized).map_err(task_boundary)? {
                return Ok(false);
            }
        }
        self.is_resizeable_for_info()
    }
    pub(in crate::window_manager) fn dim_bounds_for_input(self: &Arc<Self>) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        if self.parent_for_ordering().as_ref().map_or(true, |parent| !matches!(parent, AreaParent::Task(_))) {
            return self.bounds_for_metrics();
        }
        let root = self.root_task_for_launch_ticks().map_err(task_boundary)?;
        if self.windowing_mode_for_launch()? == 5 {
            let mut bounds = None::<native_framework::native_rect::Rect>;
            for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
                if activity.is_exiting_for_window_visibility() || !activity.is_client_visible()?
                    || !activity.is_visible_requested() {
                    continue;
                }
                if let Some(window) = activity.find_main_window(true)? {
                    let rect = window.window.frame_with_visible_insets()?;
                    bounds.get_or_insert_with(Default::default).union(rect);
                }
            }
            if let Some(bounds) = bounds {
                return Ok(bounds);
            }
        }
        if !self.match_parent_bounds()? {
            let mut bounds = root.bounds_for_metrics()?;
            bounds.intersect(self.bounds_for_metrics()?);
            return Ok(bounds);
        }
        self.bounds_for_metrics()
    }

    pub(in crate::window_manager) fn is_drag_resizing(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task fields not assigned"))?.drag_resizing)
    }

    pub(in crate::window_manager) fn set_drag_resizing(self: &Arc<Self>, resizing: bool)
        -> Result<(), CallbackFailure> {
        if self.is_drag_resizing()? == resizing { return Ok(()); }
        if resizing && self.root_task_for_launch_ticks().map_err(task_boundary)?
            .window_configuration_for_ordering()?.windowing_mode != 5 {
            let id = self.root_task_for_launch_ticks().map_err(task_boundary)?.task_id();
            return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                "Drag resize not allow for root task id={id}").to_utf16_vec())));
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task fields not assigned"))?.drag_resizing = resizing;
        self.reset_drag_resizing_change_reported()
    }

    /// Task.removeLaunchTickMessages visits original ActivityRecord children top to bottom.
    pub(in crate::window_manager) fn remove_launch_tick_messages(&self) -> Result<(), CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotFound, "Task ATMS released during launch-tick removal")))?;
        let handler = atm.activity_idle_launch_handler();
        self.remove_launch_ticks_from_children(&handler)
    }

    fn remove_launch_ticks_from_children(&self, handler: &Handler)
        -> Result<(), CallbackFailure> {
        let children = self.superclass.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "Task WindowContainer is not assigned")))?
            .children().to_vec();
        for child in children.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() {
                task.remove_launch_ticks_from_children(handler)?;
            } else if let Some(record) = child.as_activity_record() {
                record.remove_launch_tick_runnable(handler);
            } else {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "Task has an unpaired Activity child type")));
            }
        }
        Ok(())
    }
    /// The same TaskFragment/WindowContainer configuration pair inherited by its
    /// ActivityRecord children when WindowContainer.setParent attaches them.
    pub(in crate::window_manager) fn configuration_pair(&self) -> Result<(Configuration, Configuration), String> {
        let guard = self
            .superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = guard
            .as_ref()
            .ok_or("Task WindowContainer superclass is not assigned")?;
        Ok((
            state.full_configuration(),
            state.merged_override_configuration().clone(),
        ))
    }

    /// Snapshot of the original WindowContainer.mChildren, retaining exactly
    /// the same ActivityRecord identities used for visibility and process attach.
    pub(in crate::window_manager) fn activity_children_snapshot(&self) -> Result<Vec<Arc<ActivityRecord>>, String> {
        let children = self
            .superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .ok_or("Task WindowContainer superclass is not assigned")?
            .children()
            .to_vec();
        children
            .into_iter()
            .map(|child| {
                child
                    .as_activity_record()
                    .ok_or_else(|| "HOME Task has a non-ActivityRecord child".to_owned())
            })
            .collect()
    }

    /// WindowContainer.forAllLeafTaskFragments(Predicate) visits TaskFragment children from
    /// top to bottom and invokes the predicate only on a fragment without fragment children.
    /// Task is the only TaskFragment concrete type in this reached HOME hierarchy. Retain each
    /// original Arc, including a still-empty leaf, rather than projecting a second Task tree.
    pub(in crate::window_manager) fn leaf_task_fragments_top_down(self: &Arc<Self>) -> Result<Vec<Arc<Self>>, String> {
        let mut result = Vec::new();
        self.append_leaf_task_fragments_top_down(&mut result)?;
        Ok(result)
    }

    fn append_leaf_task_fragments_top_down(
        self: &Arc<Self>,
        result: &mut Vec<Arc<Self>>,
    ) -> Result<(), String> {
        let children = self
            .superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .ok_or("Task WindowContainer superclass is not assigned")?
            .children()
            .to_vec();
        let mut has_fragment_child = false;
        for child in children.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() {
                has_fragment_child = true;
                task.append_leaf_task_fragments_top_down(result)?;
            } else if child.as_activity_record().is_none() {
                return Err("Task has an unpaired TaskFragment child type".into());
            }
        }
        if !has_fragment_child {
            result.push(Arc::clone(self));
        }
        Ok(())
    }

    /// Root.anyTaskForId searches attached descendants before RecentTasks. A newly-created
    /// HOME leaf is not in Recents yet, so checking only the root Task would miss its live ID.
    pub(in crate::window_manager) fn contains_attached_task_id(&self, task_id: i32) -> Result<bool, String> {
        if self.task_id() == task_id {
            return Ok(true);
        }
        let children = self
            .superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .ok_or("Task WindowContainer superclass is not assigned")?
            .children()
            .to_vec();
        for child in children.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() {
                if task.contains_attached_task_id(task_id)? {
                    return Ok(true);
                }
            } else if child.as_activity_record().is_none() {
                return Err("Task has an unpaired TaskFragment child type".into());
            }
        }
        Ok(false)
    }

    /// The TaskInfo fields actually read by PermissionPolicy are captured from this Task's
    /// WindowContainer children and DisplayContent at the policy call, under ATMS.mGlobalLock.
    #[cfg(target_os = "android")]
    pub(in crate::window_manager) fn notification_dialog_task_info(
        &self,
    ) -> Result<NotificationDialogTaskInfo, CallbackFailure> {
        let activities = self.activity_children_snapshot().map_err(|error| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error))
        })?;
        let mut top: Option<&Arc<ActivityRecord>> = None;
        let mut base_activity_package = None;
        let mut num_activities = 0;
        for activity in activities.iter().rev() {
            if activity.is_finishing() {
                continue;
            }
            num_activities += 1;
            let component = activity.activity_component_for_input_sink()?;
            base_activity_package = Some(component.package_name().to_owned());
            if top.is_none() {
                top = Some(activity);
            }
        }
        let top_activity_name = top.map(|activity| activity.info_value().class_name);
        // Task.hasVisibleChildren first requires an attached, non-force-hidden Task before
        // scanning the same child records with ActivityRecord.isVisible. This HOME leaf is
        // never force-hidden by an organizer in the currently reached branch.
        let visible = self.has_parent() && activities.iter().any(|activity| activity.is_visible());
        let activity_type = self.activity_type();
        let (task_id, source_intent) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Task constructor fields are not assigned",
                ))
            })?;
            (fields.id, fields.base_intent.clone())
        };
        if num_activities != 0 && activity_type == ACTIVITY_TYPE_HOME && source_intent.is_none() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "HOME Task has an ActivityRecord before Task.setIntent",
            )));
        }
        let base_intent = source_intent.map_or_else(Intent::default, |source| {
            let source = source
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut copy = source.value.clone_filter();
            copy.flags = source.value.flags;
            copy
        });
        let display = self
            .root
            .upgrade()
            .ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "Task Root owner was released",
                ))
            })?
            .default_display_content()
            .map_err(|error| {
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error))
            })?;
        Ok(NotificationDialogTaskInfo {
            task_id,
            base_intent,
            base_activity_package,
            top_activity_name,
            num_activities,
            focused: display.is_task_focused(self).map_err(task_boundary)?,
            visible,
            running: top.is_some(),
        })
    }

    /// `Task.addChild(ActivityRecord, position)` publishes the already-constructed record in
    /// this Task's one WindowContainer child list. The same identity is then traversed by Root
    /// attachApplication, visibility, input and lifecycle; no parallel ATMS task model is used.
    /// Constructor side effects must have completed before this method is reached.
    #[allow(dead_code)] // Called by the original ActivityStarter publication batch.
    pub(in crate::window_manager) fn attach_activity_child(
        self: &Arc<Self>,
        activity: Arc<ActivityRecord>,
        display: &Arc<DisplayContent>,
    ) -> Result<(), CallbackFailure> {
        let (had_activity, inherited_type) = (|| -> Result<(bool, i32), String> {
        if activity.has_parent() {
            return Err("ActivityRecord already has a WindowContainer parent".to_owned());
        }
        let had_activity = !self.activity_children_snapshot()?.is_empty();
        let inherited_type = self.activity_type();
        Ok((had_activity, inherited_type))
        })().map_err(task_boundary)?;
        let child: Arc<dyn DisplayAreaObject> = activity.clone();
        let position = self.adjusted_child_position(&child, i32::MAX)?;
        // Bind only after Task.addChild's ordered user/always-on-top queries; no
        // extra Rust Task field mutex remains held across a Record/owner callback.
        activity.bind_task_on_attachment(self).map_err(task_boundary)?;
        (|| -> Result<(), CallbackFailure> {
        {
            let mut superclass = self
                .superclass
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = superclass
                .as_mut()
                .ok_or_else(|| task_boundary("Task WindowContainer superclass is not assigned"))?;
            // ActivityRecord.Builder has no Task. Establish its one parent relationship only at
            // the original TaskFragment.addChild publication point, never at token construction.
            state.insert_child(child, position);
        }
        activity.set_parent(AreaParent::Task(Arc::downgrade(self)))?;
        self.adjust_tree_weight(activity.tree_weight()?)?;
        self.on_child_visible_requested_changed(Some(activity.as_ref()))?;
        activity.on_display_changed(display)?;
        if let Some(parent) = activity.parent_for_ordering() {
            activity.on_configuration_changed(&parent.configuration_source_for_tree(TreeMember::Full)?)?;
        }
        Ok(())
        })()?;
        activity.on_parent_changed_for_launch(self, display)?;
        // TaskFragment.addChild performs these writes after super.addChild and its
        // WindowContainer parent callbacks, never at ActivityRecord construction.
        activity.mark_in_history_after_attachment().map_err(task_boundary)?;
        self.on_descendant_activity_added(had_activity, inherited_type, &activity)
    }

    fn on_descendant_activity_added(
        &self,
        had_activity: bool,
        inherited_type: i32,
        activity: &ActivityRecord,
    ) -> Result<(), CallbackFailure> {
        if !had_activity {
            let mut activity_type = activity.activity_type_for_task();
            if activity_type == 0 {
                const ACTIVITY_TYPE_STANDARD: i32 = 1;
                activity_type = if inherited_type == 0 { ACTIVITY_TYPE_STANDARD } else { inherited_type };
                activity.set_activity_type_for_task(activity_type, true)?;
            }
            if inherited_type != activity_type {
                if inherited_type != 0 {
                    let message: Vec<u16> =
                        format!("Can't change task activity type once set from {inherited_type} to {activity_type}")
                            .encode_utf16().collect();
                    return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
                }
                self.request_activity_type_original(activity_type)?;
            }
            let (calling_uid, calling_package, calling_feature) =
                activity.launch_origin_for_task().map_err(task_boundary)?;
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                fields.is_persistable = activity.is_persistable_for_task();
                fields.calling_uid = calling_uid;
                fields.calling_package = calling_package;
                fields.calling_feature = calling_feature;
            }
            let max_app_recents = native_framework::get_max_app_recents_limit_static().map_err(task_boundary)?;
            let max_recents = activity.info_value().activity_max_recents.max(1).min(max_app_recents);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.max_recents = max_recents;
        } else {
            activity.set_activity_type_for_task(inherited_type, false)?;
        }

        let Some(root) = self.root_activity_for_stopping()? else { return Ok(()); };
        let root_info = root.info_value();
        let update_identity = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            fields.base_intent.is_none() || (!fields.never_relinquish_identity
                && (fields.effective_uid == 1000 || fields.system_app || fields.effective_uid == root_info.uid))
        };
        if update_identity {
            self.relinquish_identity_from_root_activity(&root).map_err(task_boundary)?;
        }
        let (user_id, auth_package) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let package = fields.real_activity.as_ref()
                .map(|component| component.package_name().to_owned())
                .unwrap_or(root_info.package_name);
            (fields.user_id, package)
        };
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let auth = atm.lock_task_auth_for_activity(user_id, &auth_package,
            root.lock_task_launch_mode_for_task()).map_err(task_boundary)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.lock_task_auth = auth;
        self.update_task_description()
    }

    fn relinquish_identity_from_root_activity(
        &self,
        activity: &ActivityRecord,
    ) -> Result<(), String> {
        const FLAG_ACTIVITY_RESET_TASK_IF_NEEDED: u32 = 0x0020_0000;
        const FLAG_ACTIVITY_NEW_DOCUMENT: u32 = 0x0008_0000;
        const FLAG_ACTIVITY_RETAIN_IN_RECENTS: u32 = 0x0000_2000;
        const FLAG_AUTO_REMOVE_FROM_RECENTS: u32 = 0x2000;
        const FLAG_RELINQUISH_TASK_IDENTITY: u32 = 0x1000;
        const FLAG_SUPPORTS_PICTURE_IN_PICTURE: u32 = 0x0040_0000;
        let selected = activity.info_value();
        let source = activity
            .intent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let original_component = source
            .value
            .component
            .clone()
            .ok_or("Task.setIntent root ActivityRecord lacks component")?;
        let real_activity = selected
            .activity_target_activity
            .as_ref()
            .map(|target| ComponentName::new(selected.package_name.clone(), target.clone()))
            .unwrap_or_else(|| original_component.clone());
        let base_intent = if selected.activity_target_activity.is_some()
            || source.selector.is_some()
            || source.source_bounds.is_some()
        {
            let mut copy = source.clone();
            copy.selector = None;
            copy.source_bounds = None;
            Arc::new(Mutex::new(copy))
        } else {
            Arc::clone(&activity.intent)
        };
        let intent_flags = source.value.flags;
        drop(source);
        let (affinity, window_layout_affinity) = activity.task_affinities_for_task()?;
        let user_id = selected.uid.div_euclid(100_000);
        let (calling_uid, calling_package, calling_feature) = activity.launch_origin_for_task()?;
        {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields
                .as_mut()
                .ok_or("Task constructor fields are not assigned")?;
            // Task.setIntent(ActivityRecord) assigns caller before private setIntent's live
            // Settings query; a provider failure must not roll these already-written fields back.
            fields.calling_uid = calling_uid;
            fields.calling_package = calling_package;
            fields.calling_feature = calling_feature;
            fields.never_relinquish_identity = selected.flags & FLAG_RELINQUISH_TASK_IDENTITY == 0;
            if fields.base_intent.is_none() {
                fields.root_affinity = affinity.clone();
                fields.required_display_category = selected.activity_required_display_category.clone();
            }
            fields.base_intent = Some(base_intent);
            fields.real_activity = Some(real_activity);
            fields.orig_activity = selected
                .activity_target_activity
                .as_ref()
                .map(|_| original_component);
            fields.affinity = affinity;
            fields.window_layout_affinity = window_layout_affinity;
            fields.effective_uid = selected.uid;
            fields.system_app = selected.application_flags & 1 != 0;
            fields.user_id = user_id;
            fields.root_was_reset |= intent_flags & FLAG_ACTIVITY_RESET_TASK_IF_NEEDED != 0;
        }
        *self.string_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let service = self
            .service
            .upgrade()
            .ok_or("Task WMS owner released during setIntent")?;
        let settings = service.settings_and_device_config_for_display_policy().0;
        let user_setup_complete =
            settings.int_for_user(WmDisplayObservedSetting::UserSetupComplete, 0, user_id)? != 0;
        let resize_mode = activity.resize_mode_for_task();
        let mut fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields
            .as_mut()
            .ok_or("Task constructor fields are not assigned")?;
        fields.user_setup_complete = user_setup_complete;
        fields.auto_remove_recents = selected.flags & FLAG_AUTO_REMOVE_FROM_RECENTS != 0
            || (intent_flags & (FLAG_ACTIVITY_NEW_DOCUMENT | FLAG_ACTIVITY_RETAIN_IN_RECENTS))
                == FLAG_ACTIVITY_NEW_DOCUMENT
                && selected.activity_document_launch_mode == 0;
        // The Task constructor seeded this mode from the same, already-mutated ActivityRecord.
        // Re-evaluate the canonical record here because private setIntent does so after the
        // Settings read; never fall back to Starter's pre-constructor Package projection.
        if fields.resize_mode != resize_mode {
            return Err("Task.setIntent resize-mode transition needs the original visibility and task-description callbacks".into());
        }
        fields.supports_picture_in_picture = selected.flags & FLAG_SUPPORTS_PICTURE_IN_PICTURE != 0;
        Ok(())
    }

    // Task.updateTaskDescription's actual body, shared by child publication and ACC.
    // The caller holds the same ATMS global monitor; no extra field guard crosses
    // listener callbacks or the parent Task's recursive update.
    pub(in crate::window_manager) fn update_task_description(&self) -> Result<(), CallbackFailure> {
        let activities = self.activities_top_to_bottom().map_err(task_boundary)?;
        let effective_uid = self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task constructor fields are not assigned"))?
            .effective_uid;
        let mut root: Option<Arc<ActivityRecord>> = None;
        // getRootActivity(true): ignoreRelinquishIdentity=false, setToBottomIfNone=true.
        for activity in activities.iter().rev() {
            if root.is_none() { root = Some(Arc::clone(activity)); }
            if activity.is_finishing() { continue; }
            if root.as_ref().expect("bottom candidate assigned").is_finishing() {
                root = Some(Arc::clone(activity));
            }
            let selected = root.as_ref().expect("non-finishing root assigned");
            let selected_info = selected.info_value();
            let uid = if Arc::ptr_eq(selected, activity) { effective_uid } else { activity.info_value().uid };
            if selected_info.flags & 0x1000 == 0
                || (selected_info.uid != 1000 && selected_info.application_flags & 1 == 0
                    && selected_info.uid != uid) {
                break;
            }
            root = Some(Arc::clone(activity));
        }
        let Some(root) = root else { return Ok(()); };
        let description = TaskDescription::new_default();
        for activity in &activities {
            if !activity.is_task_overlay() {
                if let Some(source) = activity.task_description() {
                    if description.label().is_none() { description.set_label(source.label()); }
                    if description.raw_icon().is_none() {
                        // getRawIcon/setIcon keeps the same original Icon reference. No
                        // Bitmap conversion, filename load or new icon authority occurs here.
                        description.set_raw_icon(source.raw_icon());
                    }
                    if description.icon_filename().is_none() {
                        description.set_icon_filename(source.icon_filename());
                    }
                    if description.primary_color() == 0 {
                        description.set_primary_color(source.primary_color())?;
                    }
                    if description.background_color() == 0 {
                        description.set_background_color(source.background_color())?;
                    }
                    if description.status_bar_color() == 0 {
                        description.set_status_bar_color(source.status_bar_color());
                        description.set_ensure_status_bar_contrast_when_transparent(
                            source.ensure_status_bar_contrast_when_transparent());
                    }
                    if description.navigation_bar_color() == 0 {
                        description.set_navigation_bar_color(source.navigation_bar_color());
                        description.set_ensure_navigation_bar_contrast_when_transparent(
                            source.ensure_navigation_bar_contrast_when_transparent());
                    }
                    if description.background_color_floating() == 0 {
                        description.set_background_color_floating(source.background_color_floating())?;
                    }
                }
            }
            if Arc::ptr_eq(activity, &root) { break; }
        }
        // No incidental snapshot lease remains across the original listener calls.
        drop(activities);
        let (resize_mode, min_width, min_height) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields
                .as_ref()
                .ok_or_else(|| task_boundary("Task constructor fields are not assigned"))?;
            (
                fields.resize_mode,
                fields.min_width,
                fields.min_height,
            )
        };
        description.set_resize_mode(resize_mode);
        description.set_min_width(min_width);
        description.set_min_height(min_height);
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
            .ok_or_else(|| task_boundary("Task constructor fields are not assigned"))?
            .task_description = description;
        // Original getTaskInfo is evaluated even with no listener/organizer, after assigning
        // this Task's description and before any local notification or parent recursion.
        let info = self.get_task_info()?;
        self.atm
            .upgrade()
            .ok_or_else(|| task_boundary("Task ATMS owner released during description update"))?
            .notify_task_description_changed(info)?;
        let parent = self
            .parent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(AreaParent::Task(parent)) = parent {
            parent
                .upgrade()
                .ok_or_else(|| task_boundary("Task parent released during description propagation"))?
                .update_task_description()?;
        }
        self.dispatch_task_info_changed_if_needed(false)?;
        Ok(())
    }

    pub(in crate::window_manager) fn activities_top_to_bottom(&self) -> Result<Vec<Arc<ActivityRecord>>, String> {
        let children = self.superclass.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Task WindowContainer superclass is not assigned")?
            .children().to_vec();
        let mut result = Vec::new();
        for child in children.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() {
                result.extend(task.activities_top_to_bottom()?);
            } else if let Some(activity) = child.as_activity_record() {
                result.push(activity);
            } else {
                return Err("Task has an unpaired TaskFragment child type".into());
            }
        }
        Ok(result)
    }

    pub(in crate::window_manager) fn dispatch_task_info_changed_if_needed(&self, force: bool) -> Result<(), CallbackFailure> {
        // isOrganized tests this Task's original mTaskOrganizer, not whether a
        // process-global organizer service exists. Constructor initialization is null.
        if self.task_organizer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            return Ok(());
        }
        let same = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .organized_task_info_changed(same, force)
    }

    pub(in crate::window_manager) fn on_app_focus_changed(&self, has_focus: bool) -> Result<(), CallbackFailure> {
        self.dispatch_task_info_changed_if_needed(false)?;
        let parent = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let AreaParent::Task(task) = parent {
            task.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .dispatch_task_info_changed_if_needed(false)?;
        }
        self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .task_change_notifications().notify_task_focus_changed(self.task_id(), has_focus)
    }

    /// Task.Builder.build has already constructed the HOME leaf and assigned its inherited
    /// HOME activity type. Task.addChild inserts that same Task in the root's mChildren before
    /// WindowContainer.setParent runs display/configuration/surface callbacks. This path has
    /// same HOME leaf at the requested position; Recents preload uses POSITION_BOTTOM.
    #[allow(dead_code)] // Consumed by ActivityStarter.setNewTask after ActivityRecord completion.
    pub(in crate::window_manager) fn attach_home_leaf_child(
        self: &Arc<Self>,
        leaf: Arc<Task>,
        display: &Arc<DisplayContent>,
        requested_position: i32,
    ) -> Result<(), CallbackFailure> {
        if leaf.has_parent() {
            return Err(task_boundary("HOME leaf Task already has a WindowContainer parent"));
        }
        if self.activity_type() != ACTIVITY_TYPE_HOME || leaf.activity_type() != 0 {
            return Err(task_boundary("HOME child Builder activity type must inherit its parent"));
        }
        let child: Arc<dyn DisplayAreaObject> = leaf.clone();
        let position = self.adjusted_child_position(&child, requested_position)?;
        (|| -> Result<(), CallbackFailure> {
        {
            let mut superclass = self
                .superclass
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = superclass
                .as_mut()
                .ok_or_else(|| task_boundary("HOME root Task WindowContainer superclass is not assigned"))?;
            state.insert_child(child, position);
        }
        leaf.set_parent(AreaParent::Task(Arc::downgrade(self)))?;
        self.adjust_tree_weight(leaf.tree_weight()?)?;
        self.on_child_visible_requested_changed(Some(leaf.as_ref()))?;
        leaf.on_display_changed(display)?;
        if let Some(parent) = leaf.parent_for_ordering() {
            leaf.on_configuration_changed(&parent.configuration_source_for_tree(TreeMember::Full)?)?;
        }
        if leaf.activity_type() != ACTIVITY_TYPE_HOME {
            return Err(task_boundary("HOME child Task did not inherit its root activity type"));
        }
        Ok(())
        })()?;
        leaf.on_parent_changed_task_parent(self, display)?;
        // Task.addChild's post-super UID update is separate from Task.onParentChanged's update.
        self.root
            .upgrade()
            .ok_or_else(|| task_boundary("HOME root Root owner released after Task.addChild"))?
            .update_uids_present_on_display()
            .map_err(task_boundary)
    }

    fn on_parent_changed_task_parent(
        &self,
        parent: &Arc<Task>,
        display: &Arc<DisplayContent>,
    ) -> Result<(), CallbackFailure> {
        let service = self
            .service
            .upgrade()
            .ok_or_else(|| task_boundary("HOME leaf WMS released on parent attach"))?;
        let parent_surface = parent
            .surface_control()
            .ok_or_else(|| task_boundary("HOME root Task parent SurfaceControl is not assigned"))?;
        let id = self.task_id();
        let mut builder = display
            .make_policy_child_surface_builder(&service)
            .map_err(CallbackFailure::new)?;
        let surface = builder
            .set_name(&format!("Task={id}"))
            .set_parent(parent_surface)
            .set_effect_layer()
            .set_task_id_metadata(id)
            .set_callsite("WindowContainer.setInitialSurfaceControlProperties")
            .build()
            .map_err(|error| error.into_callback_failure())?;
        self.set_surface_control(Arc::clone(&surface));
        self.send_task_appeared_for_drawn()?;
        // The leaf is not organizer-created and its HOME parent is not organizer-created:
        // canBeOrganized=false, so Task.onParentChanged shows the new effect layer.
        let mut destination = display.lease_policy_pending_transaction().map_err(task_boundary)?;
        destination
            .transaction()
            .set_layer(&surface, 0)?
            .show(&surface)?;
        drop(destination);
        self.root
            .upgrade()
            .ok_or_else(|| task_boundary("HOME leaf Root released on parent attach"))?
            .update_uids_present_on_display().map_err(task_boundary)
    }

    /// ActivityRecord's exact realTheme fallback and AttributeCache Window TypedArray reads.
    /// This is evaluated after Package selects the live component and before ColorDisplay attach.
    #[allow(dead_code)] // Paired by the Home ActivityRecord constructor in this owner batch.
    pub(in crate::window_manager) fn activity_window_style(
        selected: &native_package_manager_internal_client::ResolvedActivity,
    ) -> Result<ActivityWindowStyle, native_framework::native_handler_runtime::CallbackFailure> {
        (|| -> Result<_, native_framework::native_activity_thread_runtime::ActivityThreadStartupError> {
        let theme = match selected.theme_resource_id() {
            0 if selected.target_sdk_version < 11 => styleables::THEME_RESOURCE,
            0 => styleables::THEME_HOLO,
            value => value,
        };
        let user_id = u32::try_from(selected.uid.div_euclid(100_000))
            .map_err(|_| "ActivityInfo UID has no Android user".to_owned())?;
        let style = native_framework::native_attribute_cache::get(
            &selected.package_name,
            theme,
            &WINDOW_STYLEABLE,
            user_id as i32,
            |array| {
                let translucent =
                    array.get_boolean_classified(styleables::WINDOW_WINDOWISTRANSLUCENT, false)?;
                let floating = array.get_boolean_classified(styleables::WINDOW_WINDOWISFLOATING, false)?;
                let occludes = !(floating || translucent)
                    || array.get_boolean_classified(styleables::WINDOW_WINDOWSHOWWALLPAPER, false)?;
                let no_display = array.get_boolean_classified(styleables::WINDOW_WINDOWNODISPLAY, false)?;
                Ok(ActivityWindowStyle {
                    occludes_parent: occludes,
                    style_fills_parent: occludes,
                    no_display,
                })
            },
        )?;
        Ok(style.unwrap_or(ActivityWindowStyle {
            occludes_parent: true,
            style_fills_parent: true,
            no_display: false,
        }))
        })().map_err(native_framework::native_activity_thread_runtime::ActivityThreadStartupError::into_callback_failure)
    }

    pub(in crate::window_manager) fn now_wall_millis() -> i64 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(time) => time.as_millis() as i64,
            Err(before) => -(before.duration().as_millis() as i64),
        }
    }

    /// Task.Builder has already validated its TDA and obtained this ID from
    /// the same ATMS Supervisor. This performs buildInner's true constructor.
    pub(in crate::window_manager) fn new_root_home(
        service: &Arc<WindowManagerService>, root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>, id: i32, info: &ActivityInfo, last_time_moved: i64,
    ) -> Result<Arc<Self>, TaskConstructionFailure> {
        Self::new_empty_builder_task(service, root, atm, id, info, last_time_moved,
            EmptyTaskBuilderInputs { created_by_organizer: false, defer_task_appear: false,
                remove_with_organizer: false, launch_cookie: None, intent: None })
    }
    /// WindowContainer and TaskFragment allocate the same state for fresh and
    /// restored Tasks. The Tree retains the Task only when the caller attaches it.
    fn allocate_task(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        created_by_organizer: bool,
    ) -> Arc<Self> {
        let task = Arc::new_cyclic(|same| Self {
            self_reference: same.clone(),
            service: Arc::downgrade(service),
            atm: Arc::downgrade(atm),
            root: Arc::downgrade(root),
            superclass: Mutex::new(None),
            fragment: Mutex::new(None),
            fields: Mutex::new(None),
            string_name: Mutex::new(None), object_hash: AtomicI32::new(0),
            #[cfg(target_os = "android")]
            removal_message_object: native_framework::native_handler_runtime::ObjectToken::new(),
            parent: Mutex::new(None),
            surface_control: Mutex::new(None),
            task_organizer: Mutex::new(None),
            task_appeared_sent: AtomicBool::new(false),
            remove_with_task_organizer: AtomicBool::new(false),
            adjacent_task_fragment: Mutex::new(None),
            delay_last_activity_removal: AtomicBool::new(false),
            last_rotation_display_id: std::sync::atomic::AtomicI32::new(-1),
            rotation: std::sync::atomic::AtomicI32::new(0),
            last_non_fullscreen_bounds: Mutex::new(None),
            config_will_change: AtomicBool::new(false),
            layer_rank: std::sync::atomic::AtomicI32::new(-1),
            in_resume_top_activity: AtomicBool::new(false),
            task_dimmer: Mutex::new(None), last_surface_showing: AtomicBool::new(false),
            can_affect_system_ui_flags: AtomicBool::new(true),
            animating_activity_registry: crate::window_manager::animating_activity_registry::AnimatingActivityRegistry::new(),
            removing: AtomicBool::new(false), has_been_visible: AtomicBool::new(false),
            defer_task_appear: AtomicBool::new(false), shared_starting_data: Mutex::new(None),
            child_pip_activity: Mutex::new(None),
            #[cfg(target_os = "android")]
            root_process: Mutex::new(None),
            prev_affiliate: Mutex::new(None), next_affiliate: Mutex::new(None),
            container_removal_listeners: Mutex::new(Vec::new()),
            translucent_activity_waiting: Mutex::new(None),
            undrawn_activities_below_translucent: Mutex::new(Vec::new()),
        });

        // TaskFragment.super first creates the common WindowContainer, then
        // retains ATMS's *same* TaskFragmentOrganizerController and weak token.
        let superclass = WindowContainerState::new(&task, service, atm);
        *task.task_dimmer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(crate::window_manager::dimmer::DimmerState::default());
        *task
            .superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(superclass);
        let fragment = TaskFragmentState {
            organizer_controller: atm.task_fragment_organizer_controller(),
            remote_token: RemoteToken::new(&task),
            fragment_token: None,
            created_by_organizer,
            is_embedded: false,
            last_surface_size: native_framework::native_graphics_point_client::Point::default(),
            resumed_activity: None,
            pausing_activity: None,
            last_paused_activity: None,
            task_fragment_organizer: None,
            cleared_task_for_reuse: false,
            is_removal_requested: false, cleared_task_for_pip: false,
            cleared_for_reorder_activity_to_front: false,
            back_screenshots: std::collections::BTreeMap::new(),
            visibility_helper: EnsureActivitiesVisibleState::default(),
        };
        *task
            .fragment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(fragment);
        task
    }

    /// Parse the saved children through the original TaskSupervisor resolver.
    /// The caller retains the Task and ActivityRecords until hierarchy attachment.
    pub(in crate::window_manager) fn restore_from_xml(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        reader: &mut native_framework::native_xml::ResolvedReader,
        element: native_framework::native_xml::Element,
        expected_id: i32,
        expected_user: i32,
    ) -> Result<Option<(Arc<Self>, Vec<Arc<ActivityRecord>>)>, CallbackFailure> {
        let saved = persisted_xml::restore_task(reader, element, |mut activity| {
            let info = atm.resolve_activity_for_task_restore(&mut activity.intent, activity.resolved_type.as_deref(),
                activity.info_user_id)?.ok_or_else(|| persisted_xml::xml_failure(
                    native_framework::native_xml::xml_parser_exception(&format!(
                        "restoreActivity resolver error. Intent={} resolvedType={}",
                        activity.intent, activity.resolved_type.as_deref().unwrap_or("null")))))?;
            ActivityRecord::new_restored(service, atm, info, activity)
        })?;
        if saved.id != expected_id || saved.user_id != expected_user {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "TaskPersister", &format!("Task #{} for user {} found in user {} file #{}",
                    saved.id, saved.user_id, expected_user, expected_id))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(None);
        }
        Self::new_persisted_inner(service, root, atm, saved)
            .map(Some)
            .map_err(TaskConstructionFailure::into_callback_failure)
    }

    /// Task.Builder.buildInner with saved inputs and the original null ActivityInfo.
    /// Restored activities are attached by TaskPersister after construction succeeds.
    fn new_persisted_inner(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        saved: persisted_xml::PersistedTask,
    ) -> Result<(Arc<Self>, Vec<Arc<ActivityRecord>>), TaskConstructionFailure> {
        use native_framework::native_package_client::NativePackageClient;
        use native_framework::native_spannable::PlainText;
        let id = saved.id;
        let mut effective_uid = saved.effective_uid;
        if effective_uid <= 0 {
            const MATCH_UNINSTALLED_OR_DISABLED: i64 = 0x0000_2200;
            let check_intent = saved.intent.as_ref().or(saved.affinity_intent.as_ref());
            effective_uid = 0;
            if let Some(intent) = check_intent {
                let component = intent.component.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let status_failure =
                    native_framework::native_binder_death::failure::status_to_callback_failure;
                let package = NativePackageClient::connect().map_err(status_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                match package.application_info_original(component.package_name(),
                    MATCH_UNINSTALLED_OR_DISABLED, saved.user_id) {
                    Ok(info) => effective_uid = info.map_or(0, |info| info.uid),
                    Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {}
                    Err(error) => return Err(status_failure(error).into()),
                }
            }
            let intent_text = check_intent.map_or_else(|| "null".to_owned(), ToString::to_string);
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "Task", &format!("Updating task #{id} for {intent_text}: effectiveUid={effective_uid}"));
        }

        let task = Self::allocate_task(service, root, atm, false);
        let touch_active_time = native_framework::native_system_clock_client::elapsed_realtime();
        match saved.real_activity.as_ref() {
            Some(real_activity) => atm.notify_home_leaf_task_created(id, real_activity.clone())?,
            None => atm.notify_root_home_task_created(id)?,
        }
        let handler = atm.new_root_task_handler();
        let current_user = ActivityManagerInternal::get()
            .ok_or("Task constructor requires AMS ActivityManagerInternal LocalService")?
            .current_user_id();
        let retain_intent = |intent| Arc::new(Mutex::new(ParcelledIntent::from(intent)));
        let last_description = saved.last_description.map(|units|
            PlainText::from_owned(units));
        *task.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(TaskFields {
            id,
            user_id: saved.user_id,
            effective_uid,
            current_user,
            calling_uid: saved.calling_uid,
            calling_package: saved.calling_package,
            calling_feature: saved.calling_feature,
            real_activity: saved.real_activity,
            real_activity_suspended: saved.real_activity_suspended,
            align_activity_locale_with_task: false,
            orig_activity: saved.orig_activity,
            affinity: saved.affinity,
            root_affinity: saved.root_affinity,
            required_display_category: None,
            voice_session: None,
            voice_interactor: None,
            window_layout_affinity: None,
            base_intent: saved.intent.map(retain_intent),
            affinity_intent: saved.affinity_intent.map(retain_intent),
            launch_cookie: None,
            force_hidden_flags: 0,
            force_show_for_all_users: false,
            force_translucent: false,
            reparent_leaf_task_if_relaunch: false,
            drag_resizing: false,
            resize_mode: saved.resize_mode,
            supports_picture_in_picture: saved.supports_picture_in_picture,
            user_setup_complete: saved.user_setup_complete,
            system_app: false,
            is_available: true,
            asked_compat_mode: saved.asked_compat_mode,
            never_relinquish_identity: saved.never_relinquish_identity,
            auto_remove_recents: saved.auto_remove_recents,
            in_recents: false,
            is_persistable: false,
            max_recents: 0,
            lock_task_auth: LockTaskAuth::DontLock,
            root_was_reset: saved.root_was_reset,
            last_reported_requested_orientation: -1,
            reuse_task: false,
            in_remove_task: false,
            task_affiliation: saved.affiliation,
            prev_affiliate_task_id: saved.prev_affiliate,
            next_affiliate_task_id: saved.next_affiliate,
            last_time_moved: saved.last_time_moved,
            touch_active_time,
            kill_processes_on_destroyed: false,
            prev_display_id: INVALID_DISPLAY,
            orientation: SCREEN_ORIENTATION_UNSET,
            windowing_mode: 0,
            min_width: saved.min_width,
            min_height: saved.min_height,
            task_description: saved.description,
            last_description,
            last_recents_animation_transaction: None,
            snapshot_data: Arc::new(saved.snapshot),
            handler,
        });
        let _ = native_framework::native_event_log_client::write_event_int32(WM_TASK_CREATED, id);
        // A detached root is fullscreen. Task.setBounds clears its requested
        // bounds in that mode while retaining the separate last freeform bounds.
        *task.last_non_fullscreen_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            saved.last_non_fullscreen_bounds;
        task.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_layout_affinity = saved.window_layout_affinity;
        Ok((task, saved.activities))
    }

    pub(in crate::window_manager) fn mark_restored_persistable(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_persistable = true;
        Ok(())
    }

    /// Retire the actual partially attached children and their task on a
    /// recovery failure, using the same WindowContainer removal paths.
    pub(in crate::window_manager) fn discard_failed_restore(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if !self.has_parent() {
            return Ok(());
        }
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            activity.discard_failed_restore()?;
        }
        if self.has_parent() {
            self.remove_immediately_for_finish(&"restoreFromXml failed".to_utf16_vec())?;
        }
        Ok(())
    }

    /// Same Task constructor for its original empty ActivityInfo Builder inputs.
    pub(in crate::window_manager) fn new_empty_builder_task(
        service: &Arc<WindowManagerService>, root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>, id: i32, info: &ActivityInfo, last_time_moved: i64,
        inputs: EmptyTaskBuilderInputs,
    ) -> Result<Arc<Self>, TaskConstructionFailure> {
        let task = Self::allocate_task(service, root, atm, inputs.created_by_organizer);
        let description = TaskDescription::new_default();
        let snapshot = PersistedTaskSnapshotData::new_default();
        let touch_active_time = native_framework::native_system_clock_client::elapsed_realtime();
        let user_id = info.application_uid() / 100_000;
        let settings = service.settings_and_device_config_for_display_policy().0;
        let resolver = atm.context().content_resolver()?;
        if !settings.matches_resolver(&resolver) {
            return Err("Task.setIntent Settings resolver differs from ATMS.mContext".into());
        }
        // Task.setIntent(null, info) runs before notifyTaskCreated, including
        // this provider read even when it returns its documented default 0.
        let user_setup_complete =
            settings.int_for_user(WmDisplayObservedSetting::UserSetupComplete, 0, user_id)? != 0;
        atm.notify_root_home_task_created(id)?;
        let handler = atm.new_root_task_handler();
        let am = ActivityManagerInternal::get()
            .ok_or("Task constructor requires AMS ActivityManagerInternal LocalService")?;
        let current_user = am.current_user_id();
        *task
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(TaskFields {
            id,
            user_id,
            effective_uid: info.application_uid(),
            current_user,
            calling_uid: info.application_uid(),
            calling_package: info.package_name().map(str::to_owned),
            calling_feature: None,
            real_activity: None,
            real_activity_suspended: false,
            align_activity_locale_with_task: false,
            orig_activity: None,
            affinity: info.task_affinity().map(str::to_owned),
            root_affinity: info.task_affinity().map(str::to_owned),
            // Root HOME Builder supplies its original new, empty ActivityInfo and
            // null voiceSession. These are constructor values, not Package defaults.
            required_display_category: None,
            voice_session: None,
            voice_interactor: None,
            window_layout_affinity: None,
            base_intent: inputs.intent,
            affinity_intent: None,
            launch_cookie: inputs.launch_cookie,
            force_hidden_flags: 0,
            force_show_for_all_users: false,
            force_translucent: false,
            reparent_leaf_task_if_relaunch: false,
            drag_resizing: false,
            resize_mode: info.resize_mode(),
            supports_picture_in_picture: info.supports_picture_in_picture(),
            user_setup_complete,
            system_app: info.application_is_system_app(),
            is_available: true, asked_compat_mode: false,
            never_relinquish_identity: true,
            auto_remove_recents: false,
            in_recents: false,
            is_persistable: false,
            max_recents: 0,
            lock_task_auth: LockTaskAuth::DontLock,
            root_was_reset: false,
            last_reported_requested_orientation: -1,
            reuse_task: false,
            in_remove_task: false,
            task_affiliation: id,
            prev_affiliate_task_id: -1,
            next_affiliate_task_id: -1,
            last_time_moved,
            touch_active_time,
            kill_processes_on_destroyed: false,
            prev_display_id: INVALID_DISPLAY,
            orientation: SCREEN_ORIENTATION_UNSET,
            windowing_mode: 0,
            min_width: -1,
            min_height: -1,
            task_description: description,
            last_description: None,
            last_recents_animation_transaction: None,
            snapshot_data: snapshot,
            handler,
        });
        // Original assignments follow the Handler/current-user read, before EventLog.
        task.defer_task_appear.store(inputs.defer_task_appear, Ordering::Relaxed);
        task.remove_with_task_organizer.store(inputs.remove_with_organizer, Ordering::Relaxed);
        // EventLogTags.writeWmTaskCreated discards EventLog's signed result.
        let _ = native_framework::native_event_log_client::write_event_int32(WM_TASK_CREATED, id);
        Ok(task)
    }

    /// HOME root cannot be reused as the leaf (`alwaysCreateRootTask` excludes HOME). This is
    /// Task.Builder.buildInner for the selected ActivityInfo, before parent.addChild(leaf).
    #[allow(dead_code)] // Reached from the complete ActivityStarter.setNewTask branch.
    pub(in crate::window_manager) fn new_launch_leaf(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        id: i32,
        activity: &Arc<ActivityRecord>,
        source_intent: Arc<Mutex<ParcelledIntent>>,
        last_time_moved: i64,
    ) -> Result<Arc<Self>, TaskConstructionFailure> {
        if !Arc::ptr_eq(&source_intent, &activity.intent) {
            return Err("Task.Builder Intent differs from its ActivityRecord Intent".into());
        }
        // Original Task.Builder.setActivityInfo(mStartActivity.info) retains the ActivityRecord's
        // already-mutated ActivityInfo object; a Starter/Package pre-constructor copy is stale.
        let selected = activity.info_value();
        const FLAG_RELINQUISH_TASK_IDENTITY: u32 = 0x1000;
        const FLAG_AUTO_REMOVE_FROM_RECENTS: u32 = 0x2000;
        const FLAG_SUPPORTS_PICTURE_IN_PICTURE: u32 = 0x0040_0000;
        const FLAG_ACTIVITY_RESET_TASK_IF_NEEDED: u32 = 0x0020_0000;
        const FLAG_ACTIVITY_NEW_DOCUMENT: u32 = 0x0008_0000;
        const FLAG_ACTIVITY_RETAIN_IN_RECENTS: u32 = 0x0000_2000;
        let source = source_intent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let intent_flags = source.value.flags;
        let original_component = source
            .value
            .component
            .clone()
            .ok_or("HOME leaf Task.Builder has no selected Intent component")?;
        let (affinity, window_layout_affinity) = activity.task_affinities_for_task()?;
        let real_activity = selected
            .activity_target_activity
            .as_ref()
            .map(|target| ComponentName::new(selected.package_name.clone(), target.clone()))
            .unwrap_or_else(|| original_component.clone());
        let base_intent = if selected.activity_target_activity.is_some()
            || source.selector.is_some()
            || source.source_bounds.is_some()
        {
            // Task.setIntent copies the complete Intent before clearing selector/sourceBounds;
            // extras, content-user hint and the original component survive. For an alias,
            // realActivity is the target but Task.intent remains the alias Intent.
            let mut targeted = source.clone();
            targeted.selector = None;
            targeted.source_bounds = None;
            Arc::new(Mutex::new(targeted))
        } else {
            Arc::clone(&source_intent)
        };
        drop(source);
        let task = Self::allocate_task(service, root, atm, false);
        let description = TaskDescription::new_default();
        let snapshot = PersistedTaskSnapshotData::new_default();
        let touch_active_time = native_framework::native_system_clock_client::elapsed_realtime();
        let user_id = selected.uid.div_euclid(100_000);
        let settings = service.settings_and_device_config_for_display_policy().0;
        let resolver = atm.context().content_resolver()?;
        if !settings.matches_resolver(&resolver) {
            return Err("Task.setIntent Settings resolver differs from ATMS.mContext".into());
        }
        let user_setup_complete =
            settings.int_for_user(WmDisplayObservedSetting::UserSetupComplete, 0, user_id)? != 0;
        // Original Task constructor calls setMinDimensions(info) after setIntent's
        // Settings callback and before notifyTaskCreated. Re-read the same ActivityInfo's
        // live WindowLayout here, not the earlier constructor metadata snapshot.
        let window_layout=activity.info_value().activity_window_layout;
        let (min_width,min_height)=window_layout.as_ref().map(|layout|{
            let fields=layout.snapshot();(fields.min_width,fields.min_height)
        }).unwrap_or((-1,-1));
        atm.notify_home_leaf_task_created(id, real_activity.clone())?;
        let handler = atm.new_root_task_handler();
        let am = ActivityManagerInternal::get()
            .ok_or("Task constructor requires AMS ActivityManagerInternal LocalService")?;
        let current_user = am.current_user_id();
        *task
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(TaskFields {
            id,
            user_id,
            effective_uid: selected.uid,
            current_user,
            // Task.Builder.build seeds caller identity from this same ActivityInfo;
            // onDescendantActivityAdded replaces it with launchedFromUid/package.
            calling_uid: selected.uid,
            calling_package: Some(selected.package_name.clone()),
            calling_feature: None,
            real_activity: Some(real_activity),
            real_activity_suspended: false,
            align_activity_locale_with_task: false,
            orig_activity: selected
                .activity_target_activity
                .as_ref()
                .map(|_| original_component),
            root_affinity: affinity.clone(),
            required_display_category: selected.activity_required_display_category.clone(),
            // The Home Request has no voiceSession/voiceInteractor.
            voice_session: None,
            voice_interactor: None,
            affinity,
            window_layout_affinity,
            base_intent: Some(base_intent),
            affinity_intent: None,
            launch_cookie: None,
            force_hidden_flags: 0,
            force_show_for_all_users: false,
            force_translucent: false,
            reparent_leaf_task_if_relaunch: false,
            drag_resizing: false,
            resize_mode: activity.resize_mode_for_task(),
            supports_picture_in_picture: selected.flags & FLAG_SUPPORTS_PICTURE_IN_PICTURE != 0,
            user_setup_complete,
            system_app: selected.application_flags & 1 != 0,
            is_available: true, asked_compat_mode: false,
            never_relinquish_identity: selected.flags & FLAG_RELINQUISH_TASK_IDENTITY == 0,
            in_recents: false,
            auto_remove_recents: selected.flags & FLAG_AUTO_REMOVE_FROM_RECENTS != 0
                || (intent_flags & (FLAG_ACTIVITY_NEW_DOCUMENT | FLAG_ACTIVITY_RETAIN_IN_RECENTS))
                    == FLAG_ACTIVITY_NEW_DOCUMENT
                    && selected.activity_document_launch_mode == 0,
            is_persistable: false,
            max_recents: 0,
            lock_task_auth: LockTaskAuth::DontLock,
            root_was_reset: intent_flags & FLAG_ACTIVITY_RESET_TASK_IF_NEEDED != 0,
            last_reported_requested_orientation: -1,
            reuse_task: false,
            in_remove_task: false,
            task_affiliation: id,
            prev_affiliate_task_id: -1,
            next_affiliate_task_id: -1,
            last_time_moved,
            touch_active_time,
            kill_processes_on_destroyed: false,
            prev_display_id: INVALID_DISPLAY,
            orientation: SCREEN_ORIENTATION_UNSET,
            windowing_mode: 0,
            min_width,
            min_height,
            task_description: description,
            last_description: None,
            last_recents_animation_transaction: None,
            snapshot_data: snapshot,
            handler,
        });
        let _ = native_framework::native_event_log_client::write_event_int32(WM_TASK_CREATED, id);
        Ok(task)
    }

    /// Task.setWindowingMode(mode, creating=true) for the newly attached empty root.
    /// The original surface transaction and finally/continueWindowLayout remain paired.
    pub(in crate::window_manager) fn set_windowing_mode_on_creation(&self, mode: i32) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.open_surface_transaction();
        let outcome = (|| {
            let current = self.windowing_mode_for_launch()?;
            if current == mode {
                let assigned = {
                    let mut storage = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(state) = storage.as_mut() { state.request_windowing_mode(mode); true }
                    else { false }
                };
                if !assigned { return Err(native_throwable_sdk::null_pointer_failure()); }
                return Ok(());
            }
            let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            atm.defer_window_layout_for_launch()?;
            let changed = self.request_windowing_mode_original(mode);
            // creating=true returns inside the original try; finally still runs.
            atm.continue_window_layout_for_launch()?;
            changed
        })();
        service.close_surface_transaction("inSurfaceTransaction")?;
        outcome
    }

    pub(in crate::window_manager) fn set_activity_type_home(&self) -> Result<(), CallbackFailure> {
        let current = self.activity_type();
        if current == ACTIVITY_TYPE_HOME { return Ok(()); }
        if current != 0 {
            let mut message: Vec<u16> = "Can't change activity type once set: ".to_utf16_vec();
            message.extend(self.original_object_to_string()?);
            message.extend(" activityType=home".encode_utf16());
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        self.request_activity_type_original(ACTIVITY_TYPE_HOME)
    }

    pub(in crate::window_manager) fn token_binder(&self) -> Result<SpIBinder, String> {
        self.fragment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|fragment| fragment.remote_token.as_binder())
            .ok_or("TaskFragment RemoteToken is not assigned".into())
    }

    pub(in crate::window_manager) fn fragment_token_for_launch(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fragment| fragment.fragment_token.clone())
            .ok_or_else(|| task_boundary("TaskFragment superclass is not assigned"))
    }

    pub(in crate::window_manager) fn voice_interactor_for_launch(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.voice_interactor.clone())
            .ok_or_else(|| task_boundary("Task fields are not assigned"))
    }

    pub(super) fn owns_dimmer(&self) -> Result<bool, CallbackFailure> {
        let mode = self.windowing_mode_for_launch()?;
        if native_framework::WindowConfiguration::in_multi_window_mode(mode) {
            return Ok(true);
        }
        let root = !matches!(self.parent_for_ordering(), Some(AreaParent::Task(_)));
        Ok(root && !self.is_translucent(None)?)
    }

    pub(super) fn with_dimmer<T>(&self,
        run: impl FnOnce(&mut super::dimmer::DimmerState) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let mut dimmer = self.task_dimmer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        run(dimmer.as_mut().ok_or_else(|| task_boundary("Task Dimmer not assigned"))?)
    }

    pub(in crate::window_manager) fn sync_transaction_for_children(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let reference = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .sync_transaction_reference();
        reference.owner()
    }

    /// WindowContainer.setParent has inserted the same Task in TDA.mChildren.
    /// Its first onDisplayChanged merges the distinct pending transaction into
    /// the real DisplayContent's pending transaction before onParentChanged.
    pub(in crate::window_manager) fn attach_to_default_tda(
        &self,
        tda: &Arc<TaskDisplayArea>,
        display: &Arc<DisplayContent>,
    ) -> Result<(), CallbackFailure> {
        if self.has_parent() {
            return Err(task_boundary("Task already has a WindowContainer parent"));
        }
        self.set_parent(AreaParent::TaskDisplayArea(Arc::downgrade(tda)))?;
        tda.adjust_tree_weight(self.tree_weight()?)?;
        tda.on_child_visible_requested_changed(Some(self))?;
        self.root.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .invalidate_task_layers_for_launch()?;
        self.on_display_changed(display)?;
        if let Some(parent) = self.parent_for_ordering() {
            self.on_configuration_changed(&parent.configuration_source_for_tree(TreeMember::Full)?)?;
        }
        self.on_parent_changed(tda, display)
    }

    fn on_parent_changed(
        &self,
        tda: &Arc<TaskDisplayArea>,
        display: &Arc<DisplayContent>,
    ) -> Result<(), CallbackFailure> {
        let service = self
            .service
            .upgrade()
            .ok_or_else(|| task_boundary("Task WMS released on parent attach"))?;
        let _atm = self
            .atm
            .upgrade()
            .ok_or_else(|| task_boundary("Task ATMS released on parent attach"))?;
        let id = self.task_id();
        let parent_surface = tda
            .surface_control()
            .ok_or_else(|| task_boundary("TaskDisplayArea parent SurfaceControl is not assigned"))?;
        let mut builder: SurfaceControlBuilder = display
            .make_policy_child_surface_builder(&service)
            .map_err(CallbackFailure::new)?;
        let surface = builder
            .set_name(&format!("Task={id}"))
            .set_parent(parent_surface)
            .set_effect_layer()
            .set_task_id_metadata(id)
            .set_callsite("WindowContainer.setInitialSurfaceControlProperties")
            .build()
            .map_err(|error| error.into_callback_failure())?;
        self.set_surface_control(Arc::clone(&surface));
        self.send_task_appeared_for_drawn()?;
        // Task.showSurfaceOnCreation is false; the new effect layer stays hidden.
        tda.assign_new_root_task_layer(&surface)?;
        self.update_task_organizer_state(false)?;
        // Initial HOME has no voice session, no activities, no launch bounds,
        // and no override bounds. Root still calls DMS even for an empty UID map.
        self.root
            .upgrade()
            .ok_or_else(|| task_boundary("Task Root released on parent attach"))?
            .update_uids_present_on_display().map_err(task_boundary)?;
        Ok(())
    }

    pub(in crate::window_manager) fn is_focusable_and_visible_home(&self) -> Result<bool, String> {
        let activity_type = self.activity_type();
        let fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields
            .as_ref()
            .ok_or("Task constructor fields are not assigned")?;
        if activity_type != ACTIVITY_TYPE_HOME || fields.windowing_mode != 0 {
            return Err(
                "Task focusability outside initial HOME fullscreen path is unfinished".into(),
            );
        }
        // Empty HOME remains visible in TaskFragment.getVisibility, and its
        // inherited WindowContainer.mIsFocusable starts true.
        Ok(self.has_parent())
    }

    /// Root.finishDisabledPackageActivitiesHelper's !doit traversal. Children are
    /// the original WindowContainer.mChildren in top-to-bottom order; the short
    /// data lock is released before consulting an ActivityRecord or process WPC.
    pub(in crate::window_manager) fn has_force_stop_matching_activity(
        &self,
        package_name: Option<&str>,
        even_persistent: bool,
        user_id: i32,
    ) -> Result<bool, String> {
        let children = self
            .superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .ok_or("Task WindowContainer superclass is not assigned")?
            .children()
            .to_vec();
        for child in children.into_iter().rev() {
            if let Some(task) = Arc::clone(&child).as_task() {
                if task.has_force_stop_matching_activity(package_name, even_persistent, user_id)? {
                    return Ok(true);
                }
            } else if child.matches_force_stop_activity(package_name, even_persistent, user_id)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Original forAllActivities top-to-bottom collection pass. The original
    /// child count is captured, but each child is read from the live same tree.
    pub(in crate::window_manager) fn visit_force_stop_activities(&self,
        visit: &mut impl FnMut(&Arc<ActivityRecord>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let count = self.children_for_ordering()?.len();
        for index in (0..count).rev() {
            let child = self.children_for_ordering()?.get(index).cloned()
                .ok_or_else(|| task_boundary("Task activity traversal child index changed"))?;
            if let Some(task) = child.clone().as_task() {
                task.visit_force_stop_activities(visit)?;
            } else if let Some(record) = child.as_activity_record() {
                visit(&record)?;
            } else {
                return Err(task_boundary("Task activity traversal child receiver is not paired"));
            }
        }
        Ok(())
    }
}

impl TaskDisplayAreaTask for Task {
    fn configuration_source_for_tree(self: Arc<Self>, member: TreeMember) -> ConfigurationTreeSource {
        ConfigurationTreeSource::task(self, member)
    }

    fn task_id(&self) -> i32 {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("Task constructor fields assigned")
            .id
    }

    fn activity_type(&self) -> i32 {
        self.superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("Task WindowContainer superclass assigned")
            .full_configuration()
            .window
            .activity_type
    }

    fn remote_token_binder(&self) -> Result<SpIBinder, String> {
        self.token_binder()
    }

    fn is_focusable_and_visible(&self) -> Result<bool, String> {
        self.is_focusable_and_visible_home()
    }

    fn has_initial_empty_orientation(&self) -> Result<bool, String> {
        let activity_type = self.activity_type();
        let initial_home = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields
                .as_ref()
                .ok_or("Task constructor fields are not assigned")?;
            activity_type == ACTIVITY_TYPE_HOME
                && fields.windowing_mode == 0
                && fields.orientation == SCREEN_ORIENTATION_UNSET
        };
        let superclass = self
            .superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let superclass = superclass
            .as_ref()
            .ok_or("Task superclass is not assigned")?;
        Ok(initial_home && !superclass.has_orientation_child_or_override())
    }

    fn has_force_stop_matching_activity(
        &self,
        package_name: Option<&str>,
        even_persistent: bool,
        user_id: i32,
    ) -> Result<bool, String> {
        Task::has_force_stop_matching_activity(self, package_name, even_persistent, user_id)
    }

    #[cfg(target_os = "android")]
    fn as_configuration_root_task(self: Arc<Self>) -> Arc<dyn ActivityTaskConfigurationRootTask> {
        self
    }
}

#[cfg(target_os = "android")]
impl ActivityTaskConfigurationRootTask for Task {
    fn unhandled_back(&self) -> Result<(), CallbackFailure> {
        if let Some(activity) = self.top_most_activity_for_ordering()? {
            crate::native_activity_task_manager::ActivityTaskStarterRecord::finish_if_possible(
                activity, "unhandled-back", true)?;
        }
        Ok(())
    }
    fn top_running_configuration_activity(&self)
        -> Result<Option<Arc<dyn ActivityTaskConfigurationActivity>>, CallbackFailure> {
        Ok(self.top_running_activity_for_launch(false)?
            .map(|record| -> Arc<dyn ActivityTaskConfigurationActivity> { record }))
    }
    fn set_config_will_change(&self, changing: bool) {
        self.config_will_change.store(changing, Ordering::Release);
    }

}

impl crate::window_manager::display_area::MagnificationContainer for Task {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> {
        DisplayAreaObject::surface_control(self)
    }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.children_snapshot().map_err(task_boundary)
    }
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>), CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .magnification_state())
    }
    fn replace_magnification_spec(&self,
        specification: Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>)
        -> Result<Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .replace_magnification_spec(specification))
    }
}

impl DisplayAreaObject for Task {
    fn keep_closing_changing_start_bounds(&self) -> Result<bool, CallbackFailure> {
        let organized = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .task_fragment_organizer.is_some();
        if !organized { return Ok(false); }
        let display = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_content().map_err(task_boundary)?;
        let Some(display) = display else { return Ok(false); };
        if !display.remove_changing_container_for_display(self)? { return Ok(false); }
        let (bounds, identity) = {
            let fields = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fields.freezer_bounds(), fields.freezer_container())
        };
        display.record_closing_changing_container(identity
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?, bounds)?;
        Ok(true)
    }
    fn unfreeze_for_child_visibility(&self) -> Result<(), CallbackFailure> {
        crate::window_manager::display_area::unfreeze_for_child_visibility(|read| {
            let mut fields = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?);
            Ok(())
        })
    }
    fn on_merged_configuration_for_parent(&self) -> Result<(), CallbackFailure> {
        self.original_merged_configuration_changed()
    }
    fn handles_orientation_change(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        if !self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.handles_orientation_change(orientation))? { return Ok(false); }
        if self.children_for_ordering()?.iter().any(|child| child.clone().as_task().is_some()) {
            return Ok(true);
        }
        let configuration = self.window_configuration_for_ordering()?;
        if configuration.windowing_mode != 1 && !matches!(configuration.activity_type, 2 | 3 | 4) {
            return Ok(false);
        }
        self.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .can_specify_orientation(orientation)
    }
    fn update_overlay_insets_state(&self, original: &crate::window_manager::window_state::WindowState)
        -> Result<(), CallbackFailure> {
        if let Some(parent) = self.parent_for_ordering() {
            parent.update_overlay_insets_state(original)?;
        }
        let top = self.find_activity_top_down_for_visibility(&mut |activity|
            Ok(!activity.is_exiting_for_window_visibility() && activity.is_client_visible()?
                && activity.is_visible_requested()))?;
        let top = match top {
            Some(top) => top.find_main_window(true)?,
            None => None,
        };
        if !top.as_ref().map_or(false,|top| std::ptr::eq(top.window.as_ref(), original)) {
            return Ok(());
        }
        if let Some(overlay) = self.layer_state()?.overlay {
            let state = original.insets_state(true)?;
            let bounds = self.bounds_for_metrics()?;
            overlay.dispatch_insets_changed(state, bounds)?;
        }
        Ok(())
    }
    fn local_insets_sources(&self) -> Result<Option<crate::window_manager::display_area::LocalInsetsSources>, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .local_insets_sources())
    }
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        if self.adjacent_fragment_for_visibility()?.is_some()
            && self.visible_requested().map_err(task_boundary)? {
            return Ok(-1);
        }
        let config = self.window_configuration_for_ordering()?;
        if config.windowing_mode != 1 && !matches!(config.activity_type, 2 | 3 | 4) {
            return Ok(SCREEN_ORIENTATION_UNSET);
        }
        crate::window_manager::display_area::container_orientation(candidate, || self.provides_orientation_for_parent(), |read| {
            let mut state = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(state.as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?);
            Ok(())
        })
    }

    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure> {
        let fills_parent = {
            let state = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?;
            state.full_configuration().window.windowing_mode == 1
                || state.resolved_override_configuration().window.bounds.is_empty()
        };
        if fills_parent {
            return Ok(true);
        }
        Ok(self.adjacent_fragment_for_visibility()?.is_some()
            && self.visible_requested().map_err(task_boundary)?)
    }

    fn last_orientation_source(self: Arc<Self>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let source = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .orientation_source();
        crate::window_manager::display_area::deepest_orientation_source(self, source)
    }

    fn tree_weight(&self) -> Result<i32, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?.tree_weight())
    }
    fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.adjust_tree_weight(delta);
        Ok(())
    }
    fn layer_state(&self) -> Result<crate::window_manager::display_area::ContainerLayerState, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?.layer_state())
    }
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?.commit_layer(layer))
    }
    fn is_self_animating(&self, _flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .is_surface_animating(types))
    }
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.children_snapshot().map_err(task_boundary)
    }
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|state| crate::window_manager::display_area::child_at(state.children(), index))
            .ok_or_else(|| task_boundary("Task WindowContainer not assigned"))
    }
    // Original TaskFragment override: shouldDeferRemoval (children whose exit animation
    // still runs) keeps every descendant's deferred removal for a later walk.
    fn handle_complete_deferred_removal(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        if self.should_defer_removal()? { return Ok(true); }
        crate::window_manager::display_area::complete_children_deferred_removal(&|index| self.animation_child_at(index))
    }
    fn prepare_surfaces(&self) -> Result<(), CallbackFailure> {
        self.task_dimmer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task Dimmer not assigned"))?.reset_dim_states();
        let children = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| task_boundary("Task superclass not assigned"))?
            .prepare_surface_children();
        for child in children { child.prepare_surfaces()?; }
        let task = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        super::dimmer::DimHost::Task(task).finish_placement()?;
        let (controller, transaction_owner) = {
            let state = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_ref().ok_or_else(|| task_boundary("Task superclass not assigned"))?;
            (state.transition_controller(), state.sync_transaction_reference())
        };
        let transaction_owner = transaction_owner.owner()?;
        let created = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| task_boundary("TaskFragment not assigned"))?.created_by_organizer;
        if controller.is_collecting() && created { return Ok(()); }
        let visible = self.is_visible_for_system_bars()?;
        let show = visible || self.is_animating(1 | 2 | 4, -1)?;
        let previous = self.last_surface_showing.load(Ordering::Relaxed);
        if show != previous {
            let surface = self.surface_control();
            if let Some(surface) = surface {
                let mut transaction = PendingTransactionLease::new(Arc::clone(&transaction_owner))
                    .map_err(task_boundary)?;
                if show { transaction.transaction().show(&surface)?; }
                else { transaction.transaction().hide(&surface)?; }
            }
        }
        let overlay = self.layer_state()?.overlay;
        if let Some(overlay) = overlay {
            let mut transaction = PendingTransactionLease::new(transaction_owner).map_err(task_boundary)?;
            overlay.set_visibility(transaction.transaction(), visible)?;
        }
        self.last_surface_showing.store(show, Ordering::Relaxed);
        Ok(())
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        crate::window_manager::display_area::visit_windows_top_to_bottom(
            self.children_snapshot().map_err(crate::window_manager::display_area::ordering_failure)?, callback)
    }
    fn parent_for_ordering(&self) -> Option<AreaParent> {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn window_configuration_for_ordering(&self)
        -> Result<native_framework::WindowConfiguration, CallbackFailure> {
        Ok(self.configuration_pair().map_err(task_boundary)?.0.window)
    }
    fn is_attached(&self) -> Result<bool, CallbackFailure> {
        // Task inherits TaskFragment's override, not WindowContainer's recursion.
        // The same TDA's removal flag is independent of display/root attachment.
        match self.display_area_for_info().map_err(task_boundary)? {
            None => Ok(false),
            Some(area) => Ok(!area.is_removed()?),
        }
    }
    fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        self.container_is_focusable()
    }
    fn visible_requested(&self) -> Result<bool, String> {
        self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(WindowContainerState::visible_requested)
            .ok_or_else(|| "Task WindowContainer not assigned".to_owned())
    }
    fn as_task(self: Arc<Self>) -> Option<Arc<Task>> {
        Some(self)
    }
    fn can_create_app_transition_target(&self) -> bool { true }
    fn app_animation_transit(&self) -> Result<(i32, i32), CallbackFailure> {
        self.with_app_animation_state(|state| state.app_animation_transit())
    }
    fn app_transition_animation(&self)
        -> Result<Option<Arc<dyn crate::window_manager::display_area::SurfaceAnimationAdapter>>, CallbackFailure> {
        Ok(self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .animation_for_finished_log())
    }
    fn on_animation_finished(&self, kind: i32,
        animation: Option<&dyn crate::window_manager::display_area::SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let source = self.with_app_animation_state(|state| state.animation_source_at(index))?;
            let Some(source) = source else { break; };
            source.on_animation_finished(kind, animation)?; index += 1;
        }
        let retired = self.with_app_animation_state(|state| state.clear_animation_sources())?;
        drop(retired);
        if let Some(display) = self.display_for_app_animation()? {
            display.on_container_animation_finished(self, kind)?;
        }
        self.service_for_app_animation()?.on_container_animation_finished()?;
        self.with_app_animation_state(|state| state.set_needs_z_boost(false))?;
        Ok(())
    }
    fn app_transition_has_source(&self, activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        let state = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut index = 0;
        while let Some(source) = state.animation_source_at(index) {
            if std::ptr::eq(Arc::as_ptr(&source).cast::<()>(), activity as *const _ as *const ()) {
                return Ok(true);
            }
            index += 1;
        }
        Ok(false)
    }
    fn area_name(&self) -> Vec<u16> {
        format!("Task={}", self.task_id()).to_utf16_vec()
    }
    fn area_type(&self) -> Result<DisplayAreaType, CallbackFailure> {
        Ok(DisplayAreaType::Any)
    }

    fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .cloned()
    }

    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let reference = self.superclass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .pending_transaction_reference();
        reference.owner()
    }

    fn set_surface_control(&self, surface: Arc<SurfaceControl>) {
        *self
            .surface_control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(surface);
    }

    fn has_parent(&self) -> bool {
        self.parent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    fn set_parent(&self, parent: AreaParent) -> Result<(), CallbackFailure> {
        *self
            .parent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parent);
        Ok(())
    }

    fn on_display_changed(
        &self,
        display: &Arc<DisplayContent>,
    ) -> Result<(), CallbackFailure> {
        let pending = {
            let mut state = self
                .superclass
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state
                .as_mut()
                .ok_or_else(|| task_boundary("Task WindowContainer superclass is not assigned"))?;
            state.set_display_content(display);
            state.pending_transaction()
        };
        display.merge_local_pending_transaction(pending)?;
        Ok(())
    }

    fn update_organizers(&self) -> Result<(), CallbackFailure> {
        self.update_task_organizer_state(false)?;
        Ok(())
    }

    fn on_configuration_changed(&self,
        parent_full: &dyn native_framework::native_configuration::ConfigurationFieldAccess,
    ) -> Result<(), CallbackFailure> {
        self.on_configuration_changed_original(parent_full)
    }
}
