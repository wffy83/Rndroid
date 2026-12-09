// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! RootWindowContainer's ordered construction, including its WindowContainer superclass.
//! The Root retained by ATMS TaskSupervisor is the same allocation later assigned to WMS.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::wms_instance::WindowManagerService;
#[path="root_window_task_info.rs"] mod root_task_info;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::display_area::{TaskDisplayArea, TaskDisplayAreaTask};
use binder::SpIBinder;
use crate::native_activity_task_manager::{
    ActivityTaskManagerAuthority, ActivityTaskManagerError, ActivityTaskRootWindowContainer,
    ActivityTaskStarterTask,
    ActivityTaskSleepToken, ActivityTaskSleepTokenAcquirer, ActivityTaskSleepTokenError,
    ActivityTaskSleepTokenRoot,
    ActivityTaskTransitionController,
};
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::{ActivityTaskConfigurationActivity,
    ActivityTaskConfigurationRootTask, ActivityTaskNotificationDialogPolicy,
    ActivityTaskRootWindowManager,
    ActivityTaskWindowManager, ActivityTaskWindowProcessController};
use native_framework::native_configuration::{Configuration,ConfigurationFieldAccess,ConfigurationReference};
use self::configuration_container::{ConfigurationContainerMember,ConfigurationContainerMemberFields,begin_parent_configuration,apply_merged_parent,dispatch_configuration_listeners};
#[path="diagnostics/root.rs"] mod anr_diagnostics;
#[path="configuration_container.rs"] pub(in crate::window_manager) mod configuration_container;
use native_framework::native_context_impl::NativeContextDisplayManager;
use native_framework::native_display_manager_client::DisplayListener;
use crate::display_service::local_service::DisplayManagerInternal;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_throwable_print_abi::Cause;
use native_framework::native_surface_control_client::Transaction;
use crate::window_manager::root_device_state::{DeviceStateController, DisplayRotationCoordinator};
use std::collections::BTreeMap;
use std::any::Any;
use std::error::Error;
use std::io;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

type AnyError = Box<dyn Error + Send + Sync>;

#[cfg(target_os = "android")]
fn finish_recents_preload(atm: &ActivityTaskManagerAuthority, activity: &Arc<ActivityRecord>)
    -> Result<(), CallbackFailure> {
    use crate::native_activity_task_manager::ActivityTaskStarterRecord;
    if !activity.attached_to_process()? {
        let target: Arc<dyn ActivityTaskStarterRecord> = activity.clone();
        atm.start_specific_activity_for_resume(&target, false, false)?;
        if let Some(display) = activity.display_for_record_nullable()? {
            display.notify_unknown_app_removed(activity)?;
        }
    }
    if !matches!(activity.lifecycle_for_pause(), Some(crate::window_manager::activity_record::ActivityRecordLifecycle::Stopping
        | crate::window_manager::activity_record::ActivityRecordLifecycle::Stopped)) {
        activity.add_to_stopping_for_finish(true, true, "preloadRecents")?;
    }
    Ok(())
}

pub(in crate::window_manager) struct RootSleepToken {
    key: i32,
    tag: String,
    display_id: i32,
    acquired_at: i64,
    swapping: bool,
}

impl RootSleepToken {
    pub(in crate::window_manager) fn is_display_swapping(&self) -> bool {
        self.swapping && (native_framework::native_handler_runtime::uptime_millis() as i64)
            .wrapping_sub(self.acquired_at) <= 1_000
    }

    fn description(&self) -> Result<String, CallbackFailure> {
        let time = native_framework::native_time_utils::format_uptime(self.acquired_at)?;
        let swapping = if self.swapping { " is swapping " } else { "" };
        Ok(format!("{{\"{}\", display {}{}, acquire at {}}}",
            self.tag, self.display_id, swapping, String::from_utf16_lossy(&time)))
    }
}

impl ActivityTaskSleepToken for RootSleepToken {
    fn as_any(&self) -> &dyn Any { self }
}

// Original FindTaskResult state lives only for this Root query. It retains the
// actual ActivityRecord and its Info/Intent objects, not a second task index.
struct FindTaskResult {
    start: Arc<ActivityRecord>,
    ideal: Option<Arc<ActivityRecord>>,
    candidate: Option<Arc<ActivityRecord>>,
}

// Original FinishDisabledPackageActivitiesHelper members. Its collected records
// survive an exceptional process() return, exactly as the Root-owned Java list.
#[derive(Default)]
struct ForceStopActivities {
    last_task: Option<Arc<crate::window_manager::task::Task>>,
    collected: Vec<Arc<ActivityRecord>>,
}

impl FindTaskResult {
    fn process(&mut self, area: &TaskDisplayArea) -> Result<(), CallbackFailure> {
        let info = self.start.info_value();
        let intent = self.start.intent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone();
        let component = info.activity_target_activity.as_ref().map(|target|
            native_framework::native_intent::ComponentName::new(info.package_name.clone(), target.clone()))
            .or_else(|| intent.component.clone());
        let user_id = info.uid.div_euclid(100_000);
        let is_document = intent.flags & 0x0008_0000 != 0;
        let document_data = if is_document { intent.data_uri } else { None };
        let activity_type = self.start.activity_type_for_task();
        let (task_affinity, _) = self.start.task_affinities_for_task().map_err(root_task_boundary)?;
        for task in area.leaf_tasks_top_down().map_err(root_task_boundary)? {
            let fields = task.find_task_fields()?;
            if !compatible_activity_types(activity_type, fields.activity_type)
                || fields.voice_session.is_some() || fields.user_id != user_id {
                continue;
            }
            let Some(top) = task.top_non_finishing_activity_without_overlays()? else { continue; };
            if top.is_finishing() || top.user_id_for_task() != user_id
                || top.launch_mode_for_task()? == 3
                || !compatible_activity_types(top.activity_type_for_task(), activity_type) {
                continue;
            }
            let task_intent = fields.intent.as_ref().map(|intent| intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone());
            let affinity_intent = fields.affinity_intent.as_ref().map(|intent| intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone());
            let document_intent = task_intent.as_ref().filter(|intent| intent.flags & 0x0008_0000 != 0)
                .or_else(|| affinity_intent.as_ref().filter(|intent| intent.flags & 0x0008_0000 != 0));
            let task_document_data = document_intent.and_then(|intent| intent.data_uri.as_ref());
            let class_match = fields.real_activity.is_some()
                && fields.real_activity.as_ref() == component.as_ref();
            let affinity_class_match = affinity_intent.as_ref().and_then(|intent|
                intent.component.as_ref()).map_or(false, |affinity_component|
                    Some(affinity_component) == component.as_ref());
            if (class_match || affinity_class_match)
                && document_data.as_ref() == task_document_data {
                self.ideal = Some(top);
                return Ok(());
            }
            if !is_document && document_intent.is_none() && self.ideal.is_none()
                && self.candidate.is_none() && fields.root_affinity.is_some()
                && fields.root_affinity == task_affinity
                && fields.required_display_category
                    == self.start.info_value().activity_required_display_category {
                self.candidate = Some(top);
            }
        }
        Ok(())
    }
}

fn compatible_activity_types(current: i32, other: i32) -> bool {
    current == other || (current != 4 && (current == 0 || other == 0))
}

fn root_task_boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message.into()))
}

pub(in crate::window_manager) enum PlacementError {
    Gate(String),
    Callback(CallbackFailure),
}

// Diagnostic projection only: preserve both the original variant and its owned CF.
pub(super) fn placement_error_fields(error: Option<&PlacementError>) -> String {
    match error {
        Some(PlacementError::Gate(_)) => "status=error category=native_gate throwable=UNKNOWN original_failure_preserved=true payload=REDACTED".to_owned(),
        Some(PlacementError::Callback(failure)) =>
            crate::window_manager::window_surface_placer::placement_failure_fields(Some(failure)),
        None => crate::window_manager::window_surface_placer::placement_failure_fields(None),
    }
}
impl std::fmt::Display for PlacementError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Gate(error) => output.write_str(error), Self::Callback(error) => error.fmt(output) }
    }
}
impl std::fmt::Debug for PlacementError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl Error for PlacementError {}
impl From<Box<dyn Error + Send + Sync>> for PlacementError {
    fn from(error: Box<dyn Error + Send + Sync>) -> Self {
        match error.downcast::<CallbackFailure>() {
            Ok(original) => Self::Callback(*original),
            Err(error) => match error.downcast::<Self>() {
                Ok(original) => *original,
                Err(error) => Self::Callback(CallbackFailure::from_boxed(error)),
            },
        }
    }
}

impl From<String> for PlacementError {
    fn from(value: String) -> Self { Self::Gate(value) }
}

impl From<&str> for PlacementError {
    fn from(value: &str) -> Self { Self::Gate(value.into()) }
}

impl From<CallbackFailure> for PlacementError {
    fn from(value: CallbackFailure) -> Self { Self::Callback(value) }
}

impl From<ActivityTaskManagerError> for PlacementError {
    fn from(value: ActivityTaskManagerError) -> Self {
        Self::Callback(value.into_callback_failure())
    }
}

impl PlacementError {
    pub(in crate::window_manager) fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Callback(error) => error,
            Self::Gate(error) => CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                error)),
        }
    }
}

/// The original Root/Animator catch handles RuntimeException only. An opaque failure or an
/// unavailable Throwable readout escapes unchanged; it cannot be reported as a caught Java
/// exception. `uncaught()` grants an independent lease, which Log consumes or we release here.
pub(in crate::window_manager) fn report_caught_runtime_exception(failure: CallbackFailure)
    -> Result<(), CallbackFailure> {
    report_caught_runtime_exception_at(failure, "Unhandled exception in Window Manager")
}

pub(in crate::window_manager) fn is_caught_runtime_exception(failure: &CallbackFailure) -> bool {
    let Some(original) = failure.uncaught() else { return false; };
    let readout = original.readout;
    let matches = !original.thread_death && !readout.operations.thread_death
        && !readout.operations.java_error && readout.operations.runtime_exception
        && !readout.context.is_null();
    unsafe {
        if !original.error.payload.is_null() {
            original.error.destroy.expect("original exception lease owner")(
                original.error.payload);
        }
    }
    matches
}

pub(in crate::window_manager) fn report_caught_runtime_exception_at(failure: CallbackFailure, message: &str)
    -> Result<(), CallbackFailure> {
    let Some(original) = failure.uncaught() else { return Err(failure); };
    let readout = original.readout;
    if original.thread_death || readout.operations.thread_death
        || readout.operations.java_error || !readout.operations.runtime_exception
        || readout.context.is_null() || original.print_stack.is_none()
        || original.error.payload.is_null() {
        unsafe {
            if !original.error.payload.is_null() {
                original.error.destroy.expect("original exception lease owner")(
                    original.error.payload);
            }
        }
        return Err(failure);
    }
    let cause = Cause {
        context: original.error.payload, release: original.error.destroy,
        describe: original.error.describe, print_stack: original.print_stack, readout,
    };
    unsafe { native_framework::native_log_wtf::wtf_exception(native_framework::native_log_wtf::SYSTEM, "WindowManager",
        message, cause) }
        .map(|_| ())
        .map_err(|error| error.into_callback_failure())
}

/// A WindowState reached through the original WindowContainer child hierarchy.
/// Its AppOps and suspended-package mutations remain with the WindowState owner when that class
/// is constructed; Root only selects and visits the original child instances.
#[allow(dead_code)]
pub(in crate::window_manager) trait RootWindowState: Send + Sync {
    fn close_system_dialogs_if_surfaced(&self, reason: &[u16]) -> Result<(), CallbackFailure>;
    fn can_be_touched_at(&self, x: i32, y: i32, region: &mut
        native_framework::native_graphics_region_client::Region) -> Result<bool, CallbackFailure>;
    /// Retains this exact concrete WindowState while getWindow returns past its visitor borrow.
    fn retained_window_reference(&self) -> crate::window_manager::window_state::WindowStateReference;
    /// Same WindowState allocation as a retained WindowContainer, never a new wrapper/owner.
    fn orientation_container_reference(&self) -> Arc<dyn crate::window_manager::display_area::DisplayAreaObject>;
    /// Original mLegacyPolicyVisibilityAfterAnim, separate from isVisible().
    fn legacy_policy_visibility_after_animation(&self) -> bool;
    /// Original mAttrs.screenOrientation read at each caller's actual dereference point.
    fn requested_screen_orientation(&self) -> i32;
    /// Original mAttrs.getColorMode() on this actual WindowState.
    fn color_mode(&self) -> i32;
    /// Original WindowState.hasWallpaper reads SHOW_WALLPAPER or the same Activity's
    /// Letterbox wallpaper background; it does not traverse sub-windows.
    fn has_wallpaper(&self) -> bool;
    /// Original WindowState.canReceiveKeys on this same window, without a focus fallback.
    fn can_receive_keys(&self) -> Result<bool, CallbackFailure>;
    /// Original mSession.mPid. The concrete Session constructor remains its producer.
    fn session_pid_for_focus(&self) -> i32;
    /// Same nullable mActivityRecord retained by the focused WindowState.
    fn activity_for_focus(&self) -> Option<Arc<ActivityRecord>>;
    /// The actual WindowToken retained by the non-app window selected by a transition.
    fn non_activity_token_for_transition(&self) -> Result<Arc<crate::window_manager::window_token::WindowToken>, CallbackFailure>;
    /// Original WindowState.mSession object, not caller UID/PID or equal Binder keys.
    fn session_for_client_lookup(&self) -> &Arc<crate::window_manager::session::Session>;
    /// Required concrete WindowState removal, including its animation and release suffix.
    /// No empty map, token detach or default success implements this operation.
    fn remove_if_possible(&self) -> Result<(), CallbackFailure>;
    fn owning_uid(&self) -> i32;
    fn is_visible(&self) -> bool;
    /// Original isVisibleNow on the actual visited WindowState.
    fn is_visible_now(&self) -> Result<bool, CallbackFailure>;
    fn window_type(&self) -> i32;
    fn update_app_ops_state(&self) -> binder::Result<()>;
    fn owning_package(&self) -> Option<Vec<u16>>;
    fn set_hidden_while_suspended(&self, hidden: bool) -> binder::Result<()>;
    fn update_for_animator(&self) -> Result<(), CallbackFailure>;
    /// Same mToken object identity, not equality of token Binder keys or a Root search.
    fn belongs_to_activity_token(&self, activity: &crate::window_manager::activity_record::ActivityRecord) -> bool;
    /// WindowState freezes its own InsetsState at the original visibility write.
    fn freeze_insets_state(&self) -> Result<(), CallbackFailure>;
    /// Clears that same WindowState's frozen InsetsState object.
    fn clear_frozen_insets_state(&self) -> Result<(), CallbackFailure>;
    /// Original Root refresh lambda: mHasSurface guard before isSecureLocked.
    fn refresh_secure_surface_for_policy(&self) -> Result<(), CallbackFailure>;
}

/// One DisplayContent child in the Root's original bottom-to-top `mChildren` list.
#[allow(dead_code)]
pub(in crate::window_manager) trait RootDisplayChild: Send + Sync {
    /// The original mChildren element is a DisplayContent, not a separate facade.
    /// This projection retains that exact allocation for token/addWindow callbacks.
    fn display_content(self: Arc<Self>) -> Arc<DisplayContent>;
    fn destroy_leaked_surfaces(&self) -> Result<bool, CallbackFailure>;
    fn update_focused_window_locked(&self, mode: i32, update_input_windows: bool,
        top_focused_display_id: i32) -> Result<bool, CallbackFailure>;
    fn current_focused_window(&self) -> Option<crate::window_manager::window_state::WindowStateReference>;
    fn focused_app_for_root(&self) -> Option<Arc<ActivityRecord>>;
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn RootWindowState) -> Result<bool, CallbackFailure>)
        -> Result<bool, CallbackFailure>;
    fn display_id(&self) -> i32;
    /// Root.getWindowTokenDisplay checks the same token-map key and WindowToken identity.
    fn contains_window_token_for_record(&self, record: &Arc<ActivityRecord>)
        -> Result<bool, String>;
    fn focused_root_task_for_launch(&self)
        -> Result<Option<Arc<crate::window_manager::task::Task>>, CallbackFailure>;
    fn visible_requested(&self) -> Result<bool, String>;
    /// The current DisplayContent info state and WindowContainer windowing mode consulted
    /// by InputManagerCallback's desktop pointer-display search.
    fn pointer_display_state_and_mode(&self) -> Result<(i32, i32), String>;
    fn is_private(&self) -> Result<bool, String>;
    fn ime_policy(&self) -> Result<i32, String>;
    fn update_system_gesture_exclusion_limit(&self) -> binder::Result<()>;
    fn update_rotation_unchecked_for_policy(&self) -> Result<bool, CallbackFailure>;
    fn rotation_configuration_deferred(&self) -> Result<bool, CallbackFailure>;
    fn set_layout_needed_for_policy(&self);
    fn send_new_configuration_for_policy(&self) -> Result<(), PlacementError>;
    fn reconfigure_display_locked(&self, root: &RootWindowContainer,
        service: &WindowManagerService) -> Result<(), PlacementError>;
    fn on_merged_configuration_for_parent(&self)->Result<(),CallbackFailure>;
    fn dispatch_root_configuration(&self, config: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure>;
    fn pending_layout_changes_for_animator(&self) -> i32;
    /// Root's placement tail calls the same DisplayContent transition owner.
    fn check_app_transition_for_placement(&self) -> Result<(), CallbackFailure>;
    fn ensure_activity_visibility_for_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure>;
    fn ensure_activity_visibility(&self, starting: Option<&Arc<ActivityRecord>>, changes: i32,
        preserve_windows: bool, notify_clients: bool) -> Result<(), CallbackFailure>;

    fn for_all_windows_bottom_to_top(
        &self,
        callback: &mut dyn FnMut(&dyn RootWindowState) -> binder::Result<()>,
    ) -> binder::Result<()>;
    /// Same WindowContainer traversal for an in-process Android callback. Its owned
    /// failure must not be projected through a Binder reply between local owners.
    fn for_all_windows_bottom_to_top_callback(&self,
        callback: &mut dyn FnMut(&dyn RootWindowState) -> Result<bool, CallbackFailure>)
        -> Result<bool, CallbackFailure>;
}

/// The WindowContainer superclass fields created before Root's field initializers/body.
/// SurfaceAnimator/SurfaceFreezer callbacks cannot be exposed until their actual animation
/// methods are connected, so the containing WMS remains unpublishable.
#[allow(dead_code)]
struct WindowContainerBase {
    waiting_for_drawn: DrawnWindowWaitState,
    tree_weight: i32,
    configuration: ConfigurationContainerState,
    is_focusable: bool,
    visible_requested: bool,
    children: Vec<Arc<dyn RootDisplayChild>>,
    transition_controller: Arc<ActivityTaskTransitionController>,
    pending_transaction: Arc<Mutex<Option<Transaction>>>,
    sync_transaction: Arc<Mutex<Option<Transaction>>>,
    sync_state: i32,
    sync_transaction_commit_callback_depth: i32,
    sync_group: Option<Weak<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>,
    surface_animator: RootSurfaceAnimator,
    // Original nullable WindowContainer.mLocalInsetsSources, at the same superclass allocation.
    local_insets_sources: Option<crate::window_manager::display_area::LocalInsetsSources>,
    surface_freezer: RootSurfaceFreezer,
}

/// Original WindowContainer.mWaitingForDrawn and the Native identity of this
/// container for H24 Message.obj. Both live in its superclass, not a WMS snapshot.
pub(in crate::window_manager) struct DrawnWindowWaitState {
    pub(in crate::window_manager) windows: Vec<Arc<crate::window_manager::window_state::WindowState>>,
    pub(in crate::window_manager) message_object: native_framework::native_handler_runtime::ObjectToken,
}
impl DrawnWindowWaitState {
    pub(in crate::window_manager) fn new() -> Self {
        Self { windows: Vec::new(), message_object: native_framework::native_handler_runtime::ObjectToken::new() }
    }
}

/// The two actual WindowContainer receiver types accepted by original WMI.waitForAllWindowsDrawn.
#[derive(Clone)]
pub(in crate::window_manager) enum DrawnWindowContainer {
    Root(Arc<RootWindowContainer>),
    Display(Arc<DisplayContent>),
}
impl DrawnWindowContainer {
    pub(in crate::window_manager) fn identity_hash(&self) -> i32 {
        match self { Self::Root(root) => root.original_identity_hash_code_for_anr(),
            Self::Display(display) => display.original_identity_hash_code_for_anr() }
    }
    pub(in crate::window_manager) fn same_container(&self, other: &Self) -> bool {
        match (self, other) { (Self::Root(a), Self::Root(b)) => Arc::ptr_eq(a, b),
            (Self::Display(a), Self::Display(b)) => Arc::ptr_eq(a, b), _ => false }
    }
    pub(in crate::window_manager) fn with_state<R>(&self, read: impl FnOnce(&mut DrawnWindowWaitState) -> R)
        -> Result<R, CallbackFailure> {
        match self {
            Self::Root(root) => {
                let value={let mut storage=root.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    storage.as_mut().map(|base|read(&mut base.waiting_for_drawn))};
                value.ok_or_else(||root_task_boundary("Root superclass is not assigned during waitForAllWindowsDrawn"))
            },
            Self::Display(display) => display.with_waiting_for_drawn(read),
        }
    }
    pub(in crate::window_manager) fn request_draws(&self) -> Result<(), CallbackFailure> {
        let mut visit = |window: &dyn RootWindowState| {
            let window = window.retained_window_reference();
            if window.window.request_draw_if_needed()? {
                self.with_state(|state| state.windows.push(window.window.clone()))?;
            }
            Ok(false)
        };
        match self {
            Self::Root(root) => {
                let count = root.display_child_count_for_placement()?;
                for index in (0..count).rev() {
                    if root.display_child_for_surface_recovery(index)?
                        .for_all_windows_top_to_bottom(&mut visit)? { break; }
                }
            },
            Self::Display(display) => { RootDisplayChild::for_all_windows_top_to_bottom(display.as_ref(), &mut visit)?; },
        }
        Ok(())
    }
}

/// ConfigurationContainer's four separate mutable Configuration objects. Its Root parent and
/// requested override are empty at construction; ATMS supplies the first global configuration
/// before Root.setWindowManager creates any DisplayContent child.
#[derive(Default)]
#[allow(dead_code)] // Override mutation/listeners are reached with later DisplayContent work.
pub(in crate::window_manager) struct ConfigurationContainerState {
    // Original bool commits after equals and before the ordered setTo.
    pub(super) has_requested_override:bool,
    // Same original member, separate from the resolution temporary.
    pub(super) requests_tmp:Configuration,
    pub(super) requested_override: Configuration,
    pub(super) resolved_override: Configuration,
    pub(super) resolved_temporary: Configuration,
    // Original mFullConfiguration is one mutable object. Local WindowToken
    // messages retain this same object while subsequent container updates mutate it.
    pub(super) full: native_framework::native_configuration::ConfigurationReference,
    pub(super) merged_override: Configuration,
    change_listeners: Vec<Arc<dyn ConfigurationContainerListener>>,
}

/// Original ConfigurationContainerListener. Its two inherited defaults are empty;
/// a registration stores the real listener, not a stand-in for another authority.
pub(in crate::window_manager) trait ConfigurationContainerListener: Send + Sync {
    fn on_requested_override_configuration_changed(&self, _configuration: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn on_merged_override_configuration_changed(&self, _configuration: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> { Ok(()) }
}

impl ConfigurationContainerState {
    pub(in crate::window_manager) fn has_requested_override(&self)->bool{self.has_requested_override}
    /// Field algorithms read a snapshot; callback/IPC selection uses full_reference.
    pub(in crate::window_manager) fn full(&self) -> Configuration { self.full.snapshot() }
    pub(in crate::window_manager) fn full_reference(&self)
        -> native_framework::native_configuration::ConfigurationReference { self.full.clone() }

    /// The inherited override delivered before a child's full configuration callback.
    pub(in crate::window_manager) fn merged_override(&self) -> &Configuration { &self.merged_override }
    pub(in crate::window_manager) fn merged_override_mut(&mut self)->&mut Configuration{&mut self.merged_override}


    pub(in crate::window_manager) fn requested_override(&self) -> &Configuration { &self.requested_override }
    /// Same requested object for ActivityRecord's field-only size-compat update, before
    /// its later configuration dispatch. This does not resolve or notify listeners.
    pub(in crate::window_manager) fn requested_override_mut(&mut self) -> &mut Configuration {
        &mut self.requested_override
    }

    pub(in crate::window_manager) fn resolved_override(&self) -> &Configuration { &self.resolved_override }

    pub(in crate::window_manager) fn resolved_override_mut(&mut self) -> &mut Configuration {
        &mut self.resolved_override
    }










    pub(in crate::window_manager) fn change_listener_count(&self) -> usize { self.change_listeners.len() }
    pub(in crate::window_manager) fn add_change_listener(&mut self, listener: Arc<dyn ConfigurationContainerListener>) {
        let identity = Arc::as_ptr(&listener).cast::<()>();
        if !self.change_listeners.iter().any(|entry| Arc::as_ptr(entry).cast::<()>() == identity) {
            self.change_listeners.push(listener);
        }
    }
    pub(in crate::window_manager) fn remove_change_listener(&mut self, identity: *const ())
        -> Option<Arc<dyn ConfigurationContainerListener>> {
        self.change_listeners.iter().position(|entry| Arc::as_ptr(entry).cast::<()>() == identity)
            .map(|index| self.change_listeners.remove(index))
    }
    pub(in crate::window_manager) fn change_listener_at(&self, index: usize)
        -> Option<Arc<dyn ConfigurationContainerListener>> {
        self.change_listeners.get(index).cloned()
    }

    /// ConfigurationContainer.setWindowingMode first changes only the requested override.
    pub(in crate::window_manager) fn request_windowing_mode(&mut self, mode: i32) {
        self.requested_override.window.windowing_mode = mode;
    }






}

/// `new SurfaceAnimator(this, this::onAnimationFinished, wms)` captures both original owners.
/// No animation callback is registered or invoked by this constructor.
#[allow(dead_code)]
struct RootSurfaceAnimator {
    // Original SurfaceAnimator.mAnimation starts null at its real constructor.
    animation: Option<Arc<dyn crate::window_manager::display_area::SurfaceAnimationAdapter>>,
    leash: Option<Arc<native_framework::native_surface_control_client::SurfaceControl>>,
    animation_type: i32,
    animation_start_delayed: bool,
    root: Weak<RootWindowContainer>,
    service: Weak<WindowManagerService>,
}

/// `new SurfaceFreezer(this, wms)` initially holds no leash or snapshot.
#[allow(dead_code)]
struct RootSurfaceFreezer {
    root: Weak<RootWindowContainer>,
    service: Weak<WindowManagerService>,
    leash: Option<Arc<native_framework::native_surface_control_client::SurfaceControl>>,
    snapshot: Option<Arc<Mutex<crate::window_manager::display_area::AnimationSnapshot>>>,
}

/// Root's retained placement fields. The caller still holds WMS.mGlobalLock; this short
/// Rust borrow never spans a Surface transaction, a callback, or final reference release.
#[allow(dead_code)] // Later layout/WindowState producers read these same retained fields.
struct RootPlacementState {
    screen_brightness_override: f32,
    user_activity_timeout: i64,
    obscure_application_content_on_secondary_displays: bool,
    sustained_performance_mode_current: bool,
    sustained_performance_mode_enabled: bool,
    orientation_change_complete: bool,
    last_window_freeze_source: Option<Arc<dyn Any + Send + Sync>>,
    update_rotation: bool,
    wallpaper_action_pending: bool,
}

enum RootMessage { ScreenBrightness(u32), UserActivityTimeout(i64) }

struct RootHandlerDispatcher {
    root: Weak<RootWindowContainer>,
    // Resident H is inward. A queued binding independently retains its original
    // enclosing Root/WMS through observer/identity/recycle.
    source: Option<Arc<(Arc<RootWindowContainer>, Arc<WindowManagerService>)>>,
}

// The original inner Runnable uses ATMS.mH, not Root's separate power Handler.
struct RankTaskLayersDispatcher;
impl TypedEventDispatcher<Arc<RootWindowContainer>> for RankTaskLayersDispatcher {
    fn dispatch(&self, root: Arc<RootWindowContainer>) {
        self.try_dispatch(root).expect("Root task-layer callback failed");
    }
    fn try_dispatch(&self, root: Arc<RootWindowContainer>) -> Result<(), CallbackFailure> {
        let atm = root.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        atm.window_manager_global_lock().with_lock(|| {
            if root.task_layers_changed.swap(false, Ordering::Relaxed) {
                root.rank_task_layers_for_launch()?;
            }
            Ok(())
        })
    }
}

impl TypedEventDispatcher<RootMessage> for RootHandlerDispatcher {
    fn dispatch(&self, event: RootMessage) {
        self.try_dispatch(event).expect("RootWindowContainer power callback failed");
    }

    fn try_dispatch(&self, event: RootMessage) -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "Root released before power callback")))?;
        let service = root.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "WMS released before power callback")))?;
        let power = service.power_manager_internal_for_policy().ok_or_else(||
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "WMS mPowerManagerInternal is null in Root handler")))?;
        match event {
            RootMessage::ScreenBrightness(bits) =>
                power.set_screen_brightness_override_from_window_manager(f32::from_bits(bits)),
            RootMessage::UserActivityTimeout(timeout) =>
                power.set_user_activity_timeout_override_from_window_manager(timeout),
        }
    }
}

/// The original RootWindowContainer identity. Individual fields are assigned in Java order,
/// preserving partially constructed state if ATMS has retained Root before a later failure.
#[allow(dead_code)]
pub(in crate::window_manager) struct RootWindowContainer {
    object_hash:std::sync::atomic::AtomicI32,
    self_identity: Mutex<Weak<RootWindowContainer>>,
    service: Weak<WindowManagerService>,
    base: Mutex<Option<WindowContainerBase>>,
    handler: Mutex<Option<Handler>>,
    messages: Mutex<Option<TypedHandler<RootMessage>>>,
    atm: Mutex<Option<Weak<ActivityTaskManagerAuthority>>>,
    display_off_token_acquirer: Mutex<Option<Arc<ActivityTaskSleepTokenAcquirer>>>,
    sleep_tokens: Mutex<BTreeMap<i32, Arc<RootSleepToken>>>,
    device_state_controller: Mutex<Option<Arc<DeviceStateController>>>,
    display_rotation_coordinator: Mutex<Option<Arc<DisplayRotationCoordinator>>>,
    display_manager: Mutex<Option<NativeContextDisplayManager>>,
    display_manager_internal: Mutex<Option<Arc<DisplayManagerInternal>>>,
    display_access_uids: Mutex<BTreeMap<i32, Vec<i32>>>,
    top_focused_app_by_process: Mutex<BTreeMap<i32, Option<Arc<ActivityRecord>>>>,
    top_focused_display_id: Mutex<i32>,
    default_display: Mutex<Option<Arc<DisplayContent>>>,
    placement: Mutex<RootPlacementState>,
    current_user: AtomicI32,
    user_root_task_in_front: Mutex<BTreeMap<i32, i32>>,
    task_layers_changed: std::sync::atomic::AtomicBool,
    rank_task_layers_callback: native_framework::native_handler_runtime::CallbackToken,
    force_stop_activities: Mutex<ForceStopActivities>,
}

impl DisplayListener for RootWindowContainer {
    fn on_display_added(&self, _id: i32) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "Root.onDisplayAdded DisplayContent/Home callback is unfinished")))
    }

    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "WMS released during Root.onDisplayChanged")))?;
        let global_lock = service.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            // Root.getDisplayContent searches its attached children. The current product
            // attaches only the default display; an absent ID still invalidates caches.
            let content = self.default_display.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().filter(|content| content.display_id_for_root() == id).cloned();
            if content.is_none() && self.has_display_id(id) {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Root.onDisplayChanged secondary DisplayContent callback is unfinished")));
            }
            if let Some(content) = content {
                content.on_display_changed_from_manager().map_err(PlacementError::into_callback_failure)?;
            }
            service.invalidate_possible_display_infos_locked(id)?;
            self.update_display_ime_policy_cache().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))
        })
    }

    fn on_display_removed(&self, _id: i32) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "Root.onDisplayRemoved DisplayContent release callback is unfinished")))
    }
}

#[cfg(target_os = "android")]
impl ActivityTaskSleepTokenRoot for RootWindowContainer {
    fn create_sleep_token(&self, tag: &str, display_id: i32, swapping: bool)
        -> Result<Arc<dyn ActivityTaskSleepToken>, ActivityTaskSleepTokenError> {
        use ActivityTaskSleepTokenError as Error;
        let display = self.display_content_for_window(display_id).map_err(Error::Original)?
            .ok_or(Error::InvalidDisplay(display_id))?;
        // SparseArray uses the Java UTF-16 hash of the tag and decimal display ID.
        let key = tag.encode_utf16().chain(display_id.to_string().encode_utf16())
            .fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
        let mut tokens = self.sleep_tokens.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = tokens.get(&key).cloned() {
            drop(tokens);
            return Err(Error::DuplicateToken(existing.description().map_err(Error::Original)?));
        }
        let token = Arc::new(RootSleepToken {
            key, tag: tag.to_owned(), display_id,
            acquired_at: native_framework::native_handler_runtime::uptime_millis() as i64,
            swapping,
        });
        tokens.insert(key, token.clone());
        drop(tokens);
        display.add_sleep_token(token.clone()).map_err(Error::Original)?;
        Ok(token)
    }

    fn remove_sleep_token(&self, token: Arc<dyn ActivityTaskSleepToken>)
        -> Result<(), ActivityTaskSleepTokenError> {
        use ActivityTaskSleepTokenError as Error;
        let sleep_token = token.as_any().downcast_ref::<RootSleepToken>()
            .ok_or_else(|| Error::RootFailure("foreign RootWindowContainer sleep token".into()))?;
        let removed = self.sleep_tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&sleep_token.key);
        if removed.is_none() {
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM,
                "WindowManager", &format!("Remove non-exist sleep token: {}",
                    sleep_token.description().map_err(Error::Original)?));
        }
        let Some(display) = self.display_content_for_window(sleep_token.display_id)
            .map_err(Error::Original)? else {
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM,
                "WindowManager", &format!("Remove sleep token for non-existing display: {}",
                    sleep_token.description().map_err(Error::Original)?));
            return Ok(());
        };
        if display.remove_sleep_token(sleep_token).map_err(Error::Original)? {
            let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().and_then(Weak::upgrade)
                .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))?;
            atm.update_sleep_if_needed_locked()?;
            if (!atm.is_keyguard_display_occluded(sleep_token.display_id) && sleep_token.tag == "keyguard")
                || sleep_token.tag == "Display-off" {
                display.mark_skip_app_transition_animation();
            }
        }
        Ok(())
    }
}

impl ActivityTaskRootWindowContainer for RootWindowContainer {
    #[cfg(target_os = "android")]
    fn remove_dream_root_tasks_in_order(&self,
        remove: &mut dyn FnMut(Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
            -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        const ACTIVITY_TYPE_DREAM: i32 = 5;
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.clone();
        for display in displays.iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut candidates = Vec::new();
            content.for_all_root_tasks_anr(&mut |root| {
                if root.created_by_organizer()? {
                    for child in root.children_for_ordering()?.into_iter().rev() {
                        let task = child.as_task().ok_or_else(|| root_task_boundary("Organizer child is not a Task"))?;
                        if task.activity_type_for_launch() == ACTIVITY_TYPE_DREAM {
                            candidates.push(task);
                        }
                    }
                } else if root.activity_type_for_launch() == ACTIVITY_TYPE_DREAM {
                    candidates.push(root);
                }
                Ok(false)
            })?;
            for task in candidates.into_iter().rev() { remove(task)?; }
        }
        Ok(())
    }

    fn execute_default_app_transition_for_recents(&self) -> Result<(), CallbackFailure> {
        self.default_display_content().map_err(root_task_boundary)?.execute_app_transition()
    }

    fn move_home_root_task_to_front_for_recents(&self, reason: &str)
        -> Result<(), CallbackFailure> {
        self.default_display_content().map_err(root_task_boundary)?
            .default_task_display_area().map_err(root_task_boundary)?
            .move_home_root_task_to_front(reason)
    }

    fn touchable_window_type_at_point(&self, display_id: i32, x: i32, y: i32)
        -> Result<Option<i32>, CallbackFailure> {
        let display = self.launch_display_content(display_id)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.touchable_window_type_at_point(x, y)
    }
    #[cfg(target_os = "android")]
    fn restore_recent_task(
        &self,
        reader: &mut native_framework::native_xml::ResolvedReader,
        element: native_framework::native_xml::Element,
        task_id: i32,
        user_id: i32,
    ) -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure> {
        if self.attached_task_for_focus(task_id)?.is_some() {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "TaskPersister", &format!("Existing attached task with taskId {task_id} found"))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(None);
        }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = self.self_identity.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some((task, activities)) = crate::window_manager::task::Task::restore_from_xml(
            &service, &root, &atm, reader, element, task_id, user_id)? else { return Ok(None); };
        if !activities.is_empty() {
            let display = self.default_display_content().map_err(root_task_boundary)?;
            let area = display.default_task_display_area().map_err(root_task_boundary)?;
            let attached = (|| {
                area.add_root_task(task.clone(), &atm, i32::MIN)?;
                for activity in activities.into_iter().rev() {
                    task.attach_activity_child(activity, &display)?;
                }
                Ok(())
            })();
            if let Err(failure) = attached {
                task.discard_failed_restore()?;
                return Err(failure);
            }
        }
        task.mark_restored_persistable()?;
        Ok(Some(task))
    }

    fn dump_anr_state(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        self.dump_state_for_anr(writer,prefix,true)
    }
    fn dump_anr_activities(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>)->Result<bool,CallbackFailure>{
        self.dump_activity_tree_for_anr(writer)
    }
    fn dump_user_root_tasks_in_front(&self,
        writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix:&[u16])->Result<(),CallbackFailure>{
        let mut text=prefix.to_vec();
        text.extend("mUserRootTaskInFront={".encode_utf16());
        {
            // Original SparseIntArray.toString has only primitive signed-int
            // entries; end this storage loan before the actual writer call.
            let tasks=self.user_root_task_in_front.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (index,(user,task)) in tasks.iter().enumerate(){
                if index!=0{text.extend(", ".encode_utf16());}
                text.extend(format!("{user}={task}").encode_utf16());
            }
        }
        text.push(u16::from(b'}'));
        crate::window_manager::wms_instance::anr_diagnostics::line(writer,&text)
    }

    #[cfg(target_os = "android")]
    fn finish_top_crashed_activities(&self, app: &Arc<ActivityTaskWindowProcessController>, reason: &str)
        -> Result<i32, CallbackFailure> {
        let focused_root = self.top_focused_root_task_for_launch()?;
        let mut finished = None;
        self.for_all_tasks(&mut |task| {
            let current = task.finish_top_crashed_activity(app, reason)?;
            // Original assignment includes null when the focused task matches.
            if focused_root.as_ref().map_or(false, |focused| Arc::ptr_eq(focused, &task))
                || finished.is_none() { finished = current; }
            Ok(())
        })?;
        Ok(finished.map_or(-1, |task| task.task_id()))
    }
    fn display_contexts_with_non_toast_visible_windows(&self, pid: i32,
        contexts: &mut Vec<native_framework::native_context_impl::NativeApplicationContext>)
        -> Result<(), CallbackFailure> {
        let count = self.display_child_count_for_placement()?;
        for index in (0..count).rev() {
            let display = self.display_child_for_surface_recovery(index)?;
            let mut matches = |window: &dyn RootWindowState| {
                Ok(pid == window.session_pid_for_focus()
                    && window.is_visible_now()?
                    && window.window_type() != 2005)
            };
            if display.for_all_windows_top_to_bottom(&mut matches)? {
                contexts.push(display.display_content().display_ui_context()?);
            }
        }
        Ok(())
    }
    fn display_ui_context(&self, display_id: i32)
        -> Result<Option<native_framework::native_context_impl::NativeApplicationContext>, CallbackFailure> {
        // Original conditional calls getDisplayContent again in the non-null arm.
        if self.display_content_for_window(display_id)?.is_none() { return Ok(None); }
        self.display_content_for_window(display_id)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_ui_context().map(Some)
    }

    fn ensure_activities_visible_after_resume_for_launch(&self) -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility(None, 0, false, true)
    }
    fn start_home_on_empty_displays_for_launch(&self, reason: &str)
        -> Result<(), CallbackFailure> {
        fn visit(root: &RootWindowContainer,
            children: &dyn Fn() -> Vec<Arc<dyn crate::window_manager::display_area::DisplayAreaObject>>,
            reason: &str) -> Result<(), CallbackFailure> {
            let count = children().len();
            for index in (0..count).rev() {
                let child = children().get(index).cloned()
                    .ok_or_else(|| root_task_boundary("DisplayArea child changed during startHomeOnEmptyDisplays"))?;
                if let Some(area) = Arc::clone(&child).as_task_display_area() {
                    visit(root, &|| area.child_snapshot(), reason)?;
                    if area.top_running_activity_for_resume()?.is_none() {
                        let user = root.window_manager_service()
                            .ok_or_else(|| root_task_boundary("WMS released"))?
                            .user_assigned_to_display_for_home(area.display_id_for_options()?)?;
                        root.start_home_on_area(user, reason, &area, false, false)?;
                    }
                } else if let Some(area) = Arc::clone(&child).as_display_area() {
                    if child.area_type()? == crate::window_manager::display_area::DisplayAreaType::Any {
                        visit(root, &|| area.child_snapshot(), reason)?;
                    }
                }
            }
            Ok(())
        }
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer superclass not assigned"))?
            .children.len();
        for index in (0..count).rev() {
            let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer superclass not assigned"))?
                .children.get(index).cloned()
                .ok_or_else(|| root_task_boundary("Root display changed during startHomeOnEmptyDisplays"))?;
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(|| root_task_boundary("Attached Root DisplayContent not found"))?;
            visit(self, &|| content.policy_area_child_snapshot(), reason)?;
        }
        Ok(())
    }
    fn all_paused_activities_complete_for_launch(&self) -> Result<bool, CallbackFailure> {
        self.all_paused_activities_complete_for_resume()
    }
    fn current_user(&self) -> Result<i32, String> {
        Ok(self.current_user.load(Ordering::Relaxed))
    }

    fn has_attached_or_recent_task_id(&self, task_id: i32) -> Result<bool, String> {
        let content = self.default_display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("Root default DisplayContent is not assigned")?;
        let tda = content.default_task_display_area()?;
        for root_task in tda.root_tasks_top_down().map_err(|error| error.to_string())? {
            if root_task.contains_attached_task_id(task_id)? { return Ok(true); }
        }
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root.mAtmService is not assigned")?
            .upgrade().ok_or("ATMS released during Root.anyTaskForId")?;
        Ok(atm.recent_task_exists(task_id))
    }

    fn focused_root_task_for_top_resumed(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>, CallbackFailure> {
        Ok(self.top_focused_root_task_for_launch()?.map(|task|
            task as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>))
    }

    fn has_awake_display(&self) -> Result<bool, String> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.clone();
        for display in displays.iter().rev() {
            if display.display_id() != 0 {
                return Err("Root.hasAwakeDisplay secondary-display branch is unfinished".into());
            }
            let content = self.default_display.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("Root default DisplayContent is not assigned")?;
            if !content.should_sleep_for_root()? { return Ok(true); }
        }
        Ok(false)
    }

    #[cfg(not(target_os = "android"))]
    fn apply_sleep_tokens(&self, apply_to_root_tasks: bool) -> Result<(), String> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.clone();
        for display in displays.iter().rev() {
            if display.display_id() != 0 {
                return Err("Root.applySleepTokens secondary-display branch is unfinished".into());
            }
            let content = self.default_display.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("Root default DisplayContent is not assigned")?;
            content.apply_sleep_token_state_for_root(apply_to_root_tasks)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn apply_sleep_tokens(&self, apply_to_root_tasks: bool) -> Result<(), CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer superclass is not assigned"))?
            .children.clone();
        let mut built_sleep_transition = false;
        for display in displays.iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            content.apply_sleep_token_state_for_root(apply_to_root_tasks, &mut built_sleep_transition)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn put_tasks_to_sleep(&self, allow_delay: bool, shutting_down: bool) -> Result<bool, CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer superclass is not assigned"))?
            .children.clone();
        let mut result = true;
        for display in displays.iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for task in content.root_tasks_top_down()? {
                if allow_delay { result &= task.go_to_sleep_if_possible(shutting_down)?; }
                else { task.ensure_activities_visible_for_start()?; }
            }
        }
        Ok(result)
    }

    #[cfg(target_os = "android")]
    fn rank_task_layers(&self) -> Result<(), CallbackFailure> {
        self.rank_task_layers_for_launch()
    }

    #[cfg(target_os = "android")]
    fn execute_app_transitions_for_launch(&self) -> Result<(), CallbackFailure> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.len();
        // Original reverse traversal captures the size but reads the live child at each visit.
        // No Root storage borrow crosses DisplayContent.executeAppTransition.
        for index in (0..count).rev() {
            let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
                .children.get(index).cloned().ok_or_else(|| root_task_boundary(
                    "Root Display child disappeared during app-transition traversal"))?;
            self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.execute_app_transition()?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn top_resumed_activity_for_sleep(&self) -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        Ok(self.top_resumed_activity_for_launch()?.map(|record|
            record as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))
    }

    #[cfg(target_os = "android")]
    fn get_task_to_show_permission_dialog_on(&self, package: &str, uid: i32,
        policy: &dyn ActivityTaskNotificationDialogPolicy) -> Result<i32, CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::NotFound,
                "Root WindowContainer superclass is not assigned")))?.children.clone();
        for display in displays.iter().rev() {
            if display.display_id() != 0 {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Root notification Task query secondary-display traversal is not paired")));
            }
            let content = self.default_display_content().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            let area = content.default_task_display_area().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            for child in area.child_snapshot().into_iter().rev() {
                let root_task = child.as_task().ok_or_else(|| CallbackFailure::new(
                    io::Error::new(io::ErrorKind::InvalidData,
                    "TaskDisplayArea has a non-Task WindowContainer child")))?;
                let leaf_fragments = root_task.leaf_task_fragments_top_down().map_err(|error|
                    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
                for task in leaf_fragments {
                    let children = task.activity_children_snapshot().map_err(|error|
                        CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
                    for record in children.iter().rev() {
                        if !record.can_be_top_running()? || !record.is_visible_requested() {
                            continue;
                        }
                        let intent = record.intent.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone();
                        if policy.is_intent_to_permission_dialog(&intent)? { continue; }
                        // Fragment.getActivity stops at its first eligible ActivityRecord, even
                        // when that record's UID/package later fails the Root-level predicate.
                        let activity_info = record.info_value();
                        if activity_info.uid != uid || activity_info.package_name != package { break; }
                        let info = task.notification_dialog_task_info()?;
                        let launched_from = record.launched_from_package_for_policy()?;
                        let current_intent = record.intent.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone();
                        let name = record.name_for_notification_policy()?;
                        if policy.should_show_notification_dialog_for_task(&info, package,
                            launched_from.as_deref(), &current_intent, &name)? {
                            return Ok(info.task_id);
                        }
                        break;
                    }
                }
            }
        }
        Ok(-1)
    }
}

#[cfg(target_os = "android")]
impl ActivityTaskRootWindowManager for RootWindowContainer {
    fn close_system_dialogs_for_home_key(&self, reason: &str) -> Result<(), CallbackFailure> {
        let reason_utf16: Vec<_> = reason.encode_utf16().collect();
        self.for_all_windows_bottom_to_top_callback(&mut |window| {
            window.close_system_dialogs_if_surfaced(&reason_utf16)?;
            Ok(false)
        })?;

        let wm = self.window_manager_service()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let close_assistant = wm.assistant_on_top_of_dream_for_ordering().map_err(root_task_boundary)?;
        for child in self.display_children_for_rotation().map_err(root_task_boundary)?.into_iter().rev() {
            for task in child.display_content().root_tasks_top_down()? {
                for record in task.activities_top_to_bottom().map_err(root_task_boundary)? {
                    const FLAG_FINISH_ON_CLOSE_SYSTEM_DIALOGS: u32 = 0x0100;
                    const ACTIVITY_TYPE_ASSISTANT: i32 = 4;
                    if record.info_value().flags & FLAG_FINISH_ON_CLOSE_SYSTEM_DIALOGS != 0
                        || (close_assistant && record.activity_type_for_task() == ACTIVITY_TYPE_ASSISTANT) {
                        record.finish_if_possible_for_start(reason, true)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn attached_task_for_focus(&self,id:i32)->Result<Option<Arc<dyn ActivityTaskStarterTask>>,CallbackFailure>{
        let mut found=None;
        let count=self.display_child_count_for_placement()?;
        for index in (0..count).rev(){
            let display=self.display_child_for_surface_recovery(index)?.display_content();
            let count=display.policy_area_child_snapshot().len();
            for index in (0..count).rev(){
                let child=display.policy_area_child_snapshot().get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let matched=crate::window_manager::display_area::visit_tasks_until(child,&mut |task|{
                    if task.task_id_for_launch()!=id{return Ok(false);}
                    found=Some(task.clone() as Arc<dyn ActivityTaskStarterTask>);Ok(true)
                })?;
                if matched{return Ok(found);}
            }
        }
        Ok(None)
    }

    fn get_root_task_info(&self,mode:i32,kind:i32)->Result<Option<Arc<
        native_framework::native_activity_task_manager_framework::root_task_info::RootTaskInfo>>,CallbackFailure>{
        self.query_root_task_info(mode,kind)
    }
    fn home_activity_for_snapshot(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure>{
        let display=self.default_display_content().map_err(root_task_boundary)?;
        let area=display.default_task_display_area().map_err(root_task_boundary)?;
        let Some(home)=area.get_root_home_task()else{return Ok(None);};
        let task=home.as_task().ok_or_else(||root_task_boundary("HOME Task has no original Task allocation".to_owned()))?;
        Ok(task.top_running_activity_for_launch(false)?.map(|record|
            record as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))
    }
    fn on_settings_retrieved(&self) -> Result<(), CallbackFailure> {
        let service = self.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let count = self.display_child_count_for_placement()?;
        for index in 0..count {
            let display = self.display_child_for_surface_recovery(index)?.display_content();
            let settings = service.display_window_settings_for_display_content()
                .map_err(CallbackFailure::new)?;
            if !settings.update_settings_for_display(&display)? { continue; }
            display.reconfigure_display_locked(self, &service)
                .map_err(PlacementError::into_callback_failure)?;
            if display.display_id_for_root() == 0 {
                let configuration = crate::native_activity_task_manager::ActivityTaskWindowManager::
                    compute_new_configuration(service.as_ref(), display.display_id_for_root())?;
                let atm = service.activity_task_manager_for_display_window_settings()
                    .map_err(CallbackFailure::new)?;
                atm.update_configuration_locked(configuration.as_ref(), service.as_ref(), false)
                    .map_err(ActivityTaskManagerError::into_callback_failure)?;
            }
        }
        Ok(())
    }
    fn ensure_activities_visible_for_organizer(&self) -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility(None, 0, true, true)
    }
    fn display_area_for_root_task_creation(&self, id: i32)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::OrganizerTaskDisplayArea>>, CallbackFailure> {
        let Some(display) = self.display_content_for_window(id)? else { return Ok(None); };
        let area = display.default_task_display_area().map_err(root_task_boundary)?;
        Ok(Some(area as Arc<dyn crate::native_activity_task_manager::OrganizerTaskDisplayArea>))
    }
    fn for_all_display_areas_for_organizer(&self,
        callback: &mut dyn FnMut(Arc<dyn crate::native_activity_task_manager::OrganizedDisplayArea>)
            -> Result<(), CallbackFailure>,
        mut display_filter: Option<&mut dyn FnMut(i32, bool) -> Result<bool, CallbackFailure>>)
        -> Result<(), CallbackFailure> {
        fn visit(child: Arc<dyn crate::window_manager::display_area::DisplayAreaObject>,
            callback: &mut dyn FnMut(Arc<dyn crate::native_activity_task_manager::OrganizedDisplayArea>)
                -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
            let count = child.animation_children()?.len();
            for at in (0..count).rev() {
                let next = child.animation_children()?.get(at).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                visit(next, callback)?;
            }
            if let Some(area) = child.clone().as_display_area() { callback(area)?; }
            else if let Some(area) = child.as_task_display_area() { callback(area)?; }
            Ok(())
        }
        let count = self.display_child_count_for_placement()?;
        for at in (0..count).rev() {
            let display = self.display_child_for_surface_recovery(at)?.display_content();
            if let Some(filter) = display_filter.as_deref_mut() {
                if !filter(display.display_id_for_root(),
                    display.is_trusted().map_err(root_task_boundary)?)? { continue; }
            }
            let count = display.policy_area_child_snapshot().len();
            for child_at in (0..count).rev() {
                let child = display.policy_area_child_snapshot().get(child_at).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                visit(child, callback)?;
            }
            callback(display)?;
        }
        Ok(())
    }
    fn for_each_display_running_tasks(&self, display_id: Option<i32>,
        on_focused: &mut crate::native_activity_task_manager::RunningTasksFocus<'_>,
        on_task: &mut crate::native_activity_task_manager::RunningTasksVisitor<'_>)
        -> Result<(), CallbackFailure> {
        fn visit_areas(child: Arc<dyn crate::window_manager::display_area::DisplayAreaObject>,
            on_task: &mut crate::native_activity_task_manager::RunningTasksVisitor<'_>)
            -> Result<(), CallbackFailure> {
            if let Some(task) = Arc::clone(&child).as_task() {
                return task.for_each_leaf_task(&mut |task| on_task(task));
            }
            for child in child.animation_children()?.into_iter().rev() {
                visit_areas(child, on_task)?;
            }
            Ok(())
        }

        let count = self.display_child_count_for_placement()?;
        for at in (0..count).rev() {
            let content = self.display_child_for_surface_recovery(at)?;
            let display = content.display_content();
            if display_id.is_some_and(|id| id != display.display_id_for_root()) {
                continue;
            }
            let focus = display.focused_app_for_root().as_ref().map(|app| app.task_for_info())
                .transpose().map_err(root_task_boundary)?.flatten();
            on_focused(focus.map(|task| task as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>));
            for child in display.policy_area_child_snapshot().into_iter().rev() {
                visit_areas(child, on_task)?;
            }
        }
        Ok(())
    }
    fn for_all_tasks_for_organizer(&self,
        callback: &mut dyn FnMut(Arc<dyn crate::native_activity_task_manager::OrganizedTask>)
            -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        self.for_all_tasks(&mut |task| callback(task))
    }
    fn ensure_activity_visibility_for_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        RootWindowContainer::ensure_activity_visibility_for_finish(self, notify_clients)
    }
    fn all_resumed_activities_idle(&self) -> Result<bool, CallbackFailure> {
        let (displays, transitions) = {
            let base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let base = base.as_ref().ok_or_else(|| root_task_boundary(
                "Root WindowContainer superclass not assigned"))?;
            (base.children.clone(), Arc::clone(&base.transition_controller))
        };
        for display in displays.into_iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if content.sleeping_for_task_info() { continue; }
            let Some(task) = display.focused_root_task_for_launch()? else { continue; };
            if !task.has_activity_for_start()? { continue; }
            let Some(resumed) = task.top_resumed_activity()? else { return Ok(false); };
            if !resumed.is_idle() { return Ok(false); }
            if transitions.is_transient_launch(resumed.as_ref())? { return Ok(false); }
        }
        let service = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        service.end_launch_power_mode(1 /* POWER_MODE_REASON_START_ACTIVITY */)?;
        Ok(true)
    }

    fn all_resumed_activities_visible(&self) -> Result<bool, CallbackFailure> {
        let displays = self.display_children_for_rotation().map_err(root_task_boundary)?;
        let mut found_resumed = false;
        for display in displays.into_iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for task in content.root_tasks_top_down()? {
                if let Some(resumed) = task.top_resumed_activity()? {
                    if !resumed.now_visible_for_resume() { return Ok(false); }
                    found_resumed = true;
                }
            }
        }
        Ok(found_resumed)
    }

    fn focused_root_task_for_metrics(&self)
        -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure> {
        Ok(self.top_focused_root_task_for_launch()?.map(|task|
            task as Arc<dyn ActivityTaskStarterTask>))
    }
    fn update_user_root_task_for_start(&self, user: i32,
        task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        if user != self.current_user.load(std::sync::atomic::Ordering::Relaxed) {
            let id = Arc::clone(task).root_task()?.launch_task_id();
            self.user_root_task_in_front.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(user, id);
        }
        Ok(())
    }
    fn is_top_display_focused_root_task_for_start(&self,
        task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<bool, CallbackFailure> {
        let task = Arc::clone(task).launch_task().into_wms_task().downcast::<crate::window_manager::task::Task>()
            .map_err(|_| root_task_boundary("Focused Task concrete class mismatch"))?;
        Ok(self.top_focused_root_task_for_launch()?.as_ref()
            .map_or(false, |focused| Arc::ptr_eq(focused, &task)))
    }
    fn ensure_visibility_and_config_for_start(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let activity = Arc::clone(activity).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| root_task_boundary("Visibility/configuration Record class mismatch"))?;
        let display_id = activity.display_id_for_launch_power()?;
        self.ensure_visibility_and_config_after_finish(Some(&activity), display_id, false, true)?;
        Ok(())
    }
    fn has_visible_window_above_but_does_not_own_shade_for_start(&self, uid: i32)
        -> Result<bool, CallbackFailure> {
        self.has_visible_window_above_but_does_not_own_shade(uid)
    }
    fn resume_focused_tasks_top_activities(&self,
        target_root: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
        previous: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        defer_pause: bool) -> Result<bool, CallbackFailure> {
        let target_root = target_root.map(|task| Arc::clone(task).launch_task().into_wms_task()
            .downcast::<crate::window_manager::task::Task>().map_err(|_| root_task_boundary("Resume target Task class mismatch")))
            .transpose()?;
        let previous = previous.map(|activity| Arc::clone(activity).into_wms_activity_record()
            .downcast::<ActivityRecord>().map_err(|_| root_task_boundary("Resume previous Record class mismatch")))
            .transpose()?;
        self.resume_focused_tasks_for_launch(target_root.as_ref(), previous.as_ref(), options, defer_pause)
    }
    fn default_launch_task_display_area(&self)
        -> Result<Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>, CallbackFailure> {
        self.default_launch_area().map(|area|
            area as Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>)
    }

    fn focused_root_task_in_area(&self,
        area: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>, CallbackFailure> {
        let area = Arc::clone(area).into_wms_display_area().downcast::<TaskDisplayArea>()
            .map_err(|_| root_task_boundary("Focused TaskDisplayArea class mismatch"))?;
        Ok(area.focused_root_task()?.map(|task|
            task as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>))
    }

    fn can_start_home_record_in_area(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        area: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>)
        -> Result<bool, CallbackFailure> {
        let area = Arc::clone(area).into_wms_display_area().downcast::<TaskDisplayArea>()
            .map_err(|_| root_task_boundary("Home TaskDisplayArea class mismatch"))?;
        self.can_start_home_on_launch_area_with_instrumentation(&activity.activity_info(), &area, true)
    }

    fn can_launch_record_on_display(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        intent: &native_framework::native_intent::Intent, display_id: i32,
        target_task: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
        new_task: bool) -> Result<bool, CallbackFailure> {
        let display = self.display_content_or_create_for_launch(display_id)?;
        let Some(display) = display else { return Ok(true); };
        let mode = match target_task {
            Some(task) => Arc::clone(task).launch_task().configuration()?.window.windowing_mode,
            None => display.configuration_pair_for_child().map_err(root_task_boundary)?.0.window.windowing_mode,
        };
        display.can_launch_activity(&activity.activity_info(), intent, mode, 0, new_task)
    }

    fn find_reusable_task(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        preferred: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>, CallbackFailure> {
        let activity = Arc::clone(activity).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| root_task_boundary("Root.findTask ActivityRecord class mismatch"))?;
        let preferred = Arc::clone(preferred).into_wms_display_area().downcast::<TaskDisplayArea>()
            .map_err(|_| root_task_boundary("Root.findTask TDA class mismatch"))?;
        let found = if activity.launch_mode_for_task()? == 3 {
            // Single-instance uses findActivity's predicate, not FindTask affinity.
            let info = activity.info_value();
            let intent = activity.intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone();
            self.find_activity_for_launch(&intent, &info, activity.activity_type_for_task() == 2)?
        } else { self.find_task(&activity, Some(&preferred))? };
        let Some(found) = found else { return Ok(None); };
        if activity.launch_mode_for_task()? == 4 {
            let task = found.task_for_info().map_err(root_task_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let task_root = task.root_activity_for_launch()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if task_root.activity_component_for_input_sink()?
                != activity.activity_component_for_input_sink()? { return Ok(None); }
        }
        // Home never reuses a matched record on another TDA. Compare actual areas,
        // not their display IDs (several areas may occupy the same display).
        if activity.activity_type_for_task() == 2 || found.activity_type_for_task() == 2 {
            let area = found.task_for_info().map_err(root_task_boundary)?
                .map(|task| task.display_area_for_launch()).transpose()?.flatten();
            if !area.as_ref().map_or(false, |area| Arc::ptr_eq(area, &preferred)) { return Ok(None); }
        }
        Ok(found.task_for_info().map_err(root_task_boundary)?
            .map(|task| task as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>))
    }

    fn start_power_mode_launch_if_needed(&self, force_send: bool,
        target: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let target = Arc::clone(target).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| root_task_boundary("Root launch-power ActivityRecord class mismatch"))?;
        let target_process = if force_send { None } else { target.process_for_launch_power() };
        if let Some(target_process) = target_process {
            let mut focused_process_matches = false;
            let displays = self.display_children_for_rotation().map_err(root_task_boundary)?;
            for display in displays.into_iter().rev() {
                display.display_content().for_all_task_display_areas(&mut |area| {
                    let focused_process = area.focused_activity()?
                        .and_then(|activity| activity.process_for_launch_power());
                    focused_process_matches |= focused_process.as_ref()
                        .is_some_and(|process| Arc::ptr_eq(process, &target_process));
                    Ok(false)
                })?;
            }
            if focused_process_matches {
                return Ok(());
            }
        }
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        let mut reason = 1; // POWER_MODE_REASON_START_ACTIVITY
        if atm.is_keyguard_locked_for_launch(target.display_id_for_launch_power()?)
            && target.launch_source_type_for_power()? != 3 { // SYSTEMUI
            // This entry uses makeBasic Home options, with no SourceInfo setter.
            // Null options and that same basic object both take the original reason.
            reason |= 4; // POWER_MODE_REASON_UNKNOWN_VISIBILITY
        }
        atm.start_launch_power_mode(reason)
    }

    fn all_unknown_app_visibilities_resolved(&self) -> Result<bool, CallbackFailure> {
        let displays = self.display_children_for_rotation().map_err(root_task_boundary)?;
        let mut all_resolved = true;
        for display in displays.iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(|| root_task_boundary("Root attached DisplayContent missing"))?;
            all_resolved &= content.unknown_app_visibilities_resolved()?;
        }
        Ok(all_resolved)
    }

    fn get_or_create_home_root_task(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        area: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>,
        params: &crate::native_activity_task_manager::launch_params::LaunchParams,
        candidate_task: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>, CallbackFailure> {
        let area = Arc::clone(area).into_wms_display_area().downcast::<TaskDisplayArea>()
            .map_err(|_| root_task_boundary("Root.getOrCreateRootTask TDA class mismatch"))?;
        let service = self.window_manager_service().ok_or_else(|| root_task_boundary("Root WMS released"))?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        // Record.canBeLaunchedOnDisplay delegates to Supervisor. Display 0 returns
        // before capability/permission reads; secondary placement is not replaced by
        // a guessed default area. The selected area's identity remains unchanged.
        if area.display_id_for_options()? != 0 {
            return Err(root_task_boundary("Secondary canPlaceEntityOnDisplay is not paired"));
        }
        if activity.activity_type() != 2 {
            return Err(root_task_boundary("Root HOME selection requires the original HOME record"));
        }
        // TDA validates the requested mode before consulting its HOME root cache.
        let requested = params.windowing_mode;
        let capabilities = atm.windowing_capabilities().map_err(|error|
            root_task_boundary(error.to_string()))?;
        let mut supports_multi_window = capabilities.supports_multi_window;
        let mut supports_freeform = capabilities.supports_freeform_window_management;
        let supports_pip = capabilities.supports_picture_in_picture;
        if supports_multi_window {
            if let Some(candidate) = candidate_task {
                let task = Arc::clone(candidate).launch_task().into_wms_task().downcast::<crate::window_manager::task::Task>()
                    .map_err(|_| root_task_boundary("TDA candidate Home Task class mismatch"))?;
                supports_freeform = supports_freeform && task.supports_multi_window_for_info(Some(&area))?;
                supports_multi_window = task.supports_multi_window_for_info(Some(&area))?
                    || (requested == 2 && supports_pip);
            } else {
                // ActivityRecord.supportsMultiWindow excludes the HOME type.
                supports_freeform = false;
                supports_multi_window = false;
            }
        }
        let valid = requested == 1 || (requested != 0 && supports_multi_window
            && (requested != 5 || supports_freeform) && (requested != 2 || supports_pip));
        let validated = if valid { requested } else { 0 };
        let _resolved_mode = if validated == 0 { area.configuration_pair()
            .map_err(root_task_boundary)?.0.window.windowing_mode } else { validated };
        let task = area.get_or_create_root_home_task(&service, &atm)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(task.as_task().ok_or_else(|| root_task_boundary("TDA HOME cache class mismatch"))?)
    }
    fn launch_area_for_display_unique_id(&self, unique_id: Option<&[u16]>)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>>,
            CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.clone();
        for child in displays.iter().rev() {
            let content = self.launch_display_content(child.display_id())?
                .ok_or_else(|| root_task_boundary("Attached Root DisplayContent not found"))?;
            let display = content.display_for_policy().map_err(root_task_boundary)?;
            if display.is_valid().map_err(CallbackFailure::new)? {
                let value = display.unique_id().ok_or_else(
                    native_throwable_sdk::null_pointer_failure)?;
                if unique_id == Some(value.to_utf16_vec().as_slice()) {
                    let area = content.default_task_display_area().map_err(root_task_boundary)?;
                    return Ok(Some(area));
                }
            }
        }
        Ok(None)
    }

    fn launch_area_for_display_id(&self, display_id: i32)
        -> Result<Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>,
            CallbackFailure> {
        let display = self.launch_display_content(display_id)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(display.default_task_display_area().map_err(root_task_boundary)?)
    }

    fn calculate_task_launch_params(&self,
        task: Option<&Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTask>>,
        activity: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        request: Option<crate::native_activity_task_manager::launch_params::LaunchRequest>,
        phase: crate::native_activity_task_manager::launch_params::Phase,
        current: &crate::native_activity_task_manager::launch_params::LaunchParams)
        -> Result<crate::native_activity_task_manager::launch_params::ModifierResult, CallbackFailure> {
        let task = task.map(|task| Arc::clone(task).into_wms_task().downcast::<crate::window_manager::task::Task>()
            .map_err(|_| root_task_boundary("LaunchParams Task concrete-class projection mismatch")))
            .transpose()?;
        let activity = activity.map(|activity| Arc::clone(activity).into_wms_activity_record()
            .downcast::<ActivityRecord>().map_err(|_|
                root_task_boundary("LaunchParams ActivityRecord concrete-class projection mismatch")))
            .transpose()?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root ATMS owner released"))?;
        crate::window_manager::task_launch_params_modifier::calculate(self, &atm, task.as_ref(), activity.as_ref(),
            options, request, phase, current)
    }

    #[allow(clippy::too_many_arguments)] // Original Builder's independent request fields.
    fn build_home_activity_record(&self,
        info: Arc<Mutex<native_package_manager_internal_client::ResolvedActivity>>,
        intent: Arc<Mutex<native_framework::native_intent::ParcelledIntent>>,
        configuration: Configuration,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>,
        launched_from_pid: i32, launched_from_uid: i32,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, CallbackFailure> {
        let service = self.window_manager_service().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::NotFound, "ActivityRecord.Builder WMS owner released")))?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| CallbackFailure::new(
                io::Error::new(io::ErrorKind::NotFound, "ActivityRecord.Builder ATMS owner released")))?;
        let record = ActivityRecord::new_home(&service, &atm, info, intent, configuration,
            caller, launched_from_pid, launched_from_uid, options)?;
        Ok(record)
    }

    fn build_app_activity_record(&self,
        info: native_package_manager_internal_client::ResolvedActivity,
        intent: Arc<Mutex<native_framework::native_intent::ParcelledIntent>>,
        caller: Option<&Arc<ActivityTaskWindowProcessController>>,
        source: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
        request: &crate::native_activity_task_manager::ActivityInterceptorInfo,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, CallbackFailure> {
        let service = self.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = source.map(|source| Arc::clone(source).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))).transpose()?;
        let configuration = atm.global_configuration_for_record()?;
        let record = ActivityRecord::new_from_app_start(&service, &atm, info, intent, request,
            caller, source.as_ref(), configuration, options)?;
        Ok(record)
    }

    fn restore_task_for_recents_launch(&self, task: &Arc<dyn ActivityTaskStarterTask>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        if task.is_attached_for_start()? {
            return Arc::clone(task).resolve_placement_for_recents(options);
        }
        let task = Arc::clone(task).launch_task().into_wms_task().downcast::<crate::window_manager::task::Task>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display = self.default_display_content().map_err(root_task_boundary)?;
        let area = display.default_task_display_area().map_err(root_task_boundary)?;
        // Standalone fullscreen tasks are themselves the root selected by getOrCreateRootTask.
        // Validate the requested placement before publishing the retained Task in the hierarchy.
        if let Some(options) = options {
            let placement = native_framework::native_activity_options::home_options_from_reference(options);
            let requested_area = placement.task_display_area.as_ref()
                .map(TaskDisplayArea::from_remote_token).transpose()?.flatten();
            if options.launch_root_task().is_some()
                || requested_area.as_ref().is_some_and(|requested| !Arc::ptr_eq(&area, requested))
                || (placement.launch_display_id != -1 && placement.launch_display_id != area.display_id_for_options()?)
                || !matches!(placement.launch_windowing_mode, 0 | 1)
                || !matches!(placement.launch_activity_type, 0 | 1)
            {
                return Err(root_task_boundary("Recent Task restore requires its selected non-fullscreen root"));
            }
        }
        area.add_root_task(task.clone(), &atm, i32::MAX)?;
        task.set_windowing_mode_on_creation(1)
    }

    fn preload_recents_activity(&self, component: Option<&native_framework::native_intent::ComponentName>,
        user_id: i32, activity_type: i32) -> Result<bool, CallbackFailure> {
        let display = self.default_display_content().map_err(root_task_boundary)?;
        let area = display.default_task_display_area().map_err(root_task_boundary)?;
        let leaf_tasks = area.leaf_tasks_top_down().map_err(root_task_boundary)?;
        let mut found = None;
        if let Some(component) = component {
            for task in &leaf_tasks {
                if task.user_id_for_ordering()? != user_id
                    || task.root_task_for_launch_ticks().map_err(root_task_boundary)?
                        .activity_type_for_launch() != activity_type { continue; }
                let base = crate::native_activity_task_manager::ActivityTaskStarterTask::intent_for_recents_activation(task.as_ref())?;
                let matches = base.as_ref().is_some_and(|intent| intent.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).value.component.as_ref() == Some(component));
                if matches {
                    if let Some(activity) = task.top_non_finishing_activity()? {
                        found = Some(activity);
                        break;
                    }
                }
            }
        }
        let Some(activity) = found else {
            for task in leaf_tasks.iter().rev() {
                for activity in task.activities_for_layer_rank()?.iter().rev() {
                    if activity.occludes_parent_for_visibility(false)? {
                        return Ok(false);
                    }
                }
            }
            return Ok(true);
        };
        use crate::native_activity_task_manager::ActivityTaskStarterRecord;
        if activity.is_visible_requested() || activity.is_top_running_activity()? { return Ok(true); }
        if activity.attached_to_process()? {
            activity.ensure_activity_configuration_for_visibility(0, false, true)?;
        }
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        finish_recents_preload(&atm, &activity)?;
        Ok(true)
    }

    fn start_recents_preload_in_background(&self, request: crate::native_activity_task_manager::RecentsPreloadStart)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        use crate::native_activity_task_manager::{ActivityTaskStarterRecord, ActivityTaskStarterTask};
        let service = self.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = service.root_for_animator().map_err(root_task_boundary)?;
        let area = self.default_display_content().map_err(root_task_boundary)?
            .default_task_display_area().map_err(root_task_boundary)?;
        let options = request.options.clone();
        let activity_kind = native_framework::native_activity_options::home_options_from_reference(&options)
            .launch_activity_type;
        let activity = ActivityRecord::new_for_recents_preload(&service, &atm, request)?;
        if activity.activity_type_for_task() != activity_kind {
            return Err(root_task_boundary("Recents preload target is not the original Home or Recents activity"));
        }
        let record: Arc<dyn ActivityTaskStarterRecord> = activity.clone();
        let intent = activity.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.clone();
        if !self.can_launch_record_on_display(&record, &intent, 0, None, true)?
            || atm.is_new_task_lock_task_mode_violation(&record, &intent)? {
            return Ok(None);
        }
        let area_for_params: Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea> = area.clone();
        if activity_kind == 2 && !self.can_start_home_record_in_area(&record, &area_for_params)? {
            return Ok(None);
        }
        let previous = self.focused_root_task_in_area(&area_for_params)?;
        let (task, target_root): (Arc<dyn ActivityTaskStarterTask>, _) = if activity_kind == 2 {
            let home = area.get_or_create_root_home_task_at(&service, &atm, i32::MIN)?
                .and_then(|home| home.as_task()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let target_root: Arc<dyn ActivityTaskStarterTask> = home;
            (Arc::clone(&target_root).reuse_or_create_home_task(&record, Some(&options), false)?, target_root)
        } else {
            for leaf in area.leaf_tasks_top_down().map_err(root_task_boundary)? {
                let parent = leaf.root_task_for_launch_ticks().map_err(root_task_boundary)?;
                if parent.activity_type_for_launch() == 3 {
                    return Err(root_task_boundary("Recents preload with an existing different Recents root task"));
                }
            }
            let id = atm.next_leaf_task_id_for_user(activity.user_id_for_task()).map_err(root_task_boundary)?;
            let task = crate::window_manager::task::Task::new_launch_leaf(&service, &root, &atm, id, &activity,
                activity.intent.clone(), crate::window_manager::task::Task::now_wall_millis())
                .map_err(crate::window_manager::task::TaskConstructionFailure::into_callback_failure)?;
            let attached = area.add_root_task(task.clone(), &atm, i32::MIN)
                .and_then(|()| task.set_windowing_mode_on_creation(1));
            if let Err(failure) = attached {
                task.remove_if_possible_for_finish(&"preloadRecents".encode_utf16().collect::<Vec<_>>())?;
                return Err(failure);
            }
            (task.clone(), task as Arc<dyn ActivityTaskStarterTask>)
        };
        let placed = (|| {
            Arc::clone(&task).add_activity(record.clone())?;
            Arc::clone(&task).log_create_task(activity.user_id_for_task())?;
            record.log_start_activity(30005, &task)?;
            task.clear_last_paused_activity()?;
            self.start_power_mode_launch_if_needed(false, &record)?;
            Arc::clone(&target_root).start_home_activity_locked(record.clone(), previous.as_ref(),
                true, true, Some(&options))?;
            self.update_user_root_task_for_start(activity.user_id_for_task(), &target_root)?;
            atm.add_recent_task_for_start(task.clone())?;
            finish_recents_preload(&atm, &activity)
        })();
        if let Err(failure) = placed {
            if record.task()?.is_some() { record.finish_if_possible("preloadRecents", true)?; }
            else { self.remove_empty_task_after_start_failure(&task)?; }
            return Err(failure);
        }
        Ok(Some(record))
    }

    fn create_fullscreen_root_task_for_launch(&self,
        area: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>, CallbackFailure> {
        let area = Arc::clone(area).into_wms_display_area().downcast::<TaskDisplayArea>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        let record = Arc::clone(activity).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        let service = self.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = service.root_for_animator().map_err(root_task_boundary)?;
        let id = atm.next_leaf_task_id_for_user(record.user_id_for_task()).map_err(root_task_boundary)?;
        let task = crate::window_manager::task::Task::new_launch_leaf(&service, &root, &atm, id, &record,
            Arc::clone(&record.intent), crate::window_manager::task::Task::now_wall_millis())
            .map_err(crate::window_manager::task::TaskConstructionFailure::into_callback_failure)?;
        let attached = area.add_root_task(task.clone(), &atm, i32::MAX)
            .and_then(|()| task.set_windowing_mode_on_creation(1));
        if let Err(failure) = attached {
            let reason: Vec<_> = "startActivity".encode_utf16().collect();
            task.remove_if_possible_for_finish(&reason)?;
            return Err(failure);
        }
        Ok(task)
    }

    fn remove_empty_task_after_start_failure(&self,
        task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>) -> Result<(), CallbackFailure> {
        let task = Arc::clone(task).launch_task().into_wms_task().downcast::<crate::window_manager::task::Task>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        if !task.activities_for_layer_rank()?.is_empty() { return Ok(()); }
        let reason: Vec<_> = "startActivity".encode_utf16().collect();
        task.remove_if_possible_for_finish(&reason)
    }

    fn reset_task_for_app_launch(&self, task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let target = Arc::clone(task).launch_task().into_wms_task().downcast::<crate::window_manager::task::Task>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        let new_activity = Arc::clone(activity).into_wms_activity_record().downcast::<ActivityRecord>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        let affinity = target.affinity_for_task_reset()?;
        let mut target_found = false;
        for display in self.display_children_for_rotation().map_err(root_task_boundary)?.into_iter().rev() {
            let display = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for task in display.leaf_tasks_top_down().map_err(root_task_boundary)? {
                if Arc::ptr_eq(&task, &target) {
                    target_found = true;
                } else if target_found && affinity.is_some() && task.has_reparentable_activity_for_reset(affinity.as_deref())? {
                    return Err(root_task_boundary("ResetTargetTaskHelper affinity reparenting is not paired"));
                }
            }
        }
        target.reset_for_app_launch(&new_activity)
    }

    fn top_display_focused_root_task_for_launch(&self)
        -> Result<Option<Arc<dyn ActivityTaskConfigurationRootTask>>, CallbackFailure> {
        Ok(self.top_focused_root_task_for_launch()?.map(|task|
            task as Arc<dyn ActivityTaskConfigurationRootTask>))
    }
    fn home_task_display_area_for_token(&self, token: &SpIBinder)
        -> Result<Option<i32>, CallbackFailure> {
        // WindowContainer.fromBinder upgrades the token's original Weak before the
        // concrete TaskDisplayArea cast. A lookup through Root's child tree would change
        // both wrong-class and detached-but-live token behavior.
        crate::window_manager::display_area::TaskDisplayArea::from_remote_token(token)?
            .map(|area| area.display_id_for_options())
            .transpose()
    }

    fn home_launch_display_flags(&self, display_id: i32)
        -> Result<Option<i32>, String> {
        if display_id != 0 {
            return Err("SafeActivityOptions secondary-display creation is not paired".into());
        }
        let content = self.default_display_content()?;
        if content.display_id_for_root() != display_id {
            return Ok(None);
        }
        Ok(Some(content.display_for_policy()?.flags()))
    }

    fn on_force_stop_package(&self, package_name: Option<&str>, doit: bool,
        even_persistent: bool, user_id: i32) -> Result<bool, CallbackFailure> {
        self.force_stop_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_task = None;
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::NotFound,
                "Root WindowContainer superclass is not assigned")))?.children.clone();
        for display in displays.iter().rev() {
            if display.display_id() != 0 {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Root.forceStop secondary-display Task traversal is unfinished")));
            }
            let content = self.default_display_content().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            let area = content.default_task_display_area().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            let tasks = area.child_snapshot();
            if tasks.is_empty() { continue; }
            if tasks.len() != 1 {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Root.forceStop multi-Task traversal is unfinished")));
            }
            let home = area.get_root_home_task().ok_or_else(|| CallbackFailure::new(
                io::Error::new(io::ErrorKind::NotFound,
                    "Root attached Task list has no same-TDA HOME identity")))?;
            if !doit {
                if home.has_force_stop_matching_activity(package_name, even_persistent, user_id)
                    .map_err(root_task_boundary)? { return Ok(true); }
            } else {
                let home = home.as_task().ok_or_else(|| root_task_boundary(
                    "Root HOME task projection lost its original Task allocation"))?;
                home.visit_force_stop_activities(&mut |record| {
                    let last_task = self.force_stop_activities.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).last_task.clone();
                    if record.matches_force_stop_selection(package_name, even_persistent,
                        user_id, last_task.as_ref())? {
                        self.force_stop_activities.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .collected.push(record.clone());
                        let task = record.task_for_info().map_err(root_task_boundary)?;
                        self.force_stop_activities.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).last_task = task;
                    }
                    Ok(())
                })?;
            }
        }
        let count = self.force_stop_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).collected.len();
        let mut did_something = false;
        for index in 0..count {
            let record = self.force_stop_activities.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).collected[index].clone();
            // ATMI passes onlyRemoveNoProcess=true. Re-read app here, after
            // collection, before the original log/cleanUp(false,false)/remove.
            if record.process_for_launch_power().is_none() {
                did_something = true;
                let message = format!("  Force removing {}", record.diagnostic_string()?);
                native_framework::native_log_output::info(
                    native_framework::native_log_output::SYSTEM, "WindowManager", &message);
                record.force_stop_remove_no_process()?;
            }
        }
        self.force_stop_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).collected.clear();
        Ok(did_something)
    }

    fn attach_application(&self, process: &Arc<ActivityTaskWindowProcessController>)
        -> Result<bool, CallbackFailure> {
        // AttachApplicationHelper traverses the same real root-task/leaf hierarchy,
        // including the empty organizer roots. No separate process-name registry is used.
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::NotFound, "Root WindowContainer superclass is not assigned")))?
            .children.clone();
        let mut has_activity_started = false;
        for display in displays.iter().rev() {
            if display.display_id() != 0 {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Root.attachApplication secondary-display traversal is unfinished")));
            }
            let content = self.default_display_content().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            let area = content.default_task_display_area().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            for root_task in area.root_tasks_top_down()? {
            // AttachApplicationHelper.accept evaluates visibility before topRunningActivity
            // and before visiting any Record. The top is the original root-task snapshot,
            // not a top chosen from the leaf whose Record happens to match the process.
            if root_task.get_visibility(None)? == crate::window_manager::task::TaskFragmentVisibility::Invisible {
                continue;
            }
            let top = root_task.top_running_activity_for_launch(false)?;
            for leaf in root_task.leaf_task_fragments_top_down().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))? {
                let activities = leaf.activity_children_snapshot().map_err(|error|
                    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
                for activity in activities.iter().rev() {
                    // Preserve the short-circuit order, including the real UserManager call.
                    // showToCurrentUser can reenter: finishing is not re-read after that call.
                    if activity.is_finishing() || !activity.show_to_current_user()?
                        || !activity.visibility_ignoring_keyguard_for_finish() {
                        continue;
                    }
                    if !activity.matches_unattached_process(process)? { continue; }
                    let and_resume = top.as_ref().map_or(false, |top|
                        Arc::ptr_eq(top, activity))
                        && activity.task_for_info().map_err(root_task_boundary)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .can_be_resumed(Some(activity.as_ref()))?;
                    let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().and_then(Weak::upgrade)
                        .ok_or_else(|| root_task_boundary("Root mAtmService is null"))?;
                    let projection: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>
                        = Arc::clone(activity) as _;
                    match atm.real_start_activity_for_launch(&projection, process, and_resume, true) {
                        Ok(true) => has_activity_started = true,
                        Ok(false) => (),
                        Err(failure) => {
                            // The owner reads only this same failure's positive class fact;
                            // classification does not invoke its diagnostic formatter.
                            if !native_framework::native_binder_death::
                                is_remote_callback_failure(&failure) { return Err(failure); }
                            let top_text = match &top {
                                Some(top) => top.diagnostic_string()?,
                                None => "null".to_owned(),
                            };
                            let text: Vec<u16> = format!(
                                "Exception in new application when starting activity {top_text}")
                                .to_utf16_vec();
                            let tag: Vec<u16> = "WindowManager".to_utf16_vec();
                            let Some(readout) = native_throwable_sdk::borrowed_readout(&failure)
                                else { return Err(failure); };
                            unsafe { native_framework::native_log_output::write_exception_utf16(
                                native_framework::native_log_output::SYSTEM, 5, &tag, &text, readout) }
                                .map_err(native_framework::native_log_output::LogPrintFailure::
                                    into_callback_failure)?;
                            // The helper stops traversal then throws this exact original
                            // RemoteException; it does not run the no-start visibility suffix.
                            return Err(failure);
                        }
                    }
                }
            }
        }
        }
        // Original process() calls this only when traversal has not started any Record.
        // notifyClients is true here, unlike realStart's ensureVisibilityAndConfig prepass.
        if !has_activity_started { self.ensure_activity_visibility_for_finish(true)?; }
        Ok(has_activity_started)
    }

    fn start_home_on_all_displays(&self, user_id: i32, reason: &str)
        -> Result<bool, CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::NotFound, "Root WindowContainer superclass is not assigned")))?
            .children.clone();
        let mut started = false;
        for display in displays.iter().rev() {
            let display_id = display.display_id();
            if display_id != 0 {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Root secondary-display Home traversal is not paired")));
            }
            let content = self.default_display_content().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            let area = content.default_task_display_area().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            started |= self.start_home_on_area(user_id, reason, &area, false, false)?;
        }
        Ok(started)
    }

    fn start_home_on_display(&self, user_id: i32, reason: &str, mut display_id: i32,
        allow_instrumenting: bool, from_home_key: bool) -> Result<bool, CallbackFailure> {
        if display_id == -1 {
            display_id = match self.top_focused_root_task_for_launch()? {
                Some(task) => task.display_id_from_container().map_err(root_task_boundary)?,
                None => 0,
            };
        }
        let display = self.launch_display_content(display_id)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut started = false;
        for area in display.task_display_areas_top_down() {
            started |= self.start_home_on_area(user_id, reason, &area,
                allow_instrumenting, from_home_key)?;
        }
        Ok(started)
    }


    fn ensure_activities_visible_after_launch_configuration(&self,
        starting: Arc<dyn ActivityTaskConfigurationActivity>, changes: u32,
        preserve_windows: bool) -> Result<(), CallbackFailure> {
        let starting = starting.configuration_record_any().downcast::<ActivityRecord>()
            .map_err(|_| root_task_boundary("Root configuration Record has a foreign allocator"))?;
        self.ensure_activity_visibility(Some(&starting), changes as i32, preserve_windows, true)
    }

    fn keyguard_display_count(&self) -> usize {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("Native Root superclass assigned before Keyguard traversal")
            .children.len()
    }

    fn keyguard_display_at(&self, index: usize)
        -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskKeyguardDisplay>, CallbackFailure> {
        let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Native Root superclass not assigned"))?
            .children.get(index).cloned().ok_or_else(
                native_throwable_sdk::index_out_of_bounds_failure)?;
        Ok(display.display_content())
    }

    fn default_keyguard_display(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskKeyguardDisplay>>, CallbackFailure> {
        Ok(self.default_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().map(|display| display as Arc<dyn
                crate::native_activity_task_manager::ActivityTaskKeyguardDisplay>))
    }

    fn display_for_activity_start_transition(&self, id: i32)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionDisplay>>, CallbackFailure> {
        Ok(self.launch_display_content(id)?.map(|display|
            display as Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionDisplay>))
    }

    fn add_starting_windows_for_keyguard(&self) -> Result<(), CallbackFailure> {
        let mut added_tasks: Vec<Option<Arc<crate::window_manager::task::Task>>> = Vec::new();
        for child in self.display_children_for_rotation().map_err(root_task_boundary)?.into_iter().rev() {
            let display = child.display_content();
            for root_task in display.root_tasks_top_down()? {
                for activity in root_task.activities_top_to_bottom().map_err(root_task_boundary)? {
                    let task = activity.task_for_info().map_err(root_task_boundary)?;
                    if !activity.is_visible_requested() || activity.has_starting_data_for_launch() {
                        continue;
                    }
                    let already_added = added_tasks.iter().any(|added| match (added, &task) {
                        (Some(added), Some(task)) => Arc::ptr_eq(added, task),
                        (None, None) => true,
                        _ => false,
                    });
                    if !already_added {
                        activity.show_starting_window_for_task_switch(true)?;
                        added_tasks.push(task);
                    }
                }
            }
        }
        Ok(())
    }

    fn start_home_on_default_display_for_keyguard(&self, user: i32, reason: &str)
        -> Result<(), CallbackFailure> {
        let display = self.launch_display_content(0)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for area in display.task_display_areas_top_down() {
            let _ = self.start_home_on_area(user, reason, &area, false, false)?;
        }
        Ok(())
    }

    fn global_configuration(&self) -> Result<Configuration, String> {
        let service = self.service.upgrade().ok_or("WMS released before Root configuration read")?;
        let global_lock = service.global_lock_for_animator().map_err(|error| error.to_string())?;
        global_lock.with_lock(|| {
            self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().map(|base| base.configuration.full())
                .ok_or_else(|| "Root WindowContainer superclass is not assigned".to_owned())
        })
    }

    fn global_configuration_reference_for_tree(&self)->Result<ConfigurationReference,CallbackFailure>{
        let service=self.service.upgrade().ok_or_else(||root_task_boundary("WMS released before Root configuration read"))?;
        let global_lock=service.global_lock_for_animator()?;
        global_lock.with_lock(||{
            let value={let fields=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.as_ref().map(|base|base.configuration.full_reference())};
            value.ok_or_else(||root_task_boundary("Root WindowContainer superclass is not assigned"))
        })
    }
    fn merged_configuration_fields_for_process(&self)->Result<Arc<dyn ConfigurationFieldAccess+Send+Sync>,CallbackFailure>{
        // WPC's original parent is this same Root. Its superclass merged pass
        // reads Root.mMergedOverrideConfiguration, not process-global Full.
        let identity=self.self_identity.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let root=identity.upgrade().ok_or_else(||root_task_boundary("Root identity released during process configuration"))?;
        Ok(Arc::new(configuration_container::ConfigurationTreeSource::new(root,ConfigurationContainerMember::Merged)))
    }
    fn on_configuration_changed(&self, config:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        let service=self.service.upgrade().ok_or_else(||root_task_boundary("WMS released before Root configuration change"))?;
        let global_lock=service.global_lock_for_animator()?;
        global_lock.with_lock(||{
            begin_parent_configuration(self,config)?;
            apply_merged_parent(self,None)?;
            let count=self.display_child_count_for_placement()?;
            for index in (0..count).rev(){self.display_child_for_surface_recovery(index)?.on_merged_configuration_for_parent()?;}
            dispatch_configuration_listeners(self)?;
            let full=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Full);
            let count=self.display_child_count_for_placement()?;
            for index in (0..count).rev(){self.display_child_for_surface_recovery(index)?.dispatch_root_configuration(&full)?;}
            service.schedule_animation_locked()?;Ok(())
        })
    }

    fn set_window_manager(&self, _window_manager: Arc<dyn ActivityTaskWindowManager>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let service = self.service.upgrade().ok_or("WMS released before Root.setWindowManager")?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root.mAtmService is not assigned")?
            .upgrade().ok_or("ATMS released before Root.setWindowManager")?;
        let manager = atm.context().display_manager().map_err(|error| error.to_string())?;
        *self.display_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(manager.clone());
        let root = self.self_identity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or("Root identity released before display listener registration")?;
        let listener: Arc<dyn DisplayListener> = root.clone();
        manager.register_display_listener(Arc::clone(&listener), &atm.ui_handler())
            .map_err(|error| error.to_string())?;
        *self.display_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            DisplayManagerInternal::get().map(Arc::new);
        let displays = manager.get_displays().map_err(|error| error.to_string())?;
        for display in &displays {
            if display.id() != 0 {
                return Err("Root secondary-display construction/attach is unfinished".into());
            }
            let content = DisplayContent::construct_for_root_attachment(
                &service, &root, &atm, display)?;
            self.add_display_content(&root, &content)?;
            if content.display_id_for_root() == 0 {
                *self.default_display.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(content);
            }
        }
        let display = self.default_display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("Root.setWindowManager found no default display")?;
        let tda = display.default_task_display_area()?;
        let _ = tda.get_or_create_root_home_task(&service, &atm)?;
        Ok(())
    }
}

impl RootWindowContainer {
    pub(in crate::window_manager) fn handle_not_obscured_locked(&self, window: &crate::window_manager::window_state::WindowState,
        obscured: bool, syswin: bool) -> Result<bool, CallbackFailure> {
        let on_screen = window.is_on_screen()?;
        let can_be_seen = window.is_displayed()?;
        if window.has_surface() && on_screen {
            let timeout = window.attributes.user_activity_timeout.load(Ordering::Relaxed);
            if !syswin && timeout >= 0 {
                let mut state = self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.user_activity_timeout < 0 { state.user_activity_timeout = timeout; }
            }
        }
        let mut has_content = false;
        if window.has_surface() && can_be_seen {
            let brightness = *window.attributes.screen_brightness.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !syswin && brightness >= 0.0 {
                let mut state = self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.screen_brightness_override.is_nan() { state.screen_brightness_override = brightness; }
            }
            let kind = window.window_type();
            let display = window.display()?;
            if display.as_ref().map_or(false, |display| display.display_id_for_root() == 0) {
                if window.is_dream_window()?
                    || window.service_for_surface()?.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_showing() {
                    self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .obscure_application_content_on_secondary_displays = true;
                }
                has_content = true;
            } else if let Some(display) = display {
                let obscure = self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .obscure_application_content_on_secondary_displays;
                if !obscure || display.display_info_for_policy().map_err(root_task_boundary)?.flags & 0x200 != 0
                    || obscured && kind == 2009 { has_content = true; }
            }
            if window.attributes.private_flags.load(Ordering::Relaxed) & 0x0001_0000 != 0 {
                self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .sustained_performance_mode_current = true;
            }
        }
        Ok(has_content)
    }
    pub(in crate::window_manager) fn reclaim_some_surface_memory(&self,
        animator: &Arc<crate::window_manager::window_state_animator::WindowStateAnimator>,
        operation: &str, secure: bool) -> Result<bool, CallbackFailure> {
        use native_framework::native_event_log_client::{write_event_array, EventItem};
        let controller = animator.surface_controller();
        let description = animator.window_for_surface()?.description_utf16();
        let _ = write_event_array(31_000, Some(&[
            EventItem::StringUtf16(&description),
            EventItem::Int32(animator.session_for_surface().pid), EventItem::String(operation)]));
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
            "WindowManager", "Out of memory for surface!  Looking for leaks...");
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.len();
        let mut leaked = false;
        for index in 0..count {
            let display = self.display_child_for_surface_recovery(index)?;
            // Java's |= always evaluates this display, even after an earlier leak.
            leaked |= display.destroy_leaked_surfaces()?;
        }
        let mut killed = false;
        if !leaked {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "WindowManager", "No leaked surfaces; killing applications!");
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // SparseIntArray accumulates over displays and returns sorted signed keys.
            let mut candidates = std::collections::BTreeSet::new();
            for index in 0..count {
                self.display_child_for_surface_recovery(index)?
                    .for_all_windows_bottom_to_top_callback(&mut |entry| {
                        let window = entry.retained_window_reference();
                        if service.is_force_removed_for_surface(&window) { return Ok(false); }
                        let animator = window.window_animator()?;
                        if animator.surface_controller().is_some() {
                            candidates.insert(animator.session_for_surface().pid);
                        }
                        Ok(false)
                    })?;
                if !candidates.is_empty() {
                    let pids: Vec<i32> = candidates.iter().copied().collect();
                    match service.activity_manager_kill_pids_for_surface(&pids, "Free memory", secure) {
                        Ok(true) => killed = true,
                        Ok(false) => (),
                        Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => (),
                        Err(failure) => return Err(failure),
                    }
                }
            }
        }
        if leaked || killed {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "WindowManager", "Looks like we have reclaimed some memory, clearing surface for retry.");
            if controller.is_some() {
                let mut transaction = native_framework::native_surface_control_client::Transaction::new();
                animator.destroy_surface(&mut transaction)?;
                transaction.apply();
                let window = animator.window_for_surface()?;
                if let Some(activity) = window.token.as_activity_record() {
                    activity.remove_starting_window_after_drawn()?;
                }
            }
            let client = native_framework::native_window_session_client::WindowClient::from_binder(
                animator.window_for_surface()?.client.clone())
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            match client.dispatch_get_new_surface_status() {
                Ok(()) => (),
                Err(failure) if native_framework::native_binder_death::is_remote_aidl_exception_status(&failure) => (),
                Err(failure) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(failure)),
            }
        }
        Ok(leaked || killed)
    }
    /// Original WMS touch-mode loop captures count, then reads each SAME live
    /// forward child separately. No snapshot list substitutes for mChildren.
    pub(in crate::window_manager) fn display_count_for_touch_mode(&self) -> Result<usize, CallbackFailure> {
        self.display_child_count_for_placement()
    }
    pub(in crate::window_manager) fn display_for_touch_mode(&self, index: usize) -> Result<Arc<DisplayContent>, CallbackFailure> {
        Ok(self.display_child_for_surface_recovery(index)?.display_content())
    }
    fn display_child_for_surface_recovery(&self, index: usize)
        -> Result<Arc<dyn RootDisplayChild>, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .children.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
    pub(in crate::window_manager) fn update_overlay_insets_state(&self, _original: &crate::window_manager::window_state::WindowState)
        -> Result<(), CallbackFailure> {
        // This is the actual base RootWindowContainer, whose inherited mParent
        // is null. It has no Task/overlay override; no child traversal occurs.
        Ok(())
    }
    pub(in crate::window_manager) fn is_display_on_top_for_ordering(&self, display: &Arc<DisplayContent>)
        -> Result<bool, CallbackFailure> {
        let identity: Arc<dyn RootDisplayChild> = display.clone();
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.last().map_or(false, |top| std::ptr::eq(
                Arc::as_ptr(top) as *const (), Arc::as_ptr(&identity) as *const ())))
    }

    pub(in crate::window_manager) fn position_display_for_launch(&self, display: &Arc<DisplayContent>, position: i32)
        -> Result<(), CallbackFailure> {
        let identity: Arc<dyn RootDisplayChild> = display.clone();
        let changed = {
            let mut state = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_mut().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?;
            let previous = state.children.iter().position(|value| std::ptr::eq(
                Arc::as_ptr(value) as *const (), Arc::as_ptr(&identity) as *const ()))
                .ok_or_else(|| root_task_boundary("DisplayContent has a different Root parent"))?;
            let destination = if position >= state.children.len() as i32 - 1 { state.children.len() - 1 }
                else { position.max(0) as usize };
            if previous == destination { false }
            else { let child = state.children.remove(previous); state.children.insert(destination, child); true }
        };
        if changed {
            // Original onChildPositionChanged first updates focused Window/Input state.
            // That nonempty display-order branch is not completed by a task-ID update.
            return Err(root_task_boundary("WMS.updateFocusedWindowLocked for changed display order is not paired"));
        }
        Ok(())
    }

    pub(in crate::window_manager) fn invalidate_task_layers_for_launch(&self) -> Result<(), CallbackFailure> {
        if self.task_layers_changed.swap(true, Ordering::Relaxed) { return Ok(()); }
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        let root = self.self_identity.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| root_task_boundary("Root identity released"))?;
        let handler = atm.activity_idle_launch_handler();
        let typed = handler.typed(Arc::new(RankTaskLayersDispatcher));
        match typed.send(root, MessageOptions { callback_token: Some(self.rank_task_layers_callback),
            ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn rank_task_layers_for_launch(&self) -> Result<(), CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        if self.task_layers_changed.swap(false, Ordering::Relaxed) {
            atm.activity_idle_launch_handler().remove_callbacks(self.rank_task_layers_callback, None);
        }
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?.children.clone();
        let mut rank = 0;
        for display in displays.iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(|| root_task_boundary("Attached DisplayContent is missing"))?;
            for task in content.leaf_tasks_top_down().map_err(root_task_boundary)? {
                    let top = task.top_running_activity_for_launch(false)?;
                    let new_rank = if top.as_ref().map_or(false, |activity| activity.is_visible_requested()) {
                        rank += 1; rank
                    } else { -1 };
                    if task.replace_layer_rank(new_rank) != new_rank {
                        for activity in task.activities_for_layer_rank()? {
                            use crate::native_activity_task_manager::ActivityIdleRecord;
                            if let Some(process) = activity.window_process() {
                                atm.note_process_activity_state_changed_for_rank(process)?;
                            }
                        }
                    }
            }
        }
        atm.finish_process_activity_state_batch_for_rank()
    }
    /// Original getDisplayContentOrCreate distinguishes an absent manager/display
    /// from a registered display that still needs its real DisplayContent constructor.
    fn display_content_or_create_for_launch(&self, display_id: i32)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        if let Some(content) = self.display_content_for_base_size(display_id)
            .map_err(root_task_boundary)? { return Ok(Some(content)); }
        let manager = self.display_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(manager) = manager else { return Ok(None); };
        let Some(_display) = manager.get_display(display_id).map_err(CallbackFailure::new)?
            else { return Ok(None); };
        Err(root_task_boundary("Registered display construction/attachment is not paired on this launch path"))
    }

    /// Root.findActivity's actual reverse-z getActivity predicate. It evaluates
    /// canBeTopRunning before the user/component/filter comparison, including the
    /// original User LocalService call; no task-ID or package-cache substitute.
    fn find_activity_for_launch(&self, intent: &native_framework::native_intent::Intent,
        info: &native_package_manager_internal_client::ResolvedActivity,
        compare_filters: bool) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let component = info.activity_target_activity.as_ref().map(|target|
            native_framework::native_intent::ComponentName::new(info.package_name.clone(), target.clone()))
            .or_else(|| intent.component.clone());
        let user = info.uid.div_euclid(100_000);
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.clone();
        for display in displays.into_iter().rev() {
            let content = self.display_content_for_base_size(display.display_id())
                .map_err(root_task_boundary)?.ok_or_else(|| root_task_boundary("Attached display missing"))?;
            for area in content.task_display_areas_top_down() {
                for task in area.leaf_tasks_top_down().map_err(root_task_boundary)? {
                    for record in task.activity_children_snapshot().map_err(root_task_boundary)?
                        .into_iter().rev() {
                        if !record.can_be_top_running()? || record.user_id_for_task() != user { continue; }
                        let matched = if compare_filters {
                            record.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                                .value.filter_equals(intent)
                        } else { Some(record.activity_component_for_input_sink()?) == component };
                        if matched { return Ok(Some(record)); }
                    }
                }
            }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn launch_display_content(&self, display_id: i32)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.display_content_for_base_size(display_id).map_err(root_task_boundary)
    }

    /// Original getDisplayContent searches the same reverse live children,
    /// without creation, under WMS.mGlobalLock for Insets registration.
    pub(in crate::window_manager) fn display_content_for_window(&self, display_id: i32)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.len();
        for index in (0..count).rev() {
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .children.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if child.display_id() == display_id { return Ok(Some(child.display_content())); }
        }
        Ok(None)
    }

    /// Original getWindowToken uses the live reverse-z display list and each
    /// DisplayContent's own token map. A token on another display takes precedence
    /// over the caller's preferred display, even when its current display is null.
    pub(in crate::window_manager) fn window_token_for_add(&self, token: &SpIBinder)
        -> Result<Option<Arc<dyn crate::window_manager::display_area::DisplayAreaObject>>, CallbackFailure> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.len();
        for index in (0..count).rev() {
            let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .children.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if let Some(window_token) = display.display_content().window_token_for_add(Some(token))? {
                return Ok(Some(window_token));
            }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn window_token_display(&self, token: &Arc<crate::window_manager::window_token::WindowToken>)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        let binder = token.binder()?;
        let candidate: Arc<dyn crate::window_manager::display_area::DisplayAreaObject> = token.clone();
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.len();
        for index in (0..count).rev() {
            let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?.display_content();
            if display.window_token_for_add(Some(&binder))?.as_ref()
                .map_or(false, |value| crate::window_manager::display_area::same_container(value, &candidate)) {
                return Ok(Some(display));
            }
        }
        Ok(None)
    }

    /// getDisplayContentOrCreate's addWindow consumer, on the same typed live
    /// DisplayContent children. The constructor's missing registered-display
    /// suffix remains explicit; an existing child is never re-created or looked
    /// up through the task/activity hierarchy.
    pub(in crate::window_manager) fn display_content_or_create_for_window(&self, display_id: i32)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.len();
        for index in (0..count).rev() {
            let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .children.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if display.display_id() == display_id { return Ok(Some(display.display_content())); }
        }
        let manager = self.display_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(manager) = manager else { return Ok(None); };
        let display = manager.get_display(display_id).map_err(|error| {
            use native_framework::native_display_manager_client::GetDisplayError;
            use native_framework::native_display_client::QueryError;
            match error {
                GetDisplayError::Query(QueryError::Framework(status)) =>
                    native_framework::native_binder_death::failure::status_to_callback_failure(status),
                GetDisplayError::Query(QueryError::DeadSystem(status)
                    | QueryError::RemoteFromSystemServer(status)) =>
                    native_framework::native_binder_death::failure::rethrow_callback_failure_from_system_server(
                        native_framework::native_binder_death::failure::status_to_callback_failure(status)),
                // These existing resource/context projections have no paired
                // Throwable lease. Keep the producer's failure opaque rather
                // than fabricating a denied or absent Display.
                GetDisplayError::Context(error) | GetDisplayError::Resources(error) =>
                    root_task_boundary(error),
            }
        })?;
        if display.is_none() { return Ok(None); }
        Err(root_task_boundary("Registered display construction/attachment is not paired on this addWindow path"))
    }

    pub(in crate::window_manager) fn has_visible_window_above_but_does_not_own_shade(&self, uid: i32)
        -> Result<bool, CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.clone();
        let mut visible_window_found = false;
        let mut callback = |window: &dyn RootWindowState| {
            if window.owning_uid() == uid && window.is_visible() {
                visible_window_found = true;
            }
            Ok(window.window_type() == 2040 && visible_window_found
                && window.owning_uid() != uid) // TYPE_NOTIFICATION_SHADE
        };
        for display in displays.into_iter().rev() {
            if display.for_all_windows_top_to_bottom(&mut callback)? { return Ok(true); }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn default_launch_area(&self) -> Result<Arc<TaskDisplayArea>, CallbackFailure> {
        self.default_display_content().map_err(root_task_boundary)?
            .default_task_display_area().map_err(root_task_boundary)
    }

    pub(in crate::window_manager) fn refresh_secure_surface_state(&self) -> Result<(), CallbackFailure> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.len();
        for index in (0..count).rev() {
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .children.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.for_all_windows_top_to_bottom(&mut |window| {
                window.refresh_secure_surface_for_policy()?;
                Ok(false)
            })?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn global_configuration_for_launch(&self) -> Result<Configuration, CallbackFailure> {
        self.global_configuration().map_err(root_task_boundary)
    }

    pub(in crate::window_manager) fn can_start_home_on_launch_area(&self,
        info: &native_package_manager_internal_client::ResolvedActivity, area: &TaskDisplayArea)
        -> Result<bool, CallbackFailure> {
        self.can_start_home_on_launch_area_with_instrumentation(info, area, false)
    }

    fn can_start_home_on_launch_area_with_instrumentation(&self,
        info: &native_package_manager_internal_client::ResolvedActivity, area: &TaskDisplayArea,
        allow_instrumenting: bool) -> Result<bool, CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root ATMS owner released"))?;
        if !atm.can_start_primary_home_with_instrumentation(info, allow_instrumenting)? { return Ok(false); }
        let display_id = area.display_id_for_options()?;
        if display_id == 0 || display_id == atm.vr_2d_display_id() { return Ok(true); }
        Err(root_task_boundary("Secondary Home primary-display/decoration policy is not paired"))
    }

    pub(in crate::window_manager) fn fallback_launch_area(&self, activity: &ActivityRecord,
        request: Option<crate::native_activity_task_manager::launch_params::LaunchRequest>)
        -> Result<Arc<TaskDisplayArea>, CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root ATMS owner released"))?;
        let (pid, uid) = activity.launched_from_pid_uid_for_launch()?;
        if let Some(process) = atm.process_controller_for_launch_pid_uid(pid, uid)? {
            if let Some(area) = Self::top_activity_display_area(&process)? { return Ok(area); }
        }
        let info = activity.info_value();
        if let Some(process) = atm.process_controller_for_launch_name(
            &activity.process_name_for_launch()?, info.uid)? {
            if let Some(area) = Self::top_activity_display_area(&process)? { return Ok(area); }
        }
        if let Some(request) = request {
            if let Some(process) = atm.process_controller_for_launch_pid_uid(
                request.real_calling_pid, request.real_calling_uid)? {
                if let Some(area) = Self::top_activity_display_area(&process)? { return Ok(area); }
            }
        }
        self.default_launch_area()
    }

    /// Original WPC.getTopActivityDisplayArea. When every activity of the process is in the
    /// same display area (or none is), the WindowContainer.compareTo selection cannot change
    /// the result. Areas that differ need that hierarchy comparison, which is not ported.
    fn top_activity_display_area(
        process: &crate::native_activity_task_manager::ActivityTaskWindowProcessController)
        -> Result<Option<Arc<TaskDisplayArea>>, CallbackFailure> {
        let mut areas = Vec::new();
        for record in process.activities_snapshot() {
            let record = record.as_any().downcast_ref::<ActivityRecord>().ok_or_else(||
                root_task_boundary("WPC activity is not a WM ActivityRecord"))?;
            let task = record.task_for_info().map_err(root_task_boundary)?;
            areas.push(match task { Some(task) => task.display_area_for_launch()?, None => None });
        }
        let Some(top) = areas.last() else { return Ok(None); };
        let same = |area: &Option<Arc<TaskDisplayArea>>| match (area, top) {
            (Some(area), Some(top)) => Arc::ptr_eq(area, top),
            (None, None) => true,
            _ => false,
        };
        if !areas.iter().all(same) {
            return Err(root_task_boundary(
                "WPC.getTopActivityDisplayArea across display areas needs WindowContainer.compareTo"));
        }
        Ok(top.clone())
    }

    /// STEP 3 consults the live definitions on each TDA of the suggested display. The
    /// Home option token normally short-circuits this original organizer selection.
    pub(in crate::window_manager) fn launch_root_display_area(&self, suggested: &TaskDisplayArea,
        mode: i32, activity_type: i32) -> Result<Option<Arc<TaskDisplayArea>>, CallbackFailure> {
        for area in suggested.display_for_launch()?.task_display_areas_top_down() {
            if area.launch_root_for_params(mode, activity_type).is_some() { return Ok(Some(area)); }
        }
        Ok(None)
    }

    /// Root.findTask searches the preferred actual TDA first, then all other TDAs
    /// for an ideal match. Only the preferred area's affinity candidate is returned.
    pub(in crate::window_manager) fn find_task(&self, start: &Arc<ActivityRecord>,
        preferred: Option<&Arc<TaskDisplayArea>>)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let mut result = FindTaskResult { start: Arc::clone(start), ideal: None, candidate: None };
        let mut preferred_candidate = None;
        if let Some(preferred) = preferred {
            result.process(preferred)?;
            if result.ideal.is_some() { return Ok(result.ideal); }
            preferred_candidate = result.candidate.clone();
        }
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.clone();
        for display in displays.iter().rev() {
            let content = self.display_content_for_base_size(display.display_id())
                .map_err(root_task_boundary)?.ok_or_else(||
                    root_task_boundary("Attached Root DisplayContent not found"))?;
            for area in content.task_display_areas_top_down() {
                if preferred.map_or(false, |preferred| Arc::ptr_eq(preferred, &area)) { continue; }
                result.process(&area)?;
                if result.ideal.is_some() { return Ok(result.ideal); }
            }
        }
        Ok(preferred_candidate)
    }

    /// Original WindowContainer/Task forAllTasks: reverse initial counts with live
    /// child reads, postorder callback, and no storage guard across the callback.
    fn for_all_tasks(&self,
        callback: &mut dyn FnMut(Arc<crate::window_manager::task::Task>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        fn visit(child: Arc<dyn crate::window_manager::display_area::DisplayAreaObject>,
            callback: &mut dyn FnMut(Arc<crate::window_manager::task::Task>)
                -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
            // WindowContainer's original reverse initial count/live getChildAt reads.
            // No container storage guard spans a Task update or organizer callback.
            let count = child.animation_children()?.len();
            for at in (0..count).rev() {
                let next = child.animation_children()?.get(at).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                visit(next, callback)?;
            }
            if let Some(task) = child.as_task() { callback(task)?; }
            Ok(())
        }
        let count = self.display_child_count_for_placement()?;
        for at in (0..count).rev() {
            let display = self.display_child_for_surface_recovery(at)?.display_content();
            let count = display.policy_area_child_snapshot().len();
            for child_at in (0..count).rev() {
                let child = display.policy_area_child_snapshot().get(child_at).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                visit(child, callback)?;
            }
        }
        Ok(())
    }

    /// Root.getTopDisplayFocusedRootTask queries each actual DisplayContent in focus order.
    /// No display ID is used to recover a second Task/TDA allocation.
    pub(in crate::window_manager) fn top_focused_root_task_for_launch(&self)
        -> Result<Option<Arc<crate::window_manager::task::Task>>, CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::NotFound, "Root WindowContainer superclass not assigned")))?
            .children.clone();
        for display in displays.into_iter().rev() {
            if let Some(task) = display.focused_root_task_for_launch()? { return Ok(Some(task)); }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn top_resumed_activity_for_launch(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let Some(focused) = self.top_focused_root_task_for_launch()? else { return Ok(None); };
        if let Some(resumed) = focused.top_resumed_activity()? {
            if resumed.process_for_launch_power().is_some() { return Ok(Some(resumed)); }
        }
        for display in self.display_children_for_rotation().map_err(root_task_boundary)?.into_iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for area in content.task_display_areas_top_down() {
                let Some(focused) = area.focused_root_task()? else { continue; };
                if let Some(resumed) = focused.top_resumed_activity()? {
                    if resumed.process_for_launch_power().is_some() { return Ok(Some(resumed)); }
                }
                if let Some(pausing) = focused.top_pausing_activity()? {
                    if pausing.process_for_launch_power().is_some() { return Ok(Some(pausing)); }
                }
                if let Some(top) = focused.top_running_activity_for_launch(true)? { return Ok(Some(top)); }
            }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn all_paused_activities_complete_for_resume(&self) -> Result<bool, CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.clone();
        for display in displays.into_iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for task in content.leaf_tasks_top_down().map_err(root_task_boundary)? {
                if let Some(pausing) = task.top_pausing_activity()? {
                    if !pausing.is_paused_stopped_stopping_or_finishing() { return Ok(false); }
                }
            }
        }
        Ok(true)
    }

    pub(in crate::window_manager) fn top_running_activity_for_resume(&self)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?
            .children.clone();
        for display in displays.into_iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for area in content.task_display_areas_top_down() {
                if let Some(activity) = area.top_running_activity_for_resume()? { return Ok(Some(activity)); }
            }
        }
        Ok(None)
    }

    fn start_home_on_area(&self, user_id: i32, reason: &str, area: &Arc<TaskDisplayArea>,
        allow_instrumenting: bool, from_home_key: bool)
        -> Result<bool, CallbackFailure> {
        let default_area = self.default_display_content().map_err(root_task_boundary)?
            .default_task_display_area().map_err(root_task_boundary)?;
        if !Arc::ptr_eq(area, &default_area) {
            return Err(root_task_boundary("Secondary home selection is not paired"));
        }
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        let (mut intent, selected) = atm.resolve_primary_home_for_user(user_id)?;
        let Some(activity) = selected else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "WindowManager",
                &format!("No home screen found for {intent} and user {user_id}"), None);
            return Ok(false);
        };
        if !self.can_start_home_on_launch_area_with_instrumentation(&activity, area,
            allow_instrumenting)? { return Ok(false); }
        // Diagnostic scope still defers the Resolver handoff after FallbackHome's
        // real finish. The admitted Launcher follows the original Home start below.
        // PM resolution and the original launch eligibility above are left intact.
        let deferred_resolver_home = (activity.package_name == "android"
            || activity.package_name == "com.android.intentresolver")
            && activity.class_name == "com.android.internal.app.ResolverActivity";
        if deferred_resolver_home {
            if let Some(previous) = atm.last_resumed_for_core_home_handoff(user_id)? {
                // This is the existing pure projection of the SAME WMS ActivityRecord;
                // no TypeId-based inheritance or APP layout is interpreted here.
                let previous = Arc::downcast::<ActivityRecord>(previous.into_wms_activity_record())
                    .map_err(|_| root_task_boundary("Last-resumed WMS ActivityRecord projection changed class"))?;
                let source = previous.info_value();
                if previous.user_id_for_task() == 0 && source.package_name == "com.android.settings"
                    && source.class_name == "com.android.settings.FallbackHome" && previous.is_finishing() {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                        &format!("Core-recovery diagnostic defers advanced HOME {}/{} for user 0 after FallbackHome finish; normal HOME handoff is unfinished",
                            activity.package_name, activity.class_name));
                    // Real false means no Home was started. Never report START_SUCCESS,
                    // retain FallbackHome or alter its original finish/release sequence.
                    return Ok(false);
                }
            }
        }
        let display_id = area.display_id_for_options()?;
        intent.component = Some(native_framework::native_intent::ComponentName::new(
            activity.package_name.clone(), activity.class_name.clone()));
        intent.add_flags(0x1000_0000);
        let wm = self.window_manager_service().ok_or_else(|| root_task_boundary("Root WMS released"))?;
        if from_home_key {
            intent.extra_from_home_key = Some(true);
            wm.cancel_recents_animation_for_home_start()?;
        }
        intent.extra_start_reason = Some(reason.to_owned());
        let launch_reason = format!("{reason}:{user_id}:{}:{display_id}", activity.uid.div_euclid(100_000));
        let (options, root_home) = atm.prepare_home_start(&activity.class_name, display_id,
            &area.token_binder(), || area.get_or_create_root_home_task(&wm, &atm))?;
        atm.start_home_activity(intent, activity, launch_reason, options)?;
        if root_home.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .as_task().ok_or_else(|| root_task_boundary("Home root Task class mismatch"))?
            .is_in_resume_top_activity() { atm.schedule_resume_top_activities()?; }
        Ok(true)
    }

    pub(in crate::window_manager) fn resume_home_activity(&self, previous: Option<&Arc<ActivityRecord>>, reason: &str,
        area: &Arc<TaskDisplayArea>) -> Result<bool, CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        let (booting, booted) = atm.boot_flags_for_activity_resume()?;
        if !booting && !booted { return Ok(false); }
        let home = area.home_activity()?;
        let my_reason = format!("{reason} resumeHomeActivity");
        if let Some(home) = home.filter(|home| !home.is_finishing()) {
            home.move_focusable_activity_to_top(&my_reason)?;
            let root = home.task_for_info().map_err(root_task_boundary)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .root_task_for_launch_ticks().map_err(root_task_boundary)?;
            return self.resume_focused_tasks_for_launch(Some(&root), previous, None, false);
        }
        let user = self.window_manager_service().ok_or_else(|| root_task_boundary("WMS released"))?
            .user_assigned_to_display_for_home(area.display_id_for_options()?)?;
        self.start_home_on_area(user, &my_reason, area, false, false)
    }

    pub(in crate::window_manager) fn next_focusable_root_task(&self, current: &Arc<crate::window_manager::task::Task>,
        ignore_current: bool) -> Result<Option<Arc<crate::window_manager::task::Task>>, CallbackFailure> {
        let area = match current.display_area_for_launch()? {
            Some(area) => area,
            None => self.launch_display_content(current.previous_display_id_for_focus()?)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .default_task_display_area().map_err(root_task_boundary)?,
        };
        if let Some(task) = area.next_focusable_root_task(current, ignore_current)? { return Ok(Some(task)); }
        let preferred_display = area.display_for_launch()?;
        if preferred_display.supports_system_decorations().map_err(root_task_boundary)? { return Ok(None); }
        for display in self.display_children_for_rotation().map_err(root_task_boundary)?.into_iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if Arc::ptr_eq(&content, &preferred_display) { continue; }
            if let Some(task) = content.default_task_display_area().map_err(root_task_boundary)?
                .next_focusable_root_task(current, ignore_current)? { return Ok(Some(task)); }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn resume_focused_tasks_for_launch(&self, target_root: Option<&Arc<crate::window_manager::task::Task>>,
        previous: Option<&Arc<ActivityRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        defer_pause: bool) -> Result<bool, CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| root_task_boundary("Root ATMS released"))?;
        if !atm.ready_to_resume_for_launch() { return Ok(false); }
        let mut result = false;
        if let Some(target_root) = target_root {
            if target_root.is_top_root_task_in_area_for_launch()?
                || self.top_focused_root_task_for_launch()?.as_ref()
                    .map_or(false, |focused| Arc::ptr_eq(focused, target_root)) {
                result = target_root.resume_top_activity_unchecked(previous, options, defer_pause)?;
            }
        }
        let displays = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| root_task_boundary("Root WindowContainer not assigned"))?.children.clone();
        for display in displays.into_iter().rev() {
            let content = self.launch_display_content(display.display_id())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let current_result = result;
            let mut resumed_on_display = false;
            for task in content.root_tasks_top_down()? {
                // The original top-running query is evaluated before the focus/visibility test.
                let top = task.top_running_activity_for_launch(false)?;
                if !task.is_focusable_and_visible_for_launch()? || top.is_none() { continue; }
                if target_root.map_or(false, |target| Arc::ptr_eq(target, &task)) {
                    resumed_on_display |= current_result;
                    continue;
                }
                let top = top.expect("top-running was tested above");
                let area = task.display_area_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if top.is_resumed_for_info() && area.top_running_activity_for_resume()?.as_ref()
                    .map_or(false, |area_top| Arc::ptr_eq(area_top, &top)) {
                    content.execute_app_transition()?;
                    // Basic Home options have no animation listener to abort.
                } else { resumed_on_display |= top.make_active_if_needed_for_resume(previous)?; }
            }
            result |= resumed_on_display;
            if !resumed_on_display {
                if let Some(focused) = content.focused_root_task()? {
                    result |= focused.resume_top_activity_unchecked(previous, options, false)?;
                } else if target_root.is_none() {
                    let area = content.default_task_display_area().map_err(root_task_boundary)?;
                    result |= self.resume_home_activity(None, "no-focusable-task", &area)?;
                }
            }
        }
        Ok(result)
    }

    pub(in crate::window_manager) fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        // The Root has no WindowContainer parent.
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|base| base.is_focusable)
            .ok_or_else(|| root_task_boundary("Root WindowContainer superclass is not assigned"))
    }

    /// Root is the last original WindowContainer parent; update its own stored visibility
    /// after child reads, without carrying the Root storage lock into DisplayContent.
    pub(in crate::window_manager) fn on_display_visible_requested_changed(&self, child: &dyn RootDisplayChild)
        -> Result<(), String> {
        let (old, children) = {
            let guard = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = guard.as_ref().ok_or("Root WindowContainer not assigned")?;
            (state.visible_requested, state.children.clone())
        };
        let requested = child.visible_requested()?;
        let mut next = old;
        if requested && !old { next = true; }
        else if !requested && old {
            next = false;
            for entry in children.iter().rev() {
                if !std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), (child as *const dyn RootDisplayChild).cast::<()>()) && entry.visible_requested()? {
                    next = true;
                    break;
                }
            }
        }
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or("Root WindowContainer not assigned")?.visible_requested = next;
        Ok(())
    }

    /// WMS.performEnableScreen visits attached DisplayContent children top-to-bottom and waits
    /// on each one's live WindowState/drawn predicate before stopping boot animation.
    pub(in crate::window_manager) fn should_wait_for_system_decor_windows_on_boot(&self)
        -> Result<bool, CallbackFailure> {
        let count = self.display_child_count_for_placement()?;
        for index in (0..count).rev() {
            if self.display_child_for_surface_recovery(index)?.display_content()
                .should_wait_for_system_decor_windows_on_boot()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn set_orientation_change_complete_for_animator(&self) {
        self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .orientation_change_complete = true;
    }
    pub(in crate::window_manager) fn orientation_change_complete_for_animator(&self) -> bool {
        self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .orientation_change_complete
    }
    pub(in crate::window_manager) fn mark_orientation_change_incomplete_for_window(&self) {
        self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .orientation_change_complete = false;
    }
    pub(in crate::window_manager) fn wallpaper_action_pending_for_window(&self) -> bool {
        self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wallpaper_action_pending
    }

    pub(in crate::window_manager) fn pending_layout_changes_for_animator(&self) -> Result<(bool, bool), String> {
        let children = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.clone();
        let mut has_changes = false;
        let mut wallpaper_pending = false;
        for display in &children {
            let pending = display.pending_layout_changes_for_animator();
            if (pending & 4) != 0 { wallpaper_pending = true; }
            if pending != 0 { has_changes = true; }
        }
        Ok((has_changes, wallpaper_pending))
    }

    pub(in crate::window_manager) fn copy_anim_to_layout_params(&self, bulk: i32,
        freeze_source: Option<Arc<dyn Any + Send + Sync>>,
        windows_freezing_screen: i32) -> bool {
        let mut placement = self.placement.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut do_request = false;
        if (bulk & 1) != 0 {
            placement.update_rotation = true;
            do_request = true;
        }
        let old_source = if placement.orientation_change_complete {
            if windows_freezing_screen != 0 { do_request = true; }
            Some(std::mem::replace(&mut placement.last_window_freeze_source, freeze_source))
        } else { None };
        if (bulk & 2) != 0 { placement.wallpaper_action_pending = true; }
        drop(placement);
        drop(old_source);
        do_request
    }

    pub(in crate::window_manager) fn animate_initial_empty_tree(&self) -> Result<(), PlacementError> {
        // Original WindowAnimator.animate: remove all deferred displays, tasks and activities
        // first (Root's WindowContainer loop over its displays, last to first).
        let display_at = |index: usize| -> Result<(Option<Arc<dyn RootDisplayChild>>, usize), PlacementError> {
            let base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let children = &base.as_ref().ok_or("Root WindowContainer superclass is not assigned")?.children;
            Ok((children.get(index).cloned(), children.len()))
        };
        let mut index = display_at(usize::MAX)?.1;
        while index > 0 {
            index -= 1;
            let display = display_at(index)?.0
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?.display_content();
            display.handle_complete_deferred_removal()?;
            if display_at(usize::MAX)?.1 == 0 { break; }
        }
        let display = self.default_display_content()?;
        let children = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.clone();
        if children.len() != 1 || children[0].display_id() != display.display_id_for_root() {
            return Err("WindowAnimator multi-display traversal is unfinished".into());
        }
        display.update_windows_for_animator()?;
        // The actual child containers prepare their own animator/surface state. A token or
        // ActivityRecord without WindowStates is not a reason to reject that traversal.
        display.prepare_surfaces_for_initial_placement()?;
        display.check_app_windows_ready_to_show()?;
        Ok(())
    }

    pub(in crate::window_manager) fn ensure_visibility_and_config_after_finish(&self,
        starting: Option<&Arc<ActivityRecord>>, display_id: i32,
        mark_frozen_if_config_changed: bool, defer_resume: bool)
        -> Result<bool, CallbackFailure> {
        self.ensure_activity_visibility_for_finish(false)?;
        if display_id == -1 { return Ok(true); }
        let display = self.display_content_for_base_size(display_id).map_err(root_task_boundary)?;
        let config = display.as_ref().map(|display|
            display.update_orientation_for_launch(starting, true)).transpose()?.flatten();
        if let Some(starting) = starting { starting.report_descendant_orientation_change_if_needed()?; }
        if let Some(starting) = starting {
            if mark_frozen_if_config_changed && config.is_some() { starting.set_frozen_before_destroy(true); }
        }
        display.map_or(Ok(true), |display| display.update_display_override_configuration_for_launch(
            config.as_ref(), starting, defer_resume))
    }

    // The current finish calls are ensureActivitiesVisible(null,0,false). Do not
    // fold their notifyClients flag into ensureVisibilityAndConfig's false path.
    pub(in crate::window_manager) fn ensure_activity_visibility_for_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility(None, 0, false, notify_clients)
    }

    pub(in crate::window_manager) fn ensure_activity_visibility(&self, starting: Option<&Arc<ActivityRecord>>, changes: i32,
        preserve_windows: bool, notify_clients: bool) -> Result<(), CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| root_task_boundary("Root mAtmService is null"))?;
        if atm.activity_visibility_update_deferred() { return Ok(()); }
        let result = (|| -> Result<(), CallbackFailure> {
            // Java's try includes begin: end still runs if its Keyguard callback throws.
            atm.begin_activity_visibility_update()?;
            let count = self.display_children_for_rotation().map_err(root_task_boundary)?.len();
            for index in (0..count).rev() {
                // Each original getChildAt observes the live list after the previous callback.
                let display = self.display_children_for_rotation().map_err(root_task_boundary)?
                    .get(index).cloned().ok_or_else(||
                        root_task_boundary("Root display index changed during visibility traversal"))?;
                display.ensure_activity_visibility(starting, changes, preserve_windows, notify_clients)?;
            }
            Ok(())
        })();
        atm.end_activity_visibility_update()?;
        result
    }

    /// Root.getDisplayContent(id) searches the attached children. AMS currently requests only
    /// DEFAULT_DISPLAY; a missing child leaves its output Point untouched in WMS.
    pub(in crate::window_manager) fn display_content_for_base_size(&self, display_id: i32)
        -> Result<Option<Arc<DisplayContent>>, String> {
        let attached = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.iter().any(|child| child.display_id() == display_id);
        if !attached { return Ok(None); }
        if display_id != 0 {
            return Err("WMS secondary-display getBaseDisplaySize is unfinished".into());
        }
        let content = self.default_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
            .ok_or("Root attached default DisplayContent is not assigned")?;
        if content.display_id_for_root() != display_id {
            return Err("Root default DisplayContent differs from attached child".into());
        }
        Ok(Some(content))
    }

    /// WMS.getDefaultDisplayContentLocked reads the retained default child, not a fresh
    /// DisplayManager projection. Root.setWindowManager assigns this after addChild.
    pub(in crate::window_manager) fn default_display_content(&self) -> Result<Arc<DisplayContent>, String> {
        self.default_display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("Root has no default DisplayContent".into())
    }

    /// ActivityRecord.forTokenLocked for the currently admitted default HOME hierarchy. It
    /// searches the same WindowContainer children that Root.attachApplication visits; there is
    /// no parallel token registry and an absent token has the original nullable result.
    #[allow(dead_code)] // ActivityClientController.activityIdle is paired with APP real Idler.
    pub(in crate::window_manager) fn activity_for_token(&self, token: &SpIBinder)
        -> Result<Option<Arc<ActivityRecord>>, String> {
        let identity = native_framework::native_binder_death::object_identity(token);
        let displays = self.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.clone();
        for display in displays.iter().rev() {
            if display.display_id() != 0 {
                return Err("Root ActivityRecord token lookup on secondary display is unfinished".into());
            }
            let content = self.default_display_content()?;
            let area = content.default_task_display_area()?;
            let tasks = area.child_snapshot();
            for child in tasks.into_iter().rev() {
                let Some(root_task) = child.as_task() else { continue; };
                for leaf in root_task.leaf_task_fragments_top_down()? {
                    for activity in leaf.activity_children_snapshot()?.into_iter().rev() {
                        if native_framework::native_binder_death::object_identity(&activity.token) == identity {
                            return Ok(Some(activity));
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    /// WindowContainer.addChild(POSITION_BOTTOM) inserts before setParent invokes callbacks.
    /// A callback failure deliberately leaves this same partially attached child in mChildren.
    fn add_display_content(&self, root: &Arc<Self>, content: &Arc<DisplayContent>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let child: Arc<dyn RootDisplayChild> = content.clone();
        {
            let mut guard = self.base.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let base = guard.as_mut().ok_or("Root WindowContainer superclass is not assigned")?;
            if base.children.iter().any(|entry| entry.display_id() == child.display_id()) {
                return Err("Root.addChild duplicate DisplayContent".into());
            }
            base.children.insert(0, child);
        }
        content.attach_parent_and_notify(root)
    }

    pub(in crate::window_manager) fn adjust_tree_weight_for_children(&self, delta: i32) -> Result<(), CallbackFailure> {
        let mut base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let base = base.as_mut().ok_or_else(|| root_task_boundary("Root superclass not assigned"))?;
        base.tree_weight = base.tree_weight.wrapping_add(delta);
        Ok(())
    }
    pub(in crate::window_manager) fn display_index_for_container_order(&self, identity: *const ())
        -> Result<i32, CallbackFailure> {
        let base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let children = &base.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children;
        Ok(children.iter().position(|child| Arc::as_ptr(child).cast::<()>() == identity)
            .map_or(-1, |index| index as i32))
    }

    /// DisplayContent.configureDisplayPolicy rebuilds this cache from the attached children
    /// even while WMS.mDisplayReady is still false. The current child is already inserted.
    pub(in crate::window_manager) fn update_display_ime_policy_cache(&self) -> Result<(), String> {
        let children = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.clone();
        let mut cache = BTreeMap::new();
        for child in children.iter().rev() {
            cache.insert(child.display_id(), child.ime_policy()?);
        }
        self.service.upgrade().ok_or("WMS released during Root IME-policy update")?
            .replace_display_ime_policy_cache(cache);
        Ok(())
    }

    /// The one WMS allocation that owns this Root; DisplayContent must not fetch
    /// a replacement service when evaluating its live decoration gates.
    pub(in crate::window_manager) fn window_manager_service(&self) -> Option<Arc<WindowManagerService>> {
        self.service.upgrade()
    }

    pub(in crate::window_manager) fn own_sync_group_for_child(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .sync_group.as_ref().and_then(Weak::upgrade))
    }

    /// Root is the same original top WindowContainer (no parent/display).
    /// Its real freezer fields participate even though construction starts null.
    pub(in crate::window_manager) fn on_child_visibility_requested(&self, visible: bool) -> Result<(), CallbackFailure> {
        if visible { return Ok(()); }
        let owner = {
            let base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let base = base.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if base.sync_state != 0 || base.sync_transaction_commit_callback_depth > 0 {
                base.sync_transaction.clone()
            } else { base.pending_transaction.clone() }
        };
        let mut transaction = crate::window_manager::display_area::PendingTransactionLease::new(owner)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let snapshot = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .surface_freezer.snapshot.clone();
        if let Some(snapshot) = snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction.transaction(), false)?;
            let retired = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .surface_freezer.snapshot.take();
            drop(retired);
        }
        let leash = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .surface_freezer.leash.take();
        if leash.is_some() {
            return Err(crate::window_manager::display_area::ordering_failure(
                "Root SurfaceFreezer nonnull legacy removeLeash receiver is not paired"));
        }
        // WindowContainer.onUnfrozen has no display to notify at this actual root;
        // getParent() is null, so the superclass recursion ends here.
        Ok(())
    }

    /// Original trace wrapper, including the exceptional exit of the same placement body.
    pub(in crate::window_manager) fn perform_surface_placement_prefix(&self) -> Result<(), PlacementError> {
        let diagnostics = crate::window_manager::window_surface_placer::placement_diagnostics_enabled();
        if diagnostics { self.placement_diagnostic("enter", None); }
        native_framework::native_trace_client::trace_begin(1 << 5,
            Some("performSurfacePlacement"));
        let outcome = self.perform_surface_placement_no_trace(diagnostics);
        native_framework::native_trace_client::trace_end(1 << 5);
        if diagnostics || outcome.is_err() { self.placement_diagnostic("return", outcome.as_ref().err()); }
        outcome
    }

    fn placement_diagnostic(&self, phase: &str, error: Option<&PlacementError>) {
        // Process-local identities only; these are not cross-process Binder IDs.
        // No Root storage loan spans the producer's borrowed Throwable readout.
        let sequence = self.service.upgrade().map(|service| service.transaction_sequence_for_window());
        let fields = placement_error_fields(error);
        native_framework::native_log_output::info_record(3, "NativeWindowDiag",
            &format!("DIAG placement owner=RootWindowContainer phase={phase} wms=0x{:x} root=0x{:x} local_identity=true sequence={sequence:?} current_binder_pid={} current_binder_uid={} {fields}",
                self.service.as_ptr() as usize, self as *const Self as usize,
                binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid()));
    }

    fn placement_apply_call<T>(&self, diagnostics: bool, operation: &'static str,
        call: impl FnOnce() -> Result<T, PlacementError>) -> Result<T, PlacementError> {
        if diagnostics { self.placement_diagnostic(&format!("apply.{operation}.enter"), None); }
        let result = call();
        if diagnostics || result.is_err() {
            self.placement_diagnostic(&format!("apply.{operation}.return"), result.as_ref().err());
        }
        result
    }

    fn perform_surface_placement_no_trace(&self, diagnostics: bool) -> Result<(), PlacementError> {
        let service = self.service.upgrade().ok_or("WMS released before Root placement")?;
        if service.focus_may_change_for_placement() {
            service.clear_focus_may_change_for_placement();
            service.update_focused_window_locked(3, false)?;
        }
        {
            let mut placement = self.placement.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            placement.screen_brightness_override = f32::NAN;
            placement.user_activity_timeout = -1;
            placement.obscure_application_content_on_secondary_displays = false;
            placement.sustained_performance_mode_current = false;
        }
        service.advance_transaction_sequence_for_placement();
        let default_display = self.default_display_content()?;
        let children = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.clone();
        if children.len() != 1 || children[0].display_id() != default_display.display_id_for_root() {
            return Err("Root multi-display surface placement is unfinished".into());
        }
        let sync = service.placement_sync_engine()?;
        native_framework::native_trace_client::trace_begin(1 << 5,
            Some("applySurfaceChanges"));
        service.open_surface_transaction();
        if diagnostics { self.placement_diagnostic("apply_enter", None); }
        let applied = (|| -> Result<(), PlacementError> {
            let (transaction_owner, needs_global_merge) =
                self.placement_apply_call(diagnostics, "getSyncTransaction", ||
                    default_display.sync_transaction_for_surface_placement().map_err(Into::into))?;
            self.placement_apply_call(diagnostics, "DisplayContent.applySurfaceChanges", ||
                default_display.apply_surface_changes_for_initial_placement())?;
            let manager = self.placement_apply_call(diagnostics, "getDisplayManagerInternal", ||
                service.display_manager_internal()
                    .ok_or("WMS mDisplayManagerInternal is null during placement").map_err(Into::into))?;
            let mut transaction = self.placement_apply_call(diagnostics, "borrowSyncTransaction", ||
                crate::window_manager::display_area::PendingTransactionLease::new(transaction_owner)
                    .map_err(crate::window_manager::display_area::ordering_failure).map_err(Into::into))?;
            self.placement_apply_call(diagnostics, "DisplayManagerInternal.performTraversal", ||
                manager.perform_traversal(transaction.transaction()).map_err(Into::into))?;
            if needs_global_merge {
                self.placement_apply_call(diagnostics, "mergeToGlobalTransaction", ||
                    native_framework::native_surface_control_client::merge_to_global_transaction(
                        transaction.transaction()).map_err(|_| native_throwable_sdk::null_pointer_failure())
                        .map_err(Into::into))?;
            }
            Ok(())
        })();
        if diagnostics { self.placement_diagnostic("apply_return", applied.as_ref().err()); }
        let caught = applied.or_else(|error| match error {
            PlacementError::Callback(failure) => report_caught_runtime_exception(failure)
                .map_err(PlacementError::Callback),
            other => Err(other),
        });
        if diagnostics { self.placement_diagnostic("apply_catch_return", caught.as_ref().err()); }
        // Root's closeSurfaceTransaction is in `finally`: it always runs after the catch,
        // and its failure replaces either the pending apply or Slog.wtf failure.
        let closed = service.close_surface_transaction("performLayoutAndPlaceSurfaces")
            .map_err(PlacementError::Callback);
        if diagnostics { self.placement_diagnostic("close_surface_return",
            closed.as_ref().err()); }
        closed?;
        // This statement follows close in the original finally body. If close throws,
        // only the enclosing performSurfacePlacement trace finally executes.
        native_framework::native_trace_client::trace_end(1 << 5);
        caught?;

        if diagnostics { self.placement_diagnostic("post_apply_organizers", None); }
        let atm = service.placement_atm()?;
        atm.dispatch_task_organizer_pending_events()?;
        atm.dispatch_task_fragment_organizer_pending_events()?;
        sync.on_surface_placement()?;
        service.placement_animator()?.execute_after_prepare_surfaces_runnables()?;
        if diagnostics { self.placement_diagnostic("post_apply_transitions", None); }
        let count = self.display_child_count_for_placement()?;
        for index in (0..count).rev() {
            // Original reverse live mChildren reads; callback reentry may change a display.
            self.display_child_for_surface_recovery(index)?.check_app_transition_for_placement()?;
        }
        service.check_recents_animation_ready_for_placement()?;
        atm.check_back_animation_ready()?;

        if default_display.wallpaper_may_change_for_placement() {
            default_display.mark_layout_change_for_placement(4);
        }
        if service.focus_may_change_for_placement() {
            service.clear_focus_may_change_for_placement();
            service.update_focused_window_locked(2, false)?;
        }
        if self.is_layout_needed()? {
            default_display.mark_layout_change_for_placement(1);
        }
        if diagnostics { self.placement_diagnostic("post_apply_resize", None); }
        service.handle_resizing_windows_for_placement()?;
        let orientation_complete = self.placement.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).orientation_change_complete;
        if orientation_complete {
            let freeze_source = self.placement.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).last_window_freeze_source.clone();
            service.finish_freezing_for_placement(freeze_source)?;
        }
        service.destroy_surfaces_for_placement()?;
        let mut index = 0;
        while index < self.display_child_count_for_placement()? {
            let display = self.display_child_for_surface_recovery(index)?;
            if display.pending_layout_changes_for_animator() != 0 {
                display.set_layout_needed_for_policy();
            }
            index += 1;
        }
        if diagnostics { self.placement_diagnostic("post_apply_display_policy", None); }
        if !service.display_frozen_for_placement() {
            let brightness = self.placement.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).screen_brightness_override;
            let brightness = if !(0.0..=1.0).contains(&brightness) { f32::NAN } else { brightness };
            self.post_power_message(RootMessage::ScreenBrightness(brightness.to_bits()), 1)?;
            let timeout = self.placement.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).user_activity_timeout;
            self.post_power_message(RootMessage::UserActivityTimeout(timeout), 2)?;
        }
        let sustained_changed = {
            let mut placement = self.placement.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if placement.sustained_performance_mode_current
                != placement.sustained_performance_mode_enabled {
                placement.sustained_performance_mode_enabled =
                    placement.sustained_performance_mode_current;
                Some(placement.sustained_performance_mode_enabled)
            } else { None }
        };
        if let Some(enabled) = sustained_changed {
            let power = service.power_manager_internal_for_policy()
                .ok_or("WMS mPowerManagerInternal is null during sustained mode")?;
            power.set_power_mode(2, enabled)?;
        }
        let update_rotation = self.placement.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).update_rotation;
        if update_rotation {
            let changed = self.update_rotation_after_placement()?;
            self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .update_rotation = changed;
        }
        let should_check_drawn = service.has_waiting_for_drawn_callbacks_for_placement()
            || {
                let orientation_complete = self.placement.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .orientation_change_complete;
                orientation_complete && !self.is_layout_needed()? && {
                    let update_rotation = self.placement.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).update_rotation;
                    !update_rotation
                }
            };
        if should_check_drawn {
            service.check_drawn_windows_for_placement()?;
        }
        let count = self.display_child_count_for_placement()?;
        for index in (0..count).rev() {
            self.display_child_for_surface_recovery(index)?.display_content()
                .update_input_and_regions_after_placement()?;
        }
        if diagnostics { self.placement_diagnostic("post_apply_enable", None); }
        service.enable_screen_if_needed_for_placement()?;
        service.schedule_animation_locked()?;
        Ok(())
    }

    fn display_child_count_for_placement(&self) -> Result<usize, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .children.len())
    }

    /// Original getDisplayContent(id), with same live attached-child identity and no creation.
    pub(in crate::window_manager) fn for_all_display_policies(&self,
        mut callback: impl FnMut(Arc<crate::window_manager::display_policy::DisplayPolicy>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let count = self.display_child_count_for_placement()?;
        for index in (0..count).rev() {
            let display = self.display_child_for_surface_recovery(index)?.display_content();
            callback(display.display_policy_for_window_add()?)?;
        }
        Ok(())
    }

    /// Original getDisplayContent(id), with same live attached-child identity and no creation.
    pub(in crate::window_manager) fn display_for_drawn_wait(&self, id: i32) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        let count = self.display_child_count_for_placement()?;
        for index in (0..count).rev() {
            let child = self.display_child_for_surface_recovery(index)?;
            if child.display_id() == id { return Ok(Some(child.display_content())); }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn is_layout_needed(&self) -> Result<bool, CallbackFailure> {
        let count = self.display_child_count_for_placement()?;
        for index in 0..count {
            if self.display_child_for_surface_recovery(index)?.display_content()
                .is_layout_needed_for_placement() { return Ok(true); }
        }
        Ok(false)
    }

    fn update_rotation_after_placement(&self) -> Result<bool, CallbackFailure> {
        let count = self.display_child_count_for_placement()?;
        let mut changed = false;
        for index in (0..count).rev() {
            let display = self.display_child_for_surface_recovery(index)?.display_content();
            if display.display_rotation_for_configuration()
                .map_err(crate::window_manager::display_area::ordering_failure)?
                .update_rotation_and_send_new_config_if_changed()? { changed = true; }
        }
        Ok(changed)
    }

    fn post_power_message(&self, message: RootMessage, what: i32)
        -> Result<(), PlacementError> {
        let handler = self.messages.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|messages| messages.handler().clone())
            .ok_or("Root mHandler is null during placement")?;
        let root = self.self_identity.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or("Root released while posting its power message")?;
        let service = self.service.upgrade().ok_or("WMS released while posting Root power message")?;
        let source = Arc::new((root.clone(), service));
        let messages = handler.typed(Arc::new(RootHandlerDispatcher {
            root: Arc::downgrade(&root), source: Some(source.clone()),
        }));
        match messages.send(message, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(PlacementError::Callback(
                failure)),
            Err(error) => Err(PlacementError::Callback(CallbackFailure::new(error))),
        }
    }

    /// WindowSurfacePlacer clears the same Root field after its placement loop, including
    /// the early waiting-for-config and !displayReady branches.
    pub(in crate::window_manager) fn clear_wallpaper_action_pending_after_placement(&self) {
        self.placement.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wallpaper_action_pending = false;
    }

    /// WMS LocalService.getDefaultDisplayContentLocked at Policy's transition-listener
    /// registration slot. Root.setWindowManager must already have attached this same display.
    pub(in crate::window_manager) fn default_display_content_for_policy_transition(
        &self,
    ) -> Result<Arc<DisplayContent>, String> {
        self.default_display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("Root default DisplayContent is null at Policy init".into())
    }

    /// The DeviceStateController allocated by this Root constructor and passed to every
    /// DisplayContent before either its DisplayPolicy or DisplayRotation is constructed.
    pub(in crate::window_manager) fn device_state_controller(&self) -> Arc<DeviceStateController> {
        self.device_state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("Root DeviceStateController assigned")
    }

    /// DisplayRotation receives Root's one coordinator after DisplayPolicy is assigned.
    /// A clone of this Arc preserves the same callback/default-rotation state for every
    /// display and for the later Root device-state path.
    #[allow(dead_code)] // Consumed at DisplayRotation's constructor slot after DisplayPolicy.
    pub(in crate::window_manager) fn display_rotation_coordinator(&self) -> Arc<DisplayRotationCoordinator> {
        self.display_rotation_coordinator.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("Root DisplayRotationCoordinator assigned")
    }

    /// Root.getDisplayContent(id) observes its current child list. A just-
    /// allocated DisplayContent has not been added and cannot match itself.
    pub(in crate::window_manager) fn has_display_id(&self, id: i32) -> bool {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("Root WindowContainer superclass assigned")
            .children.iter().any(|child| child.display_id() == id)
    }

    /// WMS.updateRotationUnchecked reads Root.mChildren in bottom-to-top order
    /// while holding the same ATMS global monitor. The cloned Arc list retains
    /// the actual DisplayContent objects through the synchronous traversal.
    pub(in crate::window_manager) fn display_children_for_rotation(&self)
        -> Result<Vec<Arc<dyn RootDisplayChild>>, String> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|base| base.children.clone())
            .ok_or("Root WindowContainer superclass is not assigned".into())
    }

    /// InputManagerCallback searches the original Root.mChildren from top to bottom.
    /// It first chooses a visible freeform display; otherwise the highest non-default one.
    pub(in crate::window_manager) fn pointer_display_id(&self) -> Result<i32, String> {
        let children = self.display_children_for_rotation()?;
        let mut first_external_display_id = 0;
        for child in children.iter().rev() {
            let (state, mode) = child.pointer_display_state_and_mode()?;
            if state == 1 { continue; } // Display.STATE_OFF
            let id = child.display_id();
            if mode == 5 { return Ok(id); } // WINDOWING_MODE_FREEFORM
            if first_external_display_id == 0 && id != 0 {
                first_external_display_id = id;
            }
        }
        Ok(first_external_display_id)
    }

    /// Task.onParentChanged always rebuilds Root.mDisplayAccessUIDs, then calls the
    /// retained DisplayManagerInternal even if every display is public and the map is empty.
    /// Private displays need the original IntArray transport and their live present-UID
    /// traversal; until that branch is connected it must not silently publish an empty map.
    #[allow(dead_code)] // First caller is the real Task.onParentChanged attachment path.
    pub(in crate::window_manager) fn update_uids_present_on_display(&self) -> Result<(), String> {
        self.display_access_uids.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
            .children.len();
        for index in (0..count).rev() {
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or("Root WindowContainer superclass is not assigned")?
                .children.get(index).cloned()
                .ok_or("Root display removed during UID traversal")?;
            if child.is_private()? {
                return Err(format!("DisplayContent {} private-display present UIDs are unfinished",
                    child.display_id()));
            }
        }
        let internal = self.display_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("Root.mDisplayManagerInternal is not assigned")?;
        internal.set_display_access_uids_empty();
        Ok(())
    }

    /// The exact `Display-off` acquirer assigned during Root construction.
    pub(in crate::window_manager) fn display_off_token_acquirer(&self) -> Arc<ActivityTaskSleepTokenAcquirer> {
        self.display_off_token_acquirer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("Root Display-off acquirer assigned")
    }

    /// Original Root focus pass. Each display's focus is read again after its synchronous
    /// update, and the display ID commits before IMS, Policy and Accessibility receive it.
    pub(in crate::window_manager) fn update_focused_window_locked(&self, mode: i32, update_input_windows: bool)
        -> Result<bool, CallbackFailure> {
        let removed = std::mem::take(&mut *self.top_focused_app_by_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(removed);
        let mut changed = false;
        let mut top_display = -1;
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.children.len();
        for index in (0..count).rev() {
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .children.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            changed |= child.update_focused_window_locked(mode, update_input_windows, top_display)?;
            if let Some(window) = child.current_focused_window() {
                let pid = window.session_pid_for_focus();
                let missing = self.top_focused_app_by_process.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&pid).and_then(Option::as_ref).is_none();
                if missing {
                    let activity = window.activity_for_focus();
                    let removed = self.top_focused_app_by_process.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).insert(pid, activity);
                    drop(removed);
                }
                if top_display == -1 { top_display = child.display_id(); }
            } else if top_display == -1 && child.focused_app_for_root().is_some() {
                top_display = child.display_id();
            }
        }
        if top_display == -1 { top_display = 0; }
        let changed_display = {
            let mut current = self.top_focused_display_id.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = *current != top_display;
            if changed { *current = top_display; }
            changed
        };
        if changed_display {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.set_focused_display_for_root(top_display)?;
        }
        Ok(changed)
    }

    /// Original mTopFocusedAppByProcess.get used by ActivityRecord's pre-Q focus rule.
    pub(in crate::window_manager) fn top_focused_activity_for_process(&self, pid: i32) -> Option<Arc<ActivityRecord>> {
        self.top_focused_app_by_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&pid).and_then(Option::as_ref).cloned()
    }
    /// Original getTopFocusedDisplayContent: attached top display, then DEFAULT_DISPLAY.
    pub(in crate::window_manager) fn top_focused_display_content_for_ime(&self)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        let id = *self.top_focused_display_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for requested in [id, 0] {
            let count = self.display_child_count_for_placement()?;
            for index in (0..count).rev() {
                let child = self.display_child_for_surface_recovery(index)?;
                if child.display_id() == requested { return Ok(Some(child.display_content())); }
            }
        }
        Ok(None)
    }

    /// Original `forAllDisplays` traverses top-to-bottom. During WMS construction the
    /// `mChildren` list is genuinely empty; the same trait later admits real DisplayContent.
    pub(in crate::window_manager) fn update_system_gesture_exclusion_limits(&self) -> binder::Result<()> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("Root WindowContainer superclass assigned").children.len();
        for index in (0..count).rev() {
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("Root WindowContainer superclass assigned")
                .children.get(index).cloned().expect("Root display removed during forAllDisplays");
            child.update_system_gesture_exclusion_limit()?;
        }
        Ok(())
    }

    /// Called from the WMS H runnable under the original ATMS global monitor. The controller
    /// owns the ordered callback list; no Root data Mutex remains held across its dispatch.
    pub(in crate::window_manager) fn on_display_manager_received_device_state(
        &self, state: i32,
    ) -> Result<(), HandlerError> {
        let controller = self.device_state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("Root DeviceStateController assigned before LocalService");
        controller.on_device_state_received_by_display_manager(state)
    }

    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>) -> Result<Arc<Self>, AnyError> {
        let (context, global_lock, atm, handler) = service.root_constructor_inputs()?;
        let root = Arc::new(Self {
            object_hash:std::sync::atomic::AtomicI32::new(0),
            self_identity: Mutex::new(Weak::new()),
            service: Arc::downgrade(service),
            base: Mutex::new(None),
            handler: Mutex::new(None),
            messages: Mutex::new(None),
            atm: Mutex::new(None),
            display_off_token_acquirer: Mutex::new(None),
            sleep_tokens: Mutex::new(BTreeMap::new()),
            device_state_controller: Mutex::new(None),
            display_rotation_coordinator: Mutex::new(None),
            display_manager: Mutex::new(None),
            display_manager_internal: Mutex::new(None),
            display_access_uids: Mutex::new(BTreeMap::new()),
            top_focused_app_by_process: Mutex::new(BTreeMap::new()),
            top_focused_display_id: Mutex::new(-1),
            default_display: Mutex::new(None),
            placement: Mutex::new(RootPlacementState {
                screen_brightness_override: f32::NAN,
                user_activity_timeout: -1,
                obscure_application_content_on_secondary_displays: false,
                sustained_performance_mode_current: false,
                sustained_performance_mode_enabled: false,
                orientation_change_complete: true,
                last_window_freeze_source: None,
                update_rotation: false,
                wallpaper_action_pending: false,
            }),
            current_user: AtomicI32::new(0),
            user_root_task_in_front: Mutex::new(BTreeMap::new()),
            task_layers_changed: std::sync::atomic::AtomicBool::new(true),
            rank_task_layers_callback: native_framework::native_handler_runtime::CallbackToken::new(),
            force_stop_activities: Mutex::new(ForceStopActivities::default()),
        });
        *root.self_identity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&root);
        root.construct_window_container_super(service, &atm);
        // `new MyHandler(service.mH.getLooper())` runs after super and field initializers.
        *root
            .handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(handler.queue().create_handler(false, false));
        let root_handler = root.handler.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("Root mHandler was not assigned")?;
        *root.messages.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(
            root_handler.typed(Arc::new(RootHandlerDispatcher {
                root: Arc::downgrade(&root), source: None,
            })));
        *root
            .atm
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::downgrade(&atm));
        // TaskSupervisor.mRootWindowContainer=this is a direct assignment. If a later
        // resource read fails, ATMS still retains this exact partially built Root Arc.
        let attached_root: Arc<dyn ActivityTaskRootWindowContainer> = root.clone();
        atm.attach_root_window_container(attached_root.clone());
        #[cfg(target_os = "android")]
        atm.attach_sleep_token_root(attached_root, root.clone())?;
        *root
            .display_off_token_acquirer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(atm.new_display_off_sleep_token_acquirer());
        let device_state = DeviceStateController::new(&context, global_lock)?;
        *root
            .device_state_controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(device_state));
        *root
            .display_rotation_coordinator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(DisplayRotationCoordinator::new()));
        Ok(root)
    }

    fn construct_window_container_super(
        self: &Arc<Self>,
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
    ) {
        // WindowContainer first captures ATMS WindowOrganizerController's one transition
        // controller; the two independent SurfaceControl transactions follow in order.
        // `WindowContainer.mChildren` is an empty WindowList field initializer before
        // the superclass constructor reads ATMS's TransitionController.
        let configuration = ConfigurationContainerState::default();
        let children = Vec::new();
        let transition_controller = atm.get_transition_controller();
        let pending_transaction = Arc::new(Mutex::new(Some(Transaction::new())));
        let sync_transaction = Arc::new(Mutex::new(Some(Transaction::new())));
        let surface_animator = RootSurfaceAnimator {
            animation: None,
            leash: None,
            animation_type: 0,
            animation_start_delayed: false,
            root: Arc::downgrade(self),
            service: Arc::downgrade(service),
        };
        let surface_freezer = RootSurfaceFreezer {
            root: Arc::downgrade(self),
            service: Arc::downgrade(service),
            leash: None,
            snapshot: None,
        };
        *self
            .base
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(WindowContainerBase {
                waiting_for_drawn: DrawnWindowWaitState::new(),
            tree_weight: 1,
            is_focusable: true,
            configuration,
            visible_requested: false,
            children,
            transition_controller,
            pending_transaction,
            sync_transaction,
            sync_state: 0,
            sync_transaction_commit_callback_depth: 0,
            sync_group: None,
            surface_animator,
            local_insets_sources: None,
            surface_freezer,
        });
    }

    /// Root.updateAppOpsState uses `forAllWindows(..., false)` under WMS's global lock.
    /// The list is genuinely empty before DisplayContent construction; later children
    /// must implement the same bottom-to-top WindowState traversal before publication.
    pub(in crate::window_manager) fn update_app_ops_state(&self) -> binder::Result<()> {
        self.for_all_windows_bottom_to_top(&mut |window| window.update_app_ops_state())
    }

    /// Root.updateHiddenWhileSuspendedState matches each WindowState's original owning package.
    /// `ArraySet` input order is unobservable here: the Java callback only performs contains().
    pub(in crate::window_manager) fn update_hidden_while_suspended_state(
        &self,
        packages: &[Option<String>],
        suspended: bool,
    ) -> binder::Result<()> {
        self.for_all_windows_bottom_to_top(&mut |window| {
            let owning_package = window.owning_package();
            if packages.iter().any(|package| match (package.as_deref(), owning_package.as_deref()) {
                (None, None) => true,
                (Some(package), Some(owner)) => package.encode_utf16().eq(owner.iter().copied()),
                _ => false,
            }) {
                window.set_hidden_while_suspended(suspended)?;
            }
            Ok(())
        })
    }

    fn for_all_windows_bottom_to_top(
        &self,
        callback: &mut dyn FnMut(&dyn RootWindowState) -> binder::Result<()>,
    ) -> binder::Result<()> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("Root WindowContainer superclass assigned").children.len();
        for index in 0..count {
            // Read each original child index after the previous callback, so reentrant
            // child mutations under mGlobalLock are not replaced by a snapshot traversal.
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("Root WindowContainer superclass assigned")
                .children.get(index).cloned().expect("Root child removed during traversal");
            child.for_all_windows_bottom_to_top(callback)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn for_all_windows_bottom_to_top_callback(&self,
        callback: &mut dyn FnMut(&dyn RootWindowState) -> Result<bool, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("Root WindowContainer superclass assigned").children.len();
        for index in 0..count {
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("Root WindowContainer superclass assigned")
                .children.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if child.for_all_windows_bottom_to_top_callback(callback)? { return Ok(true); }
        }
        Ok(false)
    }
}

impl RootWindowContainer {
    pub(in crate::window_manager) fn dump_null_focus_history(&self,
        writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>)
        ->Result<(),CallbackFailure>{
        let children=self.display_children_for_rotation().map_err(root_task_boundary)?;
        for display in children.into_iter().rev(){
            display.display_content().dump_null_focus_history(writer)?;
        }
        Ok(())
    }
}

impl RootWindowContainer{
    pub(in crate::window_manager) fn original_identity_hash_code_for_anr(&self)->i32{
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
}
impl DrawnWindowContainer{
    pub(in crate::window_manager) fn name_for_anr(&self)->Result<Vec<u16>,CallbackFailure>{
        match self{Self::Root(_)=>Ok("ROOT".to_utf16_vec()),Self::Display(display)=>display.name_for_anr()}
    }
}
