// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Default-display rotation policy, real orientation listener and existing WMS callbacks.
//! Shell display change and default-display rotation policy on the original WMS owner.

#[cfg(native_services_image)]
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_core_oj::native_system_sdk as native_system;

#[cfg(target_os = "android")]
#[cfg(not(native_services_image))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::{
    display_content::DisplayContent, display_policy::DisplayPolicy,
    display_rotation_settings_observer::DisplayRotationSettingsObserver,
    window_orientation_listener::WindowOrientationListener,
    wms_instance::{resources, WindowManagerService},
};
use native_framework::native_activity_manager_framework_client::is_low_ram_device_static;
use crate::native_activity_task_manager::WindowManagerGlobalLock;
use native_framework::native_content_runtime::USER_CURRENT;
use native_framework::native_content_settings_client::{NativeWmDisplaySettingsClient, WmDisplayObservedSetting};
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_phone_window_manager::{DefaultDisplayPolicy, DefaultDisplayRotation};
use native_framework::native_system_resources_client::Resources;
use crate::native_ui_thread::UiThread;
use crate::window_manager::root_device_state::{DeviceState, DisplayRotationCoordinator};
use std::{
    collections::VecDeque,
    error::Error,
    io,
    sync::{Arc, Mutex, Weak},
};

type AnyError = Box<dyn Error + Send + Sync>;
type RotationUpdate = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;

#[derive(Clone)]
struct RotationRecord {
    from: i32,
    to: i32,
    timestamp: i64,
    user_rotation: i32,
    user_mode: i32,
    sensor_rotation: i32,
    source: crate::window_manager::display_content::RotationHistorySource,
}

impl RotationRecord {
    fn dump(&self, writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<(), CallbackFailure> {
        use crate::window_manager::wms_instance::anr_diagnostics::{line_prefix, line_prefix_str};
        use native_framework::native_surface::Surface;
        let mut transition = native_framework::native_time_utils::log_time_of_day(self.timestamp)?;
        transition.extend(format!(" {} to {}", Surface::rotation_to_string(self.from),
            Surface::rotation_to_string(self.to)).encode_utf16());
        line_prefix(writer, prefix, &transition)?;
        let mut source = "  source=".to_utf16_vec();
        match &self.source.name {
            Some(name) => source.extend_from_slice(name),
            None => source.extend("null".encode_utf16()),
        }
        source.push(u16::from(b' '));
        source.extend(native_framework::native_activity_info_config::screen_orientation_to_string(
            self.source.orientation).encode_utf16());
        line_prefix(writer, prefix, &source)?;
        line_prefix_str(writer, prefix, &format!("  mode={} user={} sensor={}",
            crate::native_phone_window_manager::user_rotation_mode_to_string(self.user_mode),
            Surface::rotation_to_string(self.user_rotation), Surface::rotation_to_string(self.sensor_rotation)))?;
        if self.source.ignore_requests { line_prefix_str(writer, prefix, "  ignoreRequest=true")?; }
        if let Some(area) = &self.source.requesting_area {
            let mut line = "  requestingTda=".to_utf16_vec();
            line.extend_from_slice(area);
            line_prefix(writer, prefix, &line)?;
        }
        let [no_sensor, camera, half_fold] = self.source.reversion_slots;
        line_prefix_str(writer, prefix, &format!(" reversionSlots= NOSENSOR {no_sensor}, CAMERA {camera} HALF_FOLD {half_fold}"))
    }
}

/// A queued/registered inner listener retains its real enclosing graph, not just the weak
/// resident backedge. Targets precede the WMS source so all callback/code teardown is covered.
pub(super) struct OrientationSource {
    pub(super) rotation: Arc<DisplayRotation>,
    _display: Arc<DisplayContent>,
    _service: Arc<WindowManagerService>,
}
pub(super) trait OrientationEnclosing: Send + Sync {
    fn orientation_source(&self) -> Result<Arc<OrientationSource>, CallbackFailure>;
}
impl OrientationEnclosing for DisplayRotation {
    fn orientation_source(&self) -> Result<Arc<OrientationSource>, CallbackFailure> { self.source_root() }
}
// Same original Runnable/Arc, privately erased only to keep recursive owner
// fields out of cross-crate Send/Sync inference (the existing Handler pattern).
trait OrientationRunTarget: Send + Sync {
    fn run(&self) -> Result<(), CallbackFailure>;
}
struct BaseOrientationRun(Arc<OrientationSource>);
impl OrientationRunTarget for BaseOrientationRun {
    fn run(&self) -> Result<(), CallbackFailure> {
        let source = &self.0;
        let enabled = source.rotation.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).orientation_listener_enabled;
        let result = if enabled { source.rotation.orientation_listener.enable() }
            else { source.rotation.orientation_listener.disable() };
        result
    }
}
struct OrientationRun(Arc<dyn OrientationRunTarget>);
struct OrientationDispatch;
impl TypedEventDispatcher<OrientationRun> for OrientationDispatch {
    fn dispatch(&self, event: OrientationRun) {
        self.try_dispatch(event).expect("DisplayRotation orientation Runnable failed");
    }
    fn try_dispatch(&self, event: OrientationRun) -> Result<(), CallbackFailure> {
        event.0.run()
    }
}

#[allow(dead_code)] // Rotation-choice callbacks read configured fields after displayReady.
struct State {
    rotation: i32,
    // Both Java fields start at SCREEN_ORIENTATION_UNSPECIFIED. The first ready-display
    // update with an empty HOME hierarchy returns before choosing a new rotation.
    last_orientation: i32,
    current_app_orientation: i32,
    last_sensor_rotation: i32,
    landscape_rotation: i32,
    seascape_rotation: i32,
    portrait_rotation: i32,
    upside_down_rotation: i32,
    demo_hdmi_rotation: i32,
    demo_hdmi_rotation_lock: bool,
    demo_rotation: i32,
    demo_rotation_lock: bool,
    default_fixed_to_user_rotation: bool,
    // DisplayWindowSettings.restoreSettings assigns this even on the default display;
    // only user rotation/mode are sourced from Settings.Secure on that display.
    #[allow(dead_code)] // Read by fixed-to-user orientation policy after DC attach.
    fixed_to_user_rotation: i32,
    #[allow(dead_code)] // Read by future rotation-choice path after Settings application.
    allow_all_rotations: i32,
    #[allow(dead_code)] // First read is the later seamless-rotation choice callback.
    allow_seamless_rotation_despite_nav_bar_moving: bool,
    show_rotation_suggestions: i32,
    user_rotation: i32,
    user_rotation_mode: i32,
    camera_rotation_mode: i32,
    // OrientationListener.mEnabled is distinct from the base sensor listener's
    // mEnabled; its disable method posts the base disable Runnable.
    orientation_listener_enabled: bool,
    rotating_seamlessly: bool,
    seamless_rotation_count: i32,
    rotation_choice_shown_to_user_for_confirmation: i32,
    deferred_rotation_pause_count: i32,
}

/// This one object is retained by DisplayContent and referenced by the Policy
/// gesture callback and Root's default-display coordinator.
#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayRotation {
    self_weak: Weak<Self>,
    display: Weak<DisplayContent>,
    policy: Arc<DisplayPolicy>,
    context: NativeApplicationContext,
    settings: NativeWmDisplaySettingsClient,
    global_lock: WindowManagerGlobalLock,
    service_handler: Handler,
    coordinator: Arc<DisplayRotationCoordinator>,
    orientation_listener: Arc<WindowOrientationListener>,
    orientation_handler: TypedHandler<OrientationRun>,
    orientation_token: CallbackToken,
    settings_observer: Mutex<Option<Arc<DisplayRotationSettingsObserver>>>,
    status_bar: Mutex<Option<crate::native_statusbar::internal::StatusBarManagerInternal>>,
    update_rotation: Arc<RotationUpdate>,
    support_auto_rotation: bool,
    allow_rotation_resolver: bool,
    lid_open_rotation: i32,
    car_dock_rotation: i32,
    desk_dock_rotation: i32,
    undocked_hdmi_rotation: i32,
    state: Mutex<State>,
    rotation_history: Mutex<VecDeque<RotationRecord>>,
}

impl DefaultDisplayRotation for DisplayRotation {
    fn display_policy(&self) -> Result<Arc<dyn DefaultDisplayPolicy>, String> {
        let policy: Arc<dyn DefaultDisplayPolicy> = self.policy.clone();
        Ok(policy)
    }

    fn update_orientation_listener(&self) -> Result<(), CallbackFailure> {
        self.global_lock.with_lock(|| self.update_orientation_listener_locked())
    }

    fn on_user_switch(&self) -> Result<(), CallbackFailure> {
        let observer = self.settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned();
        if let Some(observer) = observer {
            observer.on_change()?;
        }
        Ok(())
    }
}

impl DisplayRotation {
    pub(in crate::window_manager) fn mark_for_seamless_rotation(&self, window: &crate::window_manager::window_state::WindowState,
        seamlessly_rotated: bool) -> Result<(), CallbackFailure> {
        if seamlessly_rotated == window.seamlessly_rotated() || window.force_seamlessly_rotate() {
            return Ok(());
        }
        window.set_seamlessly_rotated(seamlessly_rotated);
        let finished = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.seamless_rotation_count = if seamlessly_rotated {
                state.seamless_rotation_count.wrapping_add(1)
            } else { state.seamless_rotation_count.wrapping_sub(1) };
            if state.seamless_rotation_count == 0 {
                state.rotating_seamlessly = false;
                true
            } else { false }
        };
        if finished {
            let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            display.finish_async_rotation_if_possible()?;
            self.update_rotation_and_send_new_config_if_changed()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn has_seamless_rotating_window(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).seamless_rotation_count > 0
    }
    pub(in crate::window_manager) fn update_rotation_and_send_new_config_if_changed(&self) -> Result<bool, CallbackFailure> {
        let changed = self.update_rotation_unchecked(false)?;
        if changed {
            self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .send_new_configuration_for_rotation()?;
        }
        Ok(changed)
    }
    pub(in crate::window_manager) fn is_rotating_seamlessly(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .rotating_seamlessly
    }
    pub(in crate::window_manager) fn can_rotate_seamlessly(&self, old: i32, new: i32) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_seamless_rotation_despite_nav_bar_moving
            || self.policy.navigation_bar_can_move() || (old != 2 && new != 2)
    }
    pub(in crate::window_manager) fn rotation_for_configuration(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rotation
    }

    /// DisplayContent.getLastOrientation reads this Rotation's actual cached request.
    pub(in crate::window_manager) fn last_orientation(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_orientation
    }

    /// Original onSetRequestedOrientation's null immersive-policy branch.
    pub(in crate::window_manager) fn on_set_requested_orientation(&self) -> Result<(), CallbackFailure> {
        // new_default_display is the only Self constructor and rejects an enabled
        // immersive policy before publishing this allocation. Java's final policy
        // is therefore null for every constructed object here, so its first guard
        // returns before reading the rotation choice or invoking the listener.
        // The enabled constructor remains an explicit error, not a camera-policy
        // substitution or a successful unimplemented immersive callback.
        Ok(())
    }

    pub(in crate::window_manager) fn has_fold_controller(&self) -> bool {
        // The admitted constructor rejects the enabled FoldController before publishing Self.
        false
    }

    pub(in crate::window_manager) fn user_rotation_mode(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user_rotation_mode
    }

    pub(in crate::window_manager) fn apply_current_rotation(&self, display: &DisplayContent, from: i32, to: i32)
        -> Result<(), CallbackFailure> {
        let (user_rotation, user_mode, sensor_rotation) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let sensor = if state.orientation_listener_enabled { state.last_sensor_rotation } else { -2 };
            (state.user_rotation, state.user_rotation_mode, sensor)
        };
        let record = RotationRecord { from, to, user_rotation, user_mode, sensor_rotation,
            timestamp: native_system::current_time_millis(),
            source: display.rotation_history_source()? };
        {
            let mut history = self.rotation_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if history.len() == 8 { history.pop_front(); }
            history.push_back(record);
        }
        self.orientation_listener.set_current_rotation(to);
        Ok(())
    }
    pub(in crate::window_manager) fn user_rotation(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user_rotation
    }
    pub(in crate::window_manager) fn is_rotation_frozen(&self) -> Result<bool, CallbackFailure> {
        self.settings.rotation_int_for_user(WmDisplayObservedSetting::AccelerometerRotation, 0, -2)
            .map(|value| value == 0)
    }

    pub(in crate::window_manager) fn freeze_rotation(&self, rotation: i32) -> Result<(), CallbackFailure> {
        let rotation = if rotation == -1 { self.rotation_for_configuration() } else { rotation };
        self.set_user_rotation_on_default_display(1, rotation)
    }

    pub(in crate::window_manager) fn thaw_rotation(&self) -> Result<(), CallbackFailure> {
        self.set_user_rotation_on_default_display(0, self.user_rotation())
    }
    pub(in crate::window_manager) fn set_user_rotation_on_default_display(&self, mode: i32, rotation: i32)
        -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .rotation_choice_shown_to_user_for_confirmation = -1;
        let _ = self.settings.put_rotation_int_for_user(WmDisplayObservedSetting::AccelerometerRotation,
            if mode == 1 { 0 } else { 1 }, -2)?;
        let _ = self.settings.put_rotation_int_for_user(WmDisplayObservedSetting::UserRotation, rotation, -2)?;
        Ok(())
    }

    /// Original fixed-to-user policy, independently of the user rotation-lock setting.
    pub(in crate::window_manager) fn is_fixed_to_user_rotation(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.fixed_to_user_rotation {
            1 => false,
            2 => true,
            _ => state.default_fixed_to_user_rotation,
        }
    }

    /// Original policy mutation followed by focused-area and orientation updates.
    pub(in crate::window_manager) fn set_fixed_to_user_rotation(&self, mode: i32) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.fixed_to_user_rotation == mode { return Ok(()); }
            state.fixed_to_user_rotation = mode;
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.service_for_window()?.display_window_settings_for_display_content().map_err(CallbackFailure::new)?
            .set_fixed_to_user_rotation(&display, mode)?;
        if let Some(focused) = display.focused_activity_for_record() {
            let area = focused.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                .map(|task| task.display_area_for_launch()).transpose()?.flatten();
            display.on_last_focused_task_display_area_changed(area);
        }
        display.update_orientation_for_window()?;
        Ok(())
    }

    fn allow_all_rotations(&self) -> Result<i32, CallbackFailure> {
        let cached = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_all_rotations;
        if cached != -1 { return Ok(cached); }
        let enabled = self.context.context_boolean_classified(resources::CONFIG_ALLOWALLROTATIONS)
            .map_err(|mut error| match error.original.take() {
                Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                None => CallbackFailure::new(error),
            })?;
        let value = if enabled { 1 } else { 0 };
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_all_rotations = value;
        Ok(value)
    }

    /// The original default-display rotationForOrientation policy. Sensor, DeviceState,
    /// lid/dock/HDMI and user values remain owned by their existing producers. The caller
    /// holds the original global monitor; no Rust field borrow crosses their reads.
    pub(in crate::window_manager) fn rotation_for_orientation(&self, orientation: i32, last_rotation: i32)
        -> Result<i32, CallbackFailure> {
        if self.is_fixed_to_user_rotation() { return Ok(self.user_rotation()); }
        let mut sensor = self.orientation_listener.proposed_rotation();
        // FoldController is genuinely absent in this admitted constructor; an enabled
        // FoldController constructor cannot publish this DisplayRotation.
        let display = self.display.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "DisplayRotation DisplayContent retired"))?;
        let service = display.window_manager_for_orientation()?;
        let root = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        if root.device_state_controller().should_reverse_rotation_direction_around_z_axis(
            display.display_id_for_root() == 0) {
            sensor = native_framework::reverse_rotation_direction_around_z_axis(sensor);
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_sensor_rotation = sensor;
        if sensor < 0 { sensor = last_rotation; }
        let lid = self.policy.lid_state();
        let dock = self.policy.dock_mode_for_rotation();
        let hdmi = self.policy.hdmi_plugged_for_rotation();
        let car_accel = self.policy.car_dock_enables_accelerometer();
        let desk_accel = self.policy.desk_dock_enables_accelerometer();
        let (user_mode, user, portrait, upside_down, landscape, seascape,
            demo_hdmi_lock, demo_hdmi, demo_lock, demo) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.user_rotation_mode, state.user_rotation, state.portrait_rotation,
                state.upside_down_rotation, state.landscape_rotation, state.seascape_rotation,
                state.demo_hdmi_rotation_lock, state.demo_hdmi_rotation, state.demo_rotation_lock,
                state.demo_rotation)
        };
        let preferred = if display.display_id_for_root() != 0 { user }
        else if lid == 1 && self.lid_open_rotation >= 0 { self.lid_open_rotation }
        else if dock == 2 && (car_accel || self.car_dock_rotation >= 0) {
            if car_accel { sensor } else { self.car_dock_rotation }
        } else if matches!(dock, 1 | 3 | 4) && (desk_accel || self.desk_dock_rotation >= 0)
            && !matches!(orientation, 14 | 5) {
            if desk_accel { sensor } else { self.desk_dock_rotation }
        } else if hdmi && demo_hdmi_lock { demo_hdmi }
        else if hdmi && dock == 0 && self.undocked_hdmi_rotation >= 0 { self.undocked_hdmi_rotation }
        else if demo_lock { demo }
        else if self.policy.persistent_vr_mode_enabled() { portrait }
        else if orientation == 14 { last_rotation }
        else if !self.support_auto_rotation { -1 }
        else if (user_mode == 0 && matches!(orientation, 2 | -1 | 11 | 12 | 13))
            || matches!(orientation, 4 | 10 | 6 | 7) {
            if sensor != 2 || self.allow_all_rotations()? == 1 || matches!(orientation, 10 | 13) {
                sensor
            } else { last_rotation }
        } else if user_mode == 1 && !matches!(orientation, 5 | 0 | 1 | 8 | 9) { user }
        else { -1 };
        let any_portrait = |rotation| rotation == portrait || rotation == upside_down;
        let any_landscape = |rotation| rotation == landscape || rotation == seascape;
        Ok(match orientation {
            1 => if any_portrait(preferred) { preferred } else { portrait },
            0 => if any_landscape(preferred) { preferred } else { landscape },
            9 => if any_portrait(preferred) { preferred } else { upside_down },
            8 => if any_landscape(preferred) { preferred } else { seascape },
            6 | 11 => if any_landscape(preferred) { preferred } else if any_landscape(last_rotation) {
                last_rotation
            } else { landscape },
            7 | 12 => if any_portrait(preferred) { preferred } else if any_portrait(last_rotation) {
                last_rotation
            } else { portrait },
            _ => if preferred >= 0 { preferred } else { 0 },
        })
    }

    /// The realStart/finish caller forces orientation. This is the original true branch
    /// of updateOrientation/updateRotationUnchecked, not the empty-tree equality shortcut.
    /// The caller holds the same WMS global monitor. Fields commit before listener work;
    /// listener or rotation failure does not roll back the already published request.
    pub(in crate::window_manager) fn update_forced_orientation(&self, orientation: i32)
        -> Result<bool, CallbackFailure> {
        self.update_orientation_for_launch(orientation, true)
    }

    pub(in crate::window_manager) fn update_orientation_for_launch(&self, orientation: i32, force_update: bool)
        -> Result<bool, CallbackFailure> {
        let changed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.last_orientation == orientation && !force_update { return Ok(false); }
            state.last_orientation = orientation;
            let changed = state.current_app_orientation != orientation;
            if changed { state.current_app_orientation = orientation; }
            changed
        };
        // Every current constructor is new_default_display; secondary construction
        // remains outside this owner instead of pretending to share its listener.
        if changed {
            self.update_orientation_listener_locked()?;
        }
        self.update_rotation_unchecked(force_update)
    }

    /// Original updateRotationUnchecked body, also entered by seamless completion
    /// without re-running updateOrientation's equality/listener prefix.
    pub(in crate::window_manager) fn update_rotation_unchecked(&self, force_update: bool)
        -> Result<bool, CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "DisplayRotation's owning DisplayContent retired")))?;
        let service = display.window_manager_for_orientation()?;
        if !force_update {
            if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .deferred_rotation_pause_count > 0 { return Ok(false); }
            let transition = display.transition_controller_for_activity_start()?;
            if transition.is_container_in_transition(display.as_ref())?
                && self.policy.screen_on_fully_for_activity_start()
                && !transition.use_shell_transitions_rotation() { return Ok(false); }
            if service.display_frozen_for_placement() { return Ok(false); }
            if display.should_defer_rotation_for_fixed_transition()? {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_orientation = -2;
                return Ok(false);
            }
        }
        // forceUpdate=true bypasses pause/animation/frozen/fixed-rotation deferrals.
        // It does not bypass the original live mDisplayEnabled test.
        if !service.display_enabled_for_rotation() { return Ok(false); }
        let (old_rotation, last_orientation) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.rotation, state.last_orientation)
        };
        let rotation = self.rotation_for_orientation(last_orientation, old_rotation)?;
        // The only admitted constructor is for the default display and has no FoldController;
        // neither the secondary-internal reversal nor fold revert branch is fabricated here.
        if old_rotation == rotation { return Ok(false); }
        self.coordinator.on_default_display_rotation_changed(rotation)?;
        service.cancel_recents_animation_for_display_change_if_active()
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rotation = rotation;
        display.mark_rotation_configuration_pending();
        let transition = display.transition_controller_for_activity_start()?;
        if !transition.is_shell_transitions_enabled() {
            return Err(crate::window_manager::display_area::ordering_failure("DisplayRotation legacy rotation animation is unfinished"));
        }
        let was_collecting = transition.is_collecting();
        display.request_display_rotation(old_rotation, rotation)?;
        if was_collecting {
            let original = self.self_weak.clone();
            display.remote_display_change_for_rotation()?.perform_remote_display_change(
                old_rotation, rotation, None, Box::new(move |transaction| {
                    original.upgrade().map_or(Ok(()), |rotation_owner|
                        rotation_owner.continue_rotation(rotation, transaction))
                }))?;
        }
        Ok(true)
    }

    fn continue_rotation(&self, target_rotation: i32,
        transaction: Option<Arc<native_framework::native_window_container_transaction::WindowContainerTransaction>>)
        -> Result<(), CallbackFailure> {
        if target_rotation != self.rotation_for_configuration() { return Ok(()); }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = display.window_manager_for_orientation()?;
        let controller = display.transition_controller_for_activity_start()?;
        if controller.is_shell_transitions_enabled() {
            if !controller.is_collecting() {
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "DisplayRotation", "Trying to continue rotation outside a transition");
            }
            controller.collect_transition_participant(display.clone(), false)?;
        }
        let activity_task_manager = service.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        activity_task_manager.defer_window_layout_for_launch()?;
        let configured = (|| {
            display.send_new_configuration_for_rotation()?;
            if let Some(transaction) = transaction {
                activity_task_manager.apply_display_rotation_transaction(transaction)?;
            }
            Ok(())
        })();
        activity_task_manager.continue_window_layout_for_launch()?;
        configured
    }

    /// DisplayContent's first ready update has no WindowToken/ActivityRecord and resolves to
    /// SCREEN_ORIENTATION_UNSPECIFIED. Java's equality fast path returns before listener or
    /// updateRotationUnchecked; changed-orientation cases retain their explicit gate.
    pub(in crate::window_manager) fn update_initial_empty_orientation(&self) -> Result<bool, String> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.last_orientation != -1 || state.current_app_orientation != -1 {
            return Err("DisplayRotation changed-orientation update is unfinished".into());
        }
        Ok(false)
    }

}

#[allow(dead_code)]
impl DisplayRotation {
    /// DisplayPolicy.updateConfigurationAndScreenSizeDependentBehaviors reads this value
    /// from the same current-user Resources immediately after mNavigationBarCanMove.
    pub(in crate::window_manager) fn update_user_dependent_configuration(&self, resources: &Resources)
        -> Result<(), CallbackFailure> {
        let enabled = resources.boolean(
            crate::window_manager::wms_instance::resources::CONFIG_ALLOWSEAMLESSROTATIONDESPITENAVBARMOVING).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_seamless_rotation_despite_nav_bar_moving = enabled;
        Ok(())
    }

    /// The constructor rejects an active FoldController branch before returning this object.
    /// Thus the original nullable `mFoldController` guard is false for every currently
    /// constructed default-display rotation, including subsequent device-state callbacks.
    pub(in crate::window_manager) fn fold_state_changed(&self, _state: DeviceState) -> Result<(), CallbackFailure> {
        Ok(())
    }

    pub(in crate::window_manager) fn on_touch_start(&self) {
        self.orientation_listener.on_touch_start();
    }

    pub(in crate::window_manager) fn on_touch_end(&self) -> Result<(), CallbackFailure> {
        self.orientation_listener.on_touch_end()
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::window_manager) fn new_default_display(
        display: &Arc<DisplayContent>,
        policy: Arc<DisplayPolicy>,
        context: NativeApplicationContext,
        info: &DisplayInfo,
        global_lock: WindowManagerGlobalLock,
        service_handler: Handler,
        coordinator: Arc<DisplayRotationCoordinator>,
        settings: NativeWmDisplaySettingsClient,
        config: SystemServerDeviceConfig,
        update_rotation: Arc<RotationUpdate>,
        immersive_compat_enabled: bool,
    ) -> Result<Arc<Self>, AnyError> {
        // DisplayRotationImmersiveAppCompatPolicy.createIfNeeded precedes all
        // four resource reads. It is inactive on this reference product.
        if immersive_compat_enabled {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "DisplayRotationImmersiveAppCompatPolicy consumer is unfinished",
            )
            .into());
        }
        let support_auto_rotation =
            context.context_boolean_classified(resources::CONFIG_SUPPORTAUTOROTATION)?;
        let allow_rotation_resolver =
            context.context_boolean_classified(resources::CONFIG_ALLOWROTATIONRESOLVER)?;
        let lid_open_rotation = read_rotation(&context, resources::CONFIG_LIDOPENROTATION)?;
        let car_dock_rotation = read_rotation(&context, resources::CONFIG_CARDOCKROTATION)?;
        let desk_dock_rotation = read_rotation(&context, resources::CONFIG_DESKDOCKROTATION)?;
        let undocked_hdmi_rotation =
            read_rotation(&context, resources::CONFIG_UNDOCKEDHDMIROTATION)?;
        let rotation = read_default_display_rotation(info.physical_address)?;
        coordinator.set_default_display_default_rotation(rotation);
        let ui_handler = UiThread::process_shared()?.handler();
        let listener =
            WindowOrientationListener::new(context.clone(), ui_handler.clone(), rotation, config)?;
        listener.set_current_rotation(rotation);
        let owner = Arc::new_cyclic(|weak| Self {
            self_weak: weak.clone(),
            display: Arc::downgrade(display),
            policy,
            context: context.clone(),
            settings: settings.clone(),
            global_lock,
            orientation_handler: service_handler.typed(Arc::new(OrientationDispatch)),
            orientation_token: CallbackToken::new(),
            service_handler,
            coordinator,
            orientation_listener: listener.clone(),
            settings_observer: Mutex::new(None),
            status_bar: Mutex::new(None),
            update_rotation,
            support_auto_rotation,
            allow_rotation_resolver,
            lid_open_rotation,
            car_dock_rotation,
            desk_dock_rotation,
            undocked_hdmi_rotation,
            rotation_history:Mutex::new(std::collections::VecDeque::new()),
            state: Mutex::new(State {
                rotation,
                last_orientation: -1,
                current_app_orientation: -1,
                last_sensor_rotation: -1,
                landscape_rotation: 0,
                seascape_rotation: 0,
                portrait_rotation: 0,
                upside_down_rotation: 0,
                demo_hdmi_rotation: 0,
                demo_hdmi_rotation_lock: false,
                demo_rotation: 0,
                demo_rotation_lock: false,
                default_fixed_to_user_rotation: false,
                fixed_to_user_rotation: 0, // IWindowManager.FIXED_TO_USER_ROTATION_DEFAULT
                allow_all_rotations: -1, // ALLOW_ALL_ROTATIONS_UNDEFINED
                allow_seamless_rotation_despite_nav_bar_moving: false,
                show_rotation_suggestions: 0,
                user_rotation: 0,
                user_rotation_mode: 0,
                camera_rotation_mode: 0,
                orientation_listener_enabled: false,
                rotating_seamlessly: false,
                seamless_rotation_count: 0,
                rotation_choice_shown_to_user_for_confirmation: -1,
                deferred_rotation_pause_count: 0,
            }),
        });
        listener.bind_rotation(&owner);
        let weak = Arc::downgrade(&owner);
        let update_settings = Arc::new(move || {
            weak.upgrade()
                .ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other,
                        "DisplayRotation settings callback after removal",
                    ))
                })?
                .update_settings()
                .map_err(CallbackFailure::from_boxed)
        });
        let update_rotation = Arc::clone(&owner.update_rotation);
        let observer = DisplayRotationSettingsObserver::new(
            context.clone(),
            settings,
            ui_handler,
            update_settings,
            update_rotation,
        );
        *owner
            .settings_observer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&observer));
        observer.observe()?;
        if support_auto_rotation
            && context.context_boolean_classified(
                resources::CONFIG_WINDOWMANAGERHALFFOLDAUTOROTATEOVERRIDE,
            )?
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "DisplayRotation FoldController hinge sensor path is unfinished",
            )
            .into());
        }
        Ok(owner)
    }

    /// DisplayWindowSettings.applySettingsToDisplayLocked always calls this after setting the
    /// default TDA windowing mode. On the default display the two user-rotation parameters are
    /// deliberately ignored: the already-registered Settings observer owns their live values.
    #[allow(dead_code)] // Consumed by DisplayWindowSettings at its constructor-time call site.
    pub(in crate::window_manager) fn restore_settings(&self, user_rotation_mode: i32, user_rotation: i32,
        fixed_to_user_rotation: i32) -> Result<(), String> {
        let display = self.display.upgrade().ok_or("DisplayRotation DisplayContent released")?;
        if display.display_for_policy()?.id() != 0 {
            let _ = (user_rotation_mode, user_rotation);
            return Err("DisplayRotation secondary-display restoreSettings is unfinished".into());
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .fixed_to_user_rotation = fixed_to_user_rotation;
        Ok(())
    }

    /// Rotation's cached allow-all-rotations resource is invalidated by every
    /// DisplayWindowSettings.applyRotationSettingsToDisplayLocked call.
    #[allow(dead_code)] // Consumed by DisplayWindowSettings after orientation-request assignment.
    pub(in crate::window_manager) fn reset_allow_all_rotations(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_all_rotations = -1;
    }

    /// DisplayContent.configureDisplayPolicy invokes this after Policy has refreshed the
    /// current-user resources. The display's physical base dimensions, this Rotation's own
    /// Context resources, live properties and PackageManager are evaluated in Java order.
    pub(in crate::window_manager) fn configure(&self, width: i32, height: i32,
        service: &WindowManagerService) -> Result<(), AnyError> {
        let reversed = self.context.context_boolean_classified(
            resources::CONFIG_REVERSEDEFAULTROTATION)?;
        let (landscape, seascape, portrait, upside_down) = if width > height {
            (0, 2, if reversed { 1 } else { 3 }, if reversed { 3 } else { 1 })
        } else {
            (if reversed { 3 } else { 1 }, if reversed { 1 } else { 3 }, 0, 2)
        };
        let hdmi_portrait = native_framework::native_system_properties::get("persist.demo.hdmirotation")?
            == "portrait";
        let hdmi_rotation = if hdmi_portrait { portrait } else { landscape };
        let hdmi_lock = native_framework::native_system_properties::get_boolean(
            "persist.demo.hdmirotationlock", false)?;
        let remote_portrait = native_framework::native_system_properties::get("persist.demo.remoterotation")?
            == "portrait";
        let demo_rotation = if remote_portrait { portrait } else { landscape };
        let demo_lock = native_framework::native_system_properties::get_boolean("persist.demo.rotationlock", false)?;
        let pm = self.context.package_manager()?.ok_or_else(|| io::Error::new(
            io::ErrorKind::NotFound, "DisplayRotation Context.getPackageManager returned null"))?;
        let is_car = pm.has_system_feature(Some("android.hardware.type.automotive"), 0)?;
        let is_tv = pm.has_system_feature(Some("android.software.leanback"), 0)?;
        let display = self.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released during Rotation.configure"))?;
        let fixed = (is_car || is_tv || service.is_pc_for_display_window_settings()?
            || display.force_desktop_mode(service)
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?)
            && native_framework::native_system_properties::get("config.override_forced_orient")? != "true";
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.landscape_rotation = landscape;
        state.seascape_rotation = seascape;
        state.portrait_rotation = portrait;
        state.upside_down_rotation = upside_down;
        state.demo_hdmi_rotation = hdmi_rotation;
        state.demo_hdmi_rotation_lock = hdmi_lock;
        state.demo_rotation = demo_rotation;
        state.demo_rotation_lock = demo_lock;
        state.default_fixed_to_user_rotation = fixed;
        Ok(())
    }

    fn update_settings(&self) -> Result<bool, AnyError> {
        let resolver = self
            .context
            .content_resolver()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if !self.settings.matches_resolver(&resolver) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "DisplayRotation Settings must use mContext's ContentResolver",
            )
            .into());
        }
        self.global_lock.with_lock(|| {
            let mut update_orientation = false;
            let mut update_rotation = false;
            let low_ram = is_low_ram_device_static()?;
            let suggestions = if low_ram {
                0
            } else {
                self.settings.int_for_user(
                    WmDisplayObservedSetting::ShowRotationSuggestions,
                    1,
                    USER_CURRENT,
                )?
            };
            {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.show_rotation_suggestions != suggestions {
                    state.show_rotation_suggestions = suggestions;
                    update_orientation = true;
                }
            }
            let user_rotation = self.settings.int_for_user(
                WmDisplayObservedSetting::UserRotation,
                0,
                USER_CURRENT,
            )?;
            {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.user_rotation != user_rotation {
                    state.user_rotation = user_rotation;
                    update_rotation = true;
                }
            }
            let user_mode = if self.settings.int_for_user(
                WmDisplayObservedSetting::AccelerometerRotation,
                0,
                USER_CURRENT,
            )? != 0
            {
                0
            } else {
                1
            };
            {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.user_rotation_mode != user_mode {
                    state.user_rotation_mode = user_mode;
                    update_orientation = true;
                    update_rotation = true;
                }
            }
            if update_orientation {
                self.update_orientation_listener_locked()?;
            }
            let camera_mode = self.settings.int_for_user(
                WmDisplayObservedSetting::CameraAutorotate,
                0,
                USER_CURRENT,
            )?;
            {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.camera_rotation_mode != camera_mode {
                    state.camera_rotation_mode = camera_mode;
                    update_rotation = true;
                }
            }
            Ok(update_rotation)
        })
    }

    fn update_orientation_listener_locked(&self) -> Result<(), CallbackFailure> {
        if !self.orientation_listener.can_detect_orientation() { return Ok(()); }
        let screen_on_early = self.policy.is_screen_on_early();
        let awake = self.policy.is_awake();
        let keyguard_draw_complete = self.policy.is_keyguard_draw_complete();
        let window_manager_draw_complete = self.policy.is_window_manager_draw_complete();
        if native_framework::native_protolog_owner::wm_debug_orientation_enabled() {
            let (orientation, enabled) = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (state.current_app_orientation, state.orientation_listener_enabled)
            };
            let values = [screen_on_early.to_string(), awake.to_string(), orientation.to_string(),
                enabled.to_string(), keyguard_draw_complete.to_string(), window_manager_draw_complete.to_string()];
            let units: Vec<Vec<u16>> = values.iter().map(|value| value.to_utf16_vec()).collect();
            let args: Vec<Option<&[u16]>> = units.iter().map(|value| Some(value.as_slice())).collect();
            native_framework::native_protolog_owner::verbose_wm_debug_orientation(-1868124841, &args)?;
        }
        let enabled = screen_on_early
            && (awake || self.orientation_listener.should_stay_enabled_while_dreaming()?)
            && keyguard_draw_complete && window_manager_draw_complete
            && self.need_sensor_running();
        if enabled {
            let was_enabled = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .orientation_listener_enabled;
            if was_enabled { return Ok(()); }
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .orientation_listener_enabled = enabled;
        // Both original subclass methods post this SAME Runnable. Do not capture enabled:
        // run() reads the current subclass flag after any intervening enable/disable.
        let source = self.source_root()?;
        match self.orientation_handler.send(OrientationRun(Arc::new(BaseOrientationRun(source.clone()))), MessageOptions {
            callback_token: Some(self.orientation_token), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}, // Handler.post's ignored false.
            Err(HandlerError::CallbackFailed(failure)) =>
                return Err(failure),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        if native_framework::native_protolog_owner::wm_debug_orientation_enabled() {
            native_framework::native_protolog_owner::verbose_wm_debug_orientation(
                if enabled { -1568331821 } else { -439951996 }, &[])?;
        }
        Ok(())
    }

    fn need_sensor_running(&self) -> bool {
        if self.is_fixed_to_user_rotation() { return false; }
        // The admitted constructor cannot publish an enabled FoldController.
        let app = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .current_app_orientation;
        if self.support_auto_rotation && matches!(app, 4 | 10 | 6 | 7) { return true; }
        let dock = self.policy.dock_mode_for_rotation();
        if (self.policy.car_dock_enables_accelerometer() && dock == 2)
            || (self.policy.desk_dock_enables_accelerometer() && matches!(dock, 1 | 3 | 4)) {
            return true;
        }
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.user_rotation_mode == 1 {
            self.support_auto_rotation && state.show_rotation_suggestions == 1
        } else { self.support_auto_rotation }
    }

    pub(super) fn source_root(&self) -> Result<Arc<OrientationSource>, CallbackFailure> {
        let rotation = self.self_weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = display.window_manager_for_orientation()?;
        Ok(Arc::new(OrientationSource { rotation, _display: display, _service: service }))
    }

    pub(super) fn evaluate_orientation_sensor(&self) -> Result<(), CallbackFailure> {
        self.orientation_listener.evaluate_orientation_sensor()
    }

    pub(super) fn is_rotation_resolver_enabled(&self) -> Result<bool, CallbackFailure> {
        if !self.allow_rotation_resolver { return Ok(false); }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user_rotation_mode != 0 {
            return Ok(false);
        }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).camera_rotation_mode != 1 {
            return Ok(false);
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = display.window_manager_for_orientation()?;
        Ok(!service.power_manager_for_display_content().map_err(CallbackFailure::new)?
            .is_power_save_mode().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?)
    }

    pub(super) fn is_keyguard_showing_and_not_occluded(&self) -> Result<bool, CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = display.window_manager_for_orientation()?;
        Ok(service.policy_for_display_content().map_err(CallbackFailure::new)?
            .is_keyguard_showing_and_not_occluded())
    }

    pub(super) fn on_proposed_rotation_changed(&self, rotation: i32) -> Result<(), CallbackFailure> {
        if native_framework::native_protolog_owner::wm_debug_orientation_enabled() {
            let value: Vec<u16> = rotation.to_string().to_utf16_vec();
            native_framework::native_protolog_owner::verbose_wm_debug_orientation(2128917433, &[Some(&value)])?;
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = display.window_manager_for_orientation()?;
        service.power_manager_internal_for_policy().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_power_boost(0, 0)?;
        service.dispatch_proposed_rotation(&display, rotation)?;
        if self.is_rotation_choice_allowed() {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .rotation_choice_shown_to_user_for_confirmation = rotation;
            let valid = self.is_valid_rotation_choice(rotation)?;
            // Same original lazy LocalServices lookup; a missing UI bar is not a missing service.
            let mut status = self.status_bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if status.is_none() {
                status = crate::native_statusbar::internal::get();
                let retired = std::mem::replace(&mut *self.status_bar.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner), status.clone());
                drop(retired);
            }
            if let Some(status) = status {
                status.on_proposed_rotation_changed(rotation, valid)?;
            }
        } else {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .rotation_choice_shown_to_user_for_confirmation = -1;
            service.update_rotation_from_orientation_listener()?;
        }
        Ok(())
    }

    fn is_rotation_choice_allowed(&self) -> bool {
        if self.user_rotation_mode() != 1 || self.is_fixed_to_user_rotation() { return false; }
        if self.policy.lid_state() == 1 && self.lid_open_rotation >= 0 { return false; }
        let dock = self.policy.dock_mode_for_rotation();
        // Original isRotationChoiceAllowed deliberately uses a local false for car acceleration.
        if dock == 2 { return false; }
        let desk_accel = self.policy.desk_dock_enables_accelerometer();
        if matches!(dock, 1 | 3 | 4) && !desk_accel { return false; }
        let hdmi = self.policy.hdmi_plugged_for_rotation();
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if (hdmi && state.demo_hdmi_rotation_lock)
            || (hdmi && dock == 0 && self.undocked_hdmi_rotation >= 0)
            || state.demo_rotation_lock { return false; }
        drop(state);
        if self.policy.persistent_vr_mode_enabled() || !self.support_auto_rotation { return false; }
        matches!(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .current_app_orientation, 13 | 2 | -1 | 11 | 12)
    }

    fn is_valid_rotation_choice(&self, rotation: i32) -> Result<bool, CallbackFailure> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(match state.current_app_orientation {
            13 => rotation >= 0,
            12 => rotation == state.portrait_rotation,
            11 => rotation == state.landscape_rotation || rotation == state.seascape_rotation,
            2 | -1 => {
                drop(state);
                if self.allow_all_rotations()? == 1 {
                    rotation >= 0
                } else {
                    rotation >= 0 && rotation != 2
                }
            },
            _ => false,
        })
    }
}

fn read_rotation(context: &NativeApplicationContext, id: u32) -> Result<i32, AnyError> {
    let value = match context.context_integer_classified(id) {
        Ok(value) => value,
        Err(error) if error.not_found => return Ok(-1),
        Err(error) => return Err(Box::new(error)),
    };
    Ok(match value {
        0 => 0,
        90 => 1,
        180 => 2,
        270 => 3,
        _ => -1,
    })
}

fn read_default_display_rotation(address: Option<i64>) -> Result<i32, AnyError> {
    let Some(address) = address else { return Ok(0) };
    let value = native_framework::native_system_properties::get(&format!("ro.bootanim.set_orientation_{address}"))?;
    Ok(match value.as_str() {
        "ORIENTATION_90" => 1,
        "ORIENTATION_180" => 2,
        "ORIENTATION_270" => 3,
        _ => 0,
    })
}

impl DisplayRotation{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{line_prefix_str,print,print_str,line_str,line};
        macro_rules! field{($field:ident)=>{{self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).$field}};}
        macro_rules! rotation{($value:expr)=>{native_framework::native_surface::Surface::rotation_to_string($value)};}
        line_prefix_str(writer,prefix,"DisplayRotation")?;
        line_prefix_str(writer,prefix,&format!("  mCurrentAppOrientation={}",native_framework::native_activity_info_config::screen_orientation_to_string(field!(current_app_orientation))))?;
        line_prefix_str(writer,prefix,&format!("  mLastOrientation={}",field!(last_orientation)))?;
        print(writer,prefix)?;print_str(writer,&format!("  mRotation={}",field!(rotation)))?;
        line_str(writer,&format!(" mDeferredRotationPauseCount={}",field!(deferred_rotation_pause_count)))?;
        print(writer,prefix)?;print_str(writer,&format!("  mLandscapeRotation={}",rotation!(field!(landscape_rotation))))?;
        line_str(writer,&format!(" mSeascapeRotation={}",rotation!(field!(seascape_rotation))))?;
        print(writer,prefix)?;print_str(writer,&format!("  mPortraitRotation={}",rotation!(field!(portrait_rotation))))?;
        line_str(writer,&format!(" mUpsideDownRotation={}",rotation!(field!(upside_down_rotation))))?;
        line_prefix_str(writer,prefix,&format!("  mSupportAutoRotation={}",self.support_auto_rotation))?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);self.orientation_listener.dump_anr(writer,&inner)?;
        line(writer,&[])?;
        print(writer,prefix)?;print_str(writer,&format!("  mCarDockRotation={}",rotation!(self.car_dock_rotation)))?;
        line_str(writer,&format!(" mDeskDockRotation={}",rotation!(self.desk_dock_rotation)))?;
        print(writer,prefix)?;print_str(writer,&format!("  mUserRotationMode={}",crate::native_phone_window_manager::user_rotation_mode_to_string(field!(user_rotation_mode))))?;
        print_str(writer,&format!(" mUserRotation={}",rotation!(field!(user_rotation))))?;
        print_str(writer,&format!(" mCameraRotationMode={}",field!(camera_rotation_mode)))?;
        let value=field!(allow_all_rotations);let value=match value{-1=>"unknown".to_owned(),0=>"false".to_owned(),1=>"true".to_owned(),_=>value.to_string()};
        line_str(writer,&format!(" mAllowAllRotations={value}"))?;
        print(writer,prefix)?;print_str(writer,&format!("  mDemoHdmiRotation={}",rotation!(field!(demo_hdmi_rotation))))?;
        print_str(writer,&format!(" mDemoHdmiRotationLock={}",field!(demo_hdmi_rotation_lock)))?;
        line_str(writer,&format!(" mUndockedHdmiRotation={}",rotation!(self.undocked_hdmi_rotation)))?;
        line_prefix_str(writer,prefix,&format!("  mLidOpenRotation={}",rotation!(self.lid_open_rotation)))?;
        line_prefix_str(writer,prefix,&format!("  mFixedToUserRotation={}",self.is_fixed_to_user_rotation()))?;
        let mode = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fixed_to_user_rotation;
        line_prefix_str(writer,prefix,&format!("  mFixedToUserRotationMode={mode}"))?;
        // Constructor rejects the active FoldController branch before returning
        // this instance; there is no nullable surrogate or invented fold state.
        let history = self.rotation_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !history.is_empty() {
            line(writer, &[])?;
            line_prefix_str(writer, prefix, "  RotationHistory")?;
            let mut record_prefix = "    ".to_utf16_vec();
            record_prefix.extend_from_slice(prefix);
            for record in history { record.dump(writer, &record_prefix)?; }
        }
        Ok(())
    }
}
