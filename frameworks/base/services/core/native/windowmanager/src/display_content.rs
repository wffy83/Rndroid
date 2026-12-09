// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The final DisplayContent allocation and its reached superclass/field prefix.
//! The remaining field initializers and constructor body are not yet closed;
//! this Arc is not inserted into Root or exposed to ATMS.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::async_rotation_controller::AsyncRotationController;
use crate::window_manager::root_window_container::configuration_container::{ConfigurationContainerFieldAccess,
    ConfigurationContainerMember,ConfigurationContainerMemberFields,ConfigurationTreeSource,read_configuration};
use crate::window_manager::display_area::{DisplayAreaConfigurationFields,propagate_area_configuration_base,merge_area_configuration};
use native_framework::native_configuration::{ConfigurationFieldAccess,ConfigurationReference,diff_field_sources_original};
#[path="diagnostics/display.rs"] mod anr_diagnostics;
use crate::window_manager::display_area::{
    AreaParent, DisplayAreaFeatureDefinition, DisplayAreaNode, DisplayAreaObject,
    ImeContainerState, PendingTransactionLease, RootDisplayAreaState, WindowContainerState,
    TaskDisplayAreaTask,
};
use crate::window_manager::activity_record::ActivityRecord;
#[path="display_gesture_exclusion.rs"] mod gesture_exclusion;
mod fixed_rotation;
use crate::window_manager::display_area_policy::DefaultDisplayAreaPolicy;
use crate::window_manager::app_transition::AppTransition;
use crate::window_manager::app_transition_controller::AppTransitionController;
use crate::window_manager::physical_display_switch_transition_launcher::PhysicalDisplaySwitchTransitionLauncher;
use crate::window_manager::pointer_event_dispatcher::PointerEventDispatcher;
use crate::window_manager::task_tap_pointer_event_listener::TaskTapPointerEventListener;
use crate::window_manager::remote_display_change_controller::RemoteDisplayChangeController;
use crate::window_manager::unknown_app_visibility_controller::UnknownAppVisibilityController;
use crate::window_manager::display_frames::{self, DisplayFrames};
use crate::window_manager::display_window_policy_controller_helper::DisplayWindowPolicyControllerHelper;
use crate::window_manager::insets_state_controller::InsetsStateController;
use crate::window_manager::input_monitor::InputMonitor;
use crate::window_manager::insets_policy::InsetsPolicy;
use crate::window_manager::root_window_container::{PlacementError, RootDisplayChild, RootWindowContainer,
    RootSleepToken, RootWindowState};
use crate::window_manager::wallpaper_controller::WallpaperController;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_protolog_owner;
use crate::window_manager::window_context_listener_controller::WindowContextListener;
use crate::window_manager::display_policy_app_transition_listener::DisplayPolicyAppTransitionListener;
use crate::window_manager::display_policy::DisplayPolicy;
use crate::window_manager::display_rotation::DisplayRotation;
use crate::window_manager::display_rotation_reversion_controller::DisplayRotationReversionController;
use crate::window_manager::pinned_task_controller::PinnedTaskController;
use crate::native_activity_task_manager::{
    ActivityTaskAppTransitionListener, ActivityTaskManagerAuthority, ActivityTaskSleepTokenAcquirer,
    ActivityTaskStarterRecord,
};
use native_framework::native_configuration::Configuration;
use native_framework::native_display_client::{is_suspended_state, Display};
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_display_geometry_value_client::{Cutout, DefaultCutout, Geometry};
use native_framework::native_display_manager_global::get_display_info;
use native_framework::native_display_metrics::DisplayMetrics;
use native_framework::native_default_compatibility_info_client::compute_compatible_scaling;
use native_framework::native_display_utils::maximum_resolution_display_mode;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_framework::InsetsState;
use native_framework::native_graphics_point_client::Point;
use native_framework::native_graphics_region_client::Region;
use native_framework::native_privacy_indicator_bounds::PrivacyIndicatorBounds;
use native_framework::native_power_manager_client::PowerWakeLock;
use crate::native_phone_window_manager::{DefaultDisplayContentInfo, DefaultDisplayRotation, DefaultDisplayPolicy,
    PolicyAppTransitionListener};
use native_framework::native_rect::Rect;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_framework::SurfaceSession;
use native_framework::native_surface_control_client::{SurfaceControl, SurfaceControlBuilder, SurfaceCreateError, Transaction};
use native_framework::native_display_manager_internal::DisplayProperties;
use native_framework::native_window_container_token_client::WindowContainerIdentity;
use native_framework::native_window_manager_policy_constants::PointerEventListener;
use crate::window_manager::root_device_state::{DeviceStateController, StateConsumer};
use std::any::Any;
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use binder::unstable_api::AsNative;

type AnyError = Box<dyn Error + Send + Sync>;
const DEFAULT_DISPLAY: i32 = 0;
const DENSITY_DEFAULT: i32 = 160;

/// The installed original per-display camera policy, not a global compat substitute.
pub(in crate::window_manager) trait RotationCompatOrientationPolicy: Send + Sync {
    fn orientation(&self) -> Result<i32, CallbackFailure>;
    fn is_activity_eligible_for_orientation_override(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure>;
    fn is_treatment_enabled_for_activity(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure>;
}

// The four RotationCache objects capture four *different* DisplayContent
// methods. A Weak back-reference avoids an uncollectable Rust Arc cycle; no
// cache escapes its DisplayContent and it can only be called while its owner
// is alive. The cache operation is part of the later display-initialization
// batch, not a successful no-op callback at construction.
#[allow(dead_code)]
struct RotationCacheState {
    owner: Weak<DisplayContent>,
    calculation: RotationCalculation,
    cached_for: RotationCacheInput,
    entries: Vec<(i32, RotationCacheValue)>,
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
enum RotationCalculation {
    DisplayCutout,
    RoundedCorners,
    PrivacyIndicatorBounds,
    DisplayShape,
}

enum RotationCacheInput {
    Null,
    Cutout(DefaultCutout),
    Geometry(Geometry),
    Privacy(Arc<PrivacyIndicatorBounds>),
}

#[derive(Clone)]
enum RotationCacheValue {
    Cutout(DefaultCutout),
    Geometry(Geometry),
    Privacy(Arc<PrivacyIndicatorBounds>),
}

impl RotationCacheState {
    fn new(owner: &Arc<DisplayContent>, calculation: RotationCalculation) -> Self {
        Self {
            owner: Arc::downgrade(owner),
            calculation,
            cached_for: RotationCacheInput::Null,
            entries: Vec::with_capacity(4),
        }
    }

    fn same_input(&self, input: &RotationCacheInput) -> bool {
        match (&self.cached_for, input) {
            (RotationCacheInput::Null, RotationCacheInput::Null) => true,
            (RotationCacheInput::Cutout(a), RotationCacheInput::Cutout(b)) => a.same_object(b),
            (RotationCacheInput::Geometry(a), RotationCacheInput::Geometry(b)) =>
                a.same_object(b),
            (RotationCacheInput::Privacy(a), RotationCacheInput::Privacy(b)) =>
                Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    fn reset_for(&mut self, input: RotationCacheInput) {
        if !self.same_input(&input) {
            self.entries.clear();
            self.cached_for = input;
        }
    }

    fn cutout(&mut self, input: Option<&DefaultCutout>, width: i32, height: i32,
        rotation: i32) -> DefaultCutout {
        assert!(matches!(self.calculation, RotationCalculation::DisplayCutout));
        self.reset_for(input.map_or(RotationCacheInput::Null,
            |value| RotationCacheInput::Cutout(value.clone())));
        if let Some((_, RotationCacheValue::Cutout(value))) =
            self.entries.iter().find(|(key, _)| *key == rotation) {
            return value.clone();
        }
        let value = match input {
            Some(value) if width != height => value.for_display_rotation(width, height, rotation),
            _ => DefaultCutout::new(),
        };
        self.entries.push((rotation, RotationCacheValue::Cutout(value.clone())));
        value
    }

    fn rounded_corners(&mut self, input: Option<&Geometry>, rotation: i32,
        width: i32, height: i32) -> Geometry {
        assert!(matches!(self.calculation, RotationCalculation::RoundedCorners));
        self.reset_for(input.map_or(RotationCacheInput::Null,
            |value| RotationCacheInput::Geometry(value.clone())));
        if let Some((_, RotationCacheValue::Geometry(value))) =
            self.entries.iter().find(|(key, _)| *key == rotation) {
            return value.clone();
        }
        let none = Geometry::no_rounded_corners();
        let value = match input {
            None => none,
            Some(value) if value.same_object(&none) => none,
            Some(value) if rotation == 0 => value.clone(),
            Some(value) => value.rotate_corners(rotation, width, height),
        };
        self.entries.push((rotation, RotationCacheValue::Geometry(value.clone())));
        value
    }

    fn privacy(&mut self, input: Arc<PrivacyIndicatorBounds>, rotation: i32)
        -> Arc<PrivacyIndicatorBounds> {
        assert!(matches!(self.calculation, RotationCalculation::PrivacyIndicatorBounds));
        self.reset_for(RotationCacheInput::Privacy(Arc::clone(&input)));
        if let Some((_, RotationCacheValue::Privacy(value))) =
            self.entries.iter().find(|(key, _)| *key == rotation) {
            return Arc::clone(value);
        }
        let value = input.rotate(rotation);
        self.entries.push((rotation, RotationCacheValue::Privacy(Arc::clone(&value))));
        value
    }

    fn shape(&mut self, input: Option<&Geometry>, rotation: i32) -> Geometry {
        assert!(matches!(self.calculation, RotationCalculation::DisplayShape));
        self.reset_for(input.map_or(RotationCacheInput::Null,
            |value| RotationCacheInput::Geometry(value.clone())));
        if let Some((_, RotationCacheValue::Geometry(value))) =
            self.entries.iter().find(|(key, _)| *key == rotation) {
            return value.clone();
        }
        let value = match input {
            None => Geometry::none_shape(),
            Some(value) if rotation == 0 => value.clone(),
            Some(value) => value.set_shape_rotation(rotation),
        };
        self.entries.push((rotation, RotationCacheValue::Geometry(value.clone())));
        value
    }
}

// These collections are the distinct, initially empty Java field objects.
// Element-specific ArraySet/WindowToken operations remain gated on their
// original ActivityRecord/WindowState/WindowContainer producers; they are not
// an alternate authority for those objects.
#[allow(dead_code)]
struct DisplayContentFieldPrefix {
    opening_apps: Vec<Arc<dyn Any + Send + Sync>>,
    closing_apps: Vec<Arc<dyn Any + Send + Sync>>,
    changing_containers: Vec<Arc<dyn DisplayAreaObject>>,
    closing_changing_containers: Vec<(Arc<dyn WindowContainerIdentity>, Rect)>,
    no_animation_notify_on_transition_finished: Vec<binder::SpIBinder>,
    token_map: BTreeMap<binder::SpIBinder, Arc<dyn DisplayAreaObject>>,
    display_cutout_cache: RotationCacheState,
    rounded_corner_cache: RotationCacheState,
    current_privacy_indicator_bounds: Arc<PrivacyIndicatorBounds>,
    privacy_indicator_bounds_cache: RotationCacheState,
    display_shape_cache: RotationCacheState,
    display_info: DisplayInfo,
    display_metrics: DisplayMetrics,
    system_gesture_exclusion_listeners: Arc<RemoteCallbackList>,
    system_gesture_exclusion: Arc<Mutex<Region>>,
    system_gesture_exclusion_was_restricted: bool,
    system_gesture_exclusion_unrestricted: Arc<Mutex<Region>>,
    system_gesture_frame_left: Rect,
    system_gesture_frame_right: Rect,
    restricted_keep_clear_areas: Arc<native_framework::native_display_window_listener::rect_set::RectArraySet>,
    unrestricted_keep_clear_areas: Arc<native_framework::native_display_window_listener::rect_set::RectArraySet>,
    real_display_metrics: DisplayMetrics,
    tmp_display_metrics: DisplayMetrics,
    compat_display_metrics: DisplayMetrics,
    touch_exclude_region: Arc<Mutex<Region>>,
    tmp_rect: Rect,
    tmp_rect2: Rect,
    tmp_region: Arc<Mutex<Region>>,
    tmp_configuration: Configuration,
    tap_excluded_windows: Vec<crate::window_manager::window_state::WindowStateReference>,
    tap_exclude_providing_windows: Vec<crate::window_manager::window_state::WindowStateReference>,
    tmp_update_all_drawn: Vec<Arc<ActivityRecord>>,
    tmp_hold_screen_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    hold_screen_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    obscuring_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    last_wake_lock_holding_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    last_wake_lock_obscuring_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    resize_point_search: TaskForResizePointSearchResult,
    apply_surface_changes: ApplySurfaceChangesTransactionState,
    async_rotation_controller: Option<Arc<AsyncRotationController>>,
    session: SurfaceSession,
}

#[allow(dead_code)]
struct TaskForResizePointSearchResult {
    task_for_resize: Option<Arc<dyn Any + Send + Sync>>,
    x: i32,
    y: i32,
    delta: i32,
    tmp_rect: Rect,
}

#[derive(Clone)]
pub(in crate::window_manager) struct RotationHistorySource {
    pub(in crate::window_manager) name: Option<Vec<u16>>,
    pub(in crate::window_manager) orientation: i32,
    pub(in crate::window_manager) requesting_area: Option<Vec<u16>>,
    pub(in crate::window_manager) ignore_requests: bool,
    pub(in crate::window_manager) reversion_slots: [bool; 3],
}

#[allow(dead_code)]
#[derive(Default, Clone, Copy)]
struct ApplySurfaceChangesTransactionState {
    display_has_content: bool,
    obscured: bool,
    syswin: bool,
    prefer_minimal_post_processing: bool,
    preferred_refresh_rate: f32,
    preferred_mode_id: i32,
    preferred_min_refresh_rate: f32,
    preferred_max_refresh_rate: f32,
    disable_hdr_conversion: bool,
}

/// DisplayContent's independent base/initial display fields, all Java-zeroed
/// before the constructor body. The forced-size/density and ready branches are
/// false for this freshly allocated instance at initializeDisplayBaseInfo.
#[allow(dead_code)]
#[derive(Default)]
struct DisplayContentBaseInfo {
    max_ui_width: i32,
    size_forced: bool,
    density_forced: bool,
    display_ready: bool,
    sleeping: bool,
    base_width: i32,
    base_height: i32,
    base_density: i32,
    base_physical_xdpi: f32,
    base_physical_ydpi: f32,
    initial_width: i32,
    initial_height: i32,
    initial_density: i32,
    initial_physical_xdpi: f32,
    initial_physical_ydpi: f32,
    initial_cutout: Option<Cutout>,
    initial_rounded_corners: Option<Geometry>,
    initial_shape: Option<Geometry>,
    physical_display_size: Option<Point>,
}

// Java allocates these callback objects before entering DisplayContent's
// constructor body. They are not registered with another owner at this point;
// dispatch is withheld until each WindowState/Insets consumer is implemented.
// Crucially, this is not a callable no-op listener.
#[allow(dead_code)]
enum DisplayCallbackKind {
    UpdateWindowsForAnimator,
    ScheduleToastTimeout,
    FindFocusedWindow,
    PerformLayout,
    PerformLayoutAttached,
    ComputeImeTarget,
    ApplyPostLayoutPolicy,
    ApplySurfaceChangesTransaction,
}

#[allow(dead_code)]
struct DisplayCallbackIdentity {
    owner: Weak<DisplayContent>,
    kind: DisplayCallbackKind,
}

#[allow(dead_code)]
pub(in crate::window_manager) struct FixedRotationTransitionListener {
    owner: Weak<DisplayContent>,
    animating_recents: Option<Arc<ActivityRecord>>,
    recents_will_be_top: bool,
}

// The same DisplayContent field object is stored in both legacy listener
// lists. ATMS adds it without synchronous dispatch at this constructor slot.
impl ActivityTaskAppTransitionListener for FixedRotationTransitionListener {
    fn on_app_transition_finished_locked(self: Arc<Self>, token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        FixedRotationTransitionListener::on_app_transition_finished_locked(&self, token)
    }
}

impl FixedRotationTransitionListener {
    pub(in crate::window_manager) fn on_app_transition_finished_locked(&self, token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original DisplayContent.getActivityRecord is its token map, not Root.
        let record = owner.window_token_for_add(Some(token))?
            .and_then(|token| token.as_activity_record());
        let Some(record) = record else { return Ok(()); };
        if self.animating_recents.as_ref().map_or(false, |recents| Arc::ptr_eq(recents, &record)) {
            return Ok(());
        }
        if self.animating_recents.is_some() && self.recents_will_be_top { return Ok(()); }
        owner.finish_fixed_rotation_transition_for_activity(&record)
    }

    pub(in crate::window_manager) fn on_app_transition_timeout_locked(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "FixedRotationTransitionListener owner released")))?;
        owner.continue_orientation_after_app_transition()
    }
}

#[allow(dead_code)]
struct DisplayContentPostSessionFields {
    fixed_rotation_transition_listener: Arc<FixedRotationTransitionListener>,
    win_added_since_null_focus: Vec<Arc<crate::window_manager::window_state::WindowState>>,
    win_removed_since_null_focus: Vec<Arc<crate::window_manager::window_state::WindowState>>,
    shell_roots: BTreeMap<i32, Arc<dyn Any + Send + Sync>>,
    remote_insets_death: Arc<native_framework::native_binder_death::BinderDeathRecipient>,
    display_access_uids: Vec<i32>,
    all_sleep_tokens: Vec<Arc<RootSleepToken>>,
    active_size_compat_activities: Vec<Arc<dyn Any + Send + Sync>>,
    tmp_display_size: Point,
    temp_config: Configuration,
    update_windows_for_animator: Arc<DisplayCallbackIdentity>,
    schedule_toast_timeout: Arc<DisplayCallbackIdentity>,
    find_focused_window: Arc<DisplayCallbackIdentity>,
    perform_layout: Arc<DisplayCallbackIdentity>,
    perform_layout_attached: Arc<DisplayCallbackIdentity>,
    compute_ime_target: Arc<DisplayCallbackIdentity>,
    apply_post_layout_policy: Arc<DisplayCallbackIdentity>,
    apply_surface_changes: Arc<DisplayCallbackIdentity>,
}

/// Original DisplayContent.RemoteInsetsControlTarget's virtual notification.
/// Its Binder-backed producer is not introduced by a nullable display field.
pub(in crate::window_manager) trait RemoteInsetsControlTarget: crate::window_manager::insets_state_controller::InsetsControlTarget {
    fn notify_insets_changed(&self) -> Result<(), CallbackFailure>;
    fn as_control_target(self: Arc<Self>) -> Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>;
    fn top_focused_window_changed(&self, component: Option<&native_framework::native_intent::component_reference::ComponentReference>,
        requested_visible_types: i32) -> Result<(), CallbackFailure>;
    fn controller(&self) -> Arc<native_framework::native_display_window_insets::Controller>;
    fn show_insets(&self, types: i32, from_ime: bool, token: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure>;
    fn hide_insets(&self, types: i32, from_ime: bool, token: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure>;
    fn requested_visible_types(&self) -> i32;
    fn set_requested_visible_types(&self, types: i32);
    fn can_show_transient(&self) -> bool;
}

struct RemoteInsetsTarget {
    display: Weak<DisplayContent>,
    controller: Arc<native_framework::native_display_window_insets::Controller>,
    requested_visible_types: AtomicI32,
    can_show_transient: bool,
}
// A registered death recipient keeps the original enclosing DisplayContent and
// its WMS alive independently of current target/hierarchy membership. The
// source code is the same resident services product; drop display before WMS.
struct RemoteInsetsDeathRoot { _display: Arc<DisplayContent>, _service: Arc<WindowManagerService> }
impl RemoteInsetsTarget {
    fn display(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn state_controller(&self) -> Result<Arc<InsetsStateController>, CallbackFailure> {
        self.display()?.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)
    }
    fn catch_remote(&self, result: Result<(), native_framework::native_display_window_insets::CallFailure>,
        message: &str) -> Result<(), CallbackFailure> {
        match result {
            Ok(()) => Ok(()),
            Err(failure) if failure.remote_exception => {
                let readout = native_throwable_sdk::borrowed_readout(&failure.original).ok_or_else(|| failure.original.clone())?;
                unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM,
                    5, crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message.to_utf16_vec(), readout) }
                    .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
            }
            Err(failure) => Err(failure.original),
        }
    }
    fn visibility(&self, show: bool, types: i32, from_ime: bool,
        token: Option<Arc<native_framework::native_ime_tracker_token::Token>>) -> Result<(), CallbackFailure> {
        use native_framework::native_display_window_insets::CallFailure;
        let phase = if show { 23 } else { 24 };
        let result = (|| {
            native_framework::native_ime_tracker::for_logging()?.on_progress(token.as_deref(), phase)?;
            Ok::<_, CallbackFailure>(())
        })().map_err(CallFailure::local).and_then(|()| if show {
            self.controller.show_insets(types, from_ime, token.clone())
        } else { self.controller.hide_insets(types, from_ime, token.clone()) });
        let remote_failure = result.as_ref().err().map_or(false, |failure| failure.remote_exception);
        self.catch_remote(result, if show { "Failed to deliver showInsets" } else { "Failed to deliver hideInsets" })?;
        if remote_failure { native_framework::native_ime_tracker::for_logging()?.on_failed(token.as_deref(), phase)?; }
        Ok(())
    }
}
impl crate::window_manager::insets_state_controller::InsetsControlTarget for RemoteInsetsTarget {
    fn identity(&self) -> usize { self as *const Self as usize }
    fn notify_insets_control_changed(&self) -> Result<(), CallbackFailure> {
        let state = self.state_controller()?;
        let raw = native_framework::InsetsStateObject::from_shared_state(state.raw_state()).as_reference();
        let result = state.get_controls_for_dispatch(self)
            .map_err(native_framework::native_display_window_insets::CallFailure::local)
            .and_then(|controls| self.controller.insets_control_changed(Some(raw), controls));
        self.catch_remote(result, "Failed to deliver inset control state change")
    }
    fn is_requested_visible(&self, types: i32) -> Result<bool, CallbackFailure> {
        Ok((types & 8 != 0 && self.state_controller()?.is_ime_showing())
            || self.requested_visible_types.load(Ordering::Relaxed) & types != 0)
    }
    fn show_bar_insets(&self, types: i32) -> Result<(), CallbackFailure> {
        self.visibility(true, types, false, None)
    }
    fn can_show_transient_bars(&self) -> bool { self.can_show_transient }
    fn request_ime_insets(&self, show: bool,
        token: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure> {
        self.visibility(show, 8, true, token)
    }
}
impl RemoteInsetsControlTarget for RemoteInsetsTarget {
    fn notify_insets_changed(&self) -> Result<(), CallbackFailure> {
        let state = self.state_controller()?;
        let raw = native_framework::InsetsStateObject::from_shared_state(state.raw_state()).as_reference();
        self.catch_remote(self.controller.insets_changed(Some(raw)), "Failed to deliver inset state change")
    }
    fn as_control_target(self: Arc<Self>) -> Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget> { self }
    fn top_focused_window_changed(&self,
        component: Option<&native_framework::native_intent::component_reference::ComponentReference>, types: i32)
        -> Result<(), CallbackFailure> {
        self.catch_remote(self.controller.top_focused_window_changed(component.cloned(), types),
            "Failed to deliver package in top focused window change")
    }
    fn controller(&self) -> Arc<native_framework::native_display_window_insets::Controller> { self.controller.clone() }
    fn show_insets(&self, types: i32, from_ime: bool, token: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure> { self.visibility(true, types, from_ime, token) }
    fn hide_insets(&self, types: i32, from_ime: bool, token: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure> { self.visibility(false, types, from_ime, token) }
    fn requested_visible_types(&self) -> i32 { self.requested_visible_types.load(Ordering::Relaxed) }
    fn set_requested_visible_types(&self, types: i32) {
        if self.requested_visible_types.load(Ordering::Relaxed) != types {
            self.requested_visible_types.store(types, Ordering::Relaxed);
        }
    }
    fn can_show_transient(&self) -> bool { self.can_show_transient }
}

/// The original anonymous WindowContainerListener. Its inward window binding
/// does not close token→listener→window→token; each actual callback promotes the
/// same window's complete escaping lease for its entire synchronous return.
struct ImeInputTargetTokenListener { window: Weak<crate::window_manager::window_state::WindowState> }
impl crate::window_manager::root_window_container::ConfigurationContainerListener for ImeInputTargetTokenListener {}
impl crate::window_manager::display_area::WindowContainerRemovalListener for ImeInputTargetTokenListener {
    fn on_removed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_visible_requested_changed(&self, visible: bool) -> Result<(), CallbackFailure> {
        let window = self.window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference();
        window.service_for_surface()?.dispatch_ime_input_target_visibility_changed(
            Some(&window.client), visible, window.token.as_activity_record()
                .map_or(false, |activity| activity.is_finishing()))
    }
}

/// One stable DisplayContent identity. Later constructor fields are assigned to
/// this allocation, not to a movable builder or a second object.
pub(in crate::window_manager) struct DisplayContent {
    object_hash:std::sync::atomic::AtomicI32,
    // Allocation promotion for the original captured `this` in queued callbacks;
    // not a hierarchy lookup, Android field or additional owner/registry.
    self_reference: Weak<DisplayContent>,
    base: Mutex<Option<RootDisplayAreaState>>,
    min_size_of_resizeable_task_dp: Mutex<Option<i32>>,
    ime_windows_container: Mutex<Option<Arc<ImeContainer>>>,
    fields_through_session: Mutex<Option<DisplayContentFieldPrefix>>,
    fields_after_session: Mutex<Option<DisplayContentPostSessionFields>>,
    root: Mutex<Option<Weak<RootWindowContainer>>>,
    attached_parent: Mutex<Option<Weak<RootWindowContainer>>>,
    window_container_listeners: Mutex<Vec<Arc<WindowContextListener>>>,
    atm: Mutex<Option<Weak<ActivityTaskManagerAuthority>>>,
    display: Mutex<Option<Display>>,
    display_id: Mutex<Option<i32>>,
    current_unique_display_id: Mutex<Option<Option<String>>>,
    off_token_acquirer: Mutex<Option<Arc<ActivityTaskSleepTokenAcquirer>>>,
    wallpaper_controller: Mutex<Option<Arc<WallpaperController>>>,
    insets_state_controller: Mutex<Option<Arc<InsetsStateController>>>,
    display_frames: Mutex<Option<Arc<Mutex<DisplayFrames>>>>,
    hold_screen_wake_lock: Mutex<Option<Arc<PowerWakeLock>>>,
    app_transition: Mutex<Option<Arc<AppTransition>>>,
    skip_app_transition_animation: AtomicBool,
    fixed_rotation_launching_app: Mutex<Option<Arc<ActivityRecord>>>,
    app_transition_controller: Mutex<Option<Arc<AppTransitionController>>>,
    unknown_app_visibility_controller: Mutex<Option<Arc<UnknownAppVisibilityController>>>,
    display_switch_transition_launcher:
        Mutex<Option<Arc<PhysicalDisplaySwitchTransitionLauncher>>>,
    remote_display_change_controller: Mutex<Option<Arc<RemoteDisplayChangeController>>>,
    pending_rotation_transition: Mutex<Option<Weak<crate::native_activity_task_manager::ActivityTaskTransition>>>,
    pointer_event_dispatcher: Mutex<Option<Arc<PointerEventDispatcher>>>,
    tap_detector: Mutex<Option<Arc<TaskTapPointerEventListener>>>,
    device_state_controller: Mutex<Option<Arc<DeviceStateController>>>,
    device_state_consumer: Mutex<Option<Arc<StateConsumer>>>,
    display_policy: Mutex<Option<Arc<DisplayPolicy>>>,
    display_rotation: Mutex<Option<Arc<DisplayRotation>>>,
    close_to_square_max_aspect_ratio: Mutex<Option<f32>>,
    window_corner_radius: Mutex<Option<f32>>,
    pinned_task_controller: Mutex<Option<Arc<PinnedTaskController>>>,
    // DisplayContent.getMetricsLogger lazily creates one instance for this display; it is
    // distinct from Policy's DisplayFoldDurationLogger and the class-static logger.
    metrics_logger: Mutex<Option<Arc<native_framework::native_metrics_logger_client::MetricsLogger>>>,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    // Original nullable ImeScreenshot, distinct from mInputMethodWindow/IME container.
    // Its capture/attach producer is not inferred from constructor nullness.
    ime_screenshot: Mutex<Option<Arc<ImeScreenshot>>>,
    magnification_spec: Mutex<Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>>,
    // Original nullable mScreenRotationAnimation object. Its positive freeze/
    // rotation constructor remains explicit at that owner, not a fake boolean
    // readiness derived from mDisplayFrozen or a Transition's state.
    screen_rotation_animation: Mutex<Option<Arc<dyn Send + Sync>>>,
    display_area_policy: Mutex<Option<Arc<DefaultDisplayAreaPolicy>>>,
    windowing_layer: Mutex<Option<Arc<SurfaceControl>>>,
    overlay_layer: Mutex<Option<Arc<SurfaceControl>>>,
    a11y_overlay_layer: Mutex<Option<Arc<SurfaceControl>>>,
    display_rotation_reversion_controller:
        Mutex<Option<Arc<DisplayRotationReversionController>>>,
    input_monitor: Mutex<Option<Arc<InputMonitor>>>,
    insets_policy: Mutex<Option<Arc<InsetsPolicy>>>,
    display_window_policy_controller_helper:
        Mutex<Option<Arc<DisplayWindowPolicyControllerHelper>>>,
    base_display_info: Mutex<DisplayContentBaseInfo>,
    system_gesture_exclusion_limit: Mutex<Option<i32>>,
    is_default_display: AtomicBool,
    // Original mDeferredRemoval: false until the deferred removeDisplay path.
    deferred_removal: AtomicBool,
    removing: AtomicBool,
    removed: AtomicBool,
    layout_needed: AtomicBool,
    pending_layout_changes: AtomicI32,
    layout_seq: AtomicI32,
    tmp_initial: AtomicBool,
    wallpaper_may_change: AtomicBool,
    last_wallpaper_visible: AtomicBool,
    // The original recursion guard, under ATMS.mGlobalLock, not a second visibility owner.
    in_ensure_activities_visible: AtomicBool,
    // DisplayContent.mFocusedApp is an ActivityRecord identity, not a focused Task ID.
    // Original mFocusedApp retains its exact Record until setFocusedApp replaces it.
    // The Record's Task/display/container reverse bindings remain inward Weak.
    focused_app: Mutex<Option<Arc<ActivityRecord>>>,
    // Original mCurrentFocus and mTmpWindow, separate from mFocusedApp and IME targets.
    current_focus: Mutex<Option<Arc<crate::window_manager::window_state::WindowState>>>,
    tmp_window: Mutex<Option<Arc<crate::window_manager::window_state::WindowState>>>,
    // Original inward IME fields share the actual WindowState allocations. Only
    // an escaping reader roots their enclosing parent tree; resident references
    // must not close DisplayContent -> WindowStateReference -> DisplayContent.
    // Embedded/non-window InputTarget production is not represented by fake null.
    ime_layering_target: Mutex<Option<Arc<crate::window_manager::window_state::WindowState>>>,
    ime_input_target: Mutex<Option<Arc<crate::window_manager::window_state::WindowState>>>,
    ime_target_token_listener_pair: Mutex<Option<(binder::SpIBinder, Arc<ImeInputTargetTokenListener>)>>,
    last_ime_input_target: Mutex<Option<Arc<crate::window_manager::window_state::WindowState>>>,
    defer_update_ime_target_count: AtomicI32,
    update_ime_requested_while_deferred: AtomicBool,
    update_ime_target: AtomicBool,
    // Original IME window is separate from its input/layering targets.
    input_method_window: Mutex<Option<Arc<crate::window_manager::window_state::WindowState>>>,
    ime_control_target: Mutex<Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>>>,
    input_method_surface_parent: Mutex<Option<Arc<SurfaceControl>>>,
    remote_insets_control_target: Mutex<Option<Arc<dyn RemoteInsetsControlTarget>>>,
    // Original mOrientationRequestingTaskDisplayArea, written by focus/ignore-policy changes.
    orientation_requesting_task_display_area: Mutex<Option<Arc<crate::window_manager::display_area::TaskDisplayArea>>>,
    // Java-zeroed DisplayContent fields. The first ready-display reconfigure writes
    // mWaitingForConfig before its transition/configuration callbacks.
    waiting_for_config: AtomicBool,
    last_has_content: AtomicBool,
    #[allow(dead_code)] // Read by later WindowState override-configuration consumers.
    current_override_configuration_changes: AtomicU32,
    in_touch_mode: AtomicBool,
    // Original per-display mSandboxDisplayApis, initially enabled.
    sandbox_display_apis: AtomicBool,
    ignore_display_cutout: AtomicBool,
    display_scaling_disabled: AtomicBool,
    #[allow(dead_code)] // Read by computeScreenAppConfiguration after onDisplayInfoChanged.
    compatible_screen_scale: Mutex<f32>,
    dont_move_to_top: AtomicBool,
    // The enabled constructor is still explicitly unpaired. No NOP policy is installed.
    display_rotation_compat_policy: Mutex<Option<Arc<dyn RotationCompatOrientationPolicy>>>,
}

impl DisplayContent {
    pub(in crate::window_manager) fn rotation_history_source(&self) -> Result<RotationHistorySource, CallbackFailure> {
        use crate::window_manager::display_area::ContainerOrientationSource::{Child, SelfContainer};
        let area = self.orientation_requesting_task_display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let requesting_area = match area {
            None => Some("none".to_utf16_vec()),
            Some(area) => {
                let default = self.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?;
                if Arc::ptr_eq(&area, &default) { None }
                else { Some(area.object_to_string_for_remote_token()?) }
            }
        };
        let (name, orientation) = match self.owner_arc()?.last_orientation_source()? {
            None => (None, -2),
            Some(SelfContainer) => {
                let value = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .orientation_container().override_orientation();
                (Some(self.name_for_focused_app()?.to_utf16_vec()), value)
            }
            Some(Child(child)) => {
                if let Some(window) = child.as_window_state() {
                    let retained = window.retained_window_reference();
                    (Some(retained.diagnostic_string()), window.requested_screen_orientation())
                } else if let Some(activity) = child.clone().as_activity_record() {
                    (Some(activity.diagnostic_string()?.to_utf16_vec()), activity.override_orientation_for_parent()?)
                } else {
                    (Some(child.area_name()), self.display_rotation_for_configuration()
                        .map_err(crate::window_manager::display_area::ordering_failure)?.last_orientation())
                }
            }
        };
        let reversion = self.display_rotation_reversion_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(RotationHistorySource { name, orientation, requesting_area,
            ignore_requests: self.get_ignore_orientation_request()?, reversion_slots: reversion.slots_copy() })
    }

    pub(in crate::window_manager) fn parent_configuration_source_for_tree(&self,member:ConfigurationContainerMember)->Result<Option<ConfigurationTreeSource>,CallbackFailure>{
        let parent=self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map(|parent|parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
            .map(|parent|ConfigurationTreeSource::new(parent,member))).transpose()
    }
    /// Actual DisplayArea/ConfigurationContainer body, with the same live parent
    /// source reacquired by the merged pass after resolving the full parent.
    fn on_configuration_changed_for_tree(&self,parent_full:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        let full=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Full);
        let last_orientation=read_configuration(&full,|fields|fields.orientation)?;
        propagate_area_configuration_base(&DisplayAreaConfigurationFields::Root(&self.base),parent_full,self as *const Self as usize,
            ||self.parent_configuration_source_for_tree(ConfigurationContainerMember::Merged))?;
        let area=DisplayAreaConfigurationFields::Root(&self.base);
        crate::window_manager::display_area::update_area_surface_position(self,&area,
            &mut||self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            &mut||self.parent_configuration_source_for_tree(ConfigurationContainerMember::Full))?;
        let service=self.window_manager_for_orientation()?;
        service.schedule_animation_locked()?;
        crate::window_manager::display_area::dispatch_area_configuration_overlay(&area)?;
        crate::window_manager::display_area::notify_area_configuration_if_changed(&area,Some(self))?;
        let policy=self.display_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(policy)=policy{
            policy.on_configuration_changed()?;
            let pinned=self.pinned_task_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let pinned=pinned.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            pinned.on_post_display_configuration_changed()?;
        }
        self.update_ime_parent()?;
        if last_orientation!=read_configuration(&full,|fields|fields.orientation)?{
            let empty=self.metrics_logger.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none();
            if empty{
                let logger=Arc::new(native_framework::native_metrics_logger_client::MetricsLogger::new());
                let retired=self.metrics_logger.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(logger);drop(retired);
            }
            let logger=self.metrics_logger.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let logger=logger.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let orientation=read_configuration(&full,|fields|fields.orientation)?;
            logger.write_phone_orientation(orientation,self.display_id_for_root()).map_err(CallbackFailure::new)?;
        }Ok(())
    }

    pub(in crate::window_manager) fn corner_radius_for_app_animation(&self) -> Result<f32, CallbackFailure> {
        self.window_corner_radius.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn with_waiting_for_drawn<R>(&self,
        read: impl FnOnce(&mut crate::window_manager::root_window_container::DrawnWindowWaitState) -> R)
        -> Result<R, CallbackFailure> {
        let value={let mut storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            storage.as_mut().map(|base|read(base.orientation_container().waiting_for_drawn()))};
        value.ok_or_else(||crate::window_manager::display_area::ordering_failure("DisplayContent superclass is not assigned during waitForAllWindowsDrawn"))
    }
}

/// Pins the original target window during the transition and owns its snapshot layer.
struct ImeScreenshot {
    target: crate::window_manager::window_state::WindowStateReference,
    surface_builder: Mutex<SurfaceControlBuilder>,
    surface: Mutex<Option<Arc<SurfaceControl>>>,
    surface_position: Mutex<Option<(i32, i32)>>,
}
impl ImeScreenshot {
    fn new(builder: SurfaceControlBuilder, target: crate::window_manager::window_state::WindowStateReference) -> Arc<Self> {
        Arc::new(Self { target, surface_builder: Mutex::new(builder), surface: Mutex::new(None),
            surface_position: Mutex::new(None) })
    }

    fn create_surface(&self, transaction: &mut Transaction,
        buffer: &native_framework::native_hardware_buffer::HardwareBuffer,
        ime: &crate::window_manager::window_state::WindowStateReference)
        -> Result<Arc<SurfaceControl>, CallbackFailure> {
        const SNAPSHOT_NAME: &str = "IME-snapshot-surface";
        let activity = self.target.activity_record()?;
        let activity_surface = activity.as_ref().and_then(|activity| activity.surface_control());
        let is_base_window = self.target.window_type() == 1;
        let parent = if is_base_window { activity_surface.clone() } else { self.target.surface_control() };
        let format = buffer.format()?;
        let mut builder = self.surface_builder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        builder.set_name(SNAPSHOT_NAME).set_blast_layer().set_format(format).set_parent_nullable(parent)
            .set_callsite("DisplayContent.attachAndShowImeScreenshotOnTarget");
        let surface = builder.build().map_err(SurfaceCreateError::into_callback_failure)?;
        drop(builder);

        let display_id = ime.display()?.map_or(-1, |display| display.display_id_for_root());
        InputMonitor::set_trusted_overlay_input_info(&surface, transaction, display_id, SNAPSHOT_NAME)?;
        transaction.set_hardware_buffer(&surface, buffer)?;
        let activity_surface = activity_surface.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transaction.set_dataspace(&activity_surface, 0x0881_0000 /* SRGB */)?;
        transaction.set_layer(&surface, 1)?;
        let frame = ime.frame_for_policy();
        let (mut x, mut y) = (frame.left, frame.top);
        if !is_base_window {
            let target_frame = self.target.frame_for_policy();
            let insets = *self.target.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            x = x.wrapping_sub(target_frame.left).wrapping_add(insets.left);
            y = y.wrapping_sub(target_frame.top).wrapping_add(insets.top);
        }
        transaction.set_position(&surface, x as f32, y as f32)?;
        *self.surface_position.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((x, y));
        Ok(surface)
    }

    fn attach_and_show(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        let display = self.target.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let task = self.target.activity_record()?.map(|activity| activity.task_for_info()).transpose()
            .map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
        let mut surface = self.surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let ime = display.input_method_window_for_insets();
        let renew = match &surface {
            Some(surface) => {
                let frame = ime.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.frame_for_policy();
                surface.width() != frame.width() || surface.height() != frame.height()
            }
            None => true,
        };
        if let Some(task) = task.filter(|task| renew && !matches!(task.activity_type_for_launch(), 2 | 3)) {
            let controller = display.service_for_window()?.snapshot_controller_for_activity()?;
            if let Some(captured) = controller.task.snapshot_ime_from_attached_task(&task)? {
                let created = (|| {
                    self.detach(transaction)?;
                    let ime = ime.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    self.create_surface(transaction, &captured.buffer, ime)
                })();
                // Transaction.setBuffer retains its own GraphicBuffer reference.
                unsafe { captured.buffer.close(); }
                let created = created?;
                *self.surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(created.clone());
                surface = Some(created);
            }
        }
        if let Some(surface) = surface.filter(|surface| surface.is_valid()) {
            let controller = display.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
            if controller.is_ime_showing() {
                transaction.show(&surface)?;
                if native_framework::native_ime_tracker::debug_ime_visibility()? {
                    use native_framework::native_event_log_client::{write_event_array, EventItem};
                    let window = ime.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let target = self.target.diagnostic_string();
                    let (x, y) = self.surface_position.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let position = format!("Point({x}, {y})");
                    let _ = write_event_array(32004, Some(&[EventItem::StringUtf16(&target),
                        EventItem::Int32(window.ime_snapshot_transit_flags()), EventItem::String(&position)]));
                }
            }
        } else {
            self.detach(transaction)?;
        }
        Ok(())
    }

    fn detach(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        let surface = self.surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(surface) = surface {
            transaction.remove(&surface)?;
            let previous = self.surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
        if native_framework::native_ime_tracker::debug_ime_visibility()? {
            let target = self.target.diagnostic_string();
            let _ = native_framework::native_event_log_client::write_event_array(32005,
                Some(&[native_framework::native_event_log_client::EventItem::StringUtf16(&target)]));
        }
        Ok(())
    }
}

impl crate::native_activity_task_manager::ActivityTaskTransitionDisplay for DisplayContent {
    fn setup_display_rotation_start(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.async_rotation_controller_for_drawing()? {
            controller.setup_start_transaction(transaction)?;
        }
        Ok(())
    }

    fn on_display_rotation_transition_finished(&self) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.async_rotation_controller_for_drawing()? {
            controller.on_transition_finished()?;
        }
        Ok(())
    }

    fn remove_ime_screenshot_for_transition(&self) -> Result<(), CallbackFailure> {
        self.remove_ime_surface_immediately()
    }

    fn abort_display_rotation_transition(&self) -> Result<(), CallbackFailure> {
        let released = self.finish_async_rotation_if_possible();
        let cleared = (|| {
            let surface = self.policy_surface_control().map_err(crate::window_manager::display_area::ordering_failure)?;
            self.lease_policy_pending_transaction().map_err(crate::window_manager::display_area::ordering_failure)?
                .transaction().unset_fixed_transform_hint(&surface)?;
            self.window_manager_for_orientation()?.schedule_animation_locked()
        })();
        released.and(cleared)
    }

    fn recheck_rotation_after_transition(&self) -> Result<(), CallbackFailure> {
        let service = self.window_manager_for_orientation()?;
        crate::native_phone_window_manager::WindowManagerFuncs::update_rotation(service.as_ref(), false, false)
    }

    fn apply_rotation_configuration_for_transition(&self) -> Result<(), CallbackFailure> {
        // A rotation can return to the last requested Configuration while
        // DisplayInfo, the physical projection and the viewport still need traversal.
        if self.is_waiting_for_config() {
            self.send_new_configuration_for_rotation()?;
        }
        Ok(())
    }

    fn transition_display_id(&self) -> i32 { self.display_id_for_root() }

    fn should_sleep_for_transition(&self) -> Result<bool, CallbackFailure> {
        self.should_sleep_for_root().map_err(crate::window_manager::display_area::ordering_failure)
    }

    fn keyguard_locked_for_transition(&self) -> Result<bool, CallbackFailure> {
        let service = self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?;
        let atm = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        Ok(atm.is_keyguard_locked_for_launch(self.display_id_for_root()))
    }

    fn screen_drawn_for_transition(&self) -> Result<bool, CallbackFailure> {
        let policy = self.display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?;
        let info = self.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        Ok(policy.screen_on_fully_for_activity_start() && info.state != 1 /* STATE_OFF */)
    }

    fn freeze_display_area_for_transition(&self, area: &crate::native_activity_task_manager::TransitionSurfaceState)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        use native_framework::native_surface_control_client::capture_layers::capture_transition_snapshot;
        let crop = Rect { left: 0, top: 0, right: area.bounds.width(), bottom: area.bounds.height() };
        let parent = area.surface.as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(captured) = capture_transition_snapshot(&parent, crop, false)? else { return Ok(None); };
        if captured.buffer.width()? <= 1 || captured.buffer.height()? <= 1 { return Ok(None); }
        let service = self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?;
        let mut builder = self.make_policy_child_surface_builder(&service)
            .map_err(SurfaceCreateError::into_callback_failure)?;
        let name = if area.flags & (1 << 5) != 0 { "DisplayContent" } else { "DisplayArea" };
        let layer = builder.set_parent(parent)
            .set_name(&format!("transition snapshot: {name}"))
            .set_callsite("Transition.ScreenshotSync")
            .set_opaque(true)
            .set_blast_layer()
            .build().map_err(SurfaceCreateError::into_callback_failure)?;
        let mut transaction = Transaction::new();
        // Metadata, secure composition and the buffer become visible in one
        // transaction. This surface never exposes the captured buffer to APPs.
        transaction.set_secure(&layer, captured.contains_secure_layers())?;
        captured.configure_screenshot_layer(&mut transaction, &layer)?;
        transaction.set_layer(&layer, i32::MAX)?.show(&layer)?;
        transaction.apply();
        transaction.close();
        unsafe { captured.buffer.close(); }
        Ok(Some(layer))
    }

    fn make_transition_root(&self, transaction: &mut Transaction,
        parent: &crate::native_activity_task_manager::TransitionRootParent)
        -> Result<Arc<native_framework::native_activity_task_manager_framework::transition_info::Root>, CallbackFailure> {
        use native_framework::native_activity_task_manager_framework::transition_info::Root;
        let service = self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?;
        let mut builder = self.make_policy_child_surface_builder(&service)
            .map_err(|error| crate::window_manager::display_area::ordering_failure(error.to_string()))?;
        let leash = builder.set_name("Transition Root").set_parent(parent.surface.clone()).set_container_layer()
            .set_callsite("Transition.calculateTransitionRoots").build()
            .map_err(|error| crate::window_manager::display_area::ordering_failure(error.to_string()))?;
        transaction.set_layer(&leash, parent.layer)?.show(&leash)?;
        Ok(Arc::new(Root { display_id: self.display_id_for_root(), leash, offset: parent.offset }))
    }

    fn assign_transition_finish_layers(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.assign_child_layers_for_display_area(transaction)
    }

    fn merge_aborted_transition(
        &self, start: &native_framework::native_surface_control_client::sdk_transaction::TransactionObject)
        -> Result<(), CallbackFailure> {
        let mut pending = self.lease_policy_pending_transaction().map_err(crate::window_manager::display_area::ordering_failure)?;
        start.with_transaction(|start| { pending.transaction().merge(start); });
        self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?
            .request_traversal_locked()
    }
}

impl crate::window_manager::window_container_sync::ContainerSync for DisplayContent {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut crate::window_manager::display_area::WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        let mut fields = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let area = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(body(area.orientation_container()))
    }

    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.policy_area_child_snapshot())
    }

    fn sync_parent(&self) -> Option<AreaParent> {
        None
    }

    fn retained_sync_member(&self) -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.owner_arc()?)
    }

    fn container_get_group(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>, CallbackFailure> {
        self.inherited_sync_group_for_child()
    }
}

impl crate::window_manager::window_container_sync::InheritedContainerSync for DisplayContent {
    fn inherited_sync_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    fn inherited_sync_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.name_for_anr()
    }
    fn inherited_sync_visibility(&self) -> Result<bool, CallbackFailure> {
        Ok(!self.removing.load(Ordering::Relaxed) && !self.removed.load(Ordering::Relaxed))
    }
    fn inherited_sync_fills_parent(&self) -> bool { true }
}

impl WindowContainerIdentity for DisplayContent {
    fn object_to_string_for_remote_token(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.display_object_text_for_anr()
    }
}

impl crate::native_activity_task_manager::ActivityTaskTransitionParticipant for DisplayContent {
    fn transition_identity(&self) -> usize {
        self as *const Self as usize
    }

    fn transition_display_id(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_id_for_root())
    }

    fn transition_contains(&self, identity: usize) -> Result<bool, CallbackFailure> {
        if self.transition_identity() == identity {
            return Ok(true);
        }
        for child in self.policy_area_child_snapshot() {
            if crate::window_manager::transition_participants::contains(child.as_ref(), identity)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn transition_promotion_parent(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>>, CallbackFailure> {
        Ok(None)
    }

    fn transition_surface_state(&self) -> Result<crate::native_activity_task_manager::TransitionSurfaceState, CallbackFailure> {
        use crate::native_activity_task_manager::{TransitionRootParent, TransitionSurfaceState};
        use crate::window_manager::window_container_sync::InheritedContainerSync;

        let (configuration, _) = self.configuration_pair_for_child()
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let parent = self.policy_surface_control().map_err(crate::window_manager::display_area::ordering_failure)?;
        let root = TransitionRootParent { surface: parent.clone(), offset: [0, 0], layer: 0 };
        Ok(TransitionSurfaceState {
            token: Some(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.transition_token()),
            surface: Some(self.transition_windowing_layer()?),
            parent_surface: Some(parent),
            ancestors: vec![root],
            bounds: configuration.window.bounds,
            finish_crop: None,
            position: (0, 0),
            order: self.prefix_order_index()?,
            rotation: configuration.window.rotation,
            windowing_mode: configuration.window.windowing_mode,
            visible: self.inherited_sync_visibility()?,
            flags: 1 << 5, // FLAG_IS_DISPLAY
            task_info: None,
        })
    }

    fn transition_sync_member(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>>, CallbackFailure> {
        Ok(Some(self.owner_arc()?))
    }

    fn commit_transition_visibility(&self, _visible: bool) -> Result<(), CallbackFailure> {
        // Transition commits ActivityRecord visibility. The display stays in its hierarchy.
        Ok(())
    }
}

impl crate::native_activity_task_manager::ActivityTaskKeyguardDisplay for DisplayContent {
    fn display_id(&self) -> i32 { self.display_id_for_root() }
    fn is_removing(&self) -> bool { self.removing.load(Ordering::Relaxed) }
    fn is_removed(&self) -> bool { self.removed.load(Ordering::Relaxed) }
    fn top_root_task_for_keyguard(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>, CallbackFailure> {
        for task in self.root_tasks_top_down()? {
            if task.is_focusable_and_visible_for_launch()? && task.windowing_mode_for_launch()? != 2 {
                return Ok(Some(task));
            }
        }
        Ok(None)
    }
    fn can_show_with_insecure_keyguard(&self) -> Result<bool, CallbackFailure> {
        self.can_show_with_insecure_keyguard_for_visibility()
    }
    fn is_sleeping_for_keyguard(&self) -> bool { self.sleeping_for_task_info() }
    fn has_wallpaper_target_for_keyguard(&self) -> Result<bool, CallbackFailure> {
        Ok(self.wallpaper_controller_for_window()?.has_wallpaper_target())
    }
    fn request_wallpaper_layout_for_keyguard(&self) { self.add_pending_layout_changes(4); }
    fn request_occlusion_transition(&self, occluded: bool,
        top: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>)
        -> Result<(), CallbackFailure> {
        // Java evaluates top.getRootTask before the original DisplayContent call.
        let trigger = if occluded {
            match top {
                Some(top) => top.task()?.map(|task| task.root_task()).transpose()?,
                None => None,
            }
        } else { None };
        let (transit, flags) = if occluded { (8, 0x1000) } else { (9, 0x2000) };
        self.prepare_app_transition(transit, flags)?;
        let trigger = trigger.map(|task| task.transition_participant()).transpose()?;
        self.transition_controller_for_activity_start()?.request_keyguard_transition_if_needed(
            transit, flags, trigger, self.owner_arc()?)
    }
    fn request_going_away_transition(&self) -> Result<(), CallbackFailure> {
        self.prepare_app_transition(7, 0)?;
        self.transition_controller_for_activity_start()?.request_keyguard_transition_if_needed(
            1, 0x100, None, self.owner_arc()?)
    }
    fn request_going_away_to_back(&self, transit_flags: i32) -> Result<(), CallbackFailure> {
        self.prepare_app_transition(7 /* TRANSIT_KEYGUARD_GOING_AWAY */, transit_flags)?;
        self.transition_controller_for_activity_start()?.request_keyguard_transition_if_needed(
            4 /* TRANSIT_TO_BACK */, transit_flags, None, self.owner_arc()?)
    }
    fn show_home_wallpaper_for_keyguard_exit(&self) -> Result<(), CallbackFailure> {
        self.wallpaper_controller_for_window()?.show_wallpaper_in_transition(true)
    }
    fn contains_unocclude_transition(&self) -> Result<bool, CallbackFailure> {
        Ok(self.app_transition_for_launch()?.contains_transit_request(9))
    }
    fn collect_keyguard_activity(&self, top: Arc<dyn ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let controller = self.transition_controller_for_activity_start()?;
        if !controller.is_collecting() { return Ok(()); }
        controller.collect_transition_participant(top.transition_participant()?, false)
    }
    fn policy_showing_dream(&self) -> Result<bool, CallbackFailure> {
        Ok(self.display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?
            .is_showing_dream())
    }
    fn is_keyguard_always_unlocked(&self) -> bool {
        self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("Native DisplayInfo assigned before Keyguard query")
            .display_info.flags & (1 << 9) != 0
    }

    fn display_info_state_for_keyguard(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?.state)
    }

    fn request_keyguard_appearing_transition(&self) -> Result<(), CallbackFailure> {
        // KeyguardController has already cleared goingAway and published its
        // other state before this original cancellation transition is requested.
        self.prepare_app_transition(3 /* TRANSIT_TO_FRONT */, 0x800 /* KEYGUARD_APPEARING */)?;
        self.transition_controller_for_activity_start()?.request_keyguard_transition_if_needed(
            3, 0x800, None, self.owner_arc()?)?;
        self.wallpaper_controller_for_window()?.show_wallpaper_in_transition(false)?;
        crate::native_activity_task_manager::ActivityTaskWindowManager::execute_app_transition_for_keyguard(
            self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?.as_ref())
    }
}

impl RootDisplayChild for DisplayContent {
    fn display_content(self: Arc<Self>) -> Arc<DisplayContent> { self }
    fn destroy_leaked_surfaces(&self) -> Result<bool, CallbackFailure> {
        DisplayContent::destroy_leaked_surfaces(self)
    }
    fn update_focused_window_locked(&self, mode: i32, update_input_windows: bool,
        top_focused_display_id: i32) -> Result<bool, CallbackFailure> {
        DisplayContent::update_focused_window_locked(self, mode, update_input_windows,
            top_focused_display_id)
    }
    fn current_focused_window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.current_focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        window.map(|window| window.reference())
    }
    fn focused_app_for_root(&self) -> Option<Arc<ActivityRecord>> {
        self.focused_activity_for_record()
    }
    fn ensure_activity_visibility_for_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        DisplayContent::ensure_activity_visibility_for_finish(self, notify_clients)
    }
    fn ensure_activity_visibility(&self, starting: Option<&Arc<ActivityRecord>>, changes: i32,
        preserve_windows: bool, notify_clients: bool) -> Result<(), CallbackFailure> {
        DisplayContent::ensure_activity_visibility(self, starting, changes, preserve_windows, notify_clients)
    }
    fn contains_window_token_for_record(&self, record: &Arc<ActivityRecord>)
        -> Result<bool, String> {
        DisplayContent::contains_window_token_for_record(self, record)
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn RootWindowState) -> Result<bool, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        crate::window_manager::display_area::visit_windows_top_to_bottom(
            self.policy_area_child_snapshot(), callback)
    }
    fn focused_root_task_for_launch(&self)
        -> Result<Option<Arc<crate::window_manager::task::Task>>, CallbackFailure> {
        self.focused_root_task()
    }
    fn visible_requested(&self) -> Result<bool, String> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(RootDisplayAreaState::visible_requested)
            .ok_or_else(|| "DisplayContent RootDisplayArea not assigned".to_owned())
    }
    fn display_id(&self) -> i32 {
        self.display_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .expect("DisplayContent mDisplayId assigned before Root.addChild")
    }

    fn pending_layout_changes_for_animator(&self) -> i32 {
        self.pending_layout_changes.load(Ordering::Relaxed)
    }
    fn check_app_transition_for_placement(&self) -> Result<(), CallbackFailure> {
        DisplayContent::check_app_transition_for_placement(self)
    }

    fn pointer_display_state_and_mode(&self) -> Result<(i32, i32), String> {
        let state = self.display_info_for_policy()?.state;
        let mode = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent RootDisplayArea is not assigned")?
            .configuration().window.windowing_mode;
        Ok((state, mode))
    }

    fn is_private(&self) -> Result<bool, String> { self.is_private() }

    fn ime_policy(&self) -> Result<i32, String> {
        if !self.is_trusted()? { return Ok(1); } // DISPLAY_IME_POLICY_FALLBACK_DISPLAY
        if self.display_id() == DEFAULT_DISPLAY {
            return Ok(0); // DISPLAY_IME_POLICY_LOCAL
        }
        Err("DisplayWindowSettings secondary-display IME policy is unfinished".into())
    }

    fn update_system_gesture_exclusion_limit(&self) -> binder::Result<()> {
        self.update_system_gesture_exclusion_limit_from_manager().map_err(|error|
            native_framework::native_binder_death::failure::callback_failure_to_status(error.into_callback_failure()))
    }

    fn update_rotation_unchecked_for_policy(&self) -> Result<bool, CallbackFailure> {
        let rotation = self.display_rotation_if_assigned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        rotation.update_rotation_unchecked(false)
    }

    fn rotation_configuration_deferred(&self) -> Result<bool, CallbackFailure> {
        Ok(self.remote_display_change_for_rotation()?.is_waiting_for_remote_display_change()
            || self.transition_controller_for_activity_start()?.is_collecting())
    }

    fn set_layout_needed_for_policy(&self) {
        self.layout_needed.store(true, Ordering::Relaxed);
    }

    fn send_new_configuration_for_policy(&self) -> Result<(), PlacementError> {
        if !self.is_ready_for_window_context()? { return Ok(()); }
        let remote = self.remote_display_change_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent RemoteDisplayChangeController is not assigned")?;
        if remote.is_waiting_for_remote_display_change() { return Ok(()); }
        let root = self.attached_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent has no Root parent for sendNewConfiguration")?
            .upgrade().ok_or("DisplayContent Root parent was released")?;
        let service = root.window_manager_service()
            .ok_or("WMS released before sendNewConfiguration")?;
        service.cancel_recents_animation_for_display_change_if_active()?;
        let mut values = Configuration::default();
        self.compute_screen_configuration_for_initial_ready(&mut values)?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent ATMS is not assigned")?
            .upgrade().ok_or("ATMS released before sendNewConfiguration")?;
        let config_updated = atm.update_default_display_override_configuration(
            &mut values, self.display_id_for_root())
            .map_err(PlacementError::from)?;
        if config_updated { return Ok(()); }
        let pending = self.take_pending_rotation_transition();
        let applied = (|| {
            self.clear_fixed_rotation_launching_app()?;
            if self.waiting_for_config.swap(false, Ordering::Relaxed) {
                service.set_last_finished_freeze_source("config-unchanged");
                self.layout_needed.store(true, Ordering::Relaxed);
                service.perform_surface_placement_locked()?;
            }
            Ok(())
        })();
        let ready = pending.map_or(Ok(()), |pending| {
            self.transition_controller_for_activity_start()?
                .complete_display_configuration(&pending, applied.is_ok())
                .map_err(PlacementError::from)
        });
        applied.and(ready)
    }

    fn reconfigure_display_locked(&self, root: &RootWindowContainer,
        service: &WindowManagerService) -> Result<(), PlacementError> {
        if !self.is_ready_for_window_context()? { return Ok(()); }
        self.configure_display_policy(root, service)?;
        self.layout_needed.store(true, Ordering::Relaxed);
        let mut config_changed = self.update_orientation_for_initial_ready()?;
        let current = self.configuration_pair_for_child()?.0;
        // Java mutates the retained final mTmpConfiguration, not a throwaway result.
        // The outer WMS global monitor prevents a second reconfigure, while this
        // separate Mutex must be released across computeScreenConfiguration's own
        // DisplayContent field reads. Always put the partially written value back,
        // including when a downstream owner reports an error.
        let mut temporary = {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or("DisplayContent fields are not assigned")?;
            std::mem::take(&mut fields.tmp_configuration)
        };
        temporary.clone_from(&current); // mTmpConfiguration.setTo(currentDisplayConfig)
        let computed = self.compute_screen_configuration_for_initial_ready(&mut temporary);
        let changes = if computed.is_ok() { current.diff(&temporary) } else { 0 };
        let surface_geometry_unchanged = current.window.bounds == temporary.window.bounds
            && current.window.rotation == temporary.window.rotation;
        self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or("DisplayContent fields are not assigned")?
            .tmp_configuration = temporary;
        computed?;
        config_changed |= changes != 0;
        if config_changed {
            self.waiting_for_config.store(true, Ordering::Relaxed);
            let transition = self.base.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or("DisplayContent RootDisplayArea is not assigned")?
                .transition_controller();
            let configuration_transition = if transition.is_shell_transitions_enabled() {
                self.collect_display_configuration(&transition, changes, surface_geometry_unchanged)?
            } else if self.last_has_content.load(Ordering::Relaxed) {
                return Err("WMS.startFreezingDisplay for a content-bearing display is unfinished".into());
            } else { None };
            let updated = self.send_new_configuration_for_policy();
            let ready = configuration_transition.as_ref().map_or(Ok(()), |configuration_transition|
                transition.complete_display_configuration(configuration_transition, updated.is_ok()));
            updated?;
            ready?;
        }
        service.perform_surface_placement_locked().map_err(PlacementError::from)
    }

    fn on_merged_configuration_for_parent(&self)->Result<(),CallbackFailure>{
        let parent=self.parent_configuration_source_for_tree(ConfigurationContainerMember::Merged)?;
        merge_area_configuration(&DisplayAreaConfigurationFields::Root(&self.base),parent.as_ref())
    }
    fn dispatch_root_configuration(&self, config: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        if !self.is_default_display.load(Ordering::Relaxed) {
            return Err(crate::window_manager::display_area::ordering_failure(
                "Root secondary-display configuration dispatch is unfinished"));
        }
        self.perform_display_override_config_update_from_fields(config).map(|_| ())
    }

    fn for_all_windows_bottom_to_top(
        &self, callback: &mut dyn FnMut(&dyn RootWindowState) -> binder::Result<()>,
    ) -> binder::Result<()> {
        for child in self.policy_area_child_snapshot() {
            child.for_all_windows_bottom_to_top(&mut |window| {
                callback(window).map_err(
                    native_framework::native_binder_death::failure::status_to_callback_failure)?;
                Ok(false)
            }).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        }
        Ok(())
    }

    fn for_all_windows_bottom_to_top_callback(&self,
        callback: &mut dyn FnMut(&dyn RootWindowState) -> Result<bool, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        let mut index = 0;
        loop {
            let children = self.policy_area_child_snapshot();
            if index >= children.len() { break; }
            let child = Arc::clone(&children[index]);
            drop(children);
            if child.for_all_windows_bottom_to_top(callback)? { return Ok(true); }
            index += 1;
        }
        Ok(false)
    }
}

impl DefaultDisplayContentInfo for DisplayContent {
    fn display(&self) -> Result<Display, String> {
        self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mDisplay is not assigned".to_owned())
    }

    fn display_rotation(&self) -> Result<Arc<dyn DefaultDisplayRotation>, String> {
        self.display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
            .map(|rotation| -> Arc<dyn DefaultDisplayRotation> { rotation })
            .ok_or("DisplayContent mDisplayRotation is not assigned".to_owned())
    }
}

/// The separately allocated DisplayArea.Tokens child created by the first
/// nontrivial DisplayContent field initializer, not an alias for its parent.
pub(in crate::window_manager) struct ImeContainer {
    sync_owner: Weak<Self>,
    object_hash: AtomicI32,
    base: Mutex<Option<ImeContainerState>>,
    parent: Mutex<Option<AreaParent>>,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    window_context_listeners: Mutex<Vec<Arc<WindowContextListener>>>,
    process_configuration_listeners: Mutex<Vec<Arc<ImeProcessConfigurationListener>>>,
}

impl WindowContainerIdentity for ImeContainer {
    fn object_to_string_for_remote_token(&self)->Result<Vec<u16>,CallbackFailure>{
        let name={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            storage.as_ref().map(|base|base.name().to_owned())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let hash=native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash);
        Ok(format!("{name}@{hash}").to_utf16_vec())
    }
}

// Same original WPC ConfigurationContainerListener in the real ordered list.
// The WPC roots this container; its inward callback does not close a native cycle.
struct ImeProcessConfigurationListener {
    process: Weak<crate::native_activity_task_manager::ActivityTaskWindowProcessController>,
}
impl crate::window_manager::root_window_container::ConfigurationContainerListener for ImeProcessConfigurationListener {
    fn on_merged_override_configuration_changed(&self, configuration: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        self.process.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "ImeContainer WPC listener lost its process before unregister"))?
            .on_merged_override_configuration_changed(configuration)
    }
}

impl crate::native_activity_task_manager::ActivityTaskDisplayAreaConfiguration for ImeContainer {
    fn contains_process_listener(&self,
        process: &crate::native_activity_task_manager::ActivityTaskWindowProcessController) -> bool {
        self.process_configuration_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|listener| std::ptr::eq(listener.process.as_ptr(), process))
    }
    fn register_process_listener(&self,
        process: Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure> {
        let listener = {
            let mut listeners = self.process_configuration_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|listener| std::ptr::eq(listener.process.as_ptr(), Arc::as_ptr(&process))) {
                return Ok(());
            }
            let listener = Arc::new(ImeProcessConfigurationListener { process: Arc::downgrade(&process) });
            listeners.push(listener.clone());
            listener
        };
        self.with_configuration_container_fields(&mut|fields|fields.add_change_listener(listener.clone()))?;
        // Requested-override callback is inherited empty; merged dispatch is synchronous.
        process.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Merged))
    }
    fn unregister_process_listener(&self,
        process: &crate::native_activity_task_manager::ActivityTaskWindowProcessController)
        -> Result<(), CallbackFailure> {
        let removed = {
            let mut listeners = self.process_configuration_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|listener| std::ptr::eq(listener.process.as_ptr(), process))
                .map(|index| listeners.remove(index))
        };
        if let Some(listener) = removed {
            let retired = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .orientation_container().remove_configuration_listener(Arc::as_ptr(&listener).cast::<()>());
            drop(retired);
        }
        Ok(())
    }
}

impl ImeContainer {
    fn assign_ime_relative_layer(&self, transaction: &mut Transaction,
        relative: Arc<SurfaceControl>, layer: i32, force: bool) -> Result<(), CallbackFailure> {
        if !self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.needs_layer() {
            return Ok(());
        }
        crate::window_manager::display_area::assign_container_relative_layer(self, transaction, relative, layer, force)?;
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_needs_layer(false);
        Ok(())
    }
    pub(in crate::window_manager) fn display_for_window_context(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .orientation_container().display_content().map_err(crate::window_manager::display_area::ordering_failure)
    }

    pub(in crate::window_manager) fn register_window_context_listener(&self, listener: Arc<WindowContextListener>, dispatch: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut listeners = self.window_context_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) { return Ok(()); }
            listeners.push(listener.clone());
        }
        self.with_configuration_container_fields(&mut|fields|fields.add_change_listener(listener.clone()))?;
        if dispatch {
            listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Resolved));
            listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Merged))?;
            listener.on_display_changed()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn unregister_window_context_listener(&self, listener: &Arc<WindowContextListener>)
        -> Result<(), CallbackFailure> {
        let identity = Arc::as_ptr(listener).cast::<()>();
        let retired = {
            let mut listeners = self.window_context_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry| Arc::ptr_eq(entry, listener)).map(|index| listeners.remove(index))
        };
        let configuration = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .orientation_container().remove_configuration_listener(identity);
        drop(retired);
        drop(configuration);
        Ok(())
    }

    pub(in crate::window_manager) fn is_visible_for_layering(&self) -> Result<bool, CallbackFailure> {
        fn visible(container: &dyn DisplayAreaObject) -> Result<bool, CallbackFailure> {
            if let Some(window) = container.as_window_state() { return Ok(window.is_visible()); }
            let count = container.animation_children()?.len();
            for index in (0..count).rev() {
                let child = container.animation_children()?.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if visible(child.as_ref())? { return Ok(true); }
            }
            Ok(false)
        }
        // Inherits WindowContainer.isVisible, not requested visibility nor
        // ImeContainer.forAllWindows' separate target/frozen filtering override.
        visible(self)
    }
    pub(in crate::window_manager) fn child_snapshot(&self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("ImeContainer superclass assigned").child_snapshot()
    }
    pub(in crate::window_manager) fn configuration_pair(&self) -> Result<(Configuration, Configuration), String> {
        let mut fields = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let container = fields.as_mut().ok_or("ImeContainer superclass not assigned")?.orientation_container();
        Ok((container.full_configuration(), container.merged_override_configuration().clone()))
    }

    pub(in crate::window_manager) fn configuration_reference(&self)
        -> Result<native_framework::native_configuration::ConfigurationReference, CallbackFailure> {
        let mut fields = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "ImeContainer superclass not assigned"))?.orientation_container()
            .full_configuration_reference())
    }
    pub(in crate::window_manager) fn sync_state(&self) -> Result<i32, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().sync_state())
    }
    pub(in crate::window_manager) fn adjust_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.adjust_local_tree_weight(delta)?;
        if let Some(parent) = self.parent_for_ordering() { parent.adjust_tree_weight(delta)?; }
        Ok(())
    }
    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        let visible = crate::window_manager::display_area::visibility_after_child_change(child, |read| {
            let mut fields = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_container());
            Ok(())
        })?;
        let changed = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().set_visible_requested(visible);
        if changed {
            if let Some(parent) = self.parent_for_ordering() { parent.on_child_visible_requested_changed(Some(self))?; }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self, requesting: Option<&Arc<crate::window_manager::activity_record::ActivityRecord>>)
        -> Result<bool, CallbackFailure> {
        let orientation = requesting.map_or(Ok(-2), |record| record.override_orientation_for_parent())?;
        let policy = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_policy();
        if policy.should_ignore(orientation)? { return Ok(false); }
        self.parent_for_ordering().map_or(Ok(false), |parent| parent.on_descendant_orientation_changed(requesting))
    }
    pub(in crate::window_manager) fn position_child_for_launch(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let adjusted = crate::window_manager::display_area::display_area_child_position(&self.child_snapshot(), &child, position)?;
        let (changed, parent_position, children) = {
            let mut fields = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (changed, parent_position) = fields.orientation_container().position_child(&child, adjusted)?;
            (changed, parent_position, fields.child_snapshot())
        };
        if changed { crate::window_manager::display_area::check_display_area_child_order(crate::window_manager::display_area::DisplayAreaType::AboveTasks, &children, &child)?; }
        if including_parents {
            if let (Some(parent), Some(position)) = (self.parent_for_ordering(), parent_position) {
                parent.position_child(self.clone(), position, true)?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn add_window_token_child(self: &Arc<Self>, token: &Arc<crate::window_manager::window_token::WindowToken>,
        display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        let service = display.service_for_window()?;
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        let layer = policy.window_layer_from_type(token.window_type()?, true, false);
        let mut position = self.child_snapshot().len();
        for index in 0..position {
            let child = self.child_snapshot().get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let child = child.as_non_activity_window_token().ok_or_else(||
                crate::window_manager::display_area::ordering_failure("Tokens comparator reached a non-WindowToken child"))?;
            if layer < policy.window_layer_from_type(child.window_type()?, true, false) {
                position = index; break;
            }
        }
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().insert_child(token.clone(), position as i32);
        token.set_parent(AreaParent::ImeContainer(Arc::downgrade(self)))?;
        self.adjust_tree_weight(token.tree_weight()?)?;
        self.on_child_visible_requested_changed(Some(token.as_ref()))?;
        let child: Arc<dyn DisplayAreaObject> = token.clone();
        crate::window_manager::display_area::check_display_area_child_order(crate::window_manager::display_area::DisplayAreaType::AboveTasks,
            &self.child_snapshot(), &child)?;
        token.on_parent_changed_for_ime(self, display)
    }
    pub(in crate::window_manager) fn remove_window_token_child(&self, token: &Arc<crate::window_manager::window_token::WindowToken>)
        -> Result<(), CallbackFailure> {
        let removed = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().remove_child(token.as_ref())
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("removeChild WindowToken is not a child of ImeContainer"))?;
        self.adjust_tree_weight(token.tree_weight()?.wrapping_neg())?;
        self.on_child_visible_requested_changed(None)?;
        let child: Arc<dyn DisplayAreaObject> = token.clone();
        crate::window_manager::display_area::check_display_area_child_order(crate::window_manager::display_area::DisplayAreaType::AboveTasks,
            &self.child_snapshot(), &child)?;
        token.clear_parent()?;
        drop(removed);
        Ok(())
    }
    fn for_all_windows_force(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>, top_to_bottom: bool) -> Result<bool, CallbackFailure> {
        let count = self.animation_children()?.len();
        if top_to_bottom {
            for index in (0..count).rev() {
                let child = self.animation_children()?.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if child.for_all_windows_top_to_bottom(callback)? { return Ok(true); }
            }
        } else {
            for index in 0..count {
                let child = self.animation_children()?.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if child.for_all_windows_bottom_to_top(callback)? { return Ok(true); }
            }
        }
        Ok(false)
    }
    fn new(service: &Arc<WindowManagerService>, atm: &ActivityTaskManagerAuthority) -> Arc<Self> {
        let ime = Arc::new_cyclic(|owner| Self {
            sync_owner: owner.clone(),
            object_hash: AtomicI32::new(0),
            base: Mutex::new(None),
            parent: Mutex::new(None),
            surface_control: Mutex::new(None),
            window_context_listeners: Mutex::new(Vec::new()),
            process_configuration_listeners: Mutex::new(Vec::new()),
        });
        let parent = ImeContainerState::new(&ime, service, atm);
        *ime.base
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parent);
        ime
    }
}

impl crate::window_manager::display_area::MagnificationContainer for ImeContainer {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>), CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .magnification_state())
    }
    fn replace_magnification_spec(&self,
        specification: Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>)
        -> Result<Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .replace_magnification_spec(specification))
    }
}

impl crate::window_manager::window_container_sync::ContainerSync for ImeContainer {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut crate::window_manager::display_area::WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        let mut fields = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let area = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(body(area.orientation_container()))
    }

    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }

    fn sync_parent(&self) -> Option<AreaParent> {
        self.parent_for_ordering()
    }

    fn retained_sync_member(&self) -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.sync_owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}

impl crate::window_manager::window_container_sync::InheritedContainerSync for ImeContainer {
    fn inherited_sync_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    fn inherited_sync_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.object_to_string_for_remote_token()
    }
    fn inherited_sync_visibility(&self) -> Result<bool, CallbackFailure> {
        self.visible_requested().map_err(crate::window_manager::display_area::ordering_failure)
    }
    fn inherited_sync_fills_parent(&self) -> bool { true }
}

impl DisplayAreaObject for ImeContainer {
    fn unfreeze_for_child_visibility(&self) -> Result<(), CallbackFailure> {
        crate::window_manager::display_area::unfreeze_for_child_visibility(|read| {
            let mut fields = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_container());
            Ok(())
        })
    }
    fn as_ime_container(self: Arc<Self>) -> Option<Arc<Self>> { Some(self) }
    fn handles_orientation_change(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        let policy = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .orientation_policy();
        if policy.should_ignore(orientation)? { return Ok(false); }
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.handles_orientation_change(orientation))
    }
    fn assign_layer(&self, transaction: &mut Transaction, layer: i32)
        -> Result<(), CallbackFailure> {
        if !self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.needs_layer() {
            return Ok(());
        }
        crate::window_manager::display_area::assign_container_layer(self, transaction, layer)?;
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_needs_layer(false);
        Ok(())
    }
    fn update_above_insets_state(&self, above: &Arc<Mutex<InsetsState>>,
        from_parent: Option<crate::window_manager::display_area::LocalInsetsSources>,
        changed: &mut Vec<crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .orientation_container().display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.has_ime_layering_target() && !display.service_for_window()?
            .display_frozen_for_placement() { return Ok(()); }
        crate::window_manager::display_area::update_above_insets_state_superclass(self, above, from_parent, changed)
    }
    fn local_insets_sources(&self) -> Result<Option<crate::window_manager::display_area::LocalInsetsSources>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .orientation_container().local_insets_sources())
    }
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        // Original ImeContainer.getOrientation never contributes its WindowStates or source.
        let policy = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .orientation_policy();
        Ok(if policy.should_ignore(candidate)? { -2 } else { candidate })
    }
    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    fn last_orientation_source(self: Arc<Self>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let source = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .orientation_source();
        crate::window_manager::display_area::deepest_orientation_source(self, source)
    }
    fn tree_weight(&self) -> Result<i32, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .tree_weight())
    }
    fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .adjust_tree_weight(delta);
        Ok(())
    }
    fn layer_state(&self) -> Result<crate::window_manager::display_area::ContainerLayerState, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .layer_state())
    }
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .commit_layer(layer))
    }
    fn commit_relative_layer(&self, layer: i32, relative: Arc<SurfaceControl>)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().commit_relative_layer(layer, relative))
    }
    fn is_self_animating(&self, _flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .is_surface_animating(types))
    }
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .child_snapshot())
    }
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure> {
        Ok(crate::window_manager::display_area::child_at(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("IME superclass not assigned"))?
            .children(), index))
    }
    fn prepare_surfaces(&self) -> Result<(), CallbackFailure> {
        let children = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .prepare_surface_children();
        for child in children { child.prepare_surfaces()?; }
        Ok(())
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .orientation_container().display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.has_ime_layering_target() && !display.service_for_window()?
            .display_frozen_for_placement() { return Ok(false); }
        let children = self.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(ImeContainerState::child_snapshot)
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "ImeContainer superclass not assigned"))?;
        crate::window_manager::display_area::visit_windows_top_to_bottom(children, callback)
    }
    fn for_all_windows_bottom_to_top(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        let display = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .orientation_container().display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.has_ime_layering_target() && !display.service_for_window()?
            .display_frozen_for_placement() { return Ok(false); }
        self.for_all_windows_force(callback, false)
    }
    fn parent_for_ordering(&self) -> Option<AreaParent> {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn window_configuration_for_ordering(&self)
        -> Result<native_framework::WindowConfiguration, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(ImeContainerState::window_configuration_for_ordering)
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))
    }
    fn is_attached(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map_or(Ok(false), |parent| parent.is_attached())
    }
    fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            if !parent.is_focusable()? { return Ok(false); }
        }
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(ImeContainerState::local_is_focusable)
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))
    }
    fn visible_requested(&self) -> Result<bool, String> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(ImeContainerState::visible_requested)
            .ok_or_else(|| "ImeContainer superclass not assigned".to_owned())
    }

    fn area_name(&self) -> Vec<u16> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("ImeContainer superclass assigned").name().to_utf16_vec()
    }

    fn area_type(&self) -> Result<crate::window_manager::display_area::DisplayAreaType, CallbackFailure> {
        Ok(crate::window_manager::display_area::DisplayAreaType::AboveTasks)
    }

    fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
    }

    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let reference = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().pending_transaction_reference();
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
        let pending = {
            let mut state = self.base.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "ImeContainer superclass not assigned"))?;
            state.set_display_content(display);
            state.pending_transaction()
        };
        display.merge_local_pending_transaction(pending)?;
        for child in self.child_snapshot().into_iter().rev() { child.on_display_changed(display)?; }
        let count = self.window_context_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.window_context_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_display_changed()?;
        }
        Ok(())
    }

    fn update_organizers(&self) -> Result<(), CallbackFailure> {
        let candidate = self.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ImeContainer superclass not assigned"))?
            .organizer_candidate();
        crate::window_manager::display_area::DisplayAreaState::query_existing_organizer(candidate)
            .map_err(crate::window_manager::display_area::ordering_failure)
    }

    fn on_merged_configuration_for_parent(&self)->Result<(),CallbackFailure>{
        let parent=self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose()?;
        merge_area_configuration(&DisplayAreaConfigurationFields::Ime(&self.base),parent.as_ref())
    }
    fn on_configuration_changed(&self,parent_full:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        propagate_area_configuration_base(&DisplayAreaConfigurationFields::Ime(&self.base),parent_full,self as *const Self as usize,
            ||self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose())?;
        let area=DisplayAreaConfigurationFields::Ime(&self.base);
        crate::window_manager::display_area::update_area_surface_position(self,&area,
            &mut||self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            &mut||self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Full)).transpose())?;
        let service={let fields=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.animation_service())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        service.schedule_animation_locked()?;
        crate::window_manager::display_area::dispatch_area_configuration_overlay(&area)?;
        crate::window_manager::display_area::notify_area_configuration_if_changed(&area,None)?;
        Ok(())
    }
}

impl crate::native_activity_task_manager::OrganizedDisplayArea for DisplayContent {
    fn feature_id(&self) -> Result<i32, CallbackFailure> { self.root_display_area_feature_id() }
    fn display_id(&self) -> Result<i32, CallbackFailure> { Ok(self.display_id_for_root()) }
    fn organizer(&self) -> Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(RootDisplayAreaState::organizer)
    }
    fn set_organizer(&self,
        next: Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference>,
        skip: bool) -> Result<(), CallbackFailure> {
        let old = self.organizer();
        if match (&old, &next) { (None, None) => true,
            (Some(old), Some(next)) => old.binder() == next.binder(), _ => false } { return Ok(()); }
        if !self.is_trusted().map_err(crate::window_manager::display_area::ordering_failure)? {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Don't organize or trigger events for unavailable or untrusted display.".to_utf16_vec())));
        }
        // Commit before migration/vanished. No RootDisplayArea field guard crosses
        // libgui, the controller callback or release of the previous interface.
        let (controller, retired) = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.replace_organizer(next);
        drop(retired);
        if let Some(old) = old {
            self.migrate_organized_root_surface()?;
            controller.vanished(&old, self)?;
        }
        if !skip { if let Some(current) = self.organizer() { controller.appeared(&current, self)?; } }
        Ok(())
    }
    fn info(&self) -> Result<Arc<native_framework::native_display_area_info::DisplayAreaInfo>, CallbackFailure> {
        let id = self.display_id_for_root();
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.info_for_organizer(id))
    }
    fn leash(&self, callsite: &str) -> Result<Arc<SurfaceControl>, CallbackFailure> {
        let surface = self.policy_surface_control().map_err(crate::window_manager::display_area::ordering_failure)?;
        SurfaceControl::copy_of(&surface, callsite)
    }
    fn trusted(&self) -> Result<bool, CallbackFailure> {
        self.is_trusted().map_err(crate::window_manager::display_area::ordering_failure)
    }
    fn name(&self) -> Vec<u16> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent RootDisplayArea assigned").name().to_utf16_vec()
    }
}

impl DisplayContent {
    fn notify_root_display_area_configuration(&self) -> Result<(), CallbackFailure> {
        let changed = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.changed_organizer();
        if let Some((controller, organizer)) = changed { controller.changed(&organizer, self)?; }
        Ok(())
    }
    // Original DisplayContent override, not WindowContainer/TDA migration:
    // retain the policy/tree and overlay allocations, recreate the root surface,
    // and reparent the same immediate children on the actual sync Transaction.
    fn migrate_organized_root_surface(&self) -> Result<(), CallbackFailure> {
        let old = self.policy_surface_control().map_err(crate::window_manager::display_area::ordering_failure)?;
        let sync = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().sync_transaction_reference();
        let sync = sync.owner()?;
        let mut lease = PendingTransactionLease::new(sync).map_err(crate::window_manager::display_area::ordering_failure)?;
        let transaction = lease.transaction();
        transaction.remove(&old)?;
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().reset_removed_surface_position();
        let service = self.window_manager_for_orientation()?;
        let same = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.name().to_owned();
        let mut builder = self.make_policy_child_surface_builder(&service)
            .map_err(SurfaceCreateError::into_callback_failure)?;
        let surface = builder.set_opaque(true).set_container_layer().set_callsite("DisplayContent")
            .set_name(&name).set_container_layer().build().map_err(SurfaceCreateError::into_callback_failure)?;
        let retired = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(surface.clone());
        drop(retired);
        let policy = self.display_area_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root_surface = if let Some(windowing) = policy.windowed_magnification_root_surface(&same) {
            let retired = self.windowing_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(windowing.clone());
            drop(retired);
            transaction.reparent(&windowing, &surface)?;
            surface
        } else {
            let retired = self.windowing_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(surface.clone());
            drop(retired);
            let root = builder.set_name("RootWrapper").build().map_err(SurfaceCreateError::into_callback_failure)?;
            let retired = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(root.clone());
            drop(retired);
            transaction.reparent(&surface, &root)?.show(&surface)?;
            root
        };
        let overlay = self.overlay_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let overlay = if let Some(overlay) = overlay { transaction.reparent(&overlay, &root_surface)?; overlay } else {
            let overlay = builder.set_name("Display Overlays").set_parent(root_surface.clone()).build()
                .map_err(SurfaceCreateError::into_callback_failure)?;
            let retired = self.overlay_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(overlay.clone());
            drop(retired); overlay
        };
        let a11y = self.a11y_overlay_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let a11y = if let Some(a11y) = a11y { transaction.reparent(&a11y, &root_surface)?; a11y } else {
            let a11y = builder.set_name("Accessibility Overlays").set_parent(root_surface.clone()).build()
                .map_err(SurfaceCreateError::into_callback_failure)?;
            let retired = self.a11y_overlay_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(a11y.clone());
            drop(retired); a11y
        };
        transaction.set_layer(&root_surface, 0)?.set_layer_stack(&root_surface, self.display_id_for_root())?
            .show(&root_surface)?.set_layer(&overlay, i32::MAX)?.show(&overlay)?
            .set_layer(&a11y, i32::MAX - 1)?.show(&a11y)?;
        let mut index = 0;
        loop {
            let child = self.policy_area_child_snapshot().get(index).cloned();
            let Some(child) = child else { break; };
            index += 1;
            if let Some(surface) = child.surface_control() { transaction.reparent(&surface, &root_surface)?; }
        }
        service.schedule_animation_locked()?;
        Ok(())
    }
}

impl crate::window_manager::display_area::MagnificationContainer for DisplayContent {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.policy_area_child_snapshot())
    }
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>), CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.magnification_state())
    }
    fn replace_magnification_spec(&self,
        specification: Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>)
        -> Result<Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .replace_magnification_spec(specification))
    }
}

impl DisplayContent {
    pub(in crate::window_manager) fn owner_arc(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn transition_windowing_layer(&self) -> Result<Arc<SurfaceControl>, CallbackFailure> {
        self.windowing_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn set_ime_input_target_for_window(&self,
        target: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        let previous = self.ime_target_token_listener_pair.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some((token, listener)) = previous {
            if let Some(token) = self.window_token_for_add(Some(&token))? {
                let token = crate::window_manager::window_token::WindowTokenReference::from_container(token)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                token.unregister_window_container_listener(&listener)?;
            }
            let retired = self.ime_target_token_listener_pair.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
        }
        let retired = std::mem::replace(&mut *self.ime_input_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), target.map(|window| window.window.clone()));
        drop(retired);
        if let Some(target) = target {
            let listener = Arc::new(ImeInputTargetTokenListener { window: Arc::downgrade(&target.window) });
            *self.ime_target_token_listener_pair.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some((target.token.binder()?, listener.clone()));
            target.token.register_window_container_listener(listener)?;
            self.service_for_window()?.dispatch_ime_input_target_visibility_changed(
                Some(&target.client), target.is_visible(), false)?;
        }
        let owner = self.pending_transaction_for_container()?;
        let mut pending = PendingTransactionLease::new(owner).map_err(crate::window_manager::display_area::ordering_failure)?;
        let target = self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let can_screenshot = match target { None => true, Some(target) => !target.is_secure_locked()? };
        let ime = self.ime_windows_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let surface = ime.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let refreshed = if let Some(surface) = surface {
            pending.transaction().set_secure(&surface, !can_screenshot)?;
            true
        } else { false };
        drop(pending);
        if refreshed { self.service_for_window()?.request_traversal_locked()?; }
        Ok(())
    }

    pub(in crate::window_manager) fn update_ime_input_and_control_target(&self,
        target: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        let same = match (self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref(), target) {
            (None, None) => true,
            (Some(old), Some(target)) => Arc::ptr_eq(old, &target.window),
            _ => false,
        };
        if same { return Ok(()); }
        self.set_ime_input_target_for_window(target)?;
        let controller = self.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        let notify = controller.raw_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_source_or_default_visible(native_framework::native_insets_source_client::ID_IME, 8);
        controller.update_above_insets_state(notify)?;
        let control = self.ime_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let remote = self.remote_insets_control_target();
        let same_remote = match (control.as_ref(), remote.as_ref()) {
            (None, None) => true,
            (Some(control), Some(remote)) => control.identity() == remote.identity(),
            _ => false,
        };
        let force_parent = if same_remote {
            let parent = self.input_method_surface_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(parent) = parent {
                let ime = self.ime_windows_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let ime_parent = ime.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let surface = ime_parent.surface_for_child()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                !parent.is_same_surface(&surface)
            } else { false }
        } else { false };
        self.update_ime_control_target(force_parent)
    }

    fn compute_ime_control_target(&self)
        -> Result<Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>>, CallbackFailure> {
        let input = self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(input) = input else { return Ok(None); };
        let controlled_by_app = input.should_control_ime()?;
        let remote = self.remote_insets_control_target();
        if !controlled_by_app && remote.is_some() { return Ok(remote.map(|remote| remote.as_control_target())); }
        let host = self.ime_host_or_fallback(input.as_ref())?;
        let same_remote = match (host.as_ref(), remote.as_ref()) {
            (None, None) => true,
            (Some(host), Some(remote)) => host.identity() == remote.identity(),
            _ => false,
        };
        if same_remote { Ok(remote.map(|remote| remote.as_control_target())) }
        else { Ok(Some(input)) }
    }

    /// Original getImeHostOrFallback, shared with the actual WindowState control target.
    pub(in crate::window_manager) fn ime_host_or_fallback(&self, target: &crate::window_manager::window_state::WindowState)
        -> Result<Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>>, CallbackFailure> {
        if target.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .ime_policy().map_err(crate::window_manager::display_area::ordering_failure)? == 0 {
            return Ok(Some(target.outward_reference().window
                as Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>));
        }
        self.ime_fallback_target()
    }

    pub(in crate::window_manager) fn ime_fallback_target(&self)
        -> Result<Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>>, CallbackFailure> {
        let default = self.service_for_window()?.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        let status = default.display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?
            .status_bar_window();
        Ok(match status {
            Some(status) => Some(status.window as Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>),
            None => default.remote_insets_control_target().map(|remote| remote.as_control_target()),
        })
    }

    pub(in crate::window_manager) fn on_ime_insets_client_visibility_update(&self) -> Result<bool, CallbackFailure> {
        let input = self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let activity = input.as_ref().map(|window| window.activity_record()).transpose()?.flatten();
        let last = self.last_ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let changed_target = match (&input, &last) {
            (None, None) => false, (Some(input), Some(last)) => !Arc::ptr_eq(input, last), _ => true,
        };
        let mut changed = false;
        if changed_target || activity.as_ref().map_or(false, |activity|
            activity.is_visible_requested() && activity.ime_insets_frozen_until_start_input()) {
            for task in self.root_tasks_top_down()? {
                task.visit_force_stop_activities(&mut |activity| {
                    if activity.ime_insets_frozen_until_start_input() && activity.is_visible_requested() {
                        activity.clear_ime_insets_frozen_until_start_input();
                        changed = true;
                    }
                    Ok(())
                })?;
            }
        }
        Ok(changed)
    }

    pub(in crate::window_manager) fn update_ime_control_target(&self, force_parent: bool) -> Result<(), CallbackFailure> {
        let previous = self.ime_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let target = self.compute_ime_control_target()?;
        let retired = std::mem::replace(&mut *self.ime_control_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), target.clone());
        drop(retired);
        self.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?
            .on_ime_control_target_changed(target.clone())?;
        let changed = match (previous.as_ref(), target.as_ref()) {
            (None, None) => false,
            (Some(previous), Some(target)) => previous.identity() != target.identity(),
            _ => true,
        };
        if changed || force_parent { self.update_ime_parent()?; }
        let window = target.and_then(|target| target.window());
        self.service_for_window()?.post_report_ime_control(window.as_ref().map(|window| &window.client))
    }

    fn update_ime_parent(&self) -> Result<(), CallbackFailure> {
        let ime = self.ime_windows_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if ime.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_organized() {
            let retired = self.input_method_surface_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
            return Ok(());
        }
        let Some(parent) = self.compute_ime_parent()? else { return Ok(()); };
        let current = self.input_method_surface_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if current.as_ref().map_or(false, |current| Arc::ptr_eq(current, &parent)) { return Ok(()); }
        let retired = self.input_method_surface_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(parent.clone());
        drop(retired);
        let owner = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().sync_transaction_reference();
        let mut transaction = PendingTransactionLease::new(owner.owner()?)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let surface = ime.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transaction.transaction().reparent(&surface, &parent)?;
        if native_framework::native_ime_tracker::debug_ime_visibility()? {
            let text = parent.description_utf16();
            let _ = native_framework::native_event_log_client::write_event_array(32003,
                Some(&[native_framework::native_event_log_client::EventItem::StringUtf16(&text)]));
        }
        self.assign_relative_layer_for_ime_force(transaction.transaction(), true)?;
        // End the additional Native mutable loan before the original posted
        // Choreographer/Handler calls. The transaction remains in its same owner.
        drop(transaction);
        let service = self.service_for_window()?;
        service.schedule_animation_locked()?;
        service.post_ime_parent_changed()
    }

    fn compute_ime_parent(&self) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        let target = self.ime_layering_window();
        let input = self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !self.can_compute_ime_parent(target.as_ref(), input.as_deref())? { return Ok(None); }
        if self.should_ime_attached_to_app()? {
            let target = self.ime_layering_window().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let activity = target.activity_record()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Ok(DisplayAreaObject::surface_control(activity.as_ref()));
        }
        self.ime_container_for_policy().parent_for_ordering()
            .map_or(Ok(None), |parent| parent.surface_for_child())
    }

    // Original ImeTargetVisibilityPolicy.canComputeImeParent. The two targets
    // remain their actual allocations, not window-token/name comparisons.
    fn can_compute_ime_parent(&self, target: Option<&crate::window_manager::window_state::WindowStateReference>,
        input: Option<&crate::window_manager::window_state::WindowState>) -> Result<bool, CallbackFailure> {
        let Some(target) = target else { return Ok(false); };
        if let Some(input) = input {
            if target.is_attached()? && input.is_attached()? {
                let input_record = input.activity_record()?;
                let target_record = target.activity_record()?;
                if let (Some(input_record), Some(target_record)) = (&input_record, &target_record) {
                    if !Arc::ptr_eq(input_record, target_record) {
                        let input_task = input_record.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?;
                        let target_task = target_record.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?;
                        let same_task = match (&input_task, &target_task) {
                            (None, None) => true, (Some(input), Some(target)) => Arc::ptr_eq(input, target), _ => false,
                        };
                        let embedded = |record: &ActivityRecord| -> Result<bool, CallbackFailure> {
                            match record.parent_for_ordering() {
                                Some(AreaParent::Task(task)) => task.upgrade()
                                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_embedded_fragment(),
                                _ => Ok(false),
                            }
                        };
                        if same_task && embedded(input_record)? && embedded(target_record)? {
                            let input: Arc<dyn DisplayAreaObject> = input.outward_reference().window;
                            let target: Arc<dyn DisplayAreaObject> = target.window.clone();
                            if crate::window_manager::display_area::compare_window_containers(target, input)? > 0 { return Ok(true); }
                        }
                    }
                }
            }
        }
        let flags = target.attributes.flags.load(Ordering::Relaxed);
        let may_use_ime = flags & (8 | 0x0002_0000) == 0 || target.window_type() == 3;
        let target_record = target.activity_record()?;
        let disagree = match input {
            None => true,
            Some(input) => match (target_record.as_ref(), input.activity_record()?.as_ref()) {
                (None, None) => false, (Some(target), Some(input)) => !Arc::ptr_eq(target, input), _ => true,
            },
        };
        Ok(!(may_use_ime && disagree))
    }
    /// Original computeImeTarget, including the no-IME branch before the
    /// deferral guard. The selected target is the actual physical window.
    pub(in crate::window_manager) fn compute_ime_target(&self, update: bool)
        -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        if self.input_method_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            if update { self.set_ime_layering_target_inner(None)?; }
            return Ok(None);
        }
        let current = self.ime_layering_window();
        if self.defer_update_ime_target_count.load(Ordering::Relaxed) != 0 {
            self.update_ime_requested_while_deferred.store(true, Ordering::Relaxed);
            return Ok(current);
        }
        self.update_ime_target.store(update, Ordering::Relaxed);
        let mut target = None;
        self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            if !window.can_be_ime_target()? { return Ok(false); }
            target = Some(window);
            Ok(true)
        })?;
        if update { self.set_ime_layering_target_inner(target.as_ref())?; }
        Ok(target)
    }
    pub(in crate::window_manager) fn is_input_method_client_focus(&self, uid: i32, pid: i32)
        -> Result<bool, CallbackFailure> {
        let Some(window) = self.compute_ime_target(false)? else { return Ok(false); };
        Ok(window.window.session.uid == uid && window.window.session.pid == pid)
    }

    pub(in crate::window_manager) fn defer_update_ime_target(&self) {
        if self.defer_update_ime_target_count.load(Ordering::Relaxed) == 0 {
            self.update_ime_requested_while_deferred.store(false, Ordering::Relaxed);
        }
        self.defer_update_ime_target_count.fetch_add(1, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn continue_update_ime_target(&self) -> Result<(), CallbackFailure> {
        let count = self.defer_update_ime_target_count.load(Ordering::Relaxed);
        if count == 0 { return Ok(()); }
        let next = count.wrapping_sub(1);
        self.defer_update_ime_target_count.store(next, Ordering::Relaxed);
        if next == 0 && self.update_ime_requested_while_deferred.load(Ordering::Relaxed) {
            self.compute_ime_target(true)?;
        }
        Ok(())
    }
    fn set_ime_layering_target_inner(&self, target: Option<&crate::window_manager::window_state::WindowStateReference>)
        -> Result<(), CallbackFailure> {
        let old = self.ime_layering_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let input = self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let last_input = self.last_ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let same = |first: Option<&Arc<crate::window_manager::window_state::WindowState>>, second: Option<&Arc<crate::window_manager::window_state::WindowState>>| {
            match (first, second) { (None, None) => true,
                (Some(first), Some(second)) => Arc::ptr_eq(first, second), _ => false }
        };
        if same(old.as_ref(), target.map(|target| &target.window)) && same(last_input.as_ref(), input.as_ref()) {
            return Ok(());
        }
        let retired = std::mem::replace(&mut *self.last_ime_input_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), input);
        drop(retired);
        let input = self.ime_input_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let (Some(old), Some(input)) = (&old, input) {
            if Arc::ptr_eq(old, &input) {
                let non_app_exit = old.is_animating_exit() && old.window_type() != 1
                    && old.is_self_animating(0, 16)?;
                if old.in_transition_self_or_parent_for_ime()? || non_app_exit {
                    self.show_ime_screenshot()?;
                }
            }
        }
        let update_parent = !same(old.as_ref(), target.map(|target| &target.window));
        let retired = std::mem::replace(&mut *self.ime_layering_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), target.map(|target| target.window.clone()));
        drop(retired);
        if let Some(target) = target {
            let ime = self.ime_container_for_policy();
            let organized = ime.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_organized();
            if !organized {
                // The issued hierarchy has DisplayContent as its RootDisplayArea
                // (no RootDisplayAreaGroup producer). Never invent cross-root placement.
                let target_root = target.display()?;
                let ime_root = ime.display_for_window_context()?;
                if let (Some(target_root), Some(ime_root)) = (target_root, ime_root) {
                    if !Arc::ptr_eq(&target_root, &ime_root) {
                        return Err(crate::window_manager::display_area::ordering_failure(
                            "RootDisplayArea cross-root placeImeContainer is not paired"));
                    }
                }
            }
        }
        self.assign_window_layers(true)?;
        let controller = self.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        let state = controller.raw_state();
        let visible = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_source_or_default_visible(native_framework::native_insets_source_client::ID_IME, 8);
        controller.update_above_insets_state(visible)?;
        self.update_ime_control_target(update_parent)
    }
    // Original showImeScreenshot -> attachImeScreenshotOnTargetIfNeeded.
    // A transitioning target alone does not imply a visible IME or a capture.
    pub(in crate::window_manager) fn show_ime_screenshot(&self) -> Result<(), CallbackFailure> {
        if !self.should_ime_attached_to_app()?
            || !self.service_for_window()?.policy_for_display_content()
                .map_err(CallbackFailure::new)?.is_screen_on()? {
            return Ok(());
        }
        let ime = self.input_method_window.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if ime.as_ref().map_or(false, |window| window.is_visible()) {
            let target = self.ime_layering_window().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.attach_ime_screenshot_on_target(target, false)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn attach_ime_screenshot_on_target(&self,
        target: crate::window_manager::window_state::WindowStateReference, hide_ime: bool)
        -> Result<(), CallbackFailure> {
        let pending = self.pending_transaction_for_container()?;
        self.remove_ime_surface_immediately()?;
        let builder = self.service_for_window()?.make_surface_builder(None)
            .map_err(SurfaceCreateError::into_callback_failure)?;
        let screenshot = ImeScreenshot::new(builder, target);
        *self.ime_screenshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(screenshot.clone());
        {
            let mut transaction = PendingTransactionLease::new(pending)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            screenshot.attach_and_show(transaction.transaction())?;
        }
        if hide_ime {
            if let Some(window) = self.input_method_window_for_insets() { window.hide(false, false)?; }
        }
        Ok(())
    }
    /// Original same-display assignChildLayers override, followed by the same
    /// WindowContainer live child passes. The transaction selector is resolved
    /// outside the superclass field guard.
    pub(in crate::window_manager) fn assign_window_layers(&self, set_layout_needed: bool) -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(32, Some("assignWindowLayers"));
        (|| {
            let owner = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .orientation_container().sync_transaction_reference();
            let mut transaction = PendingTransactionLease::new(owner.owner()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.assign_relative_layer_for_ime(transaction.transaction())?;
            crate::window_manager::display_area::assign_container_child_layers(
                || Ok(self.policy_area_child_snapshot()),
                || Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .orientation_container().layer_state().overlay), transaction.transaction())?;
            if set_layout_needed { self.layout_needed.store(true, Ordering::Relaxed); }
            self.service_for_window()?.schedule_animation_locked()
        })()?;
        native_framework::native_trace_client::trace_end(32);
        Ok(())
    }
    pub(in crate::window_manager) fn assign_child_layers_for_display_area(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.assign_relative_layer_for_ime(transaction)?;
        crate::window_manager::display_area::assign_container_child_layers(
            || Ok(self.policy_area_child_snapshot()),
            || Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .orientation_container().layer_state().overlay), transaction)
    }
    fn assign_relative_layer_for_ime(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.assign_relative_layer_for_ime_force(transaction, false)
    }
    fn assign_relative_layer_for_ime_force(&self, transaction: &mut Transaction, force: bool)
        -> Result<(), CallbackFailure> {
        let ime = self.ime_windows_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let mut fields = ime.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if fields.is_organized() { return Ok(()); }
            fields.set_needs_layer(true);
        }
        let target = self.ime_layering_window();
        if let Some(target) = target {
            if !target.token.as_activity_record().map(|activity| activity.has_starting_window())
                .transpose()?.unwrap_or(false) {
                let control = self.ime_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                let control_window = control.and_then(|control| control.window());
                let same_token = control_window.as_ref().map_or(false, |window| window.token.same_object(&target.token));
                if target.surface_control().is_some() && same_token
                    && !native_framework::WindowConfiguration::in_multi_window_mode(
                        target.windowing_mode_for_policy()?) {
                    let surface = target.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    return ime.assign_ime_relative_layer(transaction, surface, 1, force);
                }
            }
        }
        let parent = self.input_method_surface_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            ime.assign_ime_relative_layer(transaction, parent, 1, force)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn input_method_window_for_insets(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.input_method_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        window.map(|window| window.reference())
    }
    /// Original isFixedRotationLaunchingApp: identity with mFixedRotationLaunchingApp.
    pub(in crate::window_manager) fn is_fixed_rotation_launching_app(&self, activity: &Arc<ActivityRecord>) -> bool {
        self.fixed_rotation_launching_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false, |fixed| Arc::ptr_eq(fixed, activity))
    }
    /// Original mayImeShowOnLaunchingActivity. A splash StartingData never has an
    /// IME surface (only the unpaired SnapshotStartingData does).
    pub(in crate::window_manager) fn may_ime_show_on_launching_activity(&self, activity: &Arc<ActivityRecord>)
        -> Result<bool, CallbackFailure> {
        use std::sync::atomic::Ordering;
        let Some(window) = activity.find_main_window(false)? else { return Ok(false); };
        // SOFT_INPUT_MASK_STATE: SOFT_INPUT_STATE_HIDDEN / SOFT_INPUT_STATE_ALWAYS_HIDDEN.
        if matches!(window.window.attributes.soft_input_mode.load(Ordering::Relaxed) & 0x0f, 2 | 3) {
            return Ok(false);
        }
        // LayoutParams.mayUseInputMethod: neither FLAG_NOT_FOCUSABLE nor FLAG_ALT_FOCUSABLE_IM.
        let use_ime = crate::window_manager::display_area::DisplayAreaObject::for_all_windows_top_to_bottom(
            activity.as_ref(), &mut |candidate| {
                let flags = candidate.retained_window_reference().window.attributes.flags.load(Ordering::Relaxed);
                Ok(flags & 0x8 != 0x8 && flags & 0x20000 != 0x20000)
            })?;
        if !use_ime { return Ok(false); }
        Ok(activity.last_ime_shown())
    }
    /// Original setInputMethodWindowLocked. All callbacks run under the caller's
    /// WMS global monitor, never under an extra native field borrow.
    pub(in crate::window_manager) fn set_input_method_window(&self,
        window: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        let retired = std::mem::replace(&mut *self.input_method_window.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), window.map(|window| window.window.clone()));
        drop(retired);
        if let Some(window) = self.input_method_window_for_insets() {
            self.service_for_window()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?.on_ime_window_set_on_display_area(
                    window.session.pid, self.ime_container_for_policy())?;
        }
        let controller = self.insets_state_controller_for_policy()
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        // Even null window obtains the same original Policy's new frame provider.
        controller.set_ime_window_container(window, || self.display_policy_for_window_add())?;
        self.compute_ime_target(true)?;
        self.update_ime_control_target(false)
    }
    pub(in crate::window_manager) fn remote_insets_control_target(&self) -> Option<Arc<dyn RemoteInsetsControlTarget>> {
        self.remote_insets_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original setter, called while WMS.mGlobalLock is held. The old controller
    /// supplies its own asBinder; the same recipient is never reconstructed.
    pub(in crate::window_manager) fn set_remote_insets_controller(&self,
        controller: Option<Arc<native_framework::native_display_window_insets::Controller>>)
        -> Result<(), CallbackFailure> {
        let death = self.fields_after_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.remote_insets_death.clone();
        let old = self.remote_insets_control_target();
        if let Some(old) = old {
            let binder = old.controller().as_binder()?;
            death.unlink(&binder).map_err(|error| native_framework::native_binder_failure_sdk::status_to_callback_failure(
                error.unlink_exception_status()))?;
            let retired = self.remote_insets_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
        }
        if let Some(controller) = controller {
            let result = (|| {
                let binder = controller.as_binder()?;
                let root = Arc::new(RemoteInsetsDeathRoot { _display: self.owner_arc()?, _service: self.service_for_window()? });
                death.link_rooted(&binder, &root).map_err(|error| native_framework::native_binder_failure_sdk::status_to_callback_failure(
                    error.original_link_exception_status()))?;
                // Original link precedes constructor/getResources. A later
                // failure leaves that registration intact, with a null target.
                let can_show_transient = self.service_for_window()?.context_for_display_content().map_err(CallbackFailure::new)?
                    .context_resources().map_err(|error| error.into_callback_failure())?.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.boolean(
                        crate::window_manager::wms_instance::resources::CONFIG_REMOTEINSETSCONTROLLERSYSTEMBARSCANBESHOWNBYUSERACTION)
                    .map_err(|error| error.into_callback_failure())?;
                let target = Arc::new(RemoteInsetsTarget { display: self.self_reference.clone(), controller,
                    requested_visible_types: AtomicI32::new(!8), can_show_transient });
                let retired = self.remote_insets_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(target);
                drop(retired);
                Ok::<_, CallbackFailure>(())
            })();
            match result {
                Err(original) if native_framework::native_binder_death::is_remote_callback_failure(&original) => return Ok(()),
                other => other?,
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn notify_insets_changed(&self,
        dispatch: &mut dyn FnMut(&crate::window_manager::window_state::WindowStateReference) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let fixed = self.fixed_rotation_launching_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(fixed) = fixed {
            if let Some(rotated) = fixed.fixed_rotation_transform_insets_state()? {
                let state = self.insets_state_controller_for_policy()
                    .map_err(crate::window_manager::display_area::ordering_failure)?.raw_state();
                // COPY_SOURCE_VISIBILITY runs only for matching SparseArray IDs,
                // in original ascending traversal order, without replacing sources.
                let mut first = 0;
                let mut second = 0;
                loop {
                    let rotated_source = {
                        let rotated = rotated.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if first >= rotated.source_size() { break; }
                        rotated.source_at(first)
                    };
                    let source = {
                        let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if second >= state.source_size() { break; }
                        state.source_at(second)
                    };
                    let first_id = unsafe { native_framework::native_insets_source::source_id(rotated_source.as_handle()) };
                    let second_id = unsafe { native_framework::native_insets_source::source_id(source.as_handle()) };
                    match first_id.cmp(&second_id) {
                        std::cmp::Ordering::Less => first += 1,
                        std::cmp::Ordering::Greater => second += 1,
                        std::cmp::Ordering::Equal => {
                            unsafe { native_framework::native_insets_source::source_set_visible(rotated_source.as_handle(),
                                native_framework::native_insets_source::source_is_visible(source.as_handle())); }
                            first += 1;
                            second += 1;
                        },
                    }
                }
            }
        }
        self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            dispatch(&window)?;
            Ok(false)
        })?;
        let remote = self.remote_insets_control_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(remote) = remote { remote.notify_insets_changed()?; }
        let service = self.service_for_window()?;
        if service.accessibility_has_callbacks_for_animator().map_err(crate::window_manager::display_area::ordering_failure)? {
            let target = self.ime_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let shown = match target { Some(target) => target.is_requested_visible(8)?, None => false };
            service.update_ime_visibility_for_accessibility(self.display_id_for_root(), shown)?;
        }
        Ok(())
    }

    /// H.UPDATE_MULTI_WINDOW_STACKS's same-display receiver. The current IME
    /// window and source geometry are read at their original distinct points.
    pub(in crate::window_manager) fn adjust_for_ime_if_needed(&self) -> Result<(), CallbackFailure> {
        let window = self.input_method_window.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let visible = if let Some(window) = window { window.is_visible() && window.is_displayed()? }
            else { false };
        let height = self.input_method_window_visible_height()?;
        self.pinned_controller_for_activity()?.set_adjusted_for_ime(visible, height)
    }
    fn input_method_window_visible_height(&self) -> Result<i32, CallbackFailure> {
        let state = self.insets_state_controller_for_policy()
            .map_err(crate::window_manager::display_area::ordering_failure)?.raw_state();
        let source = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .peek_source(native_framework::native_insets_source_client::ID_IME).cloned();
        let Some(source) = source else { return Ok(0); };
        if !unsafe { native_framework::native_insets_source::source_is_visible(source.as_handle()) } {
            return Ok(0);
        }
        let visible_frame = unsafe { native_framework::native_insets_source::source_visible_frame(source.as_handle()) };
        let frame = if visible_frame.is_some() {
            unsafe { native_framework::native_insets_source::source_visible_frame(source.as_handle()) }
                .expect("WMS globalLock preserves the original visible-frame interval")
        } else { unsafe { native_framework::native_insets_source::source_frame(source.as_handle()) } };
        let dock = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_frame();
        self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .expect("DisplayContent field initializers").tmp_rect = dock;
        let insets = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .calculate_insets(dock, 519 | 128, false);
        let mut prefix = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let rect = &mut prefix.as_mut().expect("DisplayContent field initializers").tmp_rect;
        rect.inset(insets);
        Ok(rect.bottom.wrapping_sub(frame[1]))
    }
    pub(in crate::window_manager) fn update_overlay_insets_state(&self, original: &crate::window_manager::window_state::WindowState)
        -> Result<(), CallbackFailure> {
        let parent = self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            let parent = parent.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent's actual Root parent retired"))?;
            parent.update_overlay_insets_state(original)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn service_for_window(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.window_manager_for_orientation()
    }
    pub(in crate::window_manager) fn in_transition_for_window(&self) -> Result<bool, CallbackFailure> {
        if self.screen_rotation_animation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Ok(true);
        }
        let controller = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().transition_controller();
        controller.is_container_in_transition(self)
    }
    pub(in crate::window_manager) fn current_focus_for_window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.current_focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        window.map(|window| window.reference())
    }
    /// Original DisplayContent.setInTouchMode: unchanged state does not write.
    pub(in crate::window_manager) fn set_in_touch_mode_for_window(&self, in_touch_mode: bool) -> bool {
        if self.in_touch_mode.load(Ordering::Relaxed) == in_touch_mode { return false; }
        self.in_touch_mode.store(in_touch_mode, Ordering::Relaxed);
        true
    }
    pub(in crate::window_manager) fn is_in_touch_mode_for_window(&self) -> bool {
        self.in_touch_mode.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn has_ime_layering_target(&self) -> bool {
        self.ime_layering_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    pub(in crate::window_manager) fn ime_layering_window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.ime_layering_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        window.map(|window| window.reference())
    }
    pub(in crate::window_manager) fn ime_control_target_for_visibility(&self)
        -> Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>> {
        self.ime_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn should_ime_attached_to_app(&self) -> Result<bool, CallbackFailure> {
        let ime = self.ime_container_for_policy();
        if ime.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_organized() { return Ok(false); }
        if self.magnification_spec.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Ok(false);
        }
        let input = self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(input) = input else { return Ok(false); };
        if !input.should_control_ime()? { return Ok(false); }
        let Some(target) = self.ime_layering_window() else { return Ok(false); };
        Ok(target.activity_record()?.is_some() && target.windowing_mode_for_policy()? == 1
            && target.matches_display_area_bounds()?)
    }
    pub(in crate::window_manager) fn assign_relative_layer_for_ime_target_child(&self, transaction: &mut Transaction,
        child: &crate::window_manager::window_state::WindowState) -> Result<(), CallbackFailure> {
        child.assign_relative_layer_for_ime(transaction, self.ime_container_for_policy().surface_control())
    }
    /// Original VisibleForTesting setImeLayeringTarget, not the side-effecting
    /// setImeLayeringTargetInner used by target computation.
    pub(in crate::window_manager) fn set_ime_layering_target(&self,
        target: Option<crate::window_manager::window_state::WindowStateReference>) {
        let previous = std::mem::replace(&mut *self.ime_layering_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), target.map(|target| target.window));
        drop(previous);
    }
    pub(in crate::window_manager) fn remove_tap_excluded_window(&self, window: &crate::window_manager::window_state::WindowState) {
        let removed = {
            let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().expect("original DisplayContent field initializers");
            fields.tap_excluded_windows.iter().position(|entry|
                std::ptr::eq(entry.window.as_ref(), window))
                .map(|index| fields.tap_excluded_windows.remove(index))
        };
        drop(removed);
    }
    pub(in crate::window_manager) fn record_window_added_since_null_focus(&self,
        window: &crate::window_manager::window_state::WindowStateReference) {
        if self.current_focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            self.fields_after_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().expect("original DisplayContent post-session fields")
                .win_added_since_null_focus.push(window.window.clone());
        }
    }
    pub(in crate::window_manager) fn add_tap_excluded_window(&self,
        window: &crate::window_manager::window_state::WindowStateReference) {
        let mut fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let windows = &mut fields.as_mut().expect("original DisplayContent field initializers")
            .tap_excluded_windows;
        // This original field is an ArrayList, not an ArraySet.
        windows.push(window.clone());
    }
    pub(in crate::window_manager) fn remove_tap_exclude_providing_window(&self,
        window: &crate::window_manager::window_state::WindowState) {
        let removed = {
            let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().expect("original DisplayContent field initializers");
            fields.tap_exclude_providing_windows.iter().position(|entry|
                std::ptr::eq(entry.window.as_ref(), window))
                .map(|index| fields.tap_exclude_providing_windows.remove(index))
        };
        drop(removed);
    }
    pub(in crate::window_manager) fn is_ime_layering_target_window(&self, window: &crate::window_manager::window_state::WindowState) -> bool {
        self.ime_layering_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false,|target| std::ptr::eq(target.as_ref(), window))
    }
    pub(in crate::window_manager) fn is_ime_input_target_window(&self, window: &crate::window_manager::window_state::WindowState) -> bool {
        self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false,|target| std::ptr::eq(target.as_ref(), window))
    }

    /// Original DisplayContent.refreshImeSecureFlag for the same live native
    /// GlobalTransaction. No IME target/control state is copied to a new owner.
    /// # Safety
    /// transaction is the actual live GlobalTransaction on the original WMS
    /// transaction/monitor path, and is neither freed nor concurrently mutated.
    pub(in crate::window_manager) unsafe fn refresh_ime_secure_flag_native(&self,
        transaction: std::ptr::NonNull<std::ffi::c_void>) -> Result<bool, CallbackFailure> {
        let target = self.ime_input_target.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let can_screenshot = match target {
            None => true,
            Some(target) => !target.is_secure_locked()?,
        };
        let ime = self.ime_windows_container.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let surface = ime.surface_control.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(surface) = surface else { return Ok(false); };
        native_framework::native_surface_control_client::set_secure_borrowed_transaction(
            transaction, &surface, !can_screenshot)?;
        Ok(true)
    }
    pub(in crate::window_manager) fn ime_input_window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        window.map(|window| window.reference())
    }
    pub(in crate::window_manager) fn is_input_method_window(&self, window: &crate::window_manager::window_state::WindowState) -> bool {
        self.input_method_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false,|candidate| std::ptr::eq(candidate.as_ref(), window))
    }
    pub(in crate::window_manager) fn record_window_removed_since_null_focus(&self,
        window: &crate::window_manager::window_state::WindowStateReference) {
        if self.current_focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            self.fields_after_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().expect("original DisplayContent post-session fields")
                .win_removed_since_null_focus.push(window.window.clone());
        }
    }
    pub(in crate::window_manager) fn add_pending_layout_changes(&self, changes: i32) {
        self.pending_layout_changes.fetch_or(changes, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn for_all_ime_windows(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>, top_to_bottom: bool) -> Result<bool, CallbackFailure> {
        let ime = self.ime_windows_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        ime.for_all_windows_force(callback, top_to_bottom)
    }
    pub(in crate::window_manager) fn update_above_insets_state(&self,
        above: &Arc<Mutex<native_framework::InsetsState>>,
        from_parent: Option<crate::window_manager::display_area::LocalInsetsSources>,
        changed: &mut Vec<crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        let local = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent superclass not assigned"))?
            .orientation_container().local_insets_sources();
        let merged = crate::window_manager::display_area::merge_local_insets_sources(from_parent, local);
        let count = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent superclass assigned").children().len();
        for index in (0..count).rev() {
            let child = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("DisplayContent superclass assigned").children().get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.update_above_insets_state(above, Some(Arc::clone(&merged)), changed)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn root_orientation_differs_from_display(&self) -> Result<bool, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent base not assigned"))?
            .is_orientation_different_from_display())
    }
    pub(in crate::window_manager) fn can_show_with_insecure_keyguard_for_visibility(&self)
        -> Result<bool, CallbackFailure> {
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(display.flags() & 0x20 /* Display.FLAG_CAN_SHOW_WITH_INSECURE_KEYGUARD */ != 0)
    }

    pub(in crate::window_manager) fn closing_changing_bounds_for_container(&self, container: &dyn WindowContainerIdentity)
        -> Result<Option<Rect>, CallbackFailure> {
        let identity=container as *const dyn WindowContainerIdentity as *const ();
        let value={let fields=self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.closing_changing_containers.iter()
                .find(|(entry,_)|std::ptr::eq(Arc::as_ptr(entry).cast::<()>(),identity)).map(|(_,bounds)|*bounds))};
        value.ok_or_else(||crate::window_manager::display_area::ordering_failure("DisplayContent fields not assigned"))
    }

    pub(in crate::window_manager) fn is_self_animating_for_container(&self, types: i32) -> Result<bool, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent superclass not assigned"))?
            .is_surface_animating(types))
    }
    pub(in crate::window_manager) fn prefix_order_index(&self) -> Result<i32, CallbackFailure> {
        let parent = self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(parent) = parent else { return Ok(0); };
        let root = parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut order = 0_i32;
        for child in root.display_children_for_rotation().map_err(crate::window_manager::display_area::ordering_failure)? {
            let child = child.display_content();
            if std::ptr::eq(child.as_ref(), self) { break; }
            order = order.wrapping_add(child.tree_weight_for_children()?);
        }
        // RootWindowContainer has no parent: original parent overload's final ++.
        Ok(order.wrapping_add(1))
    }
    pub(in crate::window_manager) fn prefix_order_index_for_child(&self, child: *const ()) -> Result<i32, CallbackFailure> {
        let mut order = 0_i32;
        for sibling in self.policy_area_child_snapshot() {
            if Arc::as_ptr(&sibling).cast::<()>() == child { break; }
            order = order.wrapping_add(sibling.tree_weight()?);
        }
        Ok(order.wrapping_add(self.prefix_order_index()?).wrapping_add(1))
    }
    pub(in crate::window_manager) fn app_transition_animation(&self)
        -> Result<Option<Arc<dyn crate::window_manager::display_area::SurfaceAnimationAdapter>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_container().animation_for_finished_log())
    }
    pub(in crate::window_manager) fn app_animation_transit(&self) -> Result<(i32, i32), CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_container().app_animation_transit())
    }
    pub(in crate::window_manager) fn app_transition_has_source(&self, activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        let mut guard = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = guard.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_container();
        let mut index = 0;
        while let Some(source) = state.animation_source_at(index) {
            if std::ptr::eq(Arc::as_ptr(&source).cast::<()>(), activity as *const ActivityRecord as *const ()) { return Ok(true); }
            index += 1;
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn activity_waiting_for_transition_start(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        if !self.app_transition_for_launch()?.is_transition_set() { return Ok(false); }
        let fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "DisplayContent fields not assigned"))?;
        let identity = activity as *const ActivityRecord as *const ();
        Ok(fields.opening_apps.iter().chain(fields.closing_apps.iter()).any(|entry|
            std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity))
            || fields.changing_containers.iter().any(|entry|
                std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity)))
    }

    pub(in crate::window_manager) fn remove_closing_activity_for_finish(&self, activity: &ActivityRecord)
        -> Result<(), CallbackFailure> {
        let removed = {
            let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent fields not assigned"))?;
            let identity = activity as *const ActivityRecord as *const ();
            fields.closing_apps.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity))
                .map(|index| fields.closing_apps.remove(index))
        };
        drop(removed);
        Ok(())
    }

    pub(in crate::window_manager) fn remove_opening_activity(&self, activity: &ActivityRecord)
        -> Result<(), CallbackFailure> {
        let removed = {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent fields not assigned"))?;
            let identity = activity as *const ActivityRecord as *const ();
            fields.opening_apps.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity))
                .map(|index| fields.opening_apps.remove(index))
        };
        drop(removed);
        Ok(())
    }

    pub(in crate::window_manager) fn is_closing_activity(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        let fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "DisplayContent fields not assigned"))?;
        let identity = activity as *const ActivityRecord as *const ();
        Ok(fields.closing_apps.iter().any(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity)))
    }

    pub(in crate::window_manager) fn is_opening_activity(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        let fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "DisplayContent fields not assigned"))?;
        let identity = activity as *const ActivityRecord as *const ();
        Ok(fields.opening_apps.iter().any(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity)))
    }

    pub(in crate::window_manager) fn add_closing_activity(&self, activity: Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "DisplayContent fields not assigned"))?;
        let identity = Arc::as_ptr(&activity) as *const ();
        if !fields.closing_apps.iter().any(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity)) {
            let hash = Arc::as_ptr(&activity) as usize as i32;
            let index = fields.closing_apps.partition_point(|entry|
                Arc::as_ptr(entry).cast::<()>() as usize as i32 <= hash);
            fields.closing_apps.insert(index, activity);
        }
        Ok(())
    }

    pub(in crate::window_manager) fn add_opening_activity(&self, activity: Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let identity = Arc::as_ptr(&activity).cast::<()>();
        if !fields.opening_apps.iter().any(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity)) {
            let hash = Arc::as_ptr(&activity) as usize as i32;
            let index = fields.opening_apps.partition_point(|entry|
                Arc::as_ptr(entry).cast::<()>() as usize as i32 <= hash);
            fields.opening_apps.insert(index, activity);
        }
        Ok(())
    }

    pub(in crate::window_manager) fn add_no_animation_notify_token(&self, token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "DisplayContent fields not assigned"))?;
        if !fields.no_animation_notify_on_transition_finished.contains(token) {
            let hash = token.as_native() as usize as i32;
            let index = fields.no_animation_notify_on_transition_finished.partition_point(|entry|
                entry.as_native() as usize as i32 <= hash);
            fields.no_animation_notify_on_transition_finished.insert(index, token.clone());
        }
        Ok(())
    }

    pub(in crate::window_manager) fn touchable_window_type_at_point(&self, x: i32, y: i32)
        -> Result<Option<i32>, CallbackFailure> {
        let mut region = Region::new();
        let mut kind = None;
        crate::window_manager::display_area::visit_windows_top_to_bottom(self.policy_area_child_snapshot(),
            &mut |window| {
                if !window.can_be_touched_at(x, y, &mut region)? { return Ok(false); }
                kind = Some(window.window_type());
                Ok(true)
            })?;
        Ok(kind)
    }

    pub(in crate::window_manager) fn app_transition_is_set_for_record(&self) -> Result<bool, CallbackFailure> {
        Ok(self.app_transition_for_launch()?.is_transition_set())
    }

    pub(in crate::window_manager) fn notify_keyguard_flags_changed_for_window(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !atm.is_keyguard_locked_for_launch(self.display_id_for_root()) { return Ok(()); }
        let was_transition_set = self.app_transition_for_launch()?.is_transition_set();
        if !was_transition_set { self.prepare_app_transition(0, 0)?; }
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.ensure_activity_visibility(None, 0, false, true)?;
        if !was_transition_set { self.execute_app_transition()?; }
        Ok(())
    }

    pub(in crate::window_manager) fn remove_window_token_for_activity(&self, token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        let removed = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent fields not assigned"))?
            .token_map.remove(token);
        if let Some(removed) = removed {
            if removed.as_activity_record().is_none() {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "Non-Activity WindowToken.setExiting removal receiver is not paired"));
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn remove_app_token_for_finish(&self, token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        // removeWindowToken removes the map entry before invoking the ActivityRecord.
        let removed = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent fields not assigned"))?
            .token_map.remove(token);
        let Some(removed) = removed else {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "WindowManager", &format!("Attempted to remove non-existing app token: {token:?}"));
            return Ok(());
        };
        let Some(activity) = removed.as_activity_record() else {
            // The preceding removeWindowToken(..., true) must run WindowToken.setExiting
            // for a non-Activity token. That producer is not part of this cold Activity path.
            return Err(crate::window_manager::display_area::ordering_failure(
                "Non-Activity WindowToken.setExiting removal receiver is not paired"));
        };
        activity.on_removed_from_display()?;
        let fixed = self.fixed_rotation_launching_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if fixed.as_ref().map_or(false, |fixed| Arc::ptr_eq(fixed, &activity)) {
            self.clear_fixed_rotation_launching_app()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn remove_closing_changing_container(&self, identity: &dyn WindowContainerIdentity)
        -> Result<(), CallbackFailure> {
        let removed = {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent fields not assigned"))?;
            let pointer = identity as *const dyn WindowContainerIdentity as *const ();
            fields.closing_changing_containers.iter()
                .position(|(entry, _)| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), pointer))
                .map(|index| fields.closing_changing_containers.remove(index))
        };
        drop(removed);
        Ok(())
    }

    pub(in crate::window_manager) fn container_unfrozen(&self, identity: &dyn WindowContainerIdentity)
        -> Result<(), CallbackFailure> {
        self.remove_changing_container_for_display(identity).map(|_| ())
    }

    pub(in crate::window_manager) fn record_closing_changing_container(&self,
        identity: Arc<dyn WindowContainerIdentity>, bounds: Rect) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let entries = &mut fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .closing_changing_containers;
            if let Some(index) = entries.iter().position(|(old, _)| std::ptr::eq(
                Arc::as_ptr(old).cast::<()>(), Arc::as_ptr(&identity).cast::<()>())) {
                Some(std::mem::replace(&mut entries[index], (identity, bounds)))
            } else {
                let hash = Arc::as_ptr(&identity).cast::<()>() as usize as i32;
                let index = entries.partition_point(|(old, _)|
                    (Arc::as_ptr(old).cast::<()>() as usize as i32) <= hash);
                entries.insert(index, (identity, bounds));
                None
            }
        };
        drop(retired);
        Ok(())
    }

    pub(in crate::window_manager) fn remove_changing_container_for_display(&self, identity: &dyn WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let removed = {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent fields not assigned"))?;
            let pointer = identity as *const dyn WindowContainerIdentity as *const ();
            fields.changing_containers.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), pointer))
                .map(|index| fields.changing_containers.remove(index))
        };
        let changed = removed.is_some();
        drop(removed);
        Ok(changed)
    }

    pub(in crate::window_manager) fn layout_sequence_for_window(&self) -> i32 {
        self.layout_seq.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn pinned_controller_for_activity(&self) -> Result<Arc<PinnedTaskController>, CallbackFailure> {
        self.pinned_task_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn on_running_activity_changed_for_removal(&self) -> Result<(), CallbackFailure> {
        let helper = self.display_window_policy_controller_helper.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        helper.on_running_activity_changed()
    }
    pub(in crate::window_manager) fn has_window_policy_controller(&self) -> Result<bool, CallbackFailure> {
        let helper = self.display_window_policy_controller_helper.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        helper.has_controller()
    }

    pub(in crate::window_manager) fn can_show_tasks_in_host_device_recents(&self) -> Result<bool, CallbackFailure> {
        let helper = self.display_window_policy_controller_helper.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match helper {
            None => Ok(true),
            Some(helper) => helper.can_show_tasks_in_host_device_recents(),
        }
    }
    pub(in crate::window_manager) fn rotation_for_relayout(&self) -> Result<i32, CallbackFailure> {
        let rotation = self.display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(rotation.rotation_for_configuration())
    }

    pub(in crate::window_manager) fn preferred_options_panel_gravity(&self) -> Result<i32, CallbackFailure> {
        const BOTTOM: i32 = 0x50;
        const CENTER_HORIZONTAL: i32 = 1;
        const RIGHT: i32 = 5;
        const START: i32 = 0x0080_0003;
        let rotation = self.rotation_for_relayout()?;
        let natural_portrait = {
            let base = self.base_display_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            base.initial_width < base.initial_height
        };
        let horizontal = match (natural_portrait, rotation) {
            (true, 1) | (false, 0) => RIGHT,
            (true, 3) | (false, 2) => START,
            (false, 1 | 3) | (true, _) => CENTER_HORIZONTAL,
            (false, _) => RIGHT,
        };
        Ok(BOTTOM | horizontal)
    }
    pub(in crate::window_manager) fn input_monitor_for_activity(&self) -> Result<Arc<InputMonitor>, String> {
        self.input_monitor.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| "DisplayContent InputMonitor is null".to_owned())
    }
    pub(in crate::window_manager) fn transition_controller_for_activity_start(&self)
        -> Result<Arc<crate::native_activity_task_manager::ActivityTaskTransitionController>, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(RootDisplayAreaState::transition_controller)
            .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "DisplayContent RootDisplayArea not assigned")))
    }

    pub(in crate::window_manager) fn has_app_transition_participants(&self) -> Result<bool, CallbackFailure> {
        let fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "DisplayContent fields not assigned")))?;
        Ok(!fields.opening_apps.is_empty() || !fields.closing_apps.is_empty()
            || !fields.changing_containers.is_empty())
    }

    pub(in crate::window_manager) fn app_transition_for_launch(&self) -> Result<Arc<AppTransition>, CallbackFailure> {
        self.app_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn is_next_transition_forward(&self) -> Result<bool, CallbackFailure> {
        let controller = self.transition_controller_for_activity_start()?;
        if controller.is_shell_transitions_enabled() {
            let transition_type = controller.collecting_transition_type_for_launch()?;
            return Ok(transition_type == 1 || transition_type == 3); // OPEN / TO_FRONT
        }
        let transition = self.app_transition_for_launch()?;
        Ok(transition.contains_transit_request(1) || transition.contains_transit_request(3))
    }

    pub(in crate::window_manager) fn ok_to_display_for_launch(&self, ignore_frozen: bool, ignore_screen_on: bool)
        -> Result<bool, CallbackFailure> {
        if self.is_default_display.load(Ordering::Relaxed) {
            let service = self.window_manager_for_ordering().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            if (service.display_frozen_for_placement() && !ignore_frozen)
                || !service.display_enabled_for_rotation() {
                return Ok(false);
            }
            return if ignore_screen_on { Ok(true) } else {
                service.policy_for_display_content().map_err(CallbackFailure::new)?.is_screen_on()
            };
        }
        Ok(self.display_info_for_policy().map_err(|error|
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?.state == 2)
    }

    pub(in crate::window_manager) fn ok_to_animate_for_activity(&self, ignore_frozen: bool, ignore_screen_on: bool)
        -> Result<bool, CallbackFailure> {
        if !self.ok_to_display_for_launch(ignore_frozen, ignore_screen_on)? { return Ok(false); }
        if self.is_default_display.load(Ordering::Relaxed) {
            let service = self.window_manager_for_ordering().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            if !service.policy_for_display_content().map_err(CallbackFailure::new)?
                .ok_to_animate(ignore_screen_on)? { return Ok(false); }
        }
        if ignore_frozen { return Ok(true); }
        Ok(self.display_policy_for_insets().map_err(|error|
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?
            .screen_on_fully_for_activity_start())
    }

    pub(in crate::window_manager) fn prepare_app_transition(&self, transit: i32, flags: i32)
        -> Result<(), CallbackFailure> {
        let prepared = self.app_transition_for_launch()?.prepare_app_transition(transit, flags)?;
        if prepared && self.ok_to_animate_for_activity(false, false)? && transit != 0 {
            self.skip_app_transition_animation.store(false, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Original requestTransitionAndLegacyPrepare(CLOSE, APP_CRASHED), including
    /// legacy prepare before the same controller's nullable-player branch.
    pub(in crate::window_manager) fn request_app_crash_transition(&self) -> Result<(), CallbackFailure> {
        self.prepare_app_transition(2, 0x10)?;
        self.transition_controller_for_activity_start()?
            .request_app_crash_transition(self.owner_arc()?)
    }

    pub(in crate::window_manager) fn execute_app_transition(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.transition_controller_for_activity_start()?.set_activity_start_ready(self.as_ref(), true)?;
        let transition = self.app_transition_for_launch()?;
        if transition.is_transition_set() {
            transition.set_ready()?;
            self.window_manager_for_ordering().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?
                .request_traversal_locked()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn window_manager_for_ordering(&self) -> Result<Arc<WindowManagerService>, String> {
        self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).and_then(|root| root.window_manager_service())
            .ok_or_else(|| "DisplayContent WMS released".to_owned())
    }

    fn magnification_transaction_owner(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.pending_transaction())
    }

    /// Original DisplayContent.applyMagnificationSpec: publish the actual nullable
    /// display field before the IME-parent callback, then reread the argument scale.
    /// The WindowContainer stores its independent last-applied object separately.
    pub(in crate::window_manager) fn apply_display_magnification_spec(&self,
        specification: &Arc<native_framework::native_magnification_spec::MagnificationSpec>)
        -> Result<(), CallbackFailure> {
        let next = if specification.scale() != 1.0 { Some(Arc::clone(specification)) } else { None };
        let previous = std::mem::replace(&mut *self.magnification_spec.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), next);
        drop(previous);
        self.update_ime_parent()?;
        let mut transaction = PendingTransactionLease::new(self.magnification_transaction_owner()?)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        if specification.scale() != 1.0 {
            crate::window_manager::display_area::MagnificationContainer::apply_magnification_spec(self,
                transaction.transaction(), specification)?;
        } else {
            crate::window_manager::display_area::MagnificationContainer::clear_magnification_spec(self,
                transaction.transaction())?;
        }
        drop(transaction);
        let mut transaction = PendingTransactionLease::new(self.magnification_transaction_owner()?)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        transaction.transaction().apply();
        Ok(())
    }

    /// Original onParentChanged consumer. An absent live specification does no
    /// transaction work; an actual object is kept strong through the synchronous
    /// virtual traversal and its owned failure. This is not a constant-null gate.
    pub(in crate::window_manager) fn reapply_magnification_spec(&self) -> Result<(), CallbackFailure> {
        let specification = self.magnification_spec.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(specification) = specification {
            let mut transaction = PendingTransactionLease::new(self.magnification_transaction_owner()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            crate::window_manager::display_area::MagnificationContainer::apply_magnification_spec(self,
                transaction.transaction(), &specification)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn dont_move_to_top_for_ordering(&self) -> bool {
        self.dont_move_to_top.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn is_on_top_for_ordering(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        let parent = self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match parent {
            Some(parent) => parent.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent Root parent released"))?.is_display_on_top_for_ordering(self),
            None => Ok(false),
        }
    }
    pub(in crate::window_manager) fn has_own_focus_for_input(&self) -> Result<bool, CallbackFailure> {
        let service = self.service_for_window()?;
        Ok(service.per_display_focus_enabled()?
            || self.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?.flags & 0x800 != 0)
    }
    pub(in crate::window_manager) fn display_metrics_for_input(&self) -> Result<DisplayMetrics, CallbackFailure> {
        self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.display_metrics.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn focused_window_for_input(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.current_focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        window.map(|window| window.reference())
    }

    pub(in crate::window_manager) fn position_policy_child_for_launch(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let adjusted = crate::window_manager::display_area::display_area_child_position(
            &self.policy_area_child_snapshot(), &child, position)?;
        let changed = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent RootDisplayArea not assigned"))?
            .position_child_for_launch(&child, adjusted)?;
        if changed {
            crate::window_manager::display_area::check_display_area_child_order(crate::window_manager::display_area::DisplayAreaType::Any,
                &self.policy_area_child_snapshot(), &child)?;
        }
        if including_parents && matches!(position, i32::MIN | i32::MAX) {
            let parent = self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(parent) = parent {
                parent.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                    "DisplayContent Root parent released"))?.position_display_for_launch(self, position)?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn is_attached(&self) -> Result<bool, CallbackFailure> {
        let parent = self.attached_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        // RootWindowContainer.isAttached is true. An absent actual parent is false,
        // independently of the last DisplayContent pointer stored on descendants.
        match parent {
            None => Ok(false),
            Some(parent) => parent.upgrade().map(|_| true)
                .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent Root parent released")),
        }
    }
    pub(in crate::window_manager) fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        let parent = self.attached_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            if !parent.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent Root parent released"))?
                .is_focusable()? { return Ok(false); }
        }
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(RootDisplayAreaState::local_is_focusable)
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent RootDisplayArea not assigned"))
    }
    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        let visible = crate::window_manager::display_area::visibility_after_child_change(child, |read| {
            let guard = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = guard.as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent RootDisplayArea not assigned"))?;
            state.read_visibility_container(read);
            Ok(())
        })?;
        let changed = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent RootDisplayArea not assigned"))?
            .set_visible_requested(visible);
        if changed {
            let parent = self.attached_parent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(parent) = parent {
                parent.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent Root parent released"))?
                    .on_display_visible_requested_changed(self).map_err(crate::window_manager::display_area::ordering_failure)?;
            }
        }
        Ok(())
    }

    /// The original per-display mSleeping, independent of a fresh shouldSleep decision.
    pub(in crate::window_manager) fn sleeping_for_task_info(&self) -> bool {
        self.base_display_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sleeping
    }

    pub(in crate::window_manager) fn display_swapping_for_stopping(&self) -> Result<bool, CallbackFailure> {
        let fields = self.fields_after_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tokens = &fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .all_sleep_tokens;
        Ok(tokens.iter().rev().any(|token| token.is_display_swapping()))
    }

    pub(in crate::window_manager) fn add_sleep_token(&self, token: Arc<RootSleepToken>) -> Result<(), CallbackFailure> {
        self.fields_after_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .all_sleep_tokens.push(token);
        Ok(())
    }

    pub(in crate::window_manager) fn remove_sleep_token(&self, token: &RootSleepToken) -> Result<bool, CallbackFailure> {
        let mut fields = self.fields_after_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tokens = &mut fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .all_sleep_tokens;
        if let Some(index) = tokens.iter().position(|entry| std::ptr::eq(entry.as_ref(), token)) {
            tokens.remove(index);
        }
        Ok(tokens.is_empty())
    }

    /// TaskInfo.defaultMinSize reads the same value populated by display construction/config.
    pub(in crate::window_manager) fn min_task_size_for_info(&self) -> Result<i32, String> {
        self.min_size_of_resizeable_task_dp.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .ok_or_else(|| "DisplayContent minimum Task size not assigned".to_owned())
    }

    /// NOSENSOR uses DisplayContent.getNaturalOrientation's actual base dimensions.
    pub(in crate::window_manager) fn natural_orientation_for_activity(&self) -> i32 {
        let info = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if info.base_width < info.base_height { 1 } else { 2 }
    }

    /// Task.isFocused tests whether mFocusedApp is a descendant of that same Task.
    pub(in crate::window_manager) fn is_task_focused(&self, task: &crate::window_manager::task::Task) -> Result<bool, String> {
        let activity = self.focused_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(activity) = activity else { return Ok(false); };
            // Task.isFocused includes an immediate child Task, but not an arbitrary ancestor.
        if activity.belongs_to_task(task) { return Ok(true); }
        Ok(activity.task_for_info()?.map_or(false, |focused| focused.has_immediate_task_parent(task)))
    }

    pub(in crate::window_manager) fn focused_activity_for_record(&self) -> Option<Arc<ActivityRecord>> {
        self.focused_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(in crate::window_manager) fn root_for_visible_child_request(&self) -> Result<Option<Arc<RootWindowContainer>>, CallbackFailure> {
        let parent = self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map(|parent| parent.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "DisplayContent Root parent released"))).transpose()
    }

    pub(in crate::window_manager) fn on_child_visibility_requested(&self, visible: bool) -> Result<(), CallbackFailure> {
        if !visible {
            crate::window_manager::display_area::unfreeze_for_child_visibility(|read| {
                let mut base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                read(base.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_container());
                Ok(())
            })?;
        }
        if let Some(root) = self.root_for_visible_child_request()? {
            root.on_child_visibility_requested(visible)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn overlay_layer_for_pointer(&self) -> Option<Arc<SurfaceControl>> {
        self.overlay_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn restore_pointer_icon(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        let found = self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            if window.contains_touchable_point(x as i32, y as i32)? {
                window.update_pointer_icon(x, y);
                return Ok(true);
            }
            Ok(false)
        })?;
        if !found {
            native_framework::native_input_manager_global::set_pointer_icon_type(1000)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn find_focused_window(&self) -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        let removed = self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(removed);
        self.for_all_windows_top_to_bottom(&mut |window| {
            let focused_app = self.focused_activity_for_record();
            if !window.can_receive_keys()? { return Ok(false); }
            let original = window.retained_window_reference();
            if original.is_im_window() && original.is_child_window() {
                let target = self.ime_layering_target.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if target.is_none() || !target.as_ref().expect("nonnull IME layering target")
                    .is_requested_visible(8) { return Ok(false); }
            }
            if original.window_type() == 2012 {
                let target = self.ime_layering_target.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(target) = target {
                    if !target.is_requested_visible(8) && !target.is_visible_requested() {
                        return Ok(false);
                    }
                }
            }
            let activity = original.token.as_activity_record();
            let accepts = match focused_app {
                None => true,
                Some(focused) if !focused.windows_are_focusable_for_window(false)? => true,
                Some(focused) => {
                    if let Some(activity) = activity.filter(|_| original.window_type() != 3) {
                        if crate::window_manager::display_area::compare_window_containers(focused.clone(), activity.clone())? > 0 {
                            // The original callback stops traversal with a null result.
                            let previous = self.tmp_window.lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                            drop(previous);
                            return Ok(true);
                        }
                        let fragment = match activity.parent_for_ordering() {
                            Some(AreaParent::Task(parent)) => Some(parent.upgrade()
                                .ok_or_else(native_throwable_sdk::null_pointer_failure)?),
                            _ => None,
                        };
                        if let Some(fragment) = fragment {
                            if fragment.is_embedded_fragment()? {
                                let activity_task = activity.task_for_info()
                                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                                let focused_task = focused.task_for_info()
                                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                                let same_task = match (activity_task, focused_task) {
                                    (None, None) => true,
                                    (Some(first), Some(second)) => Arc::ptr_eq(&first, &second),
                                    _ => false,
                                };
                                if same_task {
                                    let focused_fragment = match focused.parent_for_ordering() {
                                        Some(AreaParent::Task(parent)) => Some(parent.upgrade()
                                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?),
                                        _ => None,
                                    };
                                    if !focused_fragment.as_ref().map_or(false,|focused|
                                        Arc::ptr_eq(&fragment, focused)) { return Ok(false); }
                                }
                            }
                        }
                    }
                    true
                }
            };
            if accepts {
                // Keep all original window roots across replacement and the old entry's Drop.
                #[allow(clippy::redundant_clone)]
                let previous = self.tmp_window.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).replace(original.window.clone());
                drop(previous);
            }
            Ok(accepts)
        })?;
        let window = self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Ok(window.map(|window| window.reference()))
    }

    fn update_focused_window_locked(&self, mode: i32, update_input_windows: bool,
        top_focused_display_id: i32) -> Result<bool, CallbackFailure> {
        let current = self.current_focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let current = current.map(|window| window.reference());
        if let Some(current) = current.as_ref() {
            if self.transition_controller_for_activity_start()?.should_keep_focus(current.window.as_ref())? {
                if let Some(activity) = self.focused_activity_for_record() {
                    if current.is_descendant_of_activity(activity.as_ref())?
                        && current.is_visible() && current.is_focusable()? { return Ok(false); }
                }
            }
        }
        let service = self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?;
        let mut new_focus = self.find_focused_window_if_needed(top_focused_display_id)?;
        let same = |first: Option<&crate::window_manager::window_state::WindowStateReference>, second: Option<&crate::window_manager::window_state::WindowStateReference>| {
            match (first, second) { (None, None) => true,
                (Some(first), Some(second)) => Arc::ptr_eq(&first.window, &second.window), _ => false }
        };
        if same(current.as_ref(), new_focus.as_ref()) { return Ok(false); }
        let mut ime_changed = false;
        let ime_window = self.input_method_window_for_insets();
        if ime_window.is_some() {
            let previous = self.ime_layering_window();
            let target = self.compute_ime_target(true)?;
            ime_changed = !same(previous.as_ref(), target.as_ref());
            if mode != 1 && mode != 3 { self.assign_window_layers(false)?; }
            if ime_changed {
                service.set_windows_changed_for_token();
                self.layout_needed.store(true, Ordering::Relaxed);
                new_focus = self.find_focused_window_if_needed(top_focused_display_id)?;
            }
        }
        let retired = std::mem::replace(&mut *self.current_focus.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), new_focus.as_ref().map(|window| window.window.clone()));
        drop(retired);
        if let Some(window) = new_focus.as_ref() {
            let retired = {
                let mut fields = self.fields_after_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                (std::mem::take(&mut fields.win_added_since_null_focus), std::mem::take(&mut fields.win_removed_since_null_focus))
            };
            drop(retired);
            if window.can_receive_keys(false)? {
                window.token.set_token_paused_for_input(false)?;
            }
        }
        self.display_policy_for_window_add()?.focus_changed(current.clone(), new_focus.clone())?;
        service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
            .on_back_navigation_focus_changed(new_focus.as_ref().map(|window|
                window.window.as_ref() as &dyn native_framework::native_window_container_token_client::WindowContainerIdentity))?;
        if ime_changed && !same(current.as_ref(), self.input_method_window_for_insets().as_ref()) {
            if mode == 2 { self.perform_layout(true, update_input_windows)?; }
            else if mode == 3 { self.assign_window_layers(false)?; }
        }
        if mode != 1 {
            self.input_monitor_for_activity().map_err(crate::window_manager::display_area::ordering_failure)?
                .set_input_focus(new_focus.as_ref(), update_input_windows)?;
        }
        self.adjust_for_ime_if_needed()?;
        self.update_keep_clear_areas()?;
        self.schedule_toast_windows_timeout(current.as_ref(), new_focus.as_ref())?;
        if mode == 2 { self.pending_layout_changes.fetch_or(8, Ordering::Relaxed); }
        if service.accessibility_has_callbacks_for_animator().map_err(crate::window_manager::display_area::ordering_failure)? {
            self.schedule_accessibility_window_focus_changed()?;
        }
        Ok(true)
    }

    fn find_focused_window_if_needed(&self, top_focused_display_id: i32)
        -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        let service = self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?;
        let own_focus = service.per_display_focus_enabled()?
            || self.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?.flags & 0x800 != 0;
        if own_focus || top_focused_display_id == -1 { self.find_focused_window() } else { Ok(None) }
    }
    fn schedule_toast_windows_timeout(&self, old: Option<&crate::window_manager::window_state::WindowStateReference>,
        new: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        let Some(old) = old else { return Ok(()); };
        if new.map_or(false, |new| new.owner_uid == old.owner_uid) { return Ok(()); }
        let retired = self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(old.window.clone());
        drop(retired);
        let service = self.service_for_window()?;
        let mut visit = |window: &dyn RootWindowState| {
            // Original lambda re-reads mTmpWindow for each visited window.
            let old = self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window = window.retained_window_reference();
            if window.window_type() == 2005 && window.owner_uid == old.owner_uid {
                service.schedule_window_hide_timeout(&window)?;
            }
            Ok(false)
        };
        for child in self.policy_area_child_snapshot() {
            if child.for_all_windows_bottom_to_top(&mut visit)? { break; }
        }
        Ok(())
    }
    fn schedule_accessibility_window_focus_changed(&self) -> Result<(), CallbackFailure> {
        self.service_for_window()?.schedule_accessibility_window_focus_changed(self.owner_arc()?)
    }

    pub(in crate::window_manager) fn on_last_focused_task_display_area_changed(&self,
        area: Option<Arc<crate::window_manager::display_area::TaskDisplayArea>>) {
        let previous = std::mem::replace(&mut *self.orientation_requesting_task_display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), area);
        drop(previous);
    }

    pub(in crate::window_manager) fn is_orientation_requesting_task_display_area(&self,
        area: &crate::window_manager::display_area::TaskDisplayArea) -> bool {
        self.orientation_requesting_task_display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map_or(false, |current| std::ptr::eq(current.as_ref(), area))
    }

    pub(in crate::window_manager) fn top_running_activity_for_orientation(&self, consider_keyguard: bool)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        for area in self.task_display_areas_top_down() {
            if let Some(activity) = area.top_running_activity_considering_keyguard(consider_keyguard)? {
                return Ok(Some(activity));
            }
        }
        Ok(None)
    }

    /// Original display-local policy read under the caller's WMS global monitor.
    pub(in crate::window_manager) fn sandbox_display_apis(&self) -> bool {
        self.sandbox_display_apis.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn get_ignore_orientation_request(&self) -> Result<bool, CallbackFailure> {
        let policy = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent base not assigned"))?
            .orientation_policy();
        policy.ignores_requests()
    }

    pub(in crate::window_manager) fn handles_orientation_change(&self, orientation: i32)
        -> Result<bool, CallbackFailure> {
        Ok(!self.should_ignore_orientation_request(orientation)?
            && !self.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
                .is_fixed_to_user_rotation())
    }

    fn should_ignore_orientation_request(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        let policy = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent base not assigned"))?
            .orientation_policy();
        policy.should_ignore(orientation)
    }

    fn clear_orientation_source(&self) -> Result<(), CallbackFailure> {
        let old = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent base not assigned"))?
            .orientation_container().replace_orientation_source(None);
        drop(old);
        Ok(())
    }

    fn orientation_for_launch(&self) -> Result<i32, CallbackFailure> {
        let service = self.window_manager_for_orientation()?;
        if service.display_frozen_for_placement()
            && service.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_locked() {
            return Ok(self.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?.last_orientation());
        }
        let compat = self.display_rotation_compat_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(compat) = compat {
            let orientation = compat.orientation()?;
            if orientation != -1 {
                self.clear_orientation_source()?;
                return Ok(orientation);
            }
        }
        let orientation = crate::window_manager::display_area::container_orientation(-2, || Ok(true), |operation| {
            let mut base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            operation(base.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent base not assigned"))?.orientation_container());
            Ok(())
        })?;
        // DisplayArea's superclass override runs before DisplayContent's own policy check.
        let orientation = if self.should_ignore_orientation_request(orientation)? {
            self.clear_orientation_source()?;
            -2
        } else { orientation };
        if self.should_ignore_orientation_request(orientation)?
            || self.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?.is_fixed_to_user_rotation() {
            if let Some(top) = self.top_running_activity_for_orientation(true)? {
                if top.should_use_display_landscape_natural_orientation()? { return Ok(0); }
            }
            self.clear_orientation_source()?;
            return Ok(-1);
        }
        Ok(if orientation == -2 { -1 } else { orientation })
    }

    /// Original updateOrientation(freezeDisplayWindow, forceUpdate), preserving the
    /// ready guard, source/reversion notifications and freeze-before-config order.
    pub(in crate::window_manager) fn update_orientation_for_launch(self: &Arc<Self>,
        starting: Option<&Arc<ActivityRecord>>, force_update: bool)
        -> Result<Option<Configuration>, CallbackFailure> {
        if !self.is_ready_for_window_context().map_err(crate::window_manager::display_area::ordering_failure)? {
            return Ok(None);
        }
        if !self.update_orientation_for_launch_internal(force_update)? { return Ok(None); }
        if let Some(starting) = starting {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().and_then(Weak::upgrade).ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                    "DisplayContent Root retired during orientation update"))?;
            if !root.orientation_change_complete_for_animator()
                && starting.may_freeze_screen_for_orientation() {
                starting.start_freezing_screen_for_orientation()?;
            }
        }
        let mut config = Configuration::default();
        self.compute_screen_configuration_for_initial_ready(&mut config)
            .map_err(PlacementError::into_callback_failure)?;
        Ok(Some(config))
    }

    /// WindowContainer.getLastOrientationSource over THIS DC's inherited source.
    /// Self is represented by the existing non-owning marker; child recursion
    /// retains the actual terminal child allocation, never a synthetic DC wrapper.
    fn last_orientation_source(self: &Arc<Self>)
        -> Result<Option<crate::window_manager::display_area::ContainerOrientationSource>, CallbackFailure> {
        let source = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent base not assigned"))?
            .orientation_source();
        match source {
            Some(crate::window_manager::display_area::ContainerOrientationSource::Child(child)) =>
                child.clone().last_orientation_source().map(|source| Some(
                    crate::window_manager::display_area::ContainerOrientationSource::Child(source.unwrap_or(child)))),
            other => Ok(other),
        }
    }

    /// Original `activity == getLastOrientationSource()` identity test.
    pub(in crate::window_manager) fn is_last_orientation_source(self: &Arc<Self>, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        Ok(match self.last_orientation_source()? {
            Some(crate::window_manager::display_area::ContainerOrientationSource::Child(child)) => child.as_activity_record()
                .map_or(false, |source| std::ptr::eq(source.as_ref(), activity)),
            _ => false,
        })
    }

    /// Original no-argument updateOrientation, used after removal of a visible
    /// window. It returns the change fact without producing another configuration.
    pub(in crate::window_manager) fn update_orientation_for_window(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        self.update_orientation_for_launch_internal(false)
    }

    fn update_orientation_for_launch_internal(self: &Arc<Self>, force_update: bool)
        -> Result<bool, CallbackFailure> {
        // Java snapshots the DIRECT mLastOrientationSource, but compares it to
        // getLastOrientationSource's deepest source after getOrientation.
        let previous = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent base not assigned"))?
            .orientation_source();
        let orientation = self.orientation_for_launch()?;
        let source = self.last_orientation_source()?;
        let previous_identity = previous.as_ref().map(|value| match value {
            crate::window_manager::display_area::ContainerOrientationSource::SelfContainer => Arc::as_ptr(self).cast::<()>(),
            crate::window_manager::display_area::ContainerOrientationSource::Child(child) => Arc::as_ptr(child).cast::<()>(),
        });
        let source_identity = source.as_ref().map(|source| match source {
            crate::window_manager::display_area::ContainerOrientationSource::SelfContainer => Arc::as_ptr(self).cast::<()>(),
            crate::window_manager::display_area::ContainerOrientationSource::Child(child) => Arc::as_ptr(child).cast::<()>(),
        });
        if source_identity != previous_identity {
            let reversion = self.display_rotation_reversion_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if reversion.is_rotation_reversion_enabled()? { reversion.update_for_no_sensor_override()?; }
        }
        let record = source.and_then(|source| match source {
            crate::window_manager::display_area::ContainerOrientationSource::Child(child) => child.as_activity_record(),
            crate::window_manager::display_area::ContainerOrientationSource::SelfContainer => None,
        });
        if let Some(record) = record {
            if let Some(task) = record.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? {
                task.notify_requested_orientation_if_changed(orientation)?;
            }
            let top = if !record.is_visible_requested() {
                self.top_running_activity_for_orientation(false)?
            } else { Some(record.clone()) };
            if let Some(top) = top {
                if self.handle_top_activity_launching_in_different_orientation(&top, &record, true)? {
                    return Ok(false);
                }
            }
        }
        self.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
            .update_orientation_for_launch(orientation, force_update)
    }

    fn rotation_for_activity_in_different_orientation(&self, activity: &Arc<ActivityRecord>)
        -> Result<i32, CallbackFailure> {
        if self.transition_controller_for_activity_start()?.use_shell_transitions_rotation() {
            return Ok(-1);
        }
        let orientation = activity.override_orientation_for_parent()?;
        if !crate::window_manager::wms_instance::fixed_rotation_transform_enabled()?
            || self.should_ignore_orientation_request(orientation)? { return Ok(-1); }
        let mut candidate = activity.clone();
        if orientation == 3 {
            if let Some(below) = crate::window_manager::display_area::orientation_defining_activity_from_boundary(
                &|| Ok(self.policy_area_child_snapshot()), activity.as_ref(), &mut false)? {
                candidate = below;
            }
        }
        if !matches!(candidate.windowing_mode_for_visibility()
            .map_err(crate::window_manager::display_area::ordering_failure)?, 0 | 1)
            || candidate.requested_configuration_orientation_for_launch(true)?
                == self.configuration_pair_for_child().map_err(crate::window_manager::display_area::ordering_failure)?.0.orientation {
            return Ok(-1);
        }
        let rotation = self.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?;
        let current = rotation.rotation_for_configuration();
        let selected = rotation.rotation_for_orientation(candidate.requested_screen_orientation_for_rotation()?, current)?;
        Ok(if selected == current { -1 } else { selected })
    }

    fn fixed_rotation_listener(&self) -> Result<Arc<FixedRotationTransitionListener>, CallbackFailure> {
        self.fields_after_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.fixed_rotation_transition_listener.clone())
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent fields not assigned"))
    }

    fn has_top_fixed_rotation_launching_app(&self) -> Result<bool, CallbackFailure> {
        let fixed = self.fixed_rotation_launching_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(fixed) = fixed else { return Ok(false); };
        let recents = self.fixed_rotation_listener()?.animating_recents.clone();
        Ok(!recents.as_ref().map_or(false, |recents| Arc::ptr_eq(recents, &fixed)))
    }

    fn handle_top_activity_launching_in_different_orientation(&self,
        activity: &Arc<ActivityRecord>, source: &Arc<ActivityRecord>, check_opening: bool)
        -> Result<bool, CallbackFailure> {
        if !crate::window_manager::wms_instance::fixed_rotation_transform_enabled()? { return Ok(false); }
        if activity.is_finishing_fixed_rotation_transform()? { return Ok(false); }
        if activity.has_fixed_rotation_transform()? { return Ok(true); }
        if !activity.occludes_parent_for_visibility(false)? || activity.is_reported_drawn() {
            return Ok(false);
        }
        if check_opening {
            let transition = self.transition_controller_for_activity_start()?;
            if transition.is_shell_transitions_enabled() {
                if !transition.is_collecting_container(activity.as_ref())? { return Ok(false); }
            } else if !self.app_transition_for_launch()?.is_transition_set()
                || !self.is_opening_activity(activity)? {
                return Ok(false);
            }
            if activity.is_resumed_for_info()
                && !activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_in_resume_top_activity() {
                return Ok(false);
            }
        } else if !self.top_running_activity_for_orientation(false)?.as_ref()
            .map_or(false, |top| Arc::ptr_eq(top, activity)) {
            return Ok(false);
        }
        if self.last_wallpaper_visible.load(Ordering::Relaxed)
            && activity.windows_can_be_wallpaper_target()?
            && self.fixed_rotation_listener()?.animating_recents.is_none()
            && !self.transition_controller_for_activity_start()?.is_transient_launch(activity.as_ref())? {
            return Ok(false);
        }
        let rotation = self.rotation_for_activity_in_different_orientation(source)?;
        if rotation == -1 { return Ok(false); }
        let area = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.display_area_for_launch()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !area.match_parent_bounds()? { return Ok(false); }
        self.set_fixed_rotation_launching_app(activity, rotation)?;
        Ok(true)
    }

    pub(in crate::window_manager) fn should_defer_rotation_for_fixed_transition(&self) -> Result<bool, CallbackFailure> {
        let transition = self.transition_controller_for_activity_start()?;
        let source = if transition.is_shell_transitions_enabled() {
            let fixed = self.fixed_rotation_launching_app.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match fixed {
                Some(fixed) if transition.is_transient_launch(fixed.as_ref())? => Some(fixed),
                _ => None,
            }
        } else {
            let recents = self.fixed_rotation_listener()?.animating_recents.clone();
            if recents.is_some() && !self.has_top_fixed_rotation_launching_app()? { recents } else { None }
        };
        let Some(source) = source else { return Ok(false); };
        if source.requested_configuration_orientation_for_launch(true)? == 0 { return Ok(false); }
        self.window_manager_for_orientation()?.policy_for_display_content()
            .map_err(CallbackFailure::new)?.ok_to_animate(false)
    }

    pub(in crate::window_manager) fn mark_rotation_configuration_pending(&self) {
        self.layout_needed.store(true, Ordering::Relaxed);
        self.waiting_for_config.store(true, Ordering::Relaxed);
    }

    pub(in crate::window_manager) fn request_display_rotation(self: &Arc<Self>, from: i32, to: i32)
        -> Result<(), CallbackFailure> {
        if !self.last_has_content.load(Ordering::Relaxed) { return Ok(()); }
        let controller = self.transition_controller_for_activity_start()?;
        let already_collected = controller.is_collecting_container(self.as_ref())?;
        let transition = controller.collect_display_rotation(self.clone(), self.clone(), from, to)?;
        if !already_collected && controller.is_collecting_container(self.as_ref())? {
            if let Err(failure) = self.start_async_rotation(from, to) {
                if let Some(transition) = &transition {
                    controller.complete_display_configuration(transition, false)?;
                }
                return Err(failure);
            }
        }
        if let Some(transition) = transition {
            *self.pending_rotation_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(Arc::downgrade(&transition));
        }
        Ok(())
    }

    fn take_pending_rotation_transition(&self)
        -> Option<Arc<crate::native_activity_task_manager::ActivityTaskTransition>> {
        self.pending_rotation_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().and_then(|transition| transition.upgrade())
    }

    fn start_async_rotation(self: &Arc<Self>, from: i32, to: i32) -> Result<(), CallbackFailure> {
        if self.async_rotation_controller_for_drawing()?.is_some() { return Ok(()); }
        let controller = AsyncRotationController::new(self, from, to)?;
        if !controller.has_targets() { return Ok(()); }
        self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .async_rotation_controller = Some(controller.clone());
        let started = controller.start();
        if started.is_err() { started.and(self.finish_async_rotation_if_possible()) }
        else { started }
    }

    pub(in crate::window_manager) fn remote_display_change_for_rotation(&self)
        -> Result<Arc<RemoteDisplayChangeController>, CallbackFailure> {
        self.remote_display_change_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn apply_shell_rotation(&self, old_rotation: i32, rotation: i32) -> Result<(), CallbackFailure> {
        self.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
            .apply_current_rotation(self, old_rotation, rotation)?;
        let service = self.window_manager_for_orientation()?;
        let surface = self.policy_surface_control().map_err(crate::window_manager::display_area::ordering_failure)?;
        let (sync, _) = self.sync_transaction_for_surface_placement()?;
        let pending = self.pending_transaction_for_container()?;
        let display_manager = service.display_manager_internal()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let separate_transactions = !Arc::ptr_eq(&sync, &pending);
            let mut sync = crate::window_manager::display_area::PendingTransactionLease::new(sync)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            display_manager.perform_traversal(sync.transaction()).map_err(CallbackFailure::new)?;
            if separate_transactions {
                let mut pending = crate::window_manager::display_area::PendingTransactionLease::new(pending)
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                pending.transaction().set_fixed_transform_hint(&surface, rotation)?;
                sync.transaction().unset_fixed_transform_hint(&surface)?;
            }
        }
        service.schedule_animation_locked()?;
        service.dispatch_applied_display_rotation(self.display_id_for_root(), rotation)
    }

    pub(in crate::window_manager) fn on_descendant_orientation_changed(self: &Arc<Self>,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        let config = self.update_orientation_for_launch(requesting, false)?;
        let orientation = requesting.map_or(Ok(-2), |record| record.override_orientation_for_parent())?;
        let handled = self.handles_orientation_change(orientation)?;
        let Some(config) = config else { return Ok(handled); };
        if let Some(requesting) = requesting.filter(|_| handled) {
            let kept = self.update_display_override_configuration_for_launch(Some(&config), Some(requesting), false)?;
            requesting.set_frozen_before_destroy(true);
            if !kept {
                let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                root.resume_focused_tasks_for_launch(None, None, None, false)?;
            }
        } else {
            self.update_display_override_configuration_for_launch(Some(&config), None, false)?;
        }
        Ok(handled)
    }

    pub(in crate::window_manager) fn is_orienting_visible_window_for_tokens(&self, window: &dyn RootWindowState)
        -> Result<bool, CallbackFailure> {
        let service = self.window_manager_for_orientation()?;
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        if window.window_type() == 2040 { // PhoneWindowManager.isKeyguardHostWindow: notification shade.
            let atm = service.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?;
            if !atm.is_keyguard_locked_for_launch(self.display_id_for_root())
                && self.display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?.is_awake()
                && policy.ok_to_animate_ignoring_screen_on() { return Ok(false); }
            let unoccluding = self.app_transition_for_launch()?.contains_transit_request(9)
                && self.unknown_app_visibilities_resolved()?;
            if policy.is_keyguard_showing_and_not_occluded() || unoccluding { return Ok(true); }
        }
        Ok(!matches!(window.requested_screen_orientation(), -1 | 3 | -2))
    }

    pub(in crate::window_manager) fn set_focused_app(&self, next: Option<Arc<ActivityRecord>>)
        -> Result<bool, CallbackFailure> {
        if let Some(next) = next.as_ref() {
            let display = next.display_for_record_nullable()?;
            if display.as_ref().map_or(true, |display| !std::ptr::eq(display.as_ref(), self)) {
                let message = format!("{} is not on {} but {}", next.diagnostic_string()?,
                    self.name_for_focused_app()?, match display.as_ref() {
                        Some(display) => display.name_for_focused_app()?, None => "none".to_owned(),
                    });
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &message.to_utf16_vec())));
            }
            let area = next.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                .map(|task| task.display_area_for_launch()).transpose()?.flatten();
            self.on_last_focused_task_display_area_changed(area);
        }
        let current = self.focused_activity_for_record();
        let same = match (current.as_ref(), next.as_ref()) {
            (None, None) => true,
            (Some(current), Some(next)) => Arc::ptr_eq(current, next), _ => false,
        };
        if same { return Ok(false); }
        let old_task = current.as_ref().map(|record| record.task_for_info())
            .transpose().map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
        let new_task = next.as_ref().map(|record| record.task_for_info())
            .transpose().map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
        let previous = std::mem::replace(&mut *self.focused_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), next.clone());
        drop(previous);
        let same_task = match (old_task.as_ref(), new_task.as_ref()) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new), _ => false,
        };
        if !same_task {
            if let Some(task) = old_task { task.on_app_focus_changed(false)?; }
            if let Some(task) = new_task { task.on_app_focus_changed(true)?; }
        }
        self.input_monitor_for_activity().map_err(crate::window_manager::display_area::ordering_failure)?
            .set_focused_app_lw(next.as_ref())?;
        self.update_touch_exclude_region()?;
        Ok(true)
    }
    fn name_for_focused_app(&self) -> Result<String, CallbackFailure> {
        let info = self.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        Ok(format!("Display {} name=\"{}\"", self.display_id_for_root(),
            info.name.as_deref().unwrap_or("null")))
    }
    pub(in crate::window_manager) fn has_windows_for_placement(&self) -> Result<bool, String> {
        // Original placement traverses WindowStates, not the independent token map.
        // A published ActivityRecord with no client windows is not a WindowState.
        crate::window_manager::display_area::visit_windows_top_to_bottom(self.policy_area_child_snapshot(),
            &mut |_| Ok(true)).map_err(|failure| failure.to_string())
    }

    pub(in crate::window_manager) fn check_app_windows_ready_to_show(&self) -> Result<(), CallbackFailure> {
        for child in self.policy_area_child_snapshot().into_iter().rev() {
            child.check_app_windows_ready_to_show()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn update_windows_for_animator(&self) -> Result<(), CallbackFailure> {
        crate::window_manager::display_area::visit_windows_top_to_bottom(self.policy_area_child_snapshot(),
            &mut |window| { window.update_for_animator()?; Ok(false) })?;
        let controller = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent fields not assigned"))?
            .async_rotation_controller.clone();
        if let Some(controller) = controller { controller.update_target_windows()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn async_rotation_controller_for_drawing(&self)
        -> Result<Option<Arc<AsyncRotationController>>, CallbackFailure> {
        Ok(self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .async_rotation_controller.clone())
    }
    pub(in crate::window_manager) fn destroy_leaked_surfaces(&self) -> Result<bool, CallbackFailure> {
        let previous = self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
        let service = self.window_manager_for_orientation()?;
        let mut transaction = native_framework::native_surface_control_client::Transaction::new();
        RootDisplayChild::for_all_windows_bottom_to_top_callback(self, &mut |entry| {
            let window = entry.retained_window_reference();
            let animator = window.window_animator()?;
            let Some(controller) = animator.surface_controller() else { return Ok(false); };
            if !service.session_exists_for_surface(&animator.session_for_surface()) {
                let mut message: Vec<u16> = "LEAKED SURFACE (session doesn't exist): ".to_utf16_vec();
                message.extend(window.description_utf16());
                message.extend(" surface=".encode_utf16());
                message.extend(controller.description_utf16()?);
                message.extend(" token=".encode_utf16());
                // In the selected application-window path mToken is this same
                // ActivityRecord, so Java's virtual toString is the AR override.
                message.extend(window.token.name_utf16()?);
                message.extend(format!(" pid={} uid={}", window.session.pid, window.session.uid).encode_utf16());
                let _ = native_framework::native_log_println::println_buffer(
                    3, 5,
                    crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
                animator.destroy_surface(&mut transaction)?;
                service.add_force_remove_for_surface(window.clone());
                // Retain the complete leaked-window envelope while retiring the previous entry.
                #[allow(clippy::redundant_clone)]
                let previous = self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(window.window.clone());
                drop(previous);
            } else if !window.token.is_client_visible()? {
                let mut message: Vec<u16> = "LEAKED SURFACE (app token hidden): ".to_utf16_vec();
                message.extend(window.description_utf16());
                message.extend(" surface=".encode_utf16());
                message.extend(controller.description_utf16()?);
                message.extend(" token=".encode_utf16());
                message.extend(window.token.name_utf16()?);
                let _ = native_framework::native_log_println::println_buffer(
                    3, 5,
                    crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
                animator.destroy_surface(&mut transaction)?;
                // Same original root/lifetime contract for the hidden-token branch.
                #[allow(clippy::redundant_clone)]
                let previous = self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(window.window.clone());
                drop(previous);
            }
            Ok(false)
        })?;
        transaction.apply();
        Ok(self.tmp_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some())
    }

    pub(in crate::window_manager) fn finish_async_rotation_if_possible(&self) -> Result<(), CallbackFailure> {
        let controller = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .expect("original DisplayContent field initializers").async_rotation_controller.clone();
        if let Some(controller) = controller {
            let rotation = self.display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !rotation.has_seamless_rotating_window() {
                let completed = controller.complete_all();
                let previous = self.fields_through_session.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
                    .expect("original DisplayContent field initializers").async_rotation_controller.take();
                drop(previous);
                completed?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn should_sync_rotation_change(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<bool, CallbackFailure> {
        let controller = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .expect("original DisplayContent field initializers").async_rotation_controller.clone();
        Ok(controller.as_ref().map_or(true, |controller| !controller.is_async(window)))
    }
    pub(in crate::window_manager) fn finish_async_rotation_for_token(&self, token: &crate::window_manager::window_token::WindowTokenReference)
        -> Result<(), CallbackFailure> {
        let controller = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .expect("original DisplayContent field initializers").async_rotation_controller.clone();
        if let Some(controller) = controller {
            if controller.complete_rotation(token)? {
                let previous = self.fields_through_session.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
                    .expect("original DisplayContent field initializers").async_rotation_controller.take();
                drop(previous);
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn last_has_content_for_window(&self) -> bool {
        self.last_has_content.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn on_window_freeze_timeout(&self) -> Result<(), CallbackFailure> {
        let tag = "WindowManager".to_utf16_vec();
        let _ = native_framework::native_log_output::record_utf16(
            native_framework::native_log_output::SYSTEM, 5, &tag,
            &"Window freeze timeout expired.".to_utf16_vec());
        let service = self.service_for_window()?;
        service.set_windows_freezing_screen_timed_out();
        RootDisplayChild::for_all_windows_top_to_bottom(self, &mut |window| {
            let window = window.retained_window_reference();
            if !window.orientation_changing()? { return Ok(false); }
            window.orientation_change_timed_out();
            let duration = native_framework::native_system_clock_client::elapsed_realtime()
                .wrapping_sub(service.display_freeze_time_for_window()) as i32;
            window.set_last_freeze_duration(duration);
            let mut message = "Force clearing orientation change: ".to_utf16_vec();
            message.extend(window.diagnostic_string());
            let _ = native_framework::native_log_output::record_utf16(
                native_framework::native_log_output::SYSTEM, 5, &tag, &message);
            Ok(false)
        })?;
        service.perform_surface_placement_locked()
    }
    pub(in crate::window_manager) fn send_new_configuration_for_rotation(&self) -> Result<(), CallbackFailure> {
        self.send_new_configuration_for_policy().map_err(PlacementError::into_callback_failure)
    }
    pub(in crate::window_manager) fn send_new_configuration_for_window(&self) -> Result<(), CallbackFailure> {
        self.send_new_configuration_for_policy().map_err(PlacementError::into_callback_failure)
    }

    pub(in crate::window_manager) fn contains_window_token_for_record(&self, record: &Arc<ActivityRecord>) -> Result<bool, String> {
        let token: Arc<dyn DisplayAreaObject> = record.clone();
        Ok(self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent fields are not assigned")?.token_map.get(&record.token)
            .map_or(false, |value| crate::window_manager::display_area::same_container(value, &token)))
    }

    /// Original getWindowToken reads this DisplayContent's own mTokenMap.
    /// The selected ActivityRecord writer uses its actual Binder key; no Activity
    /// tree search or cached Root/Task projection replaces this lookup.
    pub(in crate::window_manager) fn window_token_for_add(&self, token: Option<&binder::SpIBinder>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(token.and_then(|token| fields.token_map.get(token).cloned()))
    }

    pub(in crate::window_manager) fn add_non_activity_window_token(self: &Arc<Self>, token: &Arc<crate::window_manager::window_token::WindowToken>)
        -> Result<(), CallbackFailure> {
        let binder = token.binder()?;
        let root = self.root_for_visible_child_request()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if root.window_token_display(token)?.is_some() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"WindowToken is already mapped to a display".to_utf16_vec())));
        }
        let previous = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .token_map.insert(binder, token.clone());
        drop(previous);
        token.set_display_content(self)?;
        // This DefaultProvider has no DisplayAreaGroup roots, so its original
        // selectRoot function returns this display before reading token options.
        let layer = token.window_layer_from_type()?;
        if layer == 2 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"There shouldn't be WindowToken on APPLICATION_LAYER".to_utf16_vec())));
        }
        let area = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_token_area_for_layer(layer)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(ime) = Arc::clone(&area).as_ime_container() {
            ime.add_window_token_child(token, self)
        } else {
            area.as_display_area().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .add_window_token_child(token, self)
        }
    }

    pub(in crate::window_manager) fn remove_window_token(&self, binder: &binder::SpIBinder, animate_exit: bool)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let token = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.token_map.remove(binder);
        if let Some(token) = token.as_ref().and_then(|token| Arc::clone(token).as_non_activity_window_token()) {
            token.set_exiting(animate_exit)?;
        }
        Ok(token)
    }
    pub(in crate::window_manager) fn update_input_windows_after_token_removal(&self) -> Result<(), CallbackFailure> {
        let monitor = self.input_monitor.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        monitor.update_input_windows_lw(true)
    }

    /// Same constructor-retained mDisplay used by addWindow's access and
    /// presentation preflight, with no updated DisplayInfo substitution.
    pub(in crate::window_manager) fn display_for_window_add(&self) -> Result<Display, CallbackFailure> {
        self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original DisplayContent.getDisplayUiContext delegates to its existing DisplayPolicy.
    pub(in crate::window_manager) fn display_ui_context(&self)
        -> Result<native_framework::native_context_impl::NativeApplicationContext, CallbackFailure> {
        let policy = self.display_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(policy.system_ui_context())
    }
    pub(in crate::window_manager) fn display_policy_for_window_add(&self) -> Result<Arc<DisplayPolicy>, CallbackFailure> {
        self.display_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn reparent_activity_window_token(self: &Arc<Self>, record: Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let previous = record.display_for_record_nullable()?;
        if previous.as_ref().map_or(false, |previous| Arc::ptr_eq(previous, self)) { return Ok(()); }
        if let Some(previous) = previous.as_ref() {
            let removed = previous.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
                .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent fields are not assigned"))?
                .token_map.remove(&record.token);
            drop(removed);
        }
        let service = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent RootDisplayArea not assigned"))?
            .animation_service().map_err(crate::window_manager::display_area::ordering_failure)?;
        for display in service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .display_children_for_rotation().map_err(crate::window_manager::display_area::ordering_failure)?
            .into_iter().rev() {
            if display.contains_window_token_for_record(&record).map_err(crate::window_manager::display_area::ordering_failure)? {
                let message: Vec<u16> = format!("Can't map activity token to display {}: already mapped to display {}",
                    self.display_id_for_root(), display.display_id()).to_utf16_vec();
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        }
        let token: Arc<dyn DisplayAreaObject> = record.clone();
        let old = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent fields are not assigned"))?
            .token_map.insert(record.token.clone(), token);
        drop(old);
        if service.accessibility_has_callbacks_for_animator().map_err(crate::window_manager::display_area::ordering_failure)? {
            let controller = service.accessibility_controller_for_windows()?;
            let previous_id = previous.as_ref().map_or(-1, |display| display.display_id_for_root());
            let uid = binder::ThreadState::get_calling_uid() as i32;
            controller.on_some_window_resized_or_moved_with_calling_uid(uid, previous_id)?;
            controller.on_some_window_resized_or_moved_with_calling_uid(uid, self.display_id_for_root())?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn check_app_transition_for_placement(&self) -> Result<(), CallbackFailure> {
        let transition = self.app_transition_for_launch()?;
        if transition.is_ready() {
            let controller = self.app_transition_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            controller.handle_app_transition_ready()?;
        }
        // Fresh reads: handleReady may synchronously change both state and participants.
        if transition.is_running() && !self.is_app_transitioning()? {
            self.handle_animating_stopped_and_transition()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn app_transition_activity_count(&self, opening: bool) -> Result<usize, CallbackFailure> {
        let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(if opening { fields.opening_apps.len() } else { fields.closing_apps.len() })
    }
    pub(in crate::window_manager) fn app_transition_activity_at(&self, opening: bool, index: usize)
        -> Result<Arc<ActivityRecord>, CallbackFailure> {
        let value = {
            let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (if opening { &fields.opening_apps } else { &fields.closing_apps }).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
        };
        value.downcast::<ActivityRecord>().map_err(|_| native_throwable_sdk::class_cast_message(None))
    }
    pub(in crate::window_manager) fn changing_transition_count(&self) -> Result<usize, CallbackFailure> {
        Ok(self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.changing_containers.len())
    }
    /// Diagnostic-only scalar/identity read of these actual participant sets.
    /// No package/name/payload, owner callback, Binder transaction or CF consumption.
    pub(in crate::window_manager) fn app_transition_participants_diagnostic(&self) -> String {
        let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(fields) = fields.as_ref() else { return "participants=UNKNOWN".to_owned(); };
        let records = |values: &[Arc<dyn Any + Send + Sync>]| {
            values.iter().map(|entry| match entry.downcast_ref::<ActivityRecord>() {
                Some(record) => format!("record_local=0x{:x}/token_local=0x{:x}",
                    record as *const ActivityRecord as usize, record.token.as_native() as usize),
                None => "record=UNKNOWN".to_owned(),
            }).collect::<Vec<_>>().join(",")
        };
        format!("opening_count={} closing_count={} changing_count={} opening=[{}] closing=[{}] changing_local={:?}",
            fields.opening_apps.len(), fields.closing_apps.len(), fields.changing_containers.len(),
            records(&fields.opening_apps), records(&fields.closing_apps),
            fields.changing_containers.iter().map(|entry| Arc::as_ptr(entry).cast::<()>() as usize).collect::<Vec<_>>())
    }
    pub(in crate::window_manager) fn changing_transition_at(&self, index: usize)
        -> Result<Arc<dyn DisplayAreaObject>, CallbackFailure> {
        self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .changing_containers.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
    pub(in crate::window_manager) fn is_changing_for_app_transition(&self, container: &dyn DisplayAreaObject)
        -> Result<bool, CallbackFailure> {
        let identity = container as *const _ as *const ();
        Ok(self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .changing_containers.iter().any(|entry|
                std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), identity)))
    }
    pub(in crate::window_manager) fn has_rotation_animation_for_transition(&self) -> bool {
        self.screen_rotation_animation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    pub(in crate::window_manager) fn take_no_animation_transition_tokens(&self) -> Result<Vec<binder::SpIBinder>, CallbackFailure> {
        Ok(std::mem::take(&mut self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.no_animation_notify_on_transition_finished))
    }
    pub(in crate::window_manager) fn clear_no_animation_transition_tokens(&self) -> Result<(), CallbackFailure> {
        let retired = self.take_no_animation_transition_tokens()?;
        drop(retired);
        Ok(())
    }
    pub(in crate::window_manager) fn skip_app_transition_animation(&self) -> bool {
        self.skip_app_transition_animation.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn clear_skip_app_transition_animation(&self) {
        self.skip_app_transition_animation.store(false, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn mark_skip_app_transition_animation(&self) {
        self.skip_app_transition_animation.store(true, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn finish_app_transition_participant_sets(&self) -> Result<(), CallbackFailure> {
        let opening = std::mem::take(&mut self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.opening_apps);
        drop(opening);
        let closing = std::mem::take(&mut self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.closing_apps);
        drop(closing);
        let changing = std::mem::take(&mut self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.changing_containers);
        drop(changing);
        self.unknown_app_visibility_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clear();
        let retired = std::mem::take(&mut self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.closing_changing_containers);
        drop(retired);
        Ok(())
    }
    pub(in crate::window_manager) fn handle_closing_changing_containers_without_participants(&self)
        -> Result<(), CallbackFailure> {
        if !self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .closing_changing_containers.is_empty() {
            return Err(crate::window_manager::display_area::ordering_failure(
                "AppTransitionController live closing-changing TaskFragment surface receiver is not paired"));
        }
        Ok(())
    }
    fn is_app_transitioning(&self) -> Result<bool, CallbackFailure> {
        fn visit(children: Vec<Arc<dyn DisplayAreaObject>>) -> Result<bool, CallbackFailure> {
            for child in children.into_iter().rev() {
                if let Some(activity) = child.clone().as_activity_record() {
                    if activity.is_animating(2 | 1, -1)? { return Ok(true); }
                } else if visit(child.animation_children()?)? { return Ok(true); }
            }
            Ok(false)
        }
        visit(self.policy_area_child_snapshot())
    }
    fn handle_animating_stopped_and_transition(&self) -> Result<(), CallbackFailure> {
        let transition = self.app_transition_for_launch()?;
        transition.set_idle()?;
        let count = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .no_animation_notify_on_transition_finished.len();
        for index in (0..count).rev() {
            let token = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .no_animation_notify_on_transition_finished.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            transition.notify_app_transition_finished_locked(&token)?;
        }
        self.clear_no_animation_transition_tokens()?;
        self.wallpaper_controller_for_window()?.hide_deferred_wallpapers_legacy()?;
        let has_freezer = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().layer_state().freezer_leash.is_some();
        if has_freezer { return Err(crate::window_manager::display_area::ordering_failure(
            "DisplayContent transition-done SurfaceFreezer unfreeze receiver is not paired")); }
        let count = self.policy_area_child_snapshot().len();
        for index in (0..count).rev() {
            let child = self.policy_area_child_snapshot().get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.on_app_transition_done()?;
        }
        let service = self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?;
        service.set_windows_changed_for_token();
        let fixed = self.fixed_rotation_launching_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(fixed) = fixed {
            if !fixed.is_visible_requested() && !fixed.is_visible() {
                self.clear_fixed_rotation_launching_app()?;
            }
        }
        if native_framework::native_protolog_owner::wm_debug_wallpaper_enabled() {
            return Err(crate::window_manager::display_area::ordering_failure("DisplayContent transition-done enabled ProtoLog is not paired"));
        }
        self.compute_ime_target(true)?;
        self.wallpaper_may_change.store(true, Ordering::Relaxed);
        service.set_focus_may_change(true);
        self.mark_layout_change_for_placement(1);
        Ok(())
    }
    pub(in crate::window_manager) fn is_layout_needed_for_placement(&self) -> bool {
        self.layout_needed.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn set_layout_needed_for_task_reparent(&self) {
        self.layout_needed.store(true, Ordering::Relaxed);
    }

    pub(in crate::window_manager) fn mark_layout_change_for_placement(&self, change: i32) {
        self.pending_layout_changes.fetch_or(change, Ordering::Relaxed);
    }

    pub(in crate::window_manager) fn wallpaper_may_change_for_placement(&self) -> bool {
        self.wallpaper_may_change.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn clear_wallpaper_may_change(&self) {
        self.wallpaper_may_change.store(false, Ordering::Relaxed);
    }

    pub(in crate::window_manager) fn update_input_and_regions_after_placement(&self) -> Result<(), CallbackFailure> {
        let monitor = self.input_monitor.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        monitor.update_input_windows_lw(true)?;
        self.update_system_gesture_exclusion()?;
        self.update_keep_clear_areas()?;
        self.update_touch_exclude_region()
    }

    fn process_task_for_touch_exclude_region(&self, task: &Arc<crate::window_manager::task::Task>,
        focused: &Arc<crate::window_manager::task::Task>, delta: i32) -> Result<(), CallbackFailure> {
        let Some(top) = task.top_visible_activity_for_touch()? else { return Ok(()); };
        if !top.has_content_to_display()? { return Ok(()); }
        let bounds = if task.activity_type() == 2 && task.is_visible_for_system_bars()?
            && task.is_resizeable_for_info()? {
            task.display_area_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .window_configuration_for_ordering()?.bounds
        } else { task.dim_bounds_for_input()? };
        {
            let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            fields.tmp_rect = bounds;
            if Arc::ptr_eq(task, focused) { fields.tmp_rect2 = fields.tmp_rect; }
        }
        let freeform = task.windowing_mode_for_launch()? == 5;
        if !Arc::ptr_eq(task, focused) || freeform {
            if freeform {
                let rect = {
                    let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    fields.tmp_rect.inset([delta.wrapping_neg(); 4]);
                    fields.tmp_rect
                };
                let state = self.insets_state_controller_for_policy()
                    .map_err(crate::window_manager::display_area::ordering_failure)?.raw_state();
                let insets = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .calculate_insets(rect, 519 | 8, false);
                self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.tmp_rect.inset(insets);
            }
            let (rect, region) = {
                let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                (fields.tmp_rect, Arc::clone(&fields.touch_exclude_region))
            };
            region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .op_rect(rect.left, rect.top, rect.right, rect.bottom, 0);
        }
        Ok(())
    }

    /// Original forAllTasks is children-before-self, with top-to-bottom siblings.
    pub(in crate::window_manager) fn visit_tasks_for_snapshot(&self,
        callback: &mut dyn FnMut(&Arc<crate::window_manager::task::Task>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.visit_tasks_for_touch(callback)
    }

    /// Original forAllTasks is children-before-self, with top-to-bottom siblings.
    fn visit_tasks_for_touch(&self, callback: &mut dyn FnMut(&Arc<crate::window_manager::task::Task>)
        -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        fn visit(task: Arc<crate::window_manager::task::Task>, callback: &mut dyn FnMut(&Arc<crate::window_manager::task::Task>)
            -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
            let count = task.animation_children()?.len();
            for index in (0..count).rev() {
                let child = task.animation_children()?.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if let Some(child) = child.as_task() { visit(child, callback)?; }
            }
            callback(&task)
        }
        for task in self.root_tasks_top_down()? { visit(task, callback)?; }
        Ok(())
    }

    pub(in crate::window_manager) fn update_touch_exclude_region(&self) -> Result<(), CallbackFailure> {
        let focused = match self.focused_activity_for_record() {
            Some(activity) => activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?,
            None => None,
        };
        let (region, temporary) = {
            let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (Arc::clone(&fields.touch_exclude_region), Arc::clone(&fields.tmp_region))
        };
        if let Some(focused) = focused {
            let (width, height) = {
                let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                (fields.display_info.logical_width, fields.display_info.logical_height)
            };
            region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_rect(0, 0, width, height);
            // Rust's float-to-int cast has the same Java NaN/saturation/truncation.
            let delta = (30.0 * self.display_metrics_for_input()?.density) as i32;
            {
                let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                fields.tmp_rect = Rect::default();
                fields.tmp_rect2 = Rect::default();
            }
            self.visit_tasks_for_touch(&mut |task| self.process_task_for_touch_exclude_region(task, &focused, delta))?;
            let focused_bounds = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.tmp_rect2;
            if !focused_bounds.is_empty() {
                region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .op_rect(focused_bounds.left, focused_bounds.top, focused_bounds.right, focused_bounds.bottom, 2);
            }
        } else { region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_empty(); }
        if let Some(window) = self.input_method_window_for_insets() {
            if window.is_visible() {
                window.touchable_region(&mut temporary.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
                region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .op_region(&temporary.lock().unwrap_or_else(std::sync::PoisonError::into_inner), 2);
            }
        }
        let count = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.tap_excluded_windows.len();
        for index in (0..count).rev() {
            let window = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.tap_excluded_windows.get(index)
                .cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !window.is_visible() { continue; }
            window.touchable_region(&mut temporary.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
            region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .op_region(&temporary.lock().unwrap_or_else(std::sync::PoisonError::into_inner), 2);
        }
        let mut amendment = Region::obtain();
        let count = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.tap_exclude_providing_windows.len();
        for index in (0..count).rev() {
            let window = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.tap_exclude_providing_windows.get(index)
                .cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            window.tap_exclude_region(&mut amendment);
            region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).op_region(&amendment, 2);
        }
        amendment.recycle();
        let tap = self.tap_detector.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        tap.set_touch_exclude_region(&region.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        Ok(())
    }

    pub(in crate::window_manager) fn update_keep_clear_areas(&self) -> Result<(), CallbackFailure> {
        let restricted = native_framework::native_display_window_listener::rect_set::RectArraySet::new();
        let unrestricted = native_framework::native_display_window_listener::rect_set::RectArraySet::new();
        let service=self.collect_keep_clear_areas_for_anr(&restricted,&unrestricted)?;
        let (old_restricted, old_unrestricted) = {
            let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fields.restricted_keep_clear_areas.clone(), fields.unrestricted_keep_clear_areas.clone())
        };
        if !old_restricted.equals(&restricted)? || !old_unrestricted.equals(&unrestricted)? {
            let retired = {
            let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                (std::mem::replace(&mut fields.restricted_keep_clear_areas, restricted.clone()),
                    std::mem::replace(&mut fields.unrestricted_keep_clear_areas, unrestricted.clone()))
            };
            drop(retired);
            service.dispatch_keep_clear_areas_changed(self.display_id_for_root(), &restricted, &unrestricted)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn apply_surface_changes_for_initial_placement(&self)
        -> Result<(), PlacementError> {
        let diagnostics = crate::window_manager::window_surface_placer::placement_diagnostics_enabled();
        self.surface_placement_step(diagnostics, "applySurfaceChangesTransaction", 0, ||
            self.apply_surface_changes_transaction(diagnostics))
    }

    // Only invocation-local observation. No storage guard spans this logger or the
    // producer's borrowed Throwable readout; target addresses are process-local.
    fn surface_placement_diagnostic(&self, operation: &str, phase: &str,
        target: usize, fields: &str) {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade);
        let service = root.as_ref().and_then(|root| root.window_manager_service());
        let sequence = service.as_ref().map(|service| service.transaction_sequence_for_window());
        native_framework::native_log_output::info_record(3, "NativeWindowDiag",
            &format!("DIAG placement owner=DisplayContent operation={operation} phase={phase} dc=0x{:x} display={} root=0x{:x} sequence={sequence:?} target_local=0x{target:x} local_identity=true {fields}",
                self as *const Self as usize, self.display_id_for_root(),
                root.as_ref().map_or(0, |root| Arc::as_ptr(root) as usize)));
    }

    fn surface_placement_call<T>(&self, diagnostics: bool, operation: &'static str,
        target: usize, call: impl FnOnce() -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        if diagnostics { self.surface_placement_diagnostic(operation, "enter", target, "status=enter"); }
        let result = call();
        if diagnostics || result.is_err() {
            self.surface_placement_diagnostic(operation, "return", target,
                &crate::window_manager::window_surface_placer::placement_failure_fields(result.as_ref().err()));
        }
        result
    }

    fn surface_placement_step<T>(&self, diagnostics: bool, operation: &'static str,
        target: usize, call: impl FnOnce() -> Result<T, PlacementError>)
        -> Result<T, PlacementError> {
        if diagnostics { self.surface_placement_diagnostic(operation, "enter", target, "status=enter"); }
        let result = call();
        if diagnostics || result.is_err() {
            self.surface_placement_diagnostic(operation, "return", target,
                &crate::window_manager::root_window_container::placement_error_fields(result.as_ref().err()));
        }
        result
    }

    pub(in crate::window_manager) fn perform_layout(&self, initial: bool, update_input_windows: bool)
        -> Result<(), CallbackFailure> {
        self.perform_layout_for_surface_placement(initial, update_input_windows, false)
    }
    fn perform_layout_for_surface_placement(&self, initial: bool, update_input_windows: bool,
        diagnostics: bool) -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(32, Some("performLayout"));
        let result = self.perform_layout_no_trace(initial, update_input_windows, diagnostics);
        native_framework::native_trace_client::trace_end(32);
        result
    }
    fn perform_layout_no_trace(&self, initial: bool, update_input_windows: bool, diagnostics: bool)
        -> Result<(), CallbackFailure> {
        if !self.layout_needed.swap(false, Ordering::Relaxed) { return Ok(()); }
        let sequence = self.layout_seq.load(Ordering::Relaxed).wrapping_add(1);
        self.layout_seq.store(if sequence < 0 { 0 } else { sequence }, Ordering::Relaxed);
        self.tmp_initial.store(initial, Ordering::Relaxed);
        self.surface_placement_call(diagnostics, "forAllWindows.layout.nonAttached", 0, ||
            self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            let target = Arc::as_ptr(&window.window) as usize;
            if window.layout_attached() || !self.surface_placement_call(diagnostics,
                "WindowState.layoutRequired.nonAttached", target, || window.layout_required(false))? {
                return Ok(false);
            }
            let first_layout = window.prepare_layout(self.tmp_initial.load(Ordering::Relaxed));
            let frames = self.display_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.surface_placement_call(diagnostics, "DisplayPolicy.layoutWindow.nonAttached", target, ||
                self.display_policy_for_window_add()?.layout_window(&window, None, &frames))?;
            window.finish_layout(self.layout_seq.load(Ordering::Relaxed), first_layout);
            Ok(false)
        }))?;
        self.surface_placement_call(diagnostics, "forAllWindows.layout.attached", 0, ||
            self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            let target = Arc::as_ptr(&window.window) as usize;
            if !window.layout_attached() || !self.surface_placement_call(diagnostics,
                "WindowState.layoutRequired.attached", target, || window.layout_required(true))? {
                return Ok(false);
            }
            window.prepare_layout(self.tmp_initial.load(Ordering::Relaxed));
            let frames = self.display_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.surface_placement_call(diagnostics, "DisplayPolicy.layoutWindow.attached", target, ||
                self.display_policy_for_window_add()?.layout_window(&window,
                    window.parent_window_for_layout()?.as_ref(), &frames))?;
            window.finish_layout(self.layout_seq.load(Ordering::Relaxed), false);
            Ok(false)
        }))?;
        let monitor = self.input_monitor.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        monitor.set_update_input_windows_needed();
        if update_input_windows { monitor.update_input_windows_lw(false)?; }
        Ok(())
    }

    fn with_surface_changes_state<T>(&self, operation: impl FnOnce(&mut ApplySurfaceChangesTransactionState) -> T)
        -> Result<T, CallbackFailure> {
        let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(operation(&mut fields.apply_surface_changes))
    }

    fn apply_window_surface_changes(&self, window: &crate::window_manager::window_state::WindowStateReference,
        diagnostics: bool)
        -> Result<(), CallbackFailure> {
        let target = Arc::as_ptr(&window.window) as usize;
        let obscured = self.with_surface_changes_state(|state| state.obscured)?;
        let obscured_changed = window.set_obscured_for_placement(obscured);
        if !self.with_surface_changes_state(|state| state.obscured)? {
            let displayed = self.surface_placement_call(diagnostics, "WindowState.isDisplayed", target,
                || window.is_displayed())?;
            if displayed && self.surface_placement_call(diagnostics, "WindowState.isObscuringDisplay", target,
                || window.is_obscuring_display())? {
                let old = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .obscuring_window.replace(Arc::clone(&window.window));
                drop(old);
                self.with_surface_changes_state(|state| state.obscured = true)?;
            }
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let has_content = self.surface_placement_call(diagnostics, "Root.handleNotObscuredLocked", target, ||
                root.handle_not_obscured_locked(window,
                self.with_surface_changes_state(|state| state.obscured)?,
                self.with_surface_changes_state(|state| state.syswin)?))?;
            let policy = self.display_policy_for_window_add()?;
            if !self.with_surface_changes_state(|state| state.display_has_content)?
                && !self.surface_placement_call(diagnostics, "DisplayPolicy.isWindowExcludedFromContent", target,
                    || policy.is_window_excluded_from_content(window))? {
                self.with_surface_changes_state(|state| state.display_has_content |= has_content)?;
            }
            if window.has_surface() && displayed {
                if window.attributes.flags.load(Ordering::Relaxed) & 0x80 != 0 {
                    let old = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .tmp_hold_screen_window.replace(Arc::clone(&window.window));
                    drop(old);
                }
                let window_type = window.window_type();
                if window_type == 2008 || window_type == 2010
                    || (window_type == 2040 && self.service_for_window()?.policy_for_display_content()
                        .map_err(CallbackFailure::new)?.is_keyguard_showing()) {
                    self.with_surface_changes_state(|state| state.syswin = true)?;
                }
                let rate = *window.attributes.preferred_refresh_rate.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                self.with_surface_changes_state(|state| {
                    if state.preferred_refresh_rate == 0.0 && rate != 0.0 { state.preferred_refresh_rate = rate; }
                    state.prefer_minimal_post_processing |= window.attributes.prefer_minimal_post_processing.load(Ordering::Relaxed);
                    state.disable_hdr_conversion |= window.attributes.display_flags.load(Ordering::Relaxed) & 1 != 0;
                })?;
                let rate_policy = policy.refresh_rate_policy_for_window()?;
                let mode = self.surface_placement_call(diagnostics, "RefreshRatePolicy.preferredModeId", target,
                    || rate_policy.preferred_mode_id(window))?;
                if self.surface_placement_call(diagnostics, "WindowState.windowingMode", target,
                    || window.windowing_mode_for_policy())? != 2 {
                    self.with_surface_changes_state(|state| {
                        if state.preferred_mode_id == 0 && mode != 0 { state.preferred_mode_id = mode; }
                    })?;
                }
                let rate = self.surface_placement_call(diagnostics, "RefreshRatePolicy.preferredMinRefreshRate", target,
                    || rate_policy.preferred_min_refresh_rate(window))?;
                self.with_surface_changes_state(|state| {
                    if state.preferred_min_refresh_rate == 0.0 && rate != 0.0 { state.preferred_min_refresh_rate = rate; }
                })?;
                let rate = self.surface_placement_call(diagnostics, "RefreshRatePolicy.preferredMaxRefreshRate", target,
                    || rate_policy.preferred_max_refresh_rate(window))?;
                self.with_surface_changes_state(|state| {
                    if state.preferred_max_refresh_rate == 0.0 && rate != 0.0 { state.preferred_max_refresh_rate = rate; }
                })?;
            }
        }
        if obscured_changed && window.is_visible()
            && self.wallpaper_controller_for_window()?
                .is_wallpaper_target(window) {
            self.surface_placement_call(diagnostics, "WallpaperController.updateWallpaperVisibility", target, ||
                self.wallpaper_controller_for_window()?.update_wallpaper_visibility())?;
        }
        self.surface_placement_call(diagnostics, "WindowState.handleWindowMovedIfNeeded", target, ||
            window.handle_window_moved_if_needed())?;
        let animator = window.window_animator()?;
        window.reset_content_changed();
        if window.has_surface() && self.surface_placement_call(diagnostics,
            "WindowStateAnimator.commitFinishDrawingLocked", target, || animator.commit_finish_drawing_locked())?
            && self.display_id_for_root() == 0 && window.has_wallpaper() {
            self.wallpaper_may_change.store(true, Ordering::Relaxed);
            self.pending_layout_changes.fetch_or(4, Ordering::Relaxed);
        }
        if let Some(activity) = window.activity_record()?.filter(|activity| activity.is_visible_requested()) {
            self.surface_placement_call(diagnostics, "ActivityRecord.updateLetterboxSurface", target, ||
                activity.update_letterbox_surface_for_window(window))?;
            if self.surface_placement_call(diagnostics, "ActivityRecord.updateDrawnWindowStates", target, ||
                activity.update_drawn_window_states(window))? {
                let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !fields.tmp_update_all_drawn.iter().any(|existing| Arc::ptr_eq(existing, &activity)) {
                    fields.tmp_update_all_drawn.push(activity);
                }
            }
        }
        self.surface_placement_call(diagnostics, "WindowState.updateResizingWindowIfNeeded", target, ||
            window.update_resizing_window_if_needed())
    }

    fn apply_surface_changes_transaction(&self, diagnostics: bool)
        -> Result<(), PlacementError> {
        let no_windows = !self.surface_placement_step(diagnostics, "hasWindows", 0, ||
            self.has_windows_for_placement().map_err(Into::into))?;
        let retired = {
            let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fields.tmp_hold_screen_window.take(), fields.obscuring_window.take(),
                std::mem::take(&mut fields.tmp_update_all_drawn))
        };
        drop(retired);
        let changes = self.pending_layout_changes.load(Ordering::Relaxed);
        if changes & 4 != 0 {
            let wallpaper = self.wallpaper_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("DisplayContent mWallpaperController is null")?;
            self.surface_placement_call(diagnostics, "WallpaperController.adjustWallpaperWindows", 0, ||
                wallpaper.adjust_wallpaper_windows())?;
        }
        if changes & 2 != 0 && self.surface_placement_call(diagnostics, "updateOrientation", 0, ||
            self.owner_arc()?.update_orientation_for_window())? {
            self.layout_needed.store(true, Ordering::Relaxed);
            self.surface_placement_call(diagnostics, "sendNewConfiguration", 0, ||
                self.send_new_configuration_for_window())?;
        }
        if changes & 1 != 0 { self.layout_needed.store(true, Ordering::Relaxed); }
        self.surface_placement_call(diagnostics, "performLayout", 0, ||
            self.perform_layout_for_surface_placement(true, false, diagnostics))?;
        self.pending_layout_changes.store(0, Ordering::Relaxed);
        let policy = self.display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mDisplayPolicy is null")?;
        native_framework::native_trace_client::trace_begin(32, Some("applyPostLayoutPolicy"));
        let post_layout = (|| -> Result<(), CallbackFailure> {
            policy.begin_post_layout_policy();
            self.surface_placement_call(diagnostics, "forAllWindows.applyPostLayoutPolicy", 0, ||
                self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            self.surface_placement_call(diagnostics, "DisplayPolicy.applyPostLayoutPolicy",
                Arc::as_ptr(&window.window) as usize, || {
                    let attached = window.parent_window_for_layout()?;
                    policy.apply_post_layout_policy(&window, attached.as_ref(), self.ime_layering_window().as_ref())
                })?;
            Ok(false)
            }))?;
            self.surface_placement_call(diagnostics, "DisplayPolicy.finishPostLayoutPolicy", 0, ||
                policy.finish_post_layout_policy())
        })();
        native_framework::native_trace_client::trace_end(32);
        post_layout?;
        let insets = self.insets_state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mInsetsStateController is null")?;
        self.surface_placement_call(diagnostics, "InsetsStateController.onPostLayout", 0, ||
            insets.on_post_layout(no_windows))?;
        {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or("DisplayContent fields are not assigned")?;
            fields.apply_surface_changes = ApplySurfaceChangesTransactionState::default();
        }
        native_framework::native_trace_client::trace_begin(32, Some("applyWindowSurfaceChanges"));
        let surface_changes = self.surface_placement_call(diagnostics, "forAllWindows.applyWindowSurfaceChanges", 0, ||
            self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            self.surface_placement_call(diagnostics, "applyWindowSurfaceChanges",
                Arc::as_ptr(&window.window) as usize, ||
                    self.apply_window_surface_changes(&window, diagnostics))?;
            Ok(false)
        }));
        native_framework::native_trace_client::trace_end(32);
        surface_changes?;
        self.surface_placement_step(diagnostics, "prepareSurfaces", 0, ||
            self.prepare_surfaces_for_placement(diagnostics))?;
        self.surface_placement_call(diagnostics, "ImeInsetsSourceProvider.checkShowImePostLayout", 0, ||
            insets.check_show_ime_post_layout())?;
        self.last_has_content.store(self.with_surface_changes_state(|state| state.display_has_content)?, Ordering::Relaxed);
        let transition = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent RootDisplayArea is not assigned")?
            .transition_controller();
        let in_transition = self.surface_placement_step(diagnostics, "inTransition", 0, ||
            transition.is_display_in_transition(self.display_id_for_root()).map_err(Into::into))?;
        let rotating = self.display_rotation_if_assigned()
            .ok_or("DisplayContent mDisplayRotation is null")?
            .is_rotating_seamlessly();
        if !in_transition && !rotating {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or("DisplayContent Root is not assigned")?
                .upgrade().ok_or("DisplayContent Root released")?;
            let service = root.window_manager_service().ok_or("WMS released during placement")?;
            let manager = service.display_manager_internal()
                .ok_or("WMS mDisplayManagerInternal is null")?;
            self.surface_placement_call(diagnostics, "DisplayManagerInternal.setDisplayProperties", 0, ||
                manager.set_display_properties(&DisplayProperties {
                display_id: self.display_id_for_root(), has_content: self.last_has_content.load(Ordering::Relaxed),
                requested_refresh_rate: self.with_surface_changes_state(|state| state.preferred_refresh_rate)?,
                requested_mode_id: self.with_surface_changes_state(|state| state.preferred_mode_id)?,
                requested_min_refresh_rate: self.with_surface_changes_state(|state| state.preferred_min_refresh_rate)?,
                requested_max_refresh_rate: self.with_surface_changes_state(|state| state.preferred_max_refresh_rate)?,
                prefer_minimal_post_processing: self.with_surface_changes_state(|state| state.prefer_minimal_post_processing)?,
                disable_hdr_conversion: self.with_surface_changes_state(|state| state.disable_hdr_conversion)?,
                in_traversal: true,
            }))?;
        }
        self.surface_placement_step(diagnostics, "updateRecording", 0, ||
            self.update_recording_for_initial_placement())?;
        let wallpaper = self.wallpaper_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mWallpaperController is null")?;
        let visible = self.surface_placement_step(diagnostics, "WallpaperController.isWallpaperVisible", 0, ||
            wallpaper.is_wallpaper_visible_for_placement().map_err(Into::into))?;
        if visible != self.last_wallpaper_visible.load(Ordering::Relaxed) {
            self.last_wallpaper_visible.store(visible, Ordering::Relaxed);
            self.surface_placement_call(diagnostics, "notifyWallpaperVisibilityChanged", 0, ||
                self.service_for_window()?.notify_wallpaper_visibility_changed(self))?;
        }
        loop {
            let activity = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.tmp_update_all_drawn.pop();
            let Some(activity) = activity else { break; };
            self.surface_placement_call(diagnostics, "ActivityRecord.updateAllDrawn",
                Arc::as_ptr(&activity) as usize, || activity.update_all_drawn())?;
        }
        self.surface_placement_call(diagnostics, "finishHoldScreenUpdate", 0, ||
            self.finish_hold_screen_update())?;
        Ok(())
    }

    fn finish_hold_screen_update(&self) -> Result<(), CallbackFailure> {
        let (temporary, old) = {
            let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fields.tmp_hold_screen_window.clone(), fields.hold_screen_window.clone())
        };
        let hold = temporary.is_some();
        let wake_lock = self.hold_screen_wake_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(window) = &temporary {
            if !old.as_ref().map_or(false, |old| Arc::ptr_eq(old, window)) {
                wake_lock.set_work_source(Some(&window.session.hold_screen_work_source()?))
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            }
        }
        let retired = {
            let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let temporary = fields.tmp_hold_screen_window.take();
            std::mem::replace(&mut fields.hold_screen_window, temporary)
        };
        drop(retired);
        if hold != wake_lock.is_held() {
            let retired = {
                let mut fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let (holding, obscuring) = if hold {
                    (fields.hold_screen_window.clone(), None)
                } else { (None, fields.obscuring_window.clone()) };
                (std::mem::replace(&mut fields.last_wake_lock_holding_window, holding),
                    std::mem::replace(&mut fields.last_wake_lock_obscuring_window, obscuring))
            };
            drop(retired);
            if hold { wake_lock.acquire() } else { wake_lock.release() }
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }

    pub(super) fn with_dimmer<T>(&self,
        run: impl FnOnce(&mut super::dimmer::DimmerState) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let mut base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        run(base.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.dimmer())
    }

    pub(in crate::window_manager) fn prepare_surfaces_for_initial_placement(&self) -> Result<(), PlacementError> {
        self.prepare_surfaces_for_placement(false)
    }

    fn prepare_surfaces_for_placement(&self, diagnostics: bool) -> Result<(), PlacementError> {
        const TAG: u64 = 1 << 5;
        native_framework::native_trace_client::trace_begin(TAG, Some("prepareSurfaces"));
        let result = (|| -> Result<(), PlacementError> {
            // Java retains getPendingTransaction's reference before super.prepareSurfaces,
            // not an exclusive mutation borrow. Attached Tasks/ActivityRecords select
            // this same object through getSyncTransaction while preparing the child tree.
            let transaction_owner = self.base.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or("DisplayContent RootDisplayArea not assigned")?
                .pending_transaction();
            let children = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or("DisplayContent RootDisplayArea is not assigned")?
                .prepare_surface_children();
            for child in children {
                self.surface_placement_call(diagnostics, "WindowContainer.prepareSurfaces",
                    Arc::as_ptr(&child) as *const () as usize, || child.prepare_surfaces())?;
            }
            self.surface_placement_step(diagnostics, "WindowContainer.finishPrepareSurfaces", 0,
                || super::dimmer::DimHost::Display(self.owner_arc()?).finish_placement().map_err(Into::into))?;
            let mut lease = self.surface_placement_call(diagnostics, "borrowPendingTransaction", 0, ||
                PendingTransactionLease::new(transaction_owner).map_err(crate::window_manager::display_area::ordering_failure))?;
            self.surface_placement_call(diagnostics, "mergeToGlobalTransaction", 0, ||
                native_framework::native_surface_control_client::merge_to_global_transaction(lease.transaction())
                    .map_err(CallbackFailure::new))?;
            Ok(())
        })();
        native_framework::native_trace_client::trace_end(TAG);
        result
    }

    fn update_recording_for_initial_placement(&self) -> Result<(), PlacementError> {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent Root is not assigned")?
            .upgrade().ok_or("DisplayContent Root released")?;
        let service = root.window_manager_service().ok_or("WMS released during recording update")?;
        let manager = service.display_manager_internal()
            .ok_or("WMS mDisplayManagerInternal is null")?;
        let mirror = manager.display_id_to_mirror(self.display_id_for_root())?;
        if mirror != -1 && mirror != self.display_id_for_root() {
            return Err("DisplayContent ContentRecorder mirror session is unfinished".into());
        }
        Ok(())
    }
    /// WMS.displayReady's `setMaxUiWidth` updates the retained base metrics before the
    /// global display-ready bit is set. Current CVD reads zero and does not enter this.
    pub(in crate::window_manager) fn set_max_ui_width_before_ready(&self, width: i32) -> Result<(), String> {
        let mut base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        base.max_ui_width = width;
        if base.size_forced {
            return Err("DisplayContent forced-size cutout/rounded-corners reload is unfinished".into());
        }
        let (current_width, current_height, current_density, xdpi, ydpi) =
            (base.base_width, base.base_height, base.base_density,
                base.base_physical_xdpi, base.base_physical_ydpi);
        Self::update_unforced_metrics_before_ready(&mut base, current_width, current_height,
            current_density, xdpi, ydpi);
        Ok(())
    }

    fn update_unforced_metrics_before_ready(base: &mut DisplayContentBaseInfo,
        width: i32, height: i32, density: i32, xdpi: f32, ydpi: f32) {
        base.base_width = width;
        base.base_height = height;
        base.base_density = density;
        base.base_physical_xdpi = xdpi;
        base.base_physical_ydpi = ydpi;
        if base.max_ui_width > 0 && base.base_width > base.max_ui_width {
            let ratio = base.max_ui_width as f32 / base.base_width as f32;
            base.base_height = (base.base_height as f32 * ratio) as i32;
            base.base_width = base.max_ui_width;
            base.base_physical_xdpi *= ratio;
            base.base_physical_ydpi *= ratio;
            if !base.density_forced {
                base.base_density = (base.base_density as f32 * ratio) as i32;
            }
        }
    }

    /// The Java validator clamps both dimensions to 200..max(initial dimension)*3.
    pub(in crate::window_manager) fn apply_forced_size_before_ready(&self, width: i32, height: i32)
        -> Result<bool, String> {
        let mut base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let maximum = base.initial_width.max(base.initial_height).saturating_mul(3);
        let width = width.max(200).min(maximum);
        let height = height.max(200).min(maximum);
        if base.base_width == width && base.base_height == height { return Ok(false); }
        let (density, xdpi, ydpi) = (base.base_density, base.base_physical_xdpi,
            base.base_physical_ydpi);
        if base.size_forced {
            base.base_width = width;
            base.base_height = height;
            return Err("DisplayContent forced-size cutout/rounded-corners reload is unfinished".into());
        }
        Self::update_unforced_metrics_before_ready(&mut base, width, height,
            density, xdpi, ydpi);
        Ok(true)
    }

    pub(in crate::window_manager) fn apply_forced_density(&self, density: i32) -> bool {
        let mut base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if density == 0 || density == base.base_density { return false; }
        base.base_density = density;
        true
    }

    /// AOSP's conditional branch assigns true even when mode is zero and the old bit was
    /// true; preserve that observable quirk rather than normalizing to `mode != 0`.
    pub(in crate::window_manager) fn apply_forced_scaling_mode(&self, mode: i32) -> bool {
        if self.display_scaling_disabled.load(Ordering::Relaxed) == (mode != 0) {
            return false;
        }
        self.display_scaling_disabled.store(true, Ordering::Relaxed);
        true
    }

    /// Root.hasAwakeDisplay reads the live root-task and sleep-token lists, then the
    /// same ATMS running-voice field.
    pub(in crate::window_manager) fn should_sleep_for_root(&self) -> Result<bool, String> {
        #[cfg(target_os = "android")]
        let has_tasks = !self.root_tasks_top_down().map_err(|error| error.to_string())?.is_empty();
        #[cfg(not(target_os = "android"))]
        let tda = self.default_task_display_area()?;
        #[cfg(not(target_os = "android"))]
        let children = tda.child_snapshot();
        #[cfg(not(target_os = "android"))]
        let has_tasks = !children.is_empty();
        let has_sleep_tokens = self.has_sleep_tokens_for_root()?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent ATMS is not assigned")?
            .upgrade().ok_or("ATMS released during DisplayContent.shouldSleep")?;
        let voice_active = atm.running_voice_active().map_err(|error| error.to_string())?;
        Ok((!has_tasks || has_sleep_tokens) && !voice_active)
    }

    fn has_sleep_tokens_for_root(&self) -> Result<bool, String> {
        Ok(!self.fields_after_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent post-session fields are not assigned")?
            .all_sleep_tokens.is_empty())
    }

    pub(in crate::window_manager) fn release_self_if_needed_for_finish(&self) -> Result<(), CallbackFailure> {
        if !self.removed.load(Ordering::Relaxed) { return Ok(()); }
        Err(crate::window_manager::display_area::ordering_failure(
            "DisplayContent.releaseSelfIfNeeded removed-display teardown is not paired"))
    }

    /// Root.applySleepTokens must compare the stored per-display state even when it has no
    /// work. A changed state enters the original transition/Task path, not a silent no-op.
    #[cfg(not(target_os = "android"))]
    pub(in crate::window_manager) fn apply_sleep_token_state_for_root(&self,
        _apply_to_root_tasks: bool) -> Result<(), String> {
        let should_sleep = self.should_sleep_for_root()?;
        let sleeping = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).sleeping;
        if should_sleep == sleeping { return Ok(()); }
        Err("Root.applySleepTokens display state transition is unfinished".into())
    }

    #[cfg(target_os = "android")]
    pub(in crate::window_manager) fn apply_sleep_token_state_for_root(self: &Arc<Self>, apply_to_root_tasks: bool,
        built_sleep_transition: &mut bool)
        -> Result<(), CallbackFailure> {
        let should_sleep = self.should_sleep_for_root().map_err(crate::window_manager::display_area::ordering_failure)?;
        {
            let mut base = self.base_display_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if should_sleep == base.sleeping { return Ok(()); }
            base.sleeping = should_sleep;
        }
        let controller = self.transition_controller_for_activity_start()?;
        let shell = controller.is_shell_transitions_enabled();
        if shell && !*built_sleep_transition && should_sleep &&
            self.has_sleep_tokens_for_root().map_err(crate::window_manager::display_area::ordering_failure)? {
            *built_sleep_transition = true;
            controller.request_sleep_transition(self.clone())?;
        }
        if !apply_to_root_tasks { return Ok(()); }
        if should_sleep {
            for task in self.root_tasks_top_down()? {
                task.go_to_sleep_if_possible(false)?;
            }
            return Ok(());
        }
        use crate::native_phone_window_manager::DefaultDisplayPolicy;
        let display_id = self.display_id_for_root();
        let service = self.window_manager_for_ordering().map_err(crate::window_manager::display_area::ordering_failure)?;
        let atm = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if shell && !controller.is_collecting() {
            let policy = self.display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?;
            if !policy.is_awake() {
                controller.request_wake_transition(self.clone())?;
            } else {
                let (occluded, task) = atm.keyguard_occlusion_for_wake(display_id)?;
                if occluded {
                    controller.request_keyguard_transition_if_needed(
                        8 /* TRANSIT_KEYGUARD_OCCLUDE */, 0x1000, task, self.clone())?;
                }
            }
        }
        for task in self.root_tasks_top_down()? {
            for fragment in task.leaf_task_fragments_top_down().map_err(crate::window_manager::display_area::ordering_failure)? {
                fragment.awake_from_sleeping()?;
            }
            if task.is_focused_root_task_on_display()? && !atm.is_keyguard_or_aod_showing(display_id) {
                task.resume_top_activity_unchecked(None, None, false)?;
            }
            task.ensure_activity_visibility_for_finish(true)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn is_ready_for_window_context(&self) -> Result<bool, String> {
        let parent = self.attached_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent has no Root parent")?
            .upgrade().ok_or("DisplayContent Root parent was released")?;
        let service = parent.window_manager_service()
            .ok_or("WMS released before WindowContext configuration report")?;
        Ok(service.display_ready_for_display_content() && self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).display_ready)
    }

    /// WindowContainer.registerWindowContainerListener appends this same object to mListeners,
    /// then ConfigurationContainer.mChangeListeners, then invokes the two initial configuration
    /// callbacks and onDisplayChanged in order. Boot !isReady makes both reports return early.
    pub(in crate::window_manager) fn register_window_context_listener(
        &self, listener: Arc<WindowContextListener>, dispatch: bool) -> Result<(), CallbackFailure> {
        {
            let mut listeners = self.window_container_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) { return Ok(()); }
            listeners.push(Arc::clone(&listener));
        }
        self.with_configuration_container_fields(&mut|fields|fields.add_change_listener(listener.clone()))?;
        if !dispatch { return Ok(()); }
        listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Resolved));
        listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Merged))?;
        listener.on_display_changed()
    }

    /// Binder death removes the one identity from both original listener collections.
    pub(in crate::window_manager) fn unregister_window_context_listener(&self,listener:&Arc<WindowContextListener>)->Result<(),CallbackFailure>{
        let removed={let mut listeners=self.window_container_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry|Arc::ptr_eq(entry,listener)).map(|index|listeners.remove(index))};
        let mut configuration=None;
        self.with_configuration_container_fields(&mut|fields|configuration=fields.remove_change_listener(Arc::as_ptr(listener).cast::<()>()))?;
        drop(removed);drop(configuration);Ok(())
    }

    pub(in crate::window_manager) fn display_id_for_root(&self) -> i32 {
        self.display_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .expect("DisplayContent mDisplayId assigned before Root.addChild")
    }

    pub(in crate::window_manager) fn stable_rect_for_launch(&self) -> Result<native_framework::native_rect::Rect, String> {
        let controller = self.insets_state_controller_for_policy()?;
        let raw = controller.raw_state();
        let state = raw.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut frame = state.display_frame();
        // Same WindowInsets.Type.systemBars(), including systemOverlays on this tree.
        let insets = state.calculate_insets(frame, 1 | 2 | 4 | 512, true);
        frame.left = frame.left.wrapping_add(insets[0]);
        frame.top = frame.top.wrapping_add(insets[1]);
        frame.right = frame.right.wrapping_sub(insets[2]);
        frame.bottom = frame.bottom.wrapping_sub(insets[3]);
        Ok(frame)
    }

    /// Root.addChild has already inserted this exact Arc before assigning mParent. A failure
    /// in onParentChanged retains both child membership and this parent reference.
    pub(in crate::window_manager) fn attach_parent_and_notify(self: &Arc<Self>, root: &Arc<RootWindowContainer>)
        -> Result<(), AnyError> {
        {
            let mut parent = self.attached_parent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if parent.is_some() { return Err("DisplayContent already has a Root parent".into()); }
            *parent = Some(Arc::downgrade(root));
        }
        root.adjust_tree_weight_for_children(self.tree_weight_for_children()?)?;
        self.on_parent_changed_initial(root)
    }

    pub(in crate::window_manager) fn tree_weight_for_children(&self) -> Result<i32, CallbackFailure> {
        Ok(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent superclass not assigned"))?
            .tree_weight())
    }

    pub(in crate::window_manager) fn adjust_tree_weight_for_children(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent superclass not assigned"))?
            .adjust_tree_weight(delta);
        let parent = self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            parent.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent Root released"))?
                .adjust_tree_weight_for_children(delta)?;
        }
        Ok(())
    }

    fn on_parent_changed_initial(self: &Arc<Self>, root: &Arc<RootWindowContainer>)
        -> Result<(), AnyError> {
        let service = root.window_manager_service()
            .ok_or("WMS released during DisplayContent.onParentChanged")?;
        self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).display_ready = true;
        if let Some(internal) = service.display_manager_internal() {
            let info = self.display_info_for_policy()?;
            internal.set_display_info_override_from_window_manager(
                self.display_id_for_root(), Some(&info)).map_err(|error| error.to_string())?;
            self.configure_display_policy(root, &service)?;
        }
        // WMS.mDisplayReady is still false at AMS.setWindowManager: isReady() therefore
        // short-circuits reconfigureDisplayLocked before any orientation/surface work.
        if service.display_ready_for_display_content() {
            return Err("DisplayContent ready-display reconfigure path is unfinished".into());
        }
        self.on_requested_override_configuration_changed_initial(root)?;
        service.dispatch_display_added_for_display_content(self.display_id_for_root())?;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent ATMS is not assigned")?
            .upgrade().ok_or("ATMS released during DisplayContent.onParentChanged")?;
        let ui_context = atm.system_ui_context(self.display_id_for_root())?;
        let token = ui_context.window_context_token()
            .ok_or("SystemUiContext.getWindowContextToken returned null")?;
        service.register_system_ui_window_context_for_display(self, token)?;
        Ok(())
    }

    fn configure_display_policy(&self, root: &RootWindowContainer,
        service: &WindowManagerService) -> Result<(), PlacementError> {
        root.update_display_ime_policy_cache()?;
        self.display_policy_for_insets()?
            .update_configuration_and_screen_size_dependent_behaviors()
            .map_err(PlacementError::from)?;
        let (width, height) = self.base_display_size_for_policy();
        self.display_rotation_for_configuration()?.configure(width, height, service)
            .map_err(PlacementError::from)
    }

    fn on_requested_override_configuration_changed_initial(&self,root:&RootWindowContainer)->Result<(),CallbackFailure>{
        let requested=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Requested);
        crate::window_manager::root_window_container::configuration_container::update_requested_override_from_fields(self,&requested,&mut||Ok(true))?;
        let full=ConfigurationContainerMemberFields::new(root,ConfigurationContainerMember::Full);
        self.on_configuration_changed_for_tree(&full)?;
        let atm=self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().and_then(Weak::upgrade);
        let atm=atm.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        atm.add_config_changed_window_layout_reason().map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)
    }

    fn perform_display_override_config_update(&self,
        values: &Configuration) -> Result<u32, CallbackFailure> {
        // Existing non-tree internal value caller keeps its original Core value
        // entry and evaluation point. Actual Root/tree calls use the source entry.
        self.perform_display_override_config_update_with(|temporary|
            native_framework::native_configuration::update_from_fields_original(temporary,values,true))
    }
    fn perform_display_override_config_update_from_fields(&self,values:&dyn ConfigurationFieldAccess)->Result<u32,CallbackFailure>{
        self.perform_display_override_config_update_with(|temporary|
            native_framework::native_configuration::update_from_field_sources_original(temporary,values,true))
    }
    fn perform_display_override_config_update_with(&self,update:impl FnOnce(&dyn ConfigurationFieldAccess)->Result<u32,CallbackFailure>)->Result<u32,CallbackFailure>{
        let requested=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Requested);
        let temporary=DisplayTemporaryConfigurationFields(self);
        native_framework::native_configuration::set_to_fields_original(&temporary,&requested)?;
        let changes=update(&temporary)?;
        if changes == 0 { return Ok(0); }
        let transition = self.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent RootDisplayArea is not assigned"))?
            .configuration_transition_controller();
        let configuration_transition = if self.is_ready_for_window_context().map_err(crate::window_manager::display_area::ordering_failure)?
            && transition.is_shell_transitions_enabled() && self.last_has_content.load(Ordering::Relaxed) {
            let current_geometry = read_configuration(&requested, |fields| (fields.window.bounds, fields.window.rotation))?;
            let new_geometry = read_configuration(&temporary, |fields| (fields.window.bounds, fields.window.rotation))?;
            self.collect_display_configuration(&transition, changes, current_geometry == new_geometry)?
        } else { None };
        let updated = self.on_requested_override_configuration_changed_from_global(
            &DisplayTemporaryConfigurationFields(self));
        let configuration_transition = configuration_transition.or(self.take_pending_rotation_transition());
        let ready = configuration_transition.as_ref().map_or(Ok(()), |configuration_transition|
            transition.complete_display_configuration(configuration_transition, updated.is_ok()));
        updated?;
        ready?;
        if changes & 0x1000 != 0 && self.display_id_for_root() == 0 {
            // ActivityInfo.CONFIG_DENSITY on DEFAULT_DISPLAY: the UI hide is posted first,
            // then ATMS.mH posts AMS's background-process selection off the WMS monitor.
            let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent ATMS is not assigned"))?
                .upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ATMS released during display density update"))?;
            atm.on_default_display_density_changed(self.display_id_for_root())
                .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        }
        let root = self.attached_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent has no Root parent for changed dispatch"))?
            .upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent Root parent was released"))?;
        let service = root.window_manager_service()
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("WMS released before DisplayWindowListener dispatch"))?;
        let full = self.configuration_reference_for_window_context()?;
        service.dispatch_display_changed_for_content(self, &full)?;
        Ok(changes)
    }

    fn collect_display_configuration(&self,
        transition: &crate::native_activity_task_manager::ActivityTaskTransitionController,
        changes: u32, surface_geometry_unchanged: bool)
        -> Result<Option<Arc<crate::native_activity_task_manager::ActivityTaskTransition>>, CallbackFailure> {
        // This same DisplayContent has no animation target before the first
        // traversal discovers visible content, but its windows still need config.
        if !self.last_has_content.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let fixed_rotation = self.fixed_rotation_launching_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if !fixed_rotation && (surface_geometry_unchanged || transition.is_collecting_container(self)?) {
            let display = self.owner_arc()?;
            return transition.collect_display_configuration(display.clone(), display, changes);
        }
        Err(crate::window_manager::display_area::ordering_failure(
            "DisplayContent rotating or physical display geometry transition is unfinished"))
    }

    /// Original nullable-values/starting overload used by Root.ensureVisibilityAndConfig.
    /// It neither recomputes a null values argument nor changes Binder identity. Layout
    /// continuation is the Java finally and can supersede an earlier update failure.
    pub(in crate::window_manager) fn update_display_override_configuration_for_launch(&self,
        values: Option<&Configuration>, starting: Option<&Arc<ActivityRecord>>, defer_resume: bool)
        -> Result<bool, CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        atm.defer_window_layout_for_launch()?;
        let outcome = (|| -> Result<bool, CallbackFailure> {
            let changes = match values {
                None => 0,
                Some(values) if self.display_id_for_root() == 0 =>
                    atm.update_global_configuration_for_launch(values)
                        .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?,
                Some(values) => self.perform_display_override_config_update(values)?,
            };
            if defer_resume { return Ok(true); }
            let starting = starting.map(|starting| {
                let starting: Arc<dyn crate::native_activity_task_manager::ActivityTaskConfigurationActivity> =
                    starting.clone();
                starting
            });
            atm.ensure_config_and_visibility_after_launch_update(starting, changes)
        })();
        atm.continue_window_layout_for_launch()?;
        outcome
    }

    fn on_requested_override_configuration_changed_from_global(&self,
        source:&dyn native_framework::native_configuration::ConfigurationFieldAccess) -> Result<(), CallbackFailure> {
        let requested=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Requested);
        let old_rotation = read_configuration(&requested, |fields| fields.window.rotation)?;
        let new_rotation = read_configuration(source, |fields| fields.window.rotation)?;
        if old_rotation != -1 && new_rotation != -1 && old_rotation != new_rotation {
            if !self.transition_controller_for_activity_start()?.is_shell_transitions_enabled() {
                return Err(crate::window_manager::display_area::ordering_failure("DisplayContent legacy rotation transaction is unfinished"));
            }
            self.apply_rotation_and_finish_fixed_rotation(old_rotation, new_rotation)?;
        }
        let changes=diff_field_sources_original(&requested,source,false,false)?;
        self.current_override_configuration_changes.store(changes,Ordering::Relaxed);
        crate::window_manager::root_window_container::configuration_container::update_requested_override_from_fields(self,source,&mut||Ok(true))?;
        let parent=self.parent_configuration_source_for_tree(ConfigurationContainerMember::Full)?;
        let empty=ConfigurationReference::empty();
        self.on_configuration_changed_for_tree(parent.as_ref().map_or(&empty as &dyn ConfigurationFieldAccess,|parent|parent))?;
        let root=self.attached_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().and_then(Weak::upgrade);
        let root=root.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service=root.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.current_override_configuration_changes.store(0, Ordering::Relaxed);
        if self.waiting_for_config.swap(false, Ordering::Relaxed) {
            service.set_last_finished_freeze_source("new-config");
        }
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent ATMS is not assigned"))?
            .upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure("ATMS released during DisplayContent configuration"))?;
        atm.add_config_changed_window_layout_reason()
            .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        Ok(())
    }

    pub(in crate::window_manager) fn on_policy_hierarchy_built(
        &self,
        features: Vec<DisplayAreaFeatureDefinition>,
        area_for_layer: Vec<Option<Arc<dyn DisplayAreaObject>>>,
        feature_areas: BTreeMap<i32, Vec<Arc<DisplayAreaNode>>>,
    ) -> Result<(), String> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or("DisplayContent RootDisplayArea not assigned")?
            .on_hierarchy_built(features, area_for_layer, feature_areas)
            .map_err(str::to_owned)
    }

    pub(in crate::window_manager) fn policy_display_areas_for_feature(&self, feature_id: i32)
        -> Vec<Arc<DisplayAreaNode>> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent RootDisplayArea assigned")
            .display_areas_for_feature(feature_id)
    }

    pub(in crate::window_manager) fn ime_container_for_policy(&self) -> Arc<ImeContainer> {
        self.ime_windows_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("DisplayContent ImeContainer assigned")
    }

    /// Original findAreaForWindowType: application windows use the policy's
    /// existing TaskDisplayArea; IME and wallpaper retain their original paths.
    pub(in crate::window_manager) fn window_context_area_for_type(&self, window_type: i32,
        options: Option<&native_framework::native_bundle_object::BundleReference>, can_manage: bool)
        -> Result<crate::window_manager::window_context_listener_controller::ListenerContainer, CallbackFailure> {
        // FIRST_APPLICATION_WINDOW..LAST_APPLICATION_WINDOW precedes token-layer
        // selection. A TaskDisplayArea is not a Tokens area at APPLICATION_LAYER.
        if (1..=99).contains(&window_type) {
            if options.is_some() {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "WindowContext application TaskDisplayArea options selection is not paired"));
            }
            let area = self.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?;
            return Ok(crate::window_manager::window_context_listener_controller::ListenerContainer::TaskArea(area));
        }
        if matches!(window_type, 2011 | 2012) {
            return Ok(crate::window_manager::window_context_listener_controller::ListenerContainer::Ime(self.ime_container_for_policy()));
        }
        if window_type != 2013 {
            return Err(crate::window_manager::display_area::ordering_failure(
                "WindowContext non-IME DisplayArea policy selection is not paired"));
        }
        // The actual DefaultProvider builds no DisplayAreaGroup roots. Its original
        // selectRoot therefore returns mDisplayRoot before inspecting any options.
        let policy = self.window_manager_for_orientation()?.policy_for_display_content()
            .map_err(|error| crate::window_manager::display_area::ordering_failure(error.to_string()))?;
        let layer = policy.window_layer_from_type(window_type, can_manage, false);
        if layer == 2 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"There shouldn't be WindowToken on APPLICATION_LAYER".to_utf16_vec())));
        }
        let area = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_token_area_for_layer(layer)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let area = area.as_display_area().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(crate::window_manager::window_context_listener_controller::ListenerContainer::Area(area))
    }

    pub(in crate::window_manager) fn policy_surface_control(&self) -> Result<Arc<SurfaceControl>, String> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent base SurfaceControl is not assigned".into())
    }

    pub(in crate::window_manager) fn make_policy_child_surface_builder(
        &self, service: &Arc<WindowManagerService>,
    ) -> Result<SurfaceControlBuilder, SurfaceCreateError> {
        let fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().expect("DisplayContent SurfaceSession assigned");
        service.make_surface_builder(Some(&fields.session))
    }

    pub(in crate::window_manager) fn lease_policy_pending_transaction(&self)
        -> Result<PendingTransactionLease, String> {
        let owner = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent RootDisplayArea not assigned")?
            .pending_transaction();
        PendingTransactionLease::new(owner).map_err(str::to_owned)
    }

    /// Merges a child's local transaction into this display at the original
    /// leaf operation. Both borrows end before descendants/listeners run.
    pub(in crate::window_manager) fn merge_local_pending_transaction(&self,
        source: Arc<Mutex<Option<Transaction>>>) -> Result<(), CallbackFailure> {
        let display = self.pending_transaction_for_container()?;
        if Arc::ptr_eq(&source, &display) {
            return Ok(());
        }
        let mut destination = PendingTransactionLease::new(display)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let mut source = PendingTransactionLease::new(source)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        destination.transaction().merge(source.transaction());
        Ok(())
    }

    /// Root.applySurfaceChangesTransaction obtains getSyncTransaction before the
    /// display callbacks, then compares that same object with final mSyncTransaction.
    /// Only the reference is captured here: a child may mutate this same Transaction
    /// before Root borrows it for DisplayManagerInternal.performTraversal.
    pub(in crate::window_manager) fn sync_transaction_for_surface_placement(&self)
        -> Result<(Arc<Mutex<Option<Transaction>>>, bool), CallbackFailure> {
        let (selected, local_sync) = {
            let mut base = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let container = base.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .orientation_container();
            (container.sync_transaction_reference(), container.local_sync_transaction())
        };
        let selected = selected.owner()?;
        let needs_global_merge = !Arc::ptr_eq(&selected, &local_sync);
        Ok((selected, needs_global_merge))
    }

    pub(in crate::window_manager) fn inherited_sync_group_for_child(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>, CallbackFailure> {
        let own = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .orientation_container().own_sync_group();
        if own.is_some() { return Ok(own); }
        self.root_for_visible_child_request()?.map_or(Ok(None), |root| root.own_sync_group_for_child())
    }

    /// Original DisplayContent's own mPendingTransaction. This is deliberately
    /// the local field, not WindowContainer's attached-display forwarding getter.
    pub(in crate::window_manager) fn pending_transaction_for_container(&self)
        -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|base| base.pending_transaction())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn add_policy_area_child(&self, child: Arc<dyn DisplayAreaObject>) -> usize {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("DisplayContent RootDisplayArea assigned").add_child(child)
    }

    /// Original DisplayContent.handleCompleteDeferredRemoval. mDeferredRemoval is only set by
    /// display removal, whose removeImmediately is not represented here, so that branch fails
    /// closed; the shouldDeferRemoval term only feeds Root's ignored result and is not read.
    pub(in crate::window_manager) fn handle_complete_deferred_removal(&self) -> Result<bool, CallbackFailure> {
        let still_deferring = crate::window_manager::display_area::complete_children_deferred_removal(&|index| {
            Ok(crate::window_manager::display_area::child_at(self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("DisplayContent RootDisplayArea assigned").children(), index))
        })?;
        if !still_deferring && self.deferred_removal.load(Ordering::Relaxed) {
            return Err(crate::window_manager::display_area::ordering_failure(
                "DisplayContent deferred removeImmediately is not paired"));
        }
        Ok(still_deferring)
    }
    pub(in crate::window_manager) fn policy_area_child_snapshot(&self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent RootDisplayArea assigned")
            .children().to_vec()
    }

    /// WindowContainer.onDisplayChanged(this) after configureSurfaces.apply:
    /// set the root's display identity, then visit real children top-to-bottom.
    /// Each child merges its original pending Transaction into this same root
    /// transaction before visiting descendants; no child state lock spans libgui.
    fn on_display_changed_to_self(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let children = {
            let mut base = self.base.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let base = base.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent RootDisplayArea not assigned"))?;
            base.set_display_content(self);
            base.children().to_vec()
        };
        for child in children.iter().rev() {
            child.on_display_changed(self)?;
        }
        let listeners = self.window_container_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for listener in listeners.iter().rev() {
            listener.on_display_changed()?;
        }
        Ok(())
    }

    /// DMS's registered DisplayListener reaches this original DisplayContent after Root
    /// takes the shared ATMS/WMS monitor. The first override-change callback still has no
    /// WindowToken, input consumer, or system-gesture listener, but refreshes every retained
    /// object and schedules the original AnimationThread traversal.
    pub(in crate::window_manager) fn on_display_changed_from_manager(self: &Arc<Self>) -> Result<(), PlacementError> {
        let previous_state = self.display_info_for_policy()?.state;
        self.update_base_display_metrics_if_needed_from_manager()?;
        let display = self.display_for_policy()?;
        let mut info = self.display_info_for_policy()?;
        get_display_info(&display, &mut info).map_err(|error| error.to_string())?;
        let mut metrics = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent fields are not assigned")?
            .display_metrics.clone();
        native_framework::native_display_manager_global::display_metrics(&display, &mut metrics)
            .map_err(|error| error.to_string())?;
        {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or("DisplayContent fields are not assigned")?;
            fields.display_info = info.clone();
            fields.display_metrics = metrics;
        }
        // This existing method updates the actual DisplayFrames, InsetsStateController,
        // minimum task size, InputMonitor and DisplayPolicy in Java source order.
        self.on_display_info_changed_initial_ready(&info)?;
        self.on_display_changed_to_self()?;
        self.update_system_gesture_exclusion_limit_from_manager()?;
        self.update_keep_clear_areas()?;
        let wallpaper = self.wallpaper_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mWallpaperController is not assigned")?;
        wallpaper.reset_largest_display(&display);
        let service = self.root.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent Root is not assigned")?
            .upgrade().ok_or("DisplayContent Root was released")?
            .window_manager_service().ok_or("WMS released during display change")?;
        if is_suspended_state(previous_state)
            && !is_suspended_state(info.state) && info.state != 0 {
            service.dispatch_pending_window_context_configuration_locked(
                self.display_id_for_root())?;
        }
        service.request_traversal_locked().map_err(PlacementError::from)
    }

    fn update_base_display_metrics_if_needed_from_manager(&self) -> Result<(), String> {
        let id = self.display_id_for_root();
        let root = self.root.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent Root is not assigned")?
            .upgrade().ok_or("DisplayContent Root was released")?;
        let service = root.window_manager_service()
            .ok_or("WMS released during base-display update")?;
        let manager = service.display_manager_internal()
            .ok_or("DisplayManagerInternal is not registered")?;
        // DMS leaves mDisplayInfo untouched if its mapper has no such display.
        if let Some(info) = manager.non_override_display_info(id)
            .map_err(|error| error.to_string())? {
            self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or("DisplayContent fields are not assigned")?
                .display_info = info;
        }
        let info = self.display_info_for_policy()?;
        let rotated = info.rotation == 1 || info.rotation == 3;
        let width = if rotated { info.logical_height } else { info.logical_width };
        let height = if rotated { info.logical_width } else { info.logical_height };
        let cutout = if self.ignore_display_cutout.load(Ordering::Relaxed) {
            None
        } else {
            info.cutout.clone()
        };
        let base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let metrics_changed = base.initial_width != width
            || base.initial_height != height
            || base.initial_density != info.logical_density_dpi
            || base.initial_physical_xdpi != info.physical_xdpi
            || base.initial_physical_ydpi != info.physical_ydpi
            || base.initial_cutout != cutout
            || base.initial_rounded_corners != info.rounded_corners
            || base.initial_shape != info.shape;
        drop(base);
        let current_unique_id = self.current_unique_display_id.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let physical_changed = current_unique_id.as_ref()
            .ok_or("DisplayContent mCurrentUniqueDisplayId is not assigned")? != &info.unique_id;
        if metrics_changed || physical_changed {
            return Err("DisplayContent.updateBaseDisplayMetricsIfNeeded changed-metrics/physical-display branch is unfinished".into());
        }
        Ok(())
    }

    fn update_system_gesture_exclusion_limit_from_manager(&self) -> Result<(), PlacementError> {
        let root = self.root.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent Root is not assigned")?
            .upgrade().ok_or("DisplayContent Root was released")?;
        let service = root.window_manager_service()
            .ok_or("WMS released during gesture-exclusion update")?;
        let density = {
            let fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or("DisplayContent fields are not assigned")?;
            fields.display_metrics.density_dpi
        };
        *self.system_gesture_exclusion_limit.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(
                service.system_gesture_exclusion_limit_dp().wrapping_mul(density)
                    / DENSITY_DEFAULT);
        self.update_system_gesture_exclusion()?;
        Ok(())
    }

    /// DisplayContent.updateDisplayAreaOrganizers: trusted displays walk the
    /// same child tree in reverse z-order and query ATMS's live organizer
    /// controller after each child's descendants, then query this root area.
    fn update_display_area_organizers(&self) -> Result<(), CallbackFailure> {
        if !self.is_trusted().map_err(crate::window_manager::display_area::ordering_failure)? { return Ok(()); }
        let (children, candidate) = {
            let base = self.base.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let base = base.as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent RootDisplayArea not assigned"))?;
            (base.children().to_vec(), base.organizer_candidate())
        };
        for child in children.iter().rev() { child.update_organizers()?; }
        if let Some((controller, feature)) = candidate {
            if let Some(organizer) = controller.organizer_reference_for_feature(feature) {
                crate::native_activity_task_manager::OrganizedDisplayArea::set_organizer(
                    self, Some(organizer), false)?;
            }
        }
        Ok(())
    }

    /// Display.isTrusted reads constructor-retained mFlags, not this DisplayContent's
    /// later refreshed mDisplayInfo. The default provider's feature gate uses this.
    pub(in crate::window_manager) fn is_trusted(&self) -> Result<bool, String> {
        Ok((self.display_for_policy()?.flags() & (1 << 7)) != 0) // Display.FLAG_TRUSTED
    }

    /// DisplayContent.isPrivate delegates to Display's constructor-retained mFlags.
    /// Root must not infer access control from mutable DisplayInfo or the display ID.
    #[allow(dead_code)] // Consumed by Root's child projection after constructor completion.
    pub(in crate::window_manager) fn is_private(&self) -> Result<bool, String> {
        Ok((self.display_for_policy()?.flags() & (1 << 2)) != 0) // Display.FLAG_PRIVATE
    }

    pub(in crate::window_manager) fn is_default_display_for_policy(&self) -> bool {
        self.is_default_display.load(Ordering::Relaxed)
    }

    /// Original settings/flag/force-desktop OR, then VR exclusion and trusted gate.
    /// Its same display/provider queries retain their original short-circuit order.
    pub(in crate::window_manager) fn supports_system_decorations(&self) -> Result<bool, String> {
        let display = self.display_for_policy()?;
        let service = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .and_then(|root| root.window_manager_service())
            .ok_or("DisplayContent WMS/Root is not assigned")?;
        let settings = service.display_window_settings_for_display_content()
            .map_err(|error| error.to_string())?;
        Ok((settings.should_show_system_decors_locked(self)?
            || (display.flags() & (1 << 6)) != 0 // Display.FLAG_SHOULD_SHOW_SYSTEM_DECORATIONS
            || self.force_desktop_mode(&service)?)
            && display.id() != service.vr2d_display_id_for_display_content()
            && self.is_trusted()?)
    }

    /// Original boot barrier over live WindowStates, stopping at the first visible undrawn
    /// window. The provisional notification-shade value is not an acknowledgement of drawing.
    pub(in crate::window_manager) fn should_wait_for_system_decor_windows_on_boot(&self)
        -> Result<bool, CallbackFailure> {
        let display = self.display_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        if display.id() != 0 && !self.supports_system_decorations()
            .map_err(crate::window_manager::display_area::ordering_failure)? {
            return Ok(false);
        }
        let service = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .and_then(|root| root.window_manager_service())
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent WMS/Root is not assigned"))?;
        let mut have_boot_message = false;
        let mut have_app = false;
        let mut have_wallpaper = false;
        let mut have_keyguard = true;
        let visible_not_drawn = self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            let visible = window.is_visible() && !window.is_obscured_for_boot();
            let drawn = window.is_drawn();
            if visible && !drawn { return Ok(true); }
            if drawn {
                match window.window_type() {
                    2021 => have_boot_message = true,
                    1 => have_app = true,
                    2013 => have_wallpaper = true,
                    2040 => {
                        have_keyguard = service.policy_for_display_content()
                            .map_err(CallbackFailure::new)?.is_keyguard_drawn_lw();
                    },
                    _ => {},
                }
            }
            Ok(false)
        })?;
        if visible_not_drawn { return Ok(true); }
        let context = service.context_for_display_content()
            .map_err(CallbackFailure::new)?;
        let wallpaper_enabled = context.system_context_boolean(
            crate::window_manager::wms_instance::resources::CONFIG_ENABLEWALLPAPERSERVICE)
            .map_err(crate::window_manager::display_area::ordering_failure)?
            && context.system_context_boolean(
                crate::window_manager::wms_instance::resources::CONFIG_CHECKWALLPAPERATBOOT)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
        let (booted, _showing_boot_messages) = service.boot_screen_flags_for_display();
        if !booted && !have_boot_message { return Ok(true); }
        Ok(booted && ((!have_app && !have_keyguard) || (wallpaper_enabled && !have_wallpaper)))
    }

    pub(in crate::window_manager) fn display_for_policy(&self) -> Result<Display, String> {
        self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mDisplay is not assigned".to_owned())
    }

    pub(in crate::window_manager) fn display_info_for_policy(&self) -> Result<DisplayInfo, String> {
        self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.display_info.clone())
            .ok_or("DisplayContent mDisplayInfo is not assigned".to_owned())
    }

    /// Policy's gesture callbacks observe null before the rotation constructor assigns it.
    pub(in crate::window_manager) fn display_rotation_if_assigned(&self) -> Option<Arc<DisplayRotation>> {
        self.display_rotation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
    }

    /// WindowStateAnimator's original constructor reads this display's same controller.
    pub(in crate::window_manager) fn wallpaper_controller_for_window(&self) -> Result<Arc<WallpaperController>,
        native_framework::native_handler_runtime::CallbackFailure> {
        self.wallpaper_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn compatible_screen_scale_for_window(&self) -> f32 {
        *self.compatible_screen_scale.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(in crate::window_manager) fn display_policy_for_insets(&self) -> Result<Arc<DisplayPolicy>, String> {
        self.display_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mDisplayPolicy is not assigned".into())
    }

    pub(in crate::window_manager) fn is_virtual_display_for_window(&self) -> Result<bool, CallbackFailure> {
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(display.kind() == 5)
    }

    pub(in crate::window_manager) fn remove_ime_surface_by_target_window(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<(), CallbackFailure> {
        let screenshot = self.ime_screenshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(screenshot) = screenshot else { return Ok(()); };
        if window.attributes.window_type.load(Ordering::Relaxed) == 3 { return Ok(()); }
        let target = &screenshot.target;
        if std::ptr::eq(window, &*target.window)
            || window.get_window_matching(&mut |candidate| std::ptr::eq(candidate, &*target.window))?.is_some() {
            self.remove_ime_surface_immediately()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn on_container_animation_finished(&self, container: &dyn DisplayAreaObject, kind: i32)
        -> Result<(), CallbackFailure> {
        let screenshot = self.ime_screenshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(screenshot) = screenshot.as_ref().filter(|_| native_protolog_owner::wm_debug_ime_enabled()) {
            let target = String::from_utf16_lossy(&screenshot.target.diagnostic_string());
            let container = String::from_utf16_lossy(&container.area_name());
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                "WindowManager", &format!("IME snapshot for {target}, animation {kind} finished on {container}"));
        }
        if kind & (1 | 8 | 16) == 0 { return Ok(()); }
        let Some(screenshot) = screenshot else { return Ok(()); };
        if container.as_window_state().map_or(false, |window|
            window.retained_window_reference().window.attributes.window_type.load(Ordering::Relaxed) == 3) {
            return Ok(());
        }
        let target = screenshot.target.clone();
        let found = container.for_all_windows_top_to_bottom(&mut |window| {
            Ok(std::ptr::eq(window.retained_window_reference().window.as_ref(), target.window.as_ref()))
        })?;
        if found { self.remove_ime_surface_immediately()?; }
        Ok(())
    }

    pub(in crate::window_manager) fn compute_ime_target_if_needed_for_animation(&self, candidate: &ActivityRecord)
        -> Result<(), CallbackFailure> {
        let target = self.ime_layering_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if target.as_ref().and_then(|window| window.token.upgrade())
            .and_then(|token| token.as_activity_record().cloned())
            .map_or(false, |record| std::ptr::eq(record.as_ref(), candidate)) {
            self.compute_ime_target(true)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn remove_ime_surface_immediately(&self) -> Result<(), CallbackFailure> {
        let screenshot = self.ime_screenshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(screenshot) = screenshot {
            let owner = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .orientation_container().sync_transaction_reference();
            let owner = owner.owner()?;
            let mut transaction = PendingTransactionLease::new(owner).map_err(crate::window_manager::display_area::ordering_failure)?;
            screenshot.detach(transaction.transaction())?;
            let previous = self.ime_screenshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
        Ok(())
    }

    pub(in crate::window_manager) fn display_rotation_for_configuration(&self)
        -> Result<Arc<DisplayRotation>, String> {
        self.display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mDisplayRotation is not assigned".into())
    }

    /// Same WMS retained by the Root/caller; the Rotation never creates another service.
    pub(in crate::window_manager) fn window_manager_for_orientation(&self)
        -> Result<Arc<WindowManagerService>, CallbackFailure> {
        let service={let mut fields=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_mut().and_then(|base|base.orientation_container().window_manager_service())};
        service.ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other,"DisplayContent's owning WMS retired")))
    }

    /// Letterbox calls only the policy installed on this same actual display.
    pub(in crate::window_manager) fn camera_orientation_override_eligible(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        let policy = self.display_rotation_compat_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match policy {
            Some(policy) => policy.is_activity_eligible_for_orientation_override(activity),
            None => Ok(false),
        }
    }

    /// Letterbox's original nullable camera-policy query on this same display.
    pub(in crate::window_manager) fn camera_compat_treatment_active(&self, activity: &ActivityRecord)
        -> Result<bool, CallbackFailure> {
        let policy = self.display_rotation_compat_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match policy {
            Some(policy) => policy.is_treatment_enabled_for_activity(activity),
            None => Ok(false),
        }
    }

    pub(in crate::window_manager) fn has_rotation_compat_policy(&self) -> bool {
        self.display_rotation_compat_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    pub(in crate::window_manager) fn top_fullscreen_activity_has_no_sensor_orientation(&self) -> Result<bool, CallbackFailure> {
        let task = crate::window_manager::display_area::first_fullscreen_task(&|| Ok(self.policy_area_child_snapshot()))?;
        let Some(task) = task else { return Ok(false); };
        let Some(top) = task.top_running_activity_for_launch(false)? else { return Ok(false); };
        Ok(top.orientation_without_candidate()? == 5)
    }

    pub(in crate::window_manager) fn base_display_size_for_policy(&self) -> (i32, i32) {
        let base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (base.base_width, base.base_height)
    }

    /// Original DisplayContent.rotateBounds: first obtain this display's bounds in
    /// oldRotation, then rotate the same rectangle with RotationUtils' int arithmetic.
    pub(in crate::window_manager) fn rotate_bounds_for_compat(&self, old_rotation: i32, new_rotation: i32,
        bounds: &mut native_framework::native_rect::Rect) -> Result<(), String> {
        let mut parent = self.configuration_pair_for_child()?.0.window.bounds;
        let current = self.display_info_for_policy()?.rotation;
        let delta = native_framework::delta_rotation(current, old_rotation);
        if delta == 1 || delta == 3 {
            parent = native_framework::native_rect::Rect {
                left: 0, top: 0, right: parent.height(), bottom: parent.width(),
            };
        }
        native_framework::rotate_bounds_from_to(
            Some(bounds), Some(parent), old_rotation, new_rotation).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// WMS.getBaseDisplaySize checks the retained Display's access before reading the current
    /// base dimensions. For the default system-server caller this short-circuits at SYSTEM_UID;
    /// private-display callers use the shared Display.hasAccess owner/UID-present path.
    pub(in crate::window_manager) fn has_access_for_base_size(&self, caller_uid: i32) -> Result<bool, String> {
        let display = self.display_for_policy()?;
        let flags = display.flags();
        if flags & (1 << 2) == 0 || caller_uid == 1000 || caller_uid == 0 {
            return Ok(true);
        }
        let owner_uid = self.display_info_for_policy()?.owner_uid;
        native_framework::native_display_client::has_access(caller_uid, flags, owner_uid, display.id())
            .map_err(|error| error.to_string())
    }

    /// DisplayContent.hasAccess in addWindow reads this Display's immutable flags
    /// and owner UID, then preserves the shared Display/Global's original failure.
    pub(in crate::window_manager) fn has_access_for_window(&self, caller_uid: i32)
        -> Result<bool, CallbackFailure> {
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_framework::native_display_manager_global::display_has_access(&display, caller_uid)
            .map_err(|error| {
            use native_framework::native_display_client::{AccessError, QueryError};
            match error {
                AccessError::ColorSpace(error) => error.into_callback_failure(),
                AccessError::Query(QueryError::Framework(status)) =>
                    native_framework::native_binder_death::failure::status_to_callback_failure(status),
                AccessError::Query(QueryError::DeadSystem(status)
                    | QueryError::RemoteFromSystemServer(status)) =>
                    native_framework::native_binder_death::failure::rethrow_callback_failure_from_system_server(
                        native_framework::native_binder_death::failure::status_to_callback_failure(status)),
            }
        })
    }

    /// WindowSurfacePlacer checks the retained flag before the global-ready bit.
    pub(in crate::window_manager) fn is_waiting_for_config(&self) -> bool {
        self.waiting_for_config.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn is_rotation_changing(&self) -> Result<bool, CallbackFailure> {
        let rotation = self.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?;
        let configuration = ConfigurationContainerMemberFields::new(self, ConfigurationContainerMember::Full);
        let applied = read_configuration(&configuration, |config| config.window.rotation)?;
        Ok(applied != -1 && applied != rotation.rotation_for_configuration())
    }

    /// DisplayWindowListenerController reports changed only for an actually attached child.
    pub(in crate::window_manager) fn is_in_display_hierarchy(&self) -> Result<bool, CallbackFailure> {
        let root = self.attached_parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayContent Root parent was released"))?;
        let children = root.display_children_for_rotation().map_err(crate::window_manager::display_area::ordering_failure)?;
        let mut in_hierarchy = false;
        for child in children {
            let display = child.display_content();
            if std::ptr::eq(Arc::as_ptr(&display), self) { in_hierarchy = true; }
        }
        Ok(in_hierarchy)
    }

    pub(in crate::window_manager) fn configuration_pair_for_child(&self)
        -> Result<(Configuration, Configuration), String> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(RootDisplayAreaState::configuration_pair)
            .ok_or("DisplayContent RootDisplayArea is not assigned".into())
    }

    pub(in crate::window_manager) fn configuration_reference_for_window_context(&self)
        -> Result<native_framework::native_configuration::ConfigurationReference, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(RootDisplayAreaState::configuration_reference)
            .ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent RootDisplayArea is not assigned"))
    }

    pub(in crate::window_manager) fn unknown_app_visibilities_resolved(&self) -> Result<bool, CallbackFailure> {
        let owner = self.unknown_app_visibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "DisplayContent UnknownAppVisibilityController not constructed")))?;
        Ok(owner.all_resolved())
    }

    pub(in crate::window_manager) fn activity_visibility_unknown(&self, activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        let owner = self.unknown_app_visibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(owner.is_visibility_unknown(activity))
    }

    pub(in crate::window_manager) fn notify_unknown_app_launched(&self, activity: Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let owner = self.unknown_app_visibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        owner.notify_launched(activity);
        Ok(())
    }

    pub(in crate::window_manager) fn notify_unknown_app_removed(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let owner = self.unknown_app_visibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        owner.app_removed_or_hidden(activity);
        Ok(())
    }

    pub(in crate::window_manager) fn notify_unknown_app_resumed_finished(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let owner = self.unknown_app_visibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        owner.notify_app_resumed_finished(activity);
        Ok(())
    }
    pub(in crate::window_manager) fn notify_unknown_app_relayouted(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let owner = self.unknown_app_visibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        owner.notify_relayouted(activity)
    }

    pub(in crate::window_manager) fn default_task_display_area(&self)
        -> Result<Arc<crate::window_manager::display_area::TaskDisplayArea>, String> {
        self.display_area_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|policy| policy.default_task_display_area())
            .ok_or("DisplayContent DisplayAreaPolicy is not assigned".into())
    }
    pub(in crate::window_manager) fn root_display_area_feature_id(&self) -> Result<i32, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(crate::window_manager::display_area::RootDisplayAreaState::feature_id)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn display_frames_for_policy(&self) -> Result<Arc<Mutex<DisplayFrames>>, CallbackFailure> {
        self.display_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original getItemFromTaskDisplayAreas top-to-bottom ordering: nested TDAs
    /// precede their parent, and ordinary DisplayArea children are traversed in z-order.
    pub(in crate::window_manager) fn task_display_areas_top_down(&self)
        -> Vec<Arc<crate::window_manager::display_area::TaskDisplayArea>> {
        fn visit(children: Vec<Arc<dyn DisplayAreaObject>>,
            result: &mut Vec<Arc<crate::window_manager::display_area::TaskDisplayArea>>) {
            for child in children.into_iter().rev() {
                if let Some(area) = Arc::clone(&child).as_task_display_area() {
                    visit(area.child_snapshot(), result);
                    result.push(area);
                } else if let Some(area) = child.as_display_area() {
                    visit(area.child_snapshot(), result);
                }
            }
        }
        let mut result = Vec::new();
        visit(self.policy_area_child_snapshot(), &mut result);
        result
    }

    /// WindowContainer.forAllLeafTasks visits the display tree once. A nested TDA
    /// is already included in its parent's traversal and must not be ranked twice.
    pub(in crate::window_manager) fn leaf_tasks_top_down(&self)
        -> Result<Vec<Arc<crate::window_manager::task::Task>>, String> {
        let mut result = Vec::new();
        crate::window_manager::display_area::collect_leaf_tasks_in_display_areas(self.policy_area_child_snapshot(), &mut result)?;
        Ok(result)
    }

    pub(in crate::window_manager) fn collect_visible_non_app_windows_for_transition(&self,
        transition: &crate::native_activity_task_manager::ActivityTaskTransition) -> Result<(), CallbackFailure> {
        let async_rotation = self.async_rotation_controller_for_drawing()?.is_some();
        self.for_all_windows_top_to_bottom(&mut |window| {
            if window.activity_for_focus().is_none() && window.is_visible() {
                let token = window.non_activity_token_for_transition()?;
                let window_type = token.window_type()?;
                let can_rotate_separately = window_type > 99 && !matches!(window_type, 2011 | 2013 | 2040);
                if !(async_rotation && can_rotate_separately)
                    && !transition.has_participant(Arc::as_ptr(&token) as usize) {
                    transition.collect_display_area_descendant(token)?;
                }
            }
            Ok(false)
        })?;
        Ok(())
    }

    pub(in crate::window_manager) fn root_tasks_top_down(&self) -> Result<Vec<Arc<crate::window_manager::task::Task>>, CallbackFailure> {
        fn visit(children: Vec<Arc<dyn DisplayAreaObject>>, result: &mut Vec<Arc<crate::window_manager::task::Task>>)
            -> Result<(), CallbackFailure> {
            for child in children.into_iter().rev() {
                if let Some(area) = Arc::clone(&child).as_task_display_area() {
                    result.extend(area.root_tasks_top_down()?);
                } else if let Some(area) = child.as_display_area() { visit(area.child_snapshot(), result)?; }
            }
            Ok(())
        }
        let mut result = Vec::new();
        visit(self.policy_area_child_snapshot(), &mut result)?;
        Ok(result)
    }

    pub(in crate::window_manager) fn ensure_activity_visibility_after_finish(&self) -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility_for_finish(false)
    }

    pub(in crate::window_manager) fn handle_activity_size_compat_mode_after_pause(&self, record: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        self.handle_activity_size_compat_mode_if_needed(record)
    }

    pub(in crate::window_manager) fn handle_activity_size_compat_mode_if_needed(&self, record: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let organized = match record.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? {
            Some(task) => task.organized_task_for_finish()?, None => None,
        };
        if organized.is_some() && record.is_resumed_for_info() && record.in_size_compat_mode()? {
            let added = {
                let mut fields = self.fields_after_session.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                    "DisplayContent post-session fields not assigned"))?;
                if fields.active_size_compat_activities.iter().any(|old|
                    std::ptr::eq(Arc::as_ptr(old).cast::<()>(), Arc::as_ptr(record).cast::<()>())) {
                    false
                } else {
                    fields.active_size_compat_activities.push(record.clone());
                    true
                }
            };
            if added {
                organized.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .on_size_compat_activity_changed()?;
            }
            return Ok(());
        }
        let removed = {
            let mut fields = self.fields_after_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "DisplayContent post-session fields not assigned"))?;
            fields.active_size_compat_activities.iter().position(|old|
                std::ptr::eq(Arc::as_ptr(old).cast::<()>(), Arc::as_ptr(record).cast::<()>()))
                .map(|index| fields.active_size_compat_activities.remove(index))
        };
        let changed = removed.is_some();
        drop(removed);
        if let Some(task) = organized { if changed { task.on_size_compat_activity_changed()?; } }
        Ok(())
    }

    pub(in crate::window_manager) fn ensure_activity_visibility_for_finish(&self, notify_clients: bool)
        -> Result<(), CallbackFailure> {
        self.ensure_activity_visibility(None, 0, false, notify_clients)
    }

    pub(in crate::window_manager) fn ensure_activity_visibility(&self, starting: Option<&Arc<ActivityRecord>>, changes: i32,
        preserve_windows: bool, notify_clients: bool) -> Result<(), CallbackFailure> {
        if self.in_ensure_activities_visible.load(Ordering::Relaxed) { return Ok(()); }
        self.in_ensure_activities_visible.store(true, Ordering::Relaxed);
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original begin lies outside try. A failure here retains the recursion guard.
        atm.begin_activity_visibility_update()?;
        let result = (|| -> Result<(), CallbackFailure> {
            for task in self.root_tasks_top_down()? {
                task.ensure_activity_visibility(starting, changes, preserve_windows, notify_clients)?;
            }
            let transition = atm.get_transition_controller();
            if transition.use_shell_transitions_rotation() && transition.is_collecting() {
                let wallpaper = self.wallpaper_controller.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if wallpaper.has_wallpaper_target() {
                    wallpaper.adjust_wallpaper_windows()?;
                }
            }
            Ok(())
        })();
        // Both assignments are in Java's finally; end throwing prevents clearing the guard.
        atm.end_activity_visibility_update()?;
        self.in_ensure_activities_visible.store(false, Ordering::Relaxed);
        result
    }

    /// DisplayContent.getItemFromTaskDisplayAreas visits this same feature hierarchy in
    /// reverse z-order. Root and launch selection retain the actual resulting Task.
    pub(in crate::window_manager) fn can_launch_activity(&self,
        info: &native_package_manager_internal_client::ResolvedActivity,
        intent: &native_framework::native_intent::Intent, windowing_mode: i32,
        launching_from_display_id: i32, new_task: bool) -> Result<bool, CallbackFailure> {
        let helper = self.display_window_policy_controller_helper.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        helper.can_activity_be_launched(info, intent, windowing_mode,
            launching_from_display_id, new_task)
    }

    pub(in crate::window_manager) fn focused_root_task(&self)
        -> Result<Option<Arc<crate::window_manager::task::Task>>, CallbackFailure> {
        fn visit(children: Vec<Arc<dyn DisplayAreaObject>>)
            -> Result<Option<Arc<crate::window_manager::task::Task>>, CallbackFailure> {
            for child in children.into_iter().rev() {
                if let Some(area) = Arc::clone(&child).as_task_display_area() {
                    if let Some(task) = area.focused_root_task()? { return Ok(Some(task)); }
                } else if let Some(area) = child.as_display_area() {
                    if let Some(task) = visit(area.child_snapshot())? { return Ok(Some(task)); }
                }
            }
            Ok(None)
        }
        visit(self.policy_area_child_snapshot())
    }

    pub(in crate::window_manager) fn force_desktop_mode(&self, service: &WindowManagerService)
        -> Result<bool, String> {
        if !service.force_desktop_mode_on_external_displays() ||
            self.is_default_display.load(Ordering::Relaxed) {
            return Ok(false);
        }
        Ok(!self.is_private()?)
    }

    /// The DisplayArea override returns immediately when its constructor-default false
    /// value matches the provider's requested false value. A changed value must also update
    /// orientation and persist the override before this path can report success.
    pub(in crate::window_manager) fn set_ignore_orientation_request(&self, ignore: bool)
        -> Result<bool, String> {
        if self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent base not assigned")?.raw_ignore_orientation_request() == ignore {
            return Ok(false);
        }
        Err("DisplayContent changed ignoreOrientationRequest callback is unfinished".into())
    }

    /// DisplayWindowSettings.applySettingsToDisplayLocked's base-metrics and focus fields.
    /// A forced-size override enters resource-driven cutout/rounded-corner reload; until that
    /// original branch is connected it fails after the same base-field assignments.
    pub(in crate::window_manager) fn apply_display_window_settings_metrics(
        &self, settings: &crate::window_manager::display_window_settings_provider::SettingsEntry,
        info: &DisplayInfo,
    ) -> Result<(), String> {
        let has_density_override = settings.forced_density != 0;
        let has_size_override = settings.forced_width != 0 && settings.forced_height != 0;
        let mut base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        base.density_forced = has_density_override;
        base.size_forced = has_size_override;
        self.ignore_display_cutout.store(settings.ignore_display_cutout.unwrap_or(false),
            Ordering::Relaxed);
        let width = if has_size_override { settings.forced_width } else { base.initial_width };
        let height = if has_size_override { settings.forced_height } else { base.initial_height };
        let density = if has_density_override { settings.forced_density }
            else { base.initial_density };
        base.base_width = width;
        base.base_height = height;
        base.base_density = density;
        if has_size_override {
            return Err("DisplayContent forced-size cutout/rounded-corner reload is unfinished".into());
        }
        if base.max_ui_width > 0 && base.base_width > base.max_ui_width {
            let ratio = base.max_ui_width as f32 / base.base_width as f32;
            base.base_height = (base.base_height as f32 * ratio) as i32;
            base.base_width = base.max_ui_width;
            base.base_physical_xdpi *= ratio;
            base.base_physical_ydpi *= ratio;
            if !base.density_forced {
                base.base_density = (base.base_density as f32 * ratio) as i32;
            }
        }
        if base.display_ready {
            return Err("DisplayContent ready decor-insets invalidation is unfinished".into());
        }
        drop(base);
        self.display_scaling_disabled.store(settings.forced_scaling_mode.unwrap_or(0) == 1,
            Ordering::Relaxed);
        self.dont_move_to_top.store((info.flags & (1 << 12)) != 0 ||
            settings.dont_move_to_top.unwrap_or(false), Ordering::Relaxed);
        Ok(())
    }

    pub(in crate::window_manager) fn insets_state_controller_for_policy(
        &self) -> Result<Arc<InsetsStateController>, String> {
        self.insets_state_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mInsetsStateController is not assigned".into())
    }
    pub(in crate::window_manager) fn insets_policy_for_window(&self) -> Result<Arc<InsetsPolicy>, CallbackFailure> {
        self.insets_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn configuration_for_minimal_task_size(&self) -> Result<Configuration, String> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(RootDisplayAreaState::configuration)
            .ok_or("DisplayContent RootDisplayArea not assigned".into())
    }

    /// Allocates the final object, runs RootDisplayArea superclass initialization,
    /// then creates its distinct ImeContainer and field objects in source order.
    /// This is not a complete DisplayContent constructor and
    /// must never be returned to Root's child list or Policy as a ready display.
    pub(in crate::window_manager) fn construct_through_field_initializers(
        service: &Arc<WindowManagerService>,
        atm: &Arc<ActivityTaskManagerAuthority>,
    ) -> Arc<Self> {
        let content = Arc::new_cyclic(|self_reference| Self {
            object_hash:std::sync::atomic::AtomicI32::new(0),
            self_reference: self_reference.clone(),
            base: Mutex::new(None),
            min_size_of_resizeable_task_dp: Mutex::new(None),
            ime_windows_container: Mutex::new(None),
            fields_through_session: Mutex::new(None),
            fields_after_session: Mutex::new(None),
            root: Mutex::new(None),
            attached_parent: Mutex::new(None),
            window_container_listeners: Mutex::new(Vec::new()),
            atm: Mutex::new(None),
            display: Mutex::new(None),
            display_id: Mutex::new(None),
            current_unique_display_id: Mutex::new(None),
            off_token_acquirer: Mutex::new(None),
            wallpaper_controller: Mutex::new(None),
            insets_state_controller: Mutex::new(None),
            display_frames: Mutex::new(None),
            hold_screen_wake_lock: Mutex::new(None),
            app_transition: Mutex::new(None),
            skip_app_transition_animation: AtomicBool::new(false),
            fixed_rotation_launching_app: Mutex::new(None),
            app_transition_controller: Mutex::new(None),
            unknown_app_visibility_controller: Mutex::new(None),
            display_switch_transition_launcher: Mutex::new(None),
            remote_display_change_controller: Mutex::new(None),
            pending_rotation_transition: Mutex::new(None),
            pointer_event_dispatcher: Mutex::new(None),
            tap_detector: Mutex::new(None),
            device_state_controller: Mutex::new(None),
            device_state_consumer: Mutex::new(None),
            display_policy: Mutex::new(None),
            display_rotation: Mutex::new(None),
            close_to_square_max_aspect_ratio: Mutex::new(None),
            window_corner_radius: Mutex::new(None),
            pinned_task_controller: Mutex::new(None),
            metrics_logger: Mutex::new(None),
            surface_control: Mutex::new(None),
            ime_screenshot: Mutex::new(None),
            magnification_spec: Mutex::new(None),
            screen_rotation_animation: Mutex::new(None),
            display_area_policy: Mutex::new(None),
            windowing_layer: Mutex::new(None),
            overlay_layer: Mutex::new(None),
            a11y_overlay_layer: Mutex::new(None),
            display_rotation_reversion_controller: Mutex::new(None),
            input_monitor: Mutex::new(None),
            insets_policy: Mutex::new(None),
            display_window_policy_controller_helper: Mutex::new(None),
            base_display_info: Mutex::new(DisplayContentBaseInfo::default()),
            system_gesture_exclusion_limit: Mutex::new(None),
            is_default_display: AtomicBool::new(false),
            removed: AtomicBool::new(false),
            deferred_removal: AtomicBool::new(false),
            removing: AtomicBool::new(false),
            layout_needed: AtomicBool::new(false),
            pending_layout_changes: AtomicI32::new(0),
            layout_seq: AtomicI32::new(0),
            tmp_initial: AtomicBool::new(false),
            wallpaper_may_change: AtomicBool::new(false),
            last_wallpaper_visible: AtomicBool::new(false),
            in_ensure_activities_visible: AtomicBool::new(false),
            focused_app: Mutex::new(None),
            current_focus: Mutex::new(None),
            tmp_window: Mutex::new(None),
            ime_layering_target: Mutex::new(None),
            ime_input_target: Mutex::new(None),
            ime_target_token_listener_pair: Mutex::new(None),
            last_ime_input_target: Mutex::new(None),
            defer_update_ime_target_count: AtomicI32::new(0),
            update_ime_requested_while_deferred: AtomicBool::new(false),
            update_ime_target: AtomicBool::new(false),
            ime_control_target: Mutex::new(None),
            input_method_surface_parent: Mutex::new(None),
            remote_insets_control_target: Mutex::new(None),
            input_method_window: Mutex::new(None),
            orientation_requesting_task_display_area: Mutex::new(None),
            waiting_for_config: AtomicBool::new(false),
            last_has_content: AtomicBool::new(false),
            current_override_configuration_changes: AtomicU32::new(0),
            in_touch_mode: AtomicBool::new(false),
            sandbox_display_apis: AtomicBool::new(true),
            ignore_display_cutout: AtomicBool::new(false),
            display_scaling_disabled: AtomicBool::new(false),
            compatible_screen_scale: Mutex::new(0.0),
            dont_move_to_top: AtomicBool::new(false),
            display_rotation_compat_policy: Mutex::new(None),
        });
        let parent = RootDisplayAreaState::new_for_display_content(&content, service, atm);
        *content
            .base
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parent);
        *content
            .min_size_of_resizeable_task_dp
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(-1);
        let ime = ImeContainer::new(service, atm);
        *content
            .ime_windows_container
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ime);
        let fields = DisplayContentFieldPrefix::new(&content);
        *content
            .fields_through_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(fields);
        let later_fields = DisplayContentPostSessionFields::new(&content);
        *content
            .fields_after_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(later_fields);
        content
    }

    /// Enters the constructor body only after all field objects above exist.
    /// This stops after DisplayFrames' same-state rotation/cache update; it does not add
    /// the child to Root, expose it to Policy, or claim a ready display.
    pub(in crate::window_manager) fn construct_through_display_frames(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_field_initializers(service, atm);
        let id = display.id();
        if root.has_display_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("IllegalArgumentException: Display with ID={id} already exists"),
            )
            .into());
        }
        *content
            .root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::downgrade(root));
        *content
            .atm
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::downgrade(atm));
        *content
            .display
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(display.clone());
        *content
            .display_id
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(id);
        *content
            .current_unique_display_id
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(display.unique_id());
        *content
            .off_token_acquirer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(root.display_off_token_acquirer());
        let wallpaper = WallpaperController::new(service, &content)?;
        *content
            .wallpaper_controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&wallpaper));
        wallpaper.reset_largest_display(display);
        let mut display_info = content
            .fields_through_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("DisplayContent fields assigned")
            .display_info
            .clone();
        let _valid = get_display_info(display, &mut display_info)?;
        content
            .fields_through_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
            .expect("DisplayContent fields assigned")
            .display_info = display_info;
        let mut display_metrics = content
            .fields_through_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("DisplayContent fields assigned")
            .display_metrics
            .clone();
        native_framework::native_display_manager_global::display_metrics(display, &mut display_metrics)?;
        content
            .fields_through_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
            .expect("DisplayContent fields assigned")
            .display_metrics = display_metrics.clone();
        let limit = service
            .system_gesture_exclusion_limit_dp()
            .wrapping_mul(display_metrics.density_dpi)
            / DENSITY_DEFAULT;
        *content
            .system_gesture_exclusion_limit
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(limit);
        content
            .is_default_display
            .store(id == DEFAULT_DISPLAY, Ordering::Relaxed);
        let insets = InsetsStateController::new(&content);
        *content
            .insets_state_controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(insets);
        content.initialize_display_base_info(service, id)?;
        // `new DisplayFrames(...)` initializes its four static source IDs
        // before Java evaluates any of the six constructor arguments.
        let ids = display_frames::initialize_class();
        let state = content.insets_state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("InsetsStateController assigned").raw_state();
        let info = content.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent fields assigned").display_info.clone();
        let cutout = content.calculate_display_cutout_for_rotation(info.rotation)?;
        let corners = content.calculate_rounded_corners_for_rotation(info.rotation);
        let privacy = content.calculate_privacy_indicator_bounds_for_rotation(info.rotation);
        let shape = content.calculate_display_shape_for_rotation(info.rotation);
        let frames = Arc::new(Mutex::new(DisplayFrames::new(ids, state, &info, cutout,
            corners, privacy, shape)?));
        *content.display_frames.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(frames);
        Ok(content)
    }

    /// Advances the same DisplayContent through its display-specific hold-screen WakeLock.
    /// The following AppTransition constructor and Root insertion remain gated.
    pub(in crate::window_manager) fn construct_through_hold_screen_wake_lock(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_display_frames(service, root, atm, display)?;
        let display_id = content.display_id.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .expect("DisplayContent mDisplayId assigned before mHoldScreenWakeLock");
        let power = service.power_manager_for_display_content()?;
        let tag = format!("WindowManager/displayId:{display_id}");
        let wake_lock = Arc::new(power.new_wake_lock_for_display(
            0x2000_000A, &tag, display_id)?);
        *content.hold_screen_wake_lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&wake_lock));
        wake_lock.set_reference_counted(false);
        Ok(content)
    }

    /// Advances through the same AppTransition constructor and its first two
    /// listener registrations. AppTransitionController and Root insertion remain gated.
    pub(in crate::window_manager) fn construct_through_app_transition(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_hold_screen_wake_lock(service, root, atm, display)?;
        let context = service.context_for_display_content()?;
        let transition = AppTransition::new(context, service, &content)?;
        *content.app_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&transition));
        transition.register_activity_manager_listener_locked(
            service.app_transition_notifier_for_display());
        let fixed_rotation = content.fields_after_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent post-session fields assigned")
            .fixed_rotation_transition_listener.clone();
        transition.register_fixed_rotation_listener_locked(fixed_rotation);
        Ok(content)
    }

    /// Continues with the same WallpaperController reference captured by
    /// AppTransitionController. The following ATMS legacy-listener registration
    /// still awaits its real owner endpoint, so Root may not install this child.
    pub(in crate::window_manager) fn construct_through_app_transition_controller(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_app_transition(service, root, atm, display)?;
        let wallpaper = content.wallpaper_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("DisplayContent WallpaperController assigned");
        let controller = AppTransitionController::new(service, &content, wallpaper);
        *content.app_transition_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(controller);
        Ok(content)
    }

    /// Continues the original constructor after AppTransitionController:
    /// register the *same* fixed-rotation listener with the superclass's
    /// ATMS-owned TransitionController, then allocate the three independent
    /// per-display helpers in Java order. The caller must hold ATMS global
    /// monitor; registration only appends and never invokes a callback.
    /// InputManager.monitorInput and Root insertion remain gated.
    pub(in crate::window_manager) fn construct_through_remote_display_change_controller(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_app_transition_controller(
            service, root, atm, display)?;
        let fixed_rotation = content.fields_after_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent post-session fields assigned")
            .fixed_rotation_transition_listener.clone();
        let transition_controller = content.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent superclass assigned")
            .transition_controller();
        transition_controller.register_legacy_listener(fixed_rotation);

        let unknown = UnknownAppVisibilityController::new(service, &content);
        *content.unknown_app_visibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(unknown);
        let launcher = PhysicalDisplaySwitchTransitionLauncher::new(
            &content, Arc::clone(atm), service.context_for_display_content()?,
            Arc::clone(&transition_controller));
        *content.display_switch_transition_launcher.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(launcher);
        let display_id = content.display_id.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .expect("DisplayContent mDisplayId assigned");
        let remote = RemoteDisplayChangeController::new(service, display_id);
        *content.remote_display_change_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(remote);
        Ok(content)
    }

    /// Advances through InputManagerService.monitorInput and the original
    /// PointerEventDispatcher(InputChannel) superclass constructor, in that order.
    /// The same channel is retained by the native InputConsumer; no fd/token is copied.
    /// TaskTap, MousePositionTracker, RecentTasks listener registration and Root insertion
    /// remain gated on their real callbacks, so this is not a ready DisplayContent.
    pub(in crate::window_manager) fn construct_through_pointer_event_dispatcher(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_remote_display_change_controller(
            service, root, atm, display)?;
        let display_id = content.display_id.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .expect("DisplayContent mDisplayId assigned before monitorInput");
        let input = service.input_manager_for_display_content()?;
        let name = format!("PointerEventDispatcher{display_id}");
        let channel = input.monitor_input(Some(&name), display_id)?;
        let ui_handler = crate::native_ui_thread::UiThread::process_shared()?.handler();
        let dispatcher = PointerEventDispatcher::new(channel, &ui_handler)?;
        *content.pointer_event_dispatcher.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(dispatcher);
        Ok(content)
    }

    /// Allocates and assigns TaskTap's own Region/Rect/icon state, then registers the
    /// same TaskTap object followed by WMS's pre-body MousePositionTracker with this
    /// display's dispatcher. Neither registration calls a listener synchronously.
    /// The third listener is the same RecentTasks field object when RecentTasks exists.
    /// DisplayPolicy construction and Root insertion remain gated.
    pub(in crate::window_manager) fn construct_through_task_tap_listener(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_pointer_event_dispatcher(
            service, root, atm, display)?;
        let tap = TaskTapPointerEventListener::new(service, &content);
        *content.tap_detector.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&tap));
        let dispatcher = content.pointer_event_dispatcher.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("mPointerEventDispatcher assigned before listeners");
        let tap_listener: Arc<dyn PointerEventListener> = tap;
        dispatcher.register_input_event_listener(tap_listener)?;
        let mouse_listener: Arc<dyn PointerEventListener> =
            service.mouse_position_tracker_for_display();
        dispatcher.register_input_event_listener(mouse_listener)?;
        if let Some(recent_listener) = atm.recent_tasks_input_listener() {
            dispatcher.register_input_event_listener(recent_listener)?;
        }
        *content.device_state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(root.device_state_controller());
        Ok(content)
    }

    /// Advances the one DisplayContent through Policy's ordered constructor side effects and
    /// default-display Rotation's synchronous Settings read. Several later registered callbacks
    /// still fail explicitly; this is not a publishable display. Device-state callback, Phone
    /// policy binding, surfaces, display-area hierarchy and Root insertion are still later.
    pub(in crate::window_manager) fn construct_through_display_rotation(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_task_tap_listener(service, root, atm, display)?;
        let id = content.display_id.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .ok_or("DisplayContent mDisplayId is not assigned")?;
        let is_default = content.is_default_display.load(Ordering::Relaxed);
        let context = service.context_for_display_content()?;
        let global_lock = service.global_lock_for_animator()?;
        let policy = DisplayPolicy::construct_through_handler(
            service, &content, atm, context.clone(), global_lock.clone(), id, is_default)?;
        policy.construct_through_gestures()?;
        policy.construct_through_transition_listener(id)?;
        policy.construct_through_refresh_rate_policy(is_default)?;
        policy.construct_through_settings_observers()?;
        *content.display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&policy));
        if !is_default {
            return Err(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayRotation secondary-display constructor is unfinished").into());
        }
        let info = content.display_info_for_policy().map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        let coordinator = root.display_rotation_coordinator();
        let (settings, config) = service.settings_and_device_config_for_display_policy();
        let weak_service = Arc::downgrade(service);
        let update_rotation = Arc::new(move || {
            weak_service.upgrade().ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                io::Error::new(io::ErrorKind::Other,
                    "WMS released before rotation Settings notification")))?
                .update_rotation_after_settings()
        });
        let rotation = DisplayRotation::new_default_display(
            &content, policy, context, &info, global_lock,
            service.handler_for_display_rotation(), coordinator, settings, config,
            update_rotation, service.immersive_rotation_compat_enabled_for_display()?)?;
        *content.display_rotation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(rotation);
        Ok(content)
    }

    /// Allocates DisplayContent's one DeviceState Consumer after Rotation, retains that exact
    /// object, then registers it with Root's controller on WMS.mH. Registration does not invoke
    /// the callback synchronously. The matching unregister belongs to onDisplayRemoved.
    pub(in crate::window_manager) fn construct_through_device_state_callback(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_display_rotation(service, root, atm, display)?;
        let callback_content = Arc::clone(&content);
        let consumer: Arc<StateConsumer> = Arc::new(move |state| {
            let launcher = callback_content.display_switch_transition_launcher.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other,
                    "DisplayContent switch launcher is not assigned")))?;
            launcher.fold_state_changed(state);
            let rotation = callback_content.display_rotation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other,
                    "DisplayContent rotation is not assigned")))?;
            rotation.fold_state_changed(state)
        });
        *content.device_state_consumer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&consumer));
        let controller = content.device_state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "DisplayContent DeviceStateController is not assigned"))?;
        controller.register_callback(consumer,
            HandlerExecutor::new(&service.handler_for_display_rotation()));
        Ok(content)
    }

    /// Continues after DeviceState callback registration: read the per-device threshold and
    /// bind PhoneWindowManager to this *same* default DisplayContent. A later failure preserves
    /// its already stored Display, Rotation and Policy fields in Java assignment order.
    pub(in crate::window_manager) fn construct_through_default_policy_binding(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_device_state_callback(
            service, root, atm, display)?;
        let context = service.context_for_display_content()?;
        let aspect = context.context_resources()?.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.float(
            crate::window_manager::wms_instance::resources::CONFIG_CLOSETOSQUAREDISPLAYMAXASPECTRATIO)?;
        *content.close_to_square_max_aspect_ratio.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(aspect);
        if content.is_default_display.load(Ordering::Relaxed) {
            service.policy_for_display_content()?
                .set_default_display(content.as_ref())
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        }
        if service.display_ready_for_display_content() {
            return Err(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayPolicy onConfigurationChanged at DisplayContent construction is unfinished")
                .into());
        }
        if service.system_ready_for_display_content() {
            content.display_policy_for_window_add()?.system_ready()?;
        }
        Ok(content)
    }

    /// The remaining eager per-display scalar and PiP owner directly after Policy binding.
    /// PiP death linkage and orientation timeout are deferred until their actual consumers.
    pub(in crate::window_manager) fn construct_through_pinned_task_controller(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_default_policy_binding(
            service, root, atm, display)?;
        let policy = content.display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "DisplayContent mDisplayPolicy is not assigned"))?;
        let radius = policy.get_window_corner_radius()?;
        *content.window_corner_radius.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(radius);
        let pinned = PinnedTaskController::new(service, &content,
            crate::window_manager::wms_instance::resources::CONFIG_PICTUREINPICTUREMINASPECTRATIO,
            crate::window_manager::wms_instance::resources::CONFIG_PICTUREINPICTUREMAXASPECTRATIO)?;
        *content.pinned_task_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(pinned);
        Ok(content)
    }

    /// The first real SurfaceControl in configureSurfaces. The default DisplayAreaPolicy
    /// hierarchy must be instantiated only after this surface is retained so every child is
    /// reparented against the original DisplayContent layer.
    pub(in crate::window_manager) fn construct_through_base_surface(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_pinned_task_controller(
            service, root, atm, display)?;
        let mut builder = {
            let fields = content.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "DisplayContent SurfaceSession is not assigned"))?;
            service.make_surface_builder(Some(&fields.session))?
        };
        builder.set_opaque(true).set_container_layer().set_callsite("DisplayContent");
        let name = content.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "DisplayContent RootDisplayArea superclass is not assigned"))?
            .name().to_owned();
        let surface = builder.set_name(&name).set_container_layer().build()?;
        *content.surface_control.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(surface);
        Ok(content)
    }

    /// Completes configureSurfaces on the same DisplayContent and pending
    /// Transaction: instantiate DefaultProvider's real DisplayArea/TDA tree,
    /// choose its windowing layer, create overlay layers, then apply once.
    /// Later updateDisplayAreaOrganizers constructor steps still gate Root
    /// insertion and WMS publication.
    pub(in crate::window_manager) fn construct_through_configure_surfaces(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_base_surface(service, root, atm, display)?;
        let mut lease = content.lease_policy_pending_transaction()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let pending = lease.transaction();
        let policy = DefaultDisplayAreaPolicy::instantiate(
            service, &content, root, atm, pending)?;
        *content.display_area_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&policy));

        let base_surface = content.policy_surface_control()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let root_surface = if let Some(windowing) =
            policy.windowed_magnification_root_surface(&content) {
            *content.windowing_layer.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&windowing));
            pending.reparent(&windowing, &base_surface)?;
            base_surface
        } else {
            *content.windowing_layer.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&base_surface));
            let mut builder = content.make_policy_child_surface_builder(service)?;
            let wrapper = builder.set_opaque(true).set_container_layer()
                .set_callsite("DisplayContent").set_name("RootWrapper").build()?;
            pending.reparent(&base_surface, &wrapper)?.show(&base_surface)?;
            *content.surface_control.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&wrapper));
            wrapper
        };
        let mut builder = content.make_policy_child_surface_builder(service)?;
        builder.set_opaque(true).set_container_layer().set_callsite("DisplayContent");
        let overlay = builder.set_name("Display Overlays")
            .set_parent(Arc::clone(&root_surface)).build()?;
        *content.overlay_layer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&overlay));
        let a11y_overlay = builder.set_name("Accessibility Overlays")
            .set_parent(Arc::clone(&root_surface)).build()?;
        *content.a11y_overlay_layer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&a11y_overlay));
        pending.set_layer(&root_surface, 0)?.set_layer_stack(&root_surface, display.id())?
            .show(&root_surface)?.set_layer(&overlay, i32::MAX)?.show(&overlay)?
            .set_layer(&a11y_overlay, i32::MAX - 1)?.show(&a11y_overlay)?;
        pending.apply();
        drop(lease);
        content.on_display_changed_to_self()?;
        content.update_display_area_organizers()?;
        Ok(content)
    }

    /// After the real area hierarchy has been notified and queried for
    /// organizers, run the resource-gated camera compat branch and allocate
    /// the original per-display rotation-reversion controller. The current
    /// CVD resource disables camera compat; enabled overlays remain an
    /// explicit unimplemented branch, never a successful null policy.
    pub(in crate::window_manager) fn construct_through_rotation_reversion(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_configure_surfaces(service, root, atm, display)?;
        if service.camera_compat_treatment_enabled_for_display()? {
            return Err(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayRotationCompatPolicy enabled branch is unfinished").into());
        }
        *content.display_rotation_reversion_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(DisplayRotationReversionController::new(&content)));
        Ok(content)
    }

    /// InputMonitor's distinct Transaction, animation Handler, Runnable and
    /// consumer identities are created at the next constructor statement.
    pub(in crate::window_manager) fn construct_through_input_monitor(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_rotation_reversion(
            service, root, atm, display)?;
        let monitor = InputMonitor::new(service, &content)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        *content.input_monitor.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(monitor);
        Ok(content)
    }

    /// InsetsPolicy allocates its dummy control target/bar state and reads
    /// config_hideNavBarForKeyboard through DisplayPolicy's selected Context.
    pub(in crate::window_manager) fn construct_through_insets_policy(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_input_monitor(service, root, atm, display)?;
        let policy = InsetsPolicy::new(&content)?;
        *content.insets_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(policy);
        Ok(content)
    }

    /// The default minimum task size is obtained from a fresh ContextImpl
    /// configuration context on ATMS.mContext, not from WMS base Resources.
    /// Preserve Resources.getValue's raw type/data and the Java DIP check.
    pub(in crate::window_manager) fn construct_through_minimal_task_size(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_insets_policy(service, root, atm, display)?;
        let size = content.get_minimal_task_size_dp()?;
        *content.min_size_of_resizeable_task_dp.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(size);
        Ok(content)
    }

    fn get_minimal_task_size_dp(&self) -> Result<i32, AnyError> {
        const TYPE_DIMENSION: u8 = 5;
        const COMPLEX_UNIT_MASK: u32 = 0x0f;
        const COMPLEX_UNIT_DIP: u32 = 1;
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "DisplayContent ATMS is not assigned"))?
            .upgrade().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "ATMS was released during getMinimalTaskSizeDp"))?;
        let configuration = self.configuration_for_minimal_task_size()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let context = atm.context().create_configuration_context(&configuration)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let resources = context.context_resources()?;
        let id = crate::window_manager::wms_instance::resources::DEFAULT_MINIMAL_SIZE_RESIZABLE_TASK;
        let (value_type, data) = resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .raw_value(id, true)?;
        if value_type != TYPE_DIMENSION || (data & COMPLEX_UNIT_MASK) != COMPLEX_UNIT_DIP {
            return Err(io::Error::new(io::ErrorKind::InvalidData,
                format!("IllegalArgumentException: Resource ID #0x{id:x} is not in valid type or unit"))
                .into());
        }
        Ok(native_framework::native_system_resources_client::complex_to_float(data) as i32)
    }

    /// ConfigurationContainer.setWindowingMode(FULLSCREEN) is the first statement after
    /// mMinSizeOfResizeableTaskDp. It synchronously visits this display's existing
    /// DisplayArea hierarchy before DisplayContent.onConfigurationChanged invokes Policy.
    /// The latter reached callback remains an explicit constructor failure for now.
    pub(in crate::window_manager) fn construct_through_initial_windowing_mode(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        const WINDOWING_MODE_FULLSCREEN: i32 = 1;
        let content = Self::construct_through_minimal_task_size(service, root, atm, display)?;
        use crate::window_manager::root_window_container::configuration_container::{prepare_requests_temporary,update_requested_override_from_fields};
        prepare_requests_temporary(content.as_ref())?;
        let temporary=ConfigurationContainerMemberFields::new(content.as_ref(),ConfigurationContainerMember::RequestsTemporary);
        temporary.with_configuration_fields(&mut|fields|fields.window.windowing_mode=WINDOWING_MODE_FULLSCREEN)?;
        update_requested_override_from_fields(content.as_ref(),&temporary,&mut||Ok(true))?;
        content.on_configuration_changed_for_tree(&ConfigurationReference::empty())?;
        // No WindowState or IME target has been attached to this just-created display,
        // so computeImeParent returns null after its actual target/null checks. The later
        // target-bearing branch remains unavailable until the WindowState owner is built.
        Ok(content)
    }

    /// The next constructor statement invokes the one WMS DisplayWindowSettings provider.
    /// The following local IMS touch-mode call remains separate from this settings action.
    pub(in crate::window_manager) fn construct_through_display_window_settings(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_initial_windowing_mode(
            service, root, atm, display)?;
        service.display_window_settings_for_display_content()?
            .apply_settings_to_display_locked(&content)?;
        Ok(content)
    }

    /// Final constructor statement: the same WMS InputManagerService Arc receives this
    /// display's initial touch mode after all DisplayWindowSettings side effects.
    pub(in crate::window_manager) fn construct_for_root_attachment(
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
        display: &Display,
    ) -> Result<Arc<Self>, AnyError> {
        let content = Self::construct_through_display_window_settings(
            service, root, atm, display)?;
        content.initialize_touch_mode_after_display_settings(service)?;
        Ok(content)
    }

    /// Must follow DisplayWindowSettings.applySettingsToDisplayLocked in the constructor.
    /// Assign mInTouchMode from the WMS Context before invoking the same in-process IMS Arc;
    /// the original constructor ignores InputManagerService's bool result.
    #[allow(dead_code)] // Called by the final DisplayContent constructor suffix.
    pub(in crate::window_manager) fn initialize_touch_mode_after_display_settings(
        &self, service: &Arc<WindowManagerService>,
    ) -> Result<(), AnyError> {
        let context = service.context_for_display_content()?;
        let in_touch_mode = context.context_boolean_classified(
            crate::window_manager::wms_instance::resources::CONFIG_DEFAULTINTOUCHMODE)?;
        self.in_touch_mode.store(in_touch_mode, Ordering::Relaxed);
        let identity = crate::window_manager::initialize_class()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let input = service.input_manager_for_display_content()?;
        let display_id = self.display_for_policy()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?.id();
        let _ = input.set_in_touch_mode(in_touch_mode, identity.pid, identity.uid,
            true, display_id);
        Ok(())
    }

    /// DisplayPolicy's one AppTransitionListener is appended to both legacy registries in Java
    /// order. Neither registration invokes it synchronously; each retains the same Arc object.
    #[allow(dead_code)] // Called at DisplayPolicy's constructor registration slot.
    pub(in crate::window_manager) fn register_display_policy_transition_listener(
        &self,
        listener: Arc<DisplayPolicyAppTransitionListener>,
    ) -> Result<(), String> {
        let transition = self.app_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mAppTransition is not assigned")?;
        transition.register_display_policy_listener_locked(Arc::clone(&listener));
        let controller = self.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent TransitionController is not assigned")?
            .transition_controller();
        let same_listener: Arc<dyn ActivityTaskAppTransitionListener> = listener;
        controller.register_legacy_listener(same_listener);
        Ok(())
    }

    /// PhoneWindowManager.init's later WindowManagerInternal LocalService call: append the
    /// same Policy listener to default AppTransition, then ATMS TransitionController. The
    /// outer WMS global monitor is held by the LocalService; neither append dispatches events.
    pub(in crate::window_manager) fn register_phone_policy_transition_listener(
        &self, listener: Arc<PolicyAppTransitionListener>,
    ) -> Result<(), String> {
        let transition = self.app_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mAppTransition is null at Policy init")?;
        transition.register_phone_policy_listener_locked(Arc::clone(&listener));
        let controller = self.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent TransitionController is null at Policy init")?
            .transition_controller();
        let same_listener: Arc<dyn ActivityTaskAppTransitionListener> = listener;
        controller.register_legacy_listener(same_listener);
        Ok(())
    }

    /// DisplayPolicy.release removes only its own listener from the ATMS legacy registry.
    /// AppTransition's separate listener list is not changed by the original release method.
    pub(in crate::window_manager) fn unregister_display_policy_transition_listener(
        &self,
        listener: &Arc<DisplayPolicyAppTransitionListener>,
    ) -> Result<(), String> {
        let controller = self.base.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent TransitionController is not assigned")?
            .transition_controller();
        let same_listener: Arc<dyn ActivityTaskAppTransitionListener> = listener.clone();
        controller.unregister_legacy_listener(&same_listener);
        Ok(())
    }

    /// Appends Policy's one SystemGestures object after TaskTap, mouse tracker and RecentTasks.
    /// The dispatcher and its InputChannel are the same per-display objects created earlier.
    #[allow(dead_code)] // Called at DisplayPolicy's constructor gesture-registration slot.
    pub(in crate::window_manager) fn register_policy_pointer_listener(
        &self,
        listener: Arc<dyn PointerEventListener>,
    ) -> Result<(), CallbackFailure> {
        let dispatcher = self.pointer_event_dispatcher.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        dispatcher.register_input_event_listener(listener)
    }

    fn calculate_display_cutout_for_rotation(&self, rotation: i32)
        -> Result<DefaultCutout, AnyError> {
        let base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cutout = base.initial_cutout.clone();
        let (width, height) = (base.initial_width, base.initial_height);
        drop(base);
        Ok(self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("DisplayContent fields assigned")
            .display_cutout_cache.cutout(cutout.as_ref().map(|value| &value.0), width, height, rotation))
    }

    fn calculate_rounded_corners_for_rotation(&self, rotation: i32) -> Geometry {
        let base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let input = base.initial_rounded_corners.clone();
        let width = base.initial_width;
        let height = base.initial_height;
        drop(base);
        self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("DisplayContent fields assigned")
            .rounded_corner_cache.rounded_corners(input.as_ref(), rotation, width, height)
    }

    /// Original updatePrivacyIndicatorBounds replaces the immutable wrapper
    /// before equality testing; changed bounds update the actual display frames.
    pub(in crate::window_manager) fn update_privacy_indicator_bounds(&self,
        bounds: native_framework::native_privacy_indicator_bounds::StaticBounds)
        -> Result<(), CallbackFailure> {
        let changed = {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().expect("DisplayContent fields assigned");
            let old = fields.current_privacy_indicator_bounds.clone();
            fields.current_privacy_indicator_bounds = old.update_static_bounds(bounds);
            old != fields.current_privacy_indicator_bounds
        };
        if !changed { return Ok(()); }
        let info = self.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        let cutout = self.calculate_display_cutout_for_rotation(info.rotation)
            .map_err(CallbackFailure::from_boxed)?;
        let corners = self.calculate_rounded_corners_for_rotation(info.rotation);
        let privacy = self.calculate_privacy_indicator_bounds_for_rotation(info.rotation);
        let shape = self.calculate_display_shape_for_rotation(info.rotation);
        let frames = self.display_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let updated = frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .update_for_display(info.rotation, info.logical_width, info.logical_height,
                cutout, corners, privacy, shape)?;
        if updated { self.insets_state_controller_for_policy()
            .map_err(crate::window_manager::display_area::ordering_failure)?.on_display_frames_updated(true)?; }
        Ok(())
    }

    fn calculate_privacy_indicator_bounds_for_rotation(&self, rotation: i32)
        -> Arc<PrivacyIndicatorBounds> {
        let mut fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_mut().expect("DisplayContent fields assigned");
        let input = Arc::clone(&fields.current_privacy_indicator_bounds);
        fields.privacy_indicator_bounds_cache.privacy(input, rotation)
    }

    fn calculate_display_shape_for_rotation(&self, rotation: i32) -> Geometry {
        let input = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .initial_shape.clone();
        self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("DisplayContent fields assigned")
            .display_shape_cache.shape(input.as_ref(), rotation)
    }

    /// DecorInsets.Info.update's independent DisplayFrames allocation. It evaluates the same
    /// four rotation-cache inputs in DisplayContent.updateDisplayFrames source order; it does
    /// not reuse mDisplayFrames or manufacture a second display/InsetsState owner.
    #[allow(dead_code)] // Ready-display DecorInsets is connected with computeScreenConfiguration.
    pub(in crate::window_manager) fn temporary_decor_display_frames(&self, rotation: i32, width: i32,
        height: i32) -> Result<DisplayFrames, PlacementError> {
        let mut frames = DisplayFrames::temporary();
        let cutout = self.calculate_display_cutout_for_rotation(rotation)
            .map_err(PlacementError::from)?;
        let corners = self.calculate_rounded_corners_for_rotation(rotation);
        let privacy = self.calculate_privacy_indicator_bounds_for_rotation(rotation);
        let shape = self.calculate_display_shape_for_rotation(rotation);
        frames.update_for_display(rotation, width, height, cutout, corners, privacy, shape)?;
        Ok(frames)
    }

    fn update_orientation_for_initial_ready(&self) -> Result<bool, String> {
        if !self.is_default_display.load(Ordering::Relaxed) {
            return Err("DisplayContent secondary-display orientation traversal is unfinished".into());
        }
        let no_windows = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent field prefix is not assigned")?
            .token_map.is_empty();
        let only_empty_home = self.default_task_display_area()?
            .has_only_initial_empty_home_orientation()?;
        if !no_windows || !only_empty_home {
            return Err("DisplayContent nonempty WindowToken/Activity orientation traversal is unfinished".into());
        }
        // The reached hierarchy has no orientation-requesting ActivityRecord/WindowState.
        // RootDisplayArea resolves UNSET to UNSPECIFIED, equal to DisplayRotation's initial
        // mLastOrientation; Java returns before listener or rotation-choice work.
        self.display_rotation_for_configuration()?.update_initial_empty_orientation()
    }

    pub(in crate::window_manager) fn compute_screen_configuration_for_initial_ready(&self,
        config: &mut Configuration) -> Result<(), PlacementError> {
        // computeScreenConfiguration first enters updateDisplayAndOrientation. Retain the
        // original mutation order and its partial state if a later owner call fails.
        let rotation = self.display_rotation_for_configuration()?.rotation_for_configuration();
        let base = self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let rotated = rotation == 1 || rotation == 3;
        let width = if rotated { base.base_height } else { base.base_width };
        let height = if rotated { base.base_width } else { base.base_height };
        let (density, xdpi, ydpi) = (base.base_density, base.base_physical_xdpi,
            base.base_physical_ydpi);
        drop(base);
        let cutout = self.calculate_display_cutout_for_rotation(rotation)
            .map_err(PlacementError::from)?;
        let corners = self.calculate_rounded_corners_for_rotation(rotation);
        let shape = self.calculate_display_shape_for_rotation(rotation);
        let policy = self.display_policy_for_insets()?;
        let first_decor = policy
            .decor_insets_info(rotation, width, height)?;
        {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or("DisplayContent fields are not assigned")?;
            let info = &mut fields.display_info;
            info.rotation = rotation;
            info.logical_width = width;
            info.logical_height = height;
            info.logical_density_dpi = density;
            info.physical_xdpi = xdpi;
            info.physical_ydpi = ydpi;
            info.app_width = first_decor.non_decor_frame().width();
            info.app_height = first_decor.non_decor_frame().height();
            if self.is_default_display.load(Ordering::Relaxed) {
                fields.real_display_metrics = info.logical_metrics_with_default_compatibility();
            }
            info.cutout = (!cutout.is_empty()).then_some(Cutout(cutout));
            info.rounded_corners = Some(corners);
            info.shape = Some(shape);
            fields.display_metrics = info.app_metrics_with_default_compatibility(None);
            if self.display_scaling_disabled.load(Ordering::Relaxed) {
                info.flags |= 1 << 30; // Display.FLAG_SCALING_DISABLED
            } else {
                info.flags &= !(1 << 30);
            }
        }
        self.compute_size_ranges_for_initial_ready(rotated, width, height, config, &policy)?;
        let info = self.display_info_for_policy()?;
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent Root is not assigned")?
            .upgrade().ok_or("DisplayContent Root was released")?;
        let service = root.window_manager_service()
            .ok_or("DisplayContent WMS was released")?;
        let internal = service.display_manager_internal()
            .ok_or("DisplayManagerInternal is not registered")?;
        internal.set_display_info_override_from_window_manager(
            self.display_id_for_root(), Some(&info)).map_err(|error| error.to_string())?;
        if self.is_default_display.load(Ordering::Relaxed) {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or("DisplayContent fields are not assigned")?;
            let scale = compute_compatible_scaling(
                &fields.display_metrics, &mut fields.compat_display_metrics);
            *self.compatible_screen_scale.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = scale;
        }
        self.on_display_info_changed_initial_ready(&info)?;
        let bounds = Rect { left: 0, top: 0, right: info.logical_width,
            bottom: info.logical_height };
        self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or("DisplayContent fields are not assigned")?
            .tmp_rect = bounds;
        config.window.bounds = bounds;
        config.window.max_bounds = bounds;
        let mode = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent RootDisplayArea is not assigned")?
            .configuration().window.windowing_mode;
        config.window.windowing_mode = mode;
        config.window.display_windowing_mode = mode;
        self.compute_screen_app_configuration_for_initial_ready(config, &info)?;
        config.screen_layout = (config.screen_layout & !0x300) |
            if (info.flags & (1 << 4)) != 0 { 0x200 } else { 0x100 };
        config.density_dpi = info.logical_density_dpi;
        let hdr = info.is_hdr() && service.has_hdr_support_for_configuration()?;
        let wide = info.is_wide_color_gamut() &&
            service.has_wide_color_gamut_support_for_configuration()?;
        config.color_mode = (if hdr { 0x8 } else { 0x4 }) |
            if wide { 0x2 } else { 0x1 };
        self.compute_input_configuration_for_initial_ready(config, &service)
    }

    fn compute_input_configuration_for_initial_ready(&self, config: &mut Configuration,
        service: &WindowManagerService) -> Result<(), PlacementError> {
        const SOURCE_TOUCHSCREEN: i32 = 0x0000_1002;
        const SOURCE_TRACKBALL: i32 = 0x0001_0004;
        const SOURCE_DPAD: i32 = 0x0000_0201;
        const PRESENCE_INTERNAL: i32 = 1;
        const PRESENCE_EXTERNAL: i32 = 2;
        config.touchscreen = 1; // TOUCHSCREEN_NOTOUCH
        config.keyboard = 1; // KEYBOARD_NOKEYS
        config.navigation = 1; // NAVIGATION_NONAV
        let mut keyboard_presence = 0;
        let mut navigation_presence = 0;
        let input = service.input_manager_for_display_content()
            .map_err(|error| PlacementError::Callback(CallbackFailure::new(error)))?;
        let devices = input.get_input_devices();
        for device in devices.iter() {
            if device.is_virtual() { continue; }
            if !input.can_dispatch_to_display(device.id(), self.display_id_for_root()) {
                continue;
            }
            let sources = device.sources();
            let presence = if device.is_external() { PRESENCE_EXTERNAL }
                else { PRESENCE_INTERNAL };
            if service.is_touch_device_for_configuration() &&
                (sources & SOURCE_TOUCHSCREEN) == SOURCE_TOUCHSCREEN {
                config.touchscreen = 3; // TOUCHSCREEN_FINGER
            }
            if (sources & SOURCE_TRACKBALL) == SOURCE_TRACKBALL {
                config.navigation = 3; // NAVIGATION_TRACKBALL
                navigation_presence |= presence;
            } else if (sources & SOURCE_DPAD) == SOURCE_DPAD && config.navigation == 1 {
                config.navigation = 2; // NAVIGATION_DPAD
                navigation_presence |= presence;
            }
            if device.keyboard_type() == 2 { // KEYBOARD_TYPE_ALPHABETIC
                config.keyboard = 2; // KEYBOARD_QWERTY
                keyboard_presence |= presence;
            }
        }
        if config.navigation == 1 && service.has_permanent_dpad_for_configuration()? {
            config.navigation = 2;
            navigation_presence |= PRESENCE_INTERNAL;
        }
        if service.set_hard_keyboard_available_for_configuration(config.keyboard != 1) {
            service.post_hard_keyboard_status_change()?;
        }
        self.display_policy_for_insets()?
            .update_configuration_and_screen_size_dependent_behaviors()
            .map_err(PlacementError::from)?;
        config.keyboard_hidden = 1; // KEYBOARDHIDDEN_NO
        config.hard_keyboard_hidden = 1; // HARDKEYBOARDHIDDEN_NO
        config.navigation_hidden = 1; // NAVIGATIONHIDDEN_NO
        service.policy_for_display_content().map_err(|error| PlacementError::Callback(CallbackFailure::new(error)))?
            .adjust_configuration_lw(config, keyboard_presence, navigation_presence).map_err(PlacementError::from)
    }

    fn compute_screen_app_configuration_for_initial_ready(&self,
        config: &mut Configuration, info: &DisplayInfo) -> Result<(), PlacementError> {
        let decor = self.display_policy_for_insets()?.decor_insets_info(
            info.rotation, info.logical_width, info.logical_height)?;
        config.window.app_bounds = Some(decor.non_decor_frame());
        config.window.rotation = info.rotation;
        config.orientation = if info.logical_width <= info.logical_height { 1 } else { 2 };
        let density = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or("DisplayContent fields are not assigned")?
            .display_metrics.density;
        config.screen_width_dp =
            (decor.config_frame().width() as f32 / density + 0.5_f32) as i32;
        config.screen_height_dp =
            (decor.config_frame().height() as f32 / density + 0.5_f32) as i32;
        let scale = *self.compatible_screen_scale.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        config.compat_screen_width_dp = (config.screen_width_dp as f32 / scale) as i32;
        config.compat_screen_height_dp = (config.screen_height_dp as f32 / scale) as i32;
        config.screen_layout = WindowContainerState::compute_screen_layout(
            Configuration::reset_screen_layout(config.screen_layout),
            config.screen_width_dp, config.screen_height_dp);
        config.compat_smallest_screen_width_dp =
            self.compute_compat_smallest_width_for_initial_ready(info)?;
        config.window.display_rotation = info.rotation;
        Ok(())
    }

    fn compute_compat_smallest_width_for_initial_ready(&self, info: &DisplayInfo)
        -> Result<i32, PlacementError> {
        {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().ok_or("DisplayContent fields are not assigned")?;
            fields.tmp_display_metrics = fields.display_metrics.clone();
        }
        let rotated = info.rotation == 1 || info.rotation == 3;
        let (unrotated_width, unrotated_height) = if rotated {
            (info.logical_height, info.logical_width)
        } else {
            (info.logical_width, info.logical_height)
        };
        let policy = self.display_policy_for_insets()?;
        let mut smallest = 0;
        for (rotation, width, height) in [
            (0, unrotated_width, unrotated_height),
            (1, unrotated_height, unrotated_width),
            (2, unrotated_width, unrotated_height),
            (3, unrotated_height, unrotated_width),
        ] {
            let frame = policy.decor_insets_info(rotation, width, height)?.non_decor_frame();
            let input = {
                let mut fields = self.fields_through_session.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields = fields.as_mut().ok_or("DisplayContent fields are not assigned")?;
                fields.tmp_display_metrics.noncompat.0 = frame.width();
                fields.tmp_display_metrics.noncompat.1 = frame.height();
                fields.tmp_display_metrics.clone()
            };
            let mut scratch = input.clone();
            let scale = compute_compatible_scaling(&input, &mut scratch);
            let size = (input.noncompat.0 as f32 / scale / input.density + 0.5_f32) as i32;
            if smallest == 0 || size < smallest { smallest = size; }
        }
        Ok(smallest)
    }

    fn on_display_info_changed_initial_ready(&self, info: &DisplayInfo)
        -> Result<(), PlacementError> {
        // updateDisplayFrames(false) must operate on the exact field object allocated in the
        // constructor and its InsetsStateController.mState, not on a DecorInsets temporary.
        let frames = self.display_frames.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("DisplayContent mDisplayFrames is not assigned")?;
        let cutout = self.calculate_display_cutout_for_rotation(info.rotation)
            .map_err(PlacementError::from)?;
        let corners = self.calculate_rounded_corners_for_rotation(info.rotation);
        let privacy = self.calculate_privacy_indicator_bounds_for_rotation(info.rotation);
        let shape = self.calculate_display_shape_for_rotation(info.rotation);
        let frames_changed = frames.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .update_for_display(info.rotation, info.logical_width, info.logical_height,
                cutout, corners, privacy, shape)?;
        if frames_changed {
            let controller = self.insets_state_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("InsetsStateController is not assigned")?;
            controller.on_display_frames_updated(false)?;
        }
        let size = self.get_minimal_task_size_dp().map_err(PlacementError::from)?;
        *self.min_size_of_resizeable_task_dp.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(size);
        let monitor = self.input_monitor.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("InputMonitor is not assigned")?;
        monitor.layout_input_consumers(info.logical_width, info.logical_height)?;
        self.display_policy_for_insets()?.on_display_info_changed(info)
            .map_err(PlacementError::from)
    }

    fn compute_size_ranges_for_initial_ready(&self, rotated: bool, width: i32, height: i32,
        config: &mut Configuration, policy: &DisplayPolicy) -> Result<(), PlacementError> {
        let (unrotated_width, unrotated_height) = if rotated {
            (height, width)
        } else {
            (width, height)
        };
        {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let info = &mut fields.as_mut().ok_or("DisplayContent fields are not assigned")?
                .display_info;
            info.smallest_nominal_app_width = 1 << 30;
            info.smallest_nominal_app_height = 1 << 30;
            info.largest_nominal_app_width = 0;
            info.largest_nominal_app_height = 0;
        }
        for (rotation, width, height) in [
            (0, unrotated_width, unrotated_height),
            (1, unrotated_height, unrotated_width),
            (2, unrotated_width, unrotated_height),
            (3, unrotated_height, unrotated_width),
        ] {
            let frame = policy.decor_insets_info(rotation, width, height)?.config_frame();
            let (frame_width, frame_height) = (frame.width(), frame.height());
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let info = &mut fields.as_mut().ok_or("DisplayContent fields are not assigned")?
                .display_info;
            info.smallest_nominal_app_width = info.smallest_nominal_app_width.min(frame_width);
            info.smallest_nominal_app_height = info.smallest_nominal_app_height.min(frame_height);
            info.largest_nominal_app_width = info.largest_nominal_app_width.max(frame_width);
            info.largest_nominal_app_height = info.largest_nominal_app_height.max(frame_height);
        }
        let fields = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or("DisplayContent fields are not assigned")?;
        config.smallest_screen_width_dp = (
            fields.display_info.smallest_nominal_app_width as f32 /
            fields.display_metrics.density + 0.5_f32) as i32;
        Ok(())
    }

    fn initialize_display_base_info(
        self: &Arc<Self>, service: &WindowManagerService, id: i32,
    ) -> Result<(), AnyError> {
        if let Some(display_manager_internal) = service.display_manager_internal() {
            if let Some(new_info) = display_manager_internal.display_info(id)? {
                // mDisplayInfo.copyFrom mutates the same field object; no new
                // DisplayContent or DMS authority is allocated here.
                self.fields_through_session.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().expect("DisplayContent fields assigned")
                    .display_info = new_info;
            }
            let helper = DisplayWindowPolicyControllerHelper::new(
                self, &display_manager_internal, id)?;
            *self.display_window_policy_controller_helper.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(helper);
        }
        let info = self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayContent fields assigned").display_info.clone();
        {
            let mut base = self.base_display_info.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // updateBaseDisplayMetrics' forced-size, max-UI-width and ready
            // branches are false on this still-unpublished new DisplayContent.
            assert!(!base.size_forced && !base.density_forced
                && base.max_ui_width == 0 && !base.display_ready);
            base.base_width = info.logical_width;
            base.base_height = info.logical_height;
            base.base_density = info.logical_density_dpi;
            base.base_physical_xdpi = info.physical_xdpi;
            base.base_physical_ydpi = info.physical_ydpi;
            base.initial_width = info.logical_width;
            base.initial_height = info.logical_height;
            base.initial_density = info.logical_density_dpi;
            base.initial_physical_xdpi = info.physical_xdpi;
            base.initial_physical_ydpi = info.physical_ydpi;
            base.initial_cutout = info.cutout.clone();
            base.initial_rounded_corners = info.rounded_corners.clone();
        }
        // The old no-arg field object is replaced at this exact Java assignment.
        self.fields_through_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("DisplayContent fields assigned")
            .current_privacy_indicator_bounds =
            Arc::new(PrivacyIndicatorBounds::with_rotation(info.rotation));
        self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .initial_shape = info.shape.clone();
        let max_mode = maximum_resolution_display_mode(Some(&info.supported_modes));
        let physical_display_size = Point::new(
            max_mode.as_ref().map_or(info.logical_width, |mode| mode.width()),
            max_mode.as_ref().map_or(info.logical_height, |mode| mode.height()),
        );
        self.base_display_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .physical_display_size = Some(physical_display_size);
        Ok(())
    }
}

impl DisplayContentPostSessionFields {
    fn new(content: &Arc<DisplayContent>) -> Self {
        let weak = Arc::downgrade(content);
        let callback = |kind| {
            Arc::new(DisplayCallbackIdentity {
                owner: weak.clone(),
                kind,
            })
        };
        let fixed_rotation_transition_listener = Arc::new(FixedRotationTransitionListener {
            owner: weak.clone(),
            animating_recents: None,
            recents_will_be_top: false,
        });
        let win_added_since_null_focus = Vec::new();
        let win_removed_since_null_focus = Vec::new();
        let shell_roots = BTreeMap::new();
        let remote_insets_death = Arc::new(native_framework::native_binder_death::BinderDeathRecipient::new_fallible({
            let display = weak.clone();
            move |_| {
                let display = display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                display.service_for_window()?.global_lock_for_animator()?.with_lock(|| {
                    // Original lambda clears the current field, with no
                    // generation check/unlink, using the same recipient.
                    let retired = display.remote_insets_control_target.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    drop(retired);
                    Ok(())
                })
            }
        }));
        let display_access_uids = Vec::new();
        let all_sleep_tokens = Vec::new();
        let active_size_compat_activities = Vec::new();
        let tmp_display_size = Point::default();
        let temp_config = Configuration::default();
        let update_windows_for_animator = callback(DisplayCallbackKind::UpdateWindowsForAnimator);
        let schedule_toast_timeout = callback(DisplayCallbackKind::ScheduleToastTimeout);
        let find_focused_window = callback(DisplayCallbackKind::FindFocusedWindow);
        let perform_layout = callback(DisplayCallbackKind::PerformLayout);
        let perform_layout_attached = callback(DisplayCallbackKind::PerformLayoutAttached);
        let compute_ime_target = callback(DisplayCallbackKind::ComputeImeTarget);
        let apply_post_layout_policy = callback(DisplayCallbackKind::ApplyPostLayoutPolicy);
        let apply_surface_changes = callback(DisplayCallbackKind::ApplySurfaceChangesTransaction);
        Self {
            fixed_rotation_transition_listener,
            win_added_since_null_focus,
            win_removed_since_null_focus,
            shell_roots,
            remote_insets_death,
            display_access_uids,
            all_sleep_tokens,
            active_size_compat_activities,
            tmp_display_size,
            temp_config,
            update_windows_for_animator,
            schedule_toast_timeout,
            find_focused_window,
            perform_layout,
            perform_layout_attached,
            compute_ime_target,
            apply_post_layout_policy,
            apply_surface_changes,
        }
    }
}

impl DisplayContentFieldPrefix {
    fn new(content: &Arc<DisplayContent>) -> Self {
        // DisplayContent.java field initializers, in declaration order. Fields
        // whose Java default is zero/null do not execute an initializer here.
        let opening_apps = Vec::new();
        let closing_apps = Vec::new();
        let changing_containers = Vec::new();
        let closing_changing_containers = Vec::new();
        let no_animation_notify_on_transition_finished = Vec::new();
        let token_map = BTreeMap::new();
        let display_cutout_cache =
            RotationCacheState::new(content, RotationCalculation::DisplayCutout);
        let rounded_corner_cache =
            RotationCacheState::new(content, RotationCalculation::RoundedCorners);
        let current_privacy_indicator_bounds = Arc::new(PrivacyIndicatorBounds::new());
        let privacy_indicator_bounds_cache =
            RotationCacheState::new(content, RotationCalculation::PrivacyIndicatorBounds);
        let display_shape_cache =
            RotationCacheState::new(content, RotationCalculation::DisplayShape);
        let display_info = DisplayInfo::default();
        let display_metrics = DisplayMetrics::default();
        let system_gesture_exclusion_listeners = RemoteCallbackList::new();
        let system_gesture_exclusion = Arc::new(Mutex::new(Region::new()));
        let system_gesture_exclusion_unrestricted = Arc::new(Mutex::new(Region::new()));
        let system_gesture_frame_left = Rect::default();
        let system_gesture_frame_right = Rect::default();
        let restricted_keep_clear_areas = native_framework::native_display_window_listener::rect_set::RectArraySet::new();
        let unrestricted_keep_clear_areas = native_framework::native_display_window_listener::rect_set::RectArraySet::new();
        let real_display_metrics = DisplayMetrics::default();
        let tmp_display_metrics = DisplayMetrics::default();
        let compat_display_metrics = DisplayMetrics::default();
        let touch_exclude_region = Arc::new(Mutex::new(Region::new()));
        let tmp_rect = Rect::default();
        let tmp_rect2 = Rect::default();
        let tmp_region = Arc::new(Mutex::new(Region::new()));
        let tmp_configuration = Configuration::default();
        let tap_excluded_windows = Vec::new();
        let tap_exclude_providing_windows = Vec::new();
        let tmp_update_all_drawn = Vec::new();
        let resize_point_search = TaskForResizePointSearchResult {
            task_for_resize: None,
            x: 0,
            y: 0,
            delta: 0,
            tmp_rect: Rect::default(),
        };
        let apply_surface_changes = ApplySurfaceChangesTransactionState::default();
        let session = SurfaceSession::new();
        Self {
            opening_apps,
            closing_apps,
            changing_containers,
            closing_changing_containers,
            no_animation_notify_on_transition_finished,
            token_map,
            display_cutout_cache,
            rounded_corner_cache,
            current_privacy_indicator_bounds,
            privacy_indicator_bounds_cache,
            display_shape_cache,
            display_info,
            display_metrics,
            system_gesture_exclusion_listeners,
            system_gesture_exclusion,
            system_gesture_exclusion_was_restricted: false,
            system_gesture_exclusion_unrestricted,
            system_gesture_frame_left,
            system_gesture_frame_right,
            restricted_keep_clear_areas,
            unrestricted_keep_clear_areas,
            real_display_metrics,
            tmp_display_metrics,
            compat_display_metrics,
            touch_exclude_region,
            tmp_rect,
            tmp_rect2,
            tmp_region,
            tmp_configuration,
            tap_excluded_windows,
            tap_exclude_providing_windows,
            tmp_update_all_drawn,
            tmp_hold_screen_window: None,
            hold_screen_window: None,
            obscuring_window: None,
            last_wake_lock_holding_window: None,
            last_wake_lock_obscuring_window: None,
            resize_point_search,
            apply_surface_changes,
            async_rotation_controller: None,
            session,
        }
    }
}

impl DisplayContent {
    /// Original two list.toString calls occur under the caller's same Global.
    /// Only actual WindowState references are retained while their string caches
    /// are read; no Rust list storage loan spans a child or writer call.
    pub(in crate::window_manager) fn dump_null_focus_history(&self,
        writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>)
        ->Result<(),CallbackFailure>{
        let id=self.display_id_for_root();
        for added in [true,false] {
            let windows={
                let fields=self.fields_after_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields=fields.as_ref().expect("original DisplayContent post-session fields");
                if added{fields.win_added_since_null_focus.clone()}else{fields.win_removed_since_null_focus.clone()}
            };
            if windows.is_empty(){continue;}
            let mut text:Vec<u16>=format!("  Windows {} in display #{id} since null focus: [",
                if added{"added"}else{"removed"}).to_utf16_vec();
            for (index,window) in windows.iter().enumerate(){
                if index!=0{text.extend(", ".encode_utf16());}
                text.extend(window.diagnostic_string());
            }
            text.push(u16::from(b']'));
            crate::window_manager::wms_instance::anr_diagnostics::line(writer,&text)?;
        }
        Ok(())
    }
}


impl crate::window_manager::root_window_container::configuration_container::ConfigurationContainerFieldAccess for DisplayContent {
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut crate::window_manager::root_window_container::ConfigurationContainerState))->Result<(),CallbackFailure>{
        let visited={let mut storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(area)=storage.as_mut(){visit(area.orientation_container().configuration_container_fields());true}else{false}};
        if visited{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}


impl DisplayContent {
    // Original getKeepClearAreas(outRestricted,outUnrestricted), shared with its
    // existing update producer. This returns the SAME pre-traversal WMS lease
    // so update does not re-query a receiver after virtual Window calls.
    fn collect_keep_clear_areas_for_anr(&self,restricted:&native_framework::native_display_window_listener::rect_set::RectArraySet,
        unrestricted:&native_framework::native_display_window_listener::rect_set::RectArraySet)->Result<Arc<WindowManagerService>,CallbackFailure>{
        let mut matrix = native_framework::native_graphics_matrix_client::Matrix::new();
        let mut values = [0.0; 9];
        let service = self.service_for_window()?;
        let recents = service.recents_animation_controller_for_keep_clear();
        self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            if let Some(recents) = recents.as_ref() {
                if recents.should_apply_input_consumer(window.token.as_activity_record().map(Arc::as_ref))? { return Ok(false); }
            }
            if window.is_visible() && window.windowing_mode_for_policy()? != 2 {
                let (first, second) = window.get_keep_clear_areas(&mut matrix, &mut values)?;
                for rectangle in first { restricted.try_add(Some(rectangle))?; }
                for rectangle in second { unrestricted.try_add(Some(rectangle))?; }
                if window.is_im_window() {
                    let mut region = Region::obtain();
                    window.effective_touchable_region(&mut region)?;
                    let mut iterator = native_framework::RegionIterator::new(&region);
                    // Original RegionUtils.forEachRect reuses the SAME mutable
                    // Rect across accept calls, including ArraySet's cached hashes.
                    let rectangle = Arc::new(Mutex::new(Rect::default()));
                    loop {
                        let present = {
                            let mut value = rectangle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            iterator.next(Some(&mut value))?
                        };
                        if !present { break; }
                        unrestricted.try_add(Some(rectangle.clone()))?;
                    }
                }
            }
            Ok(window.window_type() == 1 && window.windowing_mode_for_policy()? == 1)
        })?;
        Ok(service)
    }
    fn keep_clear_areas_for_anr(&self)->Result<Arc<native_framework::native_display_window_listener::rect_set::RectArraySet>,CallbackFailure>{
        let areas=native_framework::native_display_window_listener::rect_set::RectArraySet::new();
        self.collect_keep_clear_areas_for_anr(&areas,&areas)?;Ok(areas)
    }
}

impl ImeContainer {
    pub(in crate::window_manager) fn is_organized_for_anr(&self)->Result<bool,CallbackFailure>{
        let value={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);storage.as_ref().map(|base|base.is_organized())};
        value.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn dump_area_for_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16],_dump_all:bool)->Result<(),CallbackFailure>{
        crate::window_manager::display_area::dump_ime_display_area_anr(self,&self.base,writer,prefix)
    }
    pub(in crate::window_manager) fn dump_child_areas_for_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        let count={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            storage.as_ref().map(|base|base.children().len())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::window_manager::display_area::dump_child_display_areas_anr(writer,prefix,dump_all,count,&mut|index|{
            let child={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                storage.as_ref().map(|base|base.children().get(index).cloned())};
            child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
        })
    }
}

struct DisplayTemporaryConfigurationFields<'a>(&'a DisplayContent);
impl native_framework::native_configuration::ConfigurationFieldAccess for DisplayTemporaryConfigurationFields<'_>{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        let visited={let mut storage=self.0.fields_after_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(fields)=storage.as_mut(){visit(&mut fields.temp_config);true}else{false}};
        if visited{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}


impl ConfigurationContainerFieldAccess for ImeContainer{
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut crate::window_manager::root_window_container::ConfigurationContainerState))->Result<(),CallbackFailure>{
        let visited={let mut storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(area)=storage.as_mut(){visit(area.orientation_container().configuration_container_fields());true}else{false}};
        if visited{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}

impl DisplayContent{
    pub(in crate::window_manager) fn original_identity_hash_code_for_anr(&self)->i32{
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    pub(in crate::window_manager) fn name_for_anr(&self)->Result<Vec<u16>,CallbackFailure>{
        let name={let fields=self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.as_ref().map(|fields|fields.display_info.name.clone())};
        let name=name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(format!("Display {} name=\"{}\"",self.display_id_for_root(),name.as_deref().unwrap_or("null")).to_utf16_vec())
    }
    pub(in crate::window_manager) fn dump_ime_targets_for_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print_str,line};
        let id=self.display_id_for_root();
        let layering={self.ime_layering_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        let input={self.ime_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        let control={self.ime_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        if let Some(target)=layering{print_str(writer,"  imeLayeringTarget in display# ")?;print_str(writer,&id.to_string())?;print_str(writer," ")?;line(writer,&target.diagnostic_string())?;}
        if let Some(target)=input{print_str(writer,"  imeInputTarget in display# ")?;print_str(writer,&id.to_string())?;print_str(writer," ")?;line(writer,&target.diagnostic_string())?;}
        if let Some(target)=control{print_str(writer,"  imeControlTarget in display# ")?;print_str(writer,&id.to_string())?;print_str(writer," ")?;
            let window=target.window().ok_or_else(||crate::window_manager::display_area::ordering_failure("Actual non-window IME control target.toString is not paired"))?;line(writer,&window.window.diagnostic_string())?;}
        print_str(writer,"  Minimum task size of display#")?;print_str(writer,&id.to_string())?;print_str(writer," ")?;
        let min={*self.min_size_of_resizeable_task_dp.lock().unwrap_or_else(std::sync::PoisonError::into_inner)};
        print_str(writer,&min.ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_string())
    }
    pub(in crate::window_manager) fn waiting_for_config_for_anr(&self)->bool{self.waiting_for_config.load(Ordering::Relaxed)}
}

impl DisplayContent {
    /// Original per-TDA resize-handle search. Its private invocation scratch
    /// does not escape or become another task/window authority.
    pub(in crate::window_manager) fn find_task_for_resize_point(&self,x:i32,y:i32)
        ->Result<Option<Arc<crate::window_manager::task::Task>>,CallbackFailure>{
        let delta=(30.0*self.display_metrics_for_input()?.density) as i32;
        for area in self.task_display_areas_top_down(){
            let mut found=None;
            let count=area.child_snapshot().len();
            for index in (0..count).rev(){
                let child=area.child_snapshot().get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let stop=crate::window_manager::display_area::visit_tasks_until(child,&mut |task|{
                    let root=task.root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?;
                    let mode=root.windowing_mode_for_launch()?;
                    if !matches!(mode,5|6){return Ok(true);}
                    if task.windowing_mode_for_launch()?==1{return Ok(true);}
                    if task.is_organized_for_input(){return Ok(true);}
                    let mut rect=task.dim_bounds_for_input()?;
                    rect.left=rect.left.wrapping_sub(delta);rect.top=rect.top.wrapping_sub(delta);
                    rect.right=rect.right.wrapping_add(delta);rect.bottom=rect.bottom.wrapping_add(delta);
                    if rect.contains_point(x,y){
                        rect.left=rect.left.wrapping_add(delta);rect.top=rect.top.wrapping_add(delta);
                        rect.right=rect.right.wrapping_sub(delta);rect.bottom=rect.bottom.wrapping_sub(delta);
                        if !rect.contains_point(x,y){found=Some(task.clone());}
                        return Ok(true);
                    }
                    Ok(false)
                })?;
                if stop{break;}
            }
            if found.is_some(){return Ok(found);}
        }
        Ok(None)
    }
}
