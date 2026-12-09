// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original TaskInfo/RunningTaskInfo snapshot, not a second Task authority.
//!
//! WMS fills this value at getTaskInfo's original call site. The same snapshot is
//! delivered to local listeners and retained by the remote notification message.
//! A is the platform's actual retained ActivityInfo projection; the Framework
//! value owner does not acquire a reverse dependency on WMS or Package services.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::TaskDescription;
use binder::SpIBinder;
use crate::native_configuration::ConfigurationReference;
use crate::native_graphics_point_client::Point;
use crate::native_intent::{ComponentName, ParcelledIntent};
use crate::native_rect::Rect;
use crate::native_picture_in_picture_params::PictureInPictureParams;
use crate::native_window_container_token_client::WindowContainerToken;
use std::sync::{Arc, Mutex};

/// A value captured by Task.fillTaskInfo. There is deliberately no Default:
/// missing live producer state cannot become an all-zero "valid" TaskInfo.
pub struct TaskInfo<A> {
    /// Once-issued identity of this original snapshot allocation. Retained API
    /// and local callback aliases share it; it is not a serialized Task field.
    pub object_token: native_handler_runtime::ObjectToken,
    /// RunningTaskInfo.id inherited-container flattening. Task.getTaskInfo's
    /// original new RunningTaskInfo leaves it zero; its Parcelable retains it
    /// separately from taskId. No deprecated field is substituted with taskId.
    pub running_task_id_legacy: i32,
    /// Leaf task user, or the original current user for a non-leaf task.
    pub user_id: i32,
    /// Original Task identifier.
    pub task_id: i32,
    /// The Task contains a non-finishing activity.
    pub is_running: bool,
    /// Copied base Intent with its flags, and extras when requested by getTasks.
    pub base_intent: Arc<ParcelledIntent>,
    /// Bottom non-finishing activity, as collected by TaskInfoHelper.
    pub base_activity: Option<ComponentName>,
    /// Top non-finishing activity, not an independently resolved package component.
    pub top_activity: Option<ComponentName>,
    /// Original alias target component field.
    pub orig_activity: Option<ComponentName>,
    /// Original Task.realActivity component field.
    pub real_activity: Option<ComponentName>,
    /// All non-finishing activities in the original child traversal.
    pub num_activities: i32,
    /// Original elapsed-realtime lastActiveTime.
    pub last_active_time: i64,
    /// This WindowContainer's actual display, or INVALID_DISPLAY when unattached.
    pub display_id: i32,
    /// Original containing TaskDisplayArea feature, or FEATURE_UNDEFINED.
    pub display_area_feature_id: i32,
    /// Original new TaskDescription(old), not the mutable Task description itself.
    pub task_description: Arc<TaskDescription>,
    /// Original nullable immutable LocusId contents.
    pub top_activity_locus_id: Option<Vec<u16>>,
    /// Original policy/TDA minimum-dimension decision.
    pub supports_multi_window: bool,
    /// Top activity Task's actual resize mode.
    pub resize_mode: i32,
    /// Configuration copied at this query, including current activity/window modes.
    pub configuration: ConfigurationReference,
    /// The original RemoteToken's lazily allocated same WindowContainerToken.
    pub token: Arc<WindowContainerToken>,
    /// Original empty() decision followed by the parameter owner's copy constructor.
    /// Non-empty options/APP producers are not paired by the default-Builder path.
    pub picture_in_picture_params: Option<Arc<PictureInPictureParams>>,
    /// Original top activity flag.
    pub should_dock_big_overlays: bool,
    /// Original host task of launch-into-PiP, or INVALID_TASK_ID.
    pub launch_into_pip_host_task_id: i32,
    /// Original previous parent task before PiP, or INVALID_TASK_ID.
    pub last_parent_task_id_before_pip: i32,
    /// Original DisplayCutout safe insets after the top-window layout mode check.
    pub display_cutout_insets: Option<Rect>,
    /// Top activity's Task activity type.
    pub top_activity_type: i32,
    /// Same ActivityRecord.info object, not another PM query or a default ActivityInfo.
    pub top_activity_info: Option<Arc<A>>,
    /// Original visibility/organized-task guarded size-compat decision.
    pub top_activity_in_size_compat: bool,
    /// Original resumed/organized-task guarded education decision.
    pub top_activity_eligible_for_letterbox_education: bool,
    /// Original LetterboxUiController reachability decision.
    pub is_letterbox_double_tap_enabled: bool,
    /// Original consuming read of LetterboxUiController.mDoubleTapEvent.
    pub is_from_letterbox_double_tap: bool,
    /// Original PROPERTY_VALUE_UNSET or vertical reachability position.
    pub top_activity_letterbox_vertical_position: i32,
    /// Original PROPERTY_VALUE_UNSET or horizontal reachability position.
    pub top_activity_letterbox_horizontal_position: i32,
    /// Original PROPERTY_VALUE_UNSET or actual activity bounds width.
    pub top_activity_letterbox_width: i32,
    /// Original PROPERTY_VALUE_UNSET or actual activity bounds height.
    pub top_activity_letterbox_height: i32,
    /// Task policy resizability, independent of the raw top resize mode.
    pub is_resizeable: bool,
    /// This Task's actual minimum width.
    pub min_width: i32,
    /// This Task's actual minimum height.
    pub min_height: i32,
    /// Display's actual minimum task dimension, or the original unattached constant.
    pub default_min_size: i32,
    /// Bounds translated to the original parent's coordinate space.
    pub position_in_parent: Arc<Mutex<Point>>,
    /// Task cookie then Activity cookies, keeping each first Binder identity.
    pub launch_cookies: Vec<SpIBinder>,
    /// Organizer-created immediate parent's Task ID, or INVALID_TASK_ID.
    pub parent_task_id: i32,
    /// Original same-display focus decision.
    pub is_focused: bool,
    /// Attached/non-force-hidden Task with a committed-visible child.
    pub is_visible: bool,
    /// WindowContainer's requested visibility, distinct from committed visibility.
    pub is_visible_requested: bool,
    /// Original keyguard/focused-display sleep decision.
    pub is_sleeping: bool,
    /// Original resumed/organized-task guarded camera-compat state.
    pub camera_compat_control_state: i32,
}

impl<A> TaskInfo<A> {
    /// Original TaskInfo.toString, preserving all field order, whitespace and
    /// dynamic owner formatters. ActivityInfo is the actual retained A instance;
    /// Binder cookies invoke their real virtual, never descriptor-derived names.
    /// The concrete platform caller supplies the original AssertionError(String
    /// detail as Object) producer for the final invalid camera-state branch.
    pub fn java_to_string(
        &self,
        activity_string: impl FnOnce(&Arc<A>) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure>,
        mut cookie_string: impl FnMut(&SpIBinder) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure>,
        invalid_camera: impl FnOnce(i32) -> native_handler_runtime::CallbackFailure,
    ) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let mut text: Vec<u16> = format!("TaskInfo{{userId={} taskId={} displayId={} isRunning={} baseIntent={}",
            self.user_id, self.task_id, self.display_id, self.is_running, self.base_intent.value).to_utf16_vec();
        for (label, component) in [(" baseActivity=", &self.base_activity), (" topActivity=", &self.top_activity),
            (" origActivity=", &self.orig_activity), (" realActivity=", &self.real_activity)] {
            text.extend(label.encode_utf16());
            match component { Some(value) => text.extend(value.to_string().encode_utf16()), None => text.extend("null".encode_utf16()) }
        }
        text.extend(format!(" numActivities={} lastActiveTime={} supportsMultiWindow={} resizeMode={} isResizeable={} minWidth={} minHeight={} defaultMinSize={} token=",
            self.num_activities, self.last_active_time, self.supports_multi_window, self.resize_mode,
            self.is_resizeable, self.min_width, self.min_height, self.default_min_size).encode_utf16());
        text.extend(self.token.object_to_string()?);
        text.extend(format!(" topActivityType={} pictureInPictureParams={}", self.top_activity_type,
            self.picture_in_picture_params.as_ref().map_or_else(|| "null".to_owned(), |value| value.java_to_string())).encode_utf16());
        text.extend(format!(" shouldDockBigOverlays={} launchIntoPipHostTaskId={} lastParentTaskIdBeforePip={} displayCutoutSafeInsets={}",
            self.should_dock_big_overlays, self.launch_into_pip_host_task_id, self.last_parent_task_id_before_pip,
            self.display_cutout_insets.as_ref().map_or_else(|| "null".to_owned(), Rect::to_string_native)).encode_utf16());
        text.extend(" topActivityInfo=".encode_utf16());
        match &self.top_activity_info { Some(value) => text.extend(activity_string(value)?), None => text.extend("null".encode_utf16()) }
        text.extend(" launchCookies=[".encode_utf16());
        for (index, cookie) in self.launch_cookies.iter().enumerate() {
            if index != 0 { text.extend(", ".encode_utf16()); }
            text.extend(cookie_string(cookie)?);
        }
        text.extend("] positionInParent=".encode_utf16());
        let point = *self.position_in_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        text.extend(format!("Point({}, {}) parentTaskId={} isFocused={} isVisible={} isVisibleRequested={} isSleeping={} topActivityInSizeCompat={} topActivityEligibleForLetterboxEducation= {} topActivityLetterboxed= {} isFromDoubleTap= {} topActivityLetterboxVerticalPosition= {} topActivityLetterboxHorizontalPosition= {} topActivityLetterboxWidth={} topActivityLetterboxHeight={} locusId=",
            point.x, point.y, self.parent_task_id, self.is_focused, self.is_visible, self.is_visible_requested,
            self.is_sleeping, self.top_activity_in_size_compat, self.top_activity_eligible_for_letterbox_education,
            self.is_letterbox_double_tap_enabled, self.is_from_letterbox_double_tap,
            self.top_activity_letterbox_vertical_position, self.top_activity_letterbox_horizontal_position,
            self.top_activity_letterbox_width, self.top_activity_letterbox_height).encode_utf16());
        match &self.top_activity_locus_id {
            // LocusId.toString sanitizes by the actual UTF-16 String length, not
            // bytes, Unicode scalar count or a copy of the possibly sensitive ID.
            Some(value) => text.extend(format!("LocusId[{}_chars]", value.len()).encode_utf16()),
            None => text.extend("null".encode_utf16()),
        }
        text.extend(format!(" displayAreaFeatureId={} cameraCompatControlState=", self.display_area_feature_id).encode_utf16());
        let camera = match self.camera_compat_control_state {
            0 => "hidden", 1 => "treatment-suggested", 2 => "treatment-applied", 3 => "dismissed",
            value => return Err(invalid_camera(value)),
        };
        text.extend(camera.encode_utf16()); text.push('}' as u16); Ok(text)
    }

    /// Original equalsForTaskOrganizer, with its nullable caller handled by the outer
    /// SDK. This does not compare unrelated TaskInfo fields or requery Task/Package.
    pub fn equals_for_task_organizer(&self, other: &Self) -> bool {
        self.top_activity_type == other.top_activity_type && self.is_resizeable == other.is_resizeable
            && self.supports_multi_window == other.supports_multi_window
            && self.display_area_feature_id == other.display_area_feature_id
            && self.is_from_letterbox_double_tap == other.is_from_letterbox_double_tap
            && self.top_activity_letterbox_vertical_position == other.top_activity_letterbox_vertical_position
            && self.top_activity_letterbox_width == other.top_activity_letterbox_width
            && self.top_activity_letterbox_height == other.top_activity_letterbox_height
            && self.top_activity_letterbox_horizontal_position == other.top_activity_letterbox_horizontal_position
            && point_equals(&self.position_in_parent, &other.position_in_parent)
            && match (&self.picture_in_picture_params, &other.picture_in_picture_params) {
                (None, None) => true,
                (Some(source), Some(target)) => Arc::ptr_eq(source, target) || source.equals(target),
                _ => false,
            }
            && self.should_dock_big_overlays == other.should_dock_big_overlays
            && self.display_cutout_insets == other.display_cutout_insets
            && self.configuration.with_fields_mut(|value| value.window.windowing_mode)
                == other.configuration.with_fields_mut(|value| value.window.windowing_mode)
            && self.configuration.with_fields_mut(|value| value.ui_mode)
                == other.configuration.with_fields_mut(|value| value.ui_mode)
            && (Arc::ptr_eq(&self.task_description, &other.task_description)
                || self.task_description.equals(&other.task_description))
            && self.is_focused == other.is_focused && self.is_visible == other.is_visible
            && self.is_visible_requested == other.is_visible_requested && self.is_sleeping == other.is_sleeping
            && self.top_activity_locus_id == other.top_activity_locus_id
            && self.parent_task_id == other.parent_task_id && self.top_activity == other.top_activity
    }

    /// Original TaskInfo.hasCompatUI, including the independently requested camera state.
    pub fn has_compat_ui(&self) -> bool {
        (self.camera_compat_control_state != 0 && self.camera_compat_control_state != 3)
            || self.top_activity_in_size_compat || self.top_activity_eligible_for_letterbox_education
            || self.is_letterbox_double_tap_enabled
    }

    /// Original equalsForCompatUi: the bounds/layout/ui/visibility tail is conditional
    /// on this object's hasCompatUI, rather than on either object or task visibility alone.
    pub fn equals_for_compat_ui(&self, other: &Self) -> bool {
        self.display_id == other.display_id && self.task_id == other.task_id
            && self.top_activity_in_size_compat == other.top_activity_in_size_compat
            && self.is_from_letterbox_double_tap == other.is_from_letterbox_double_tap
            && self.top_activity_eligible_for_letterbox_education == other.top_activity_eligible_for_letterbox_education
            && self.top_activity_letterbox_vertical_position == other.top_activity_letterbox_vertical_position
            && self.top_activity_letterbox_horizontal_position == other.top_activity_letterbox_horizontal_position
            && self.top_activity_letterbox_width == other.top_activity_letterbox_width
            && self.top_activity_letterbox_height == other.top_activity_letterbox_height
            && self.camera_compat_control_state == other.camera_compat_control_state
            && (!self.has_compat_ui() || self.configuration.with_fields_mut(|value| value.window.bounds)
                == other.configuration.with_fields_mut(|value| value.window.bounds))
            && (!self.has_compat_ui() || self.configuration.with_fields_mut(|value| (value.screen_layout & 0xc0) == 0x80)
                == other.configuration.with_fields_mut(|value| (value.screen_layout & 0xc0) == 0x80))
            && (!self.has_compat_ui() || self.configuration.with_fields_mut(|value| value.ui_mode)
                == other.configuration.with_fields_mut(|value| value.ui_mode))
            && (!self.has_compat_ui() || self.is_visible == other.is_visible)
    }
    /// TaskInfo.addLaunchCookie suppresses duplicate Binder identities and ignores null.
    pub fn add_launch_cookie(&mut self, cookie: Option<&SpIBinder>) {
        if let Some(cookie) = cookie {
            if !self.launch_cookies.iter().any(|old| old == cookie) {
                self.launch_cookies.push(cookie.clone());
            }
        }
    }
}

fn point_equals(source: &Arc<Mutex<Point>>, target: &Arc<Mutex<Point>>) -> bool {
    // Objects.equals first tests reference identity. Read each public coordinate
    // at its original short-circuit point, without holding both field borrows.
    if Arc::ptr_eq(source, target) { return true; }
    let x = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).x;
    let target_x = target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).x;
    if x != target_x { return false; }
    let y = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).y;
    let target_y = target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).y;
    y == target_y
}

/// Original TaskInfo.cameraCompatControlStateToString; unknown values throw the real AssertionError.
pub fn camera_compat_control_state_to_string(state:i32)->Result<&'static str,native_handler_runtime::CallbackFailure>{
    match state {0=>Ok("hidden"),1=>Ok("treatment-suggested"),2=>Ok("treatment-applied"),3=>Ok("dismissed"),
        _=>Err(native_throwable_sdk::assertion_error_message(&format!("Unexpected camera compat control state: {state}").to_utf16_vec()))}
}
