// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/WindowManagerService.java
// Copyright (C) 2007 The Android Open Source Project

//! WindowManagerService's Android 14 class initialization, before `main` enters its
//! DisplayThread `runWithScissors` constructor. This is WMS state, not host state.

use crate::window_manager::window_manager_thread_priority_booster::WindowManagerThreadPriorityBooster;
use crate::window_manager::display_window_settings_provider::DisplayWindowSettingsProvider;
use once_cell::sync::OnceCell;
use std::{error::Error, fmt, io};

mod high_refresh_rate_denylist;
mod window_manager_constants;
const WINDOW_MANAGER_LOG_TAG: &[u16] = &native_utf16::ascii_utf16(b"WindowManager");
mod letterbox_device_config;
mod letterbox_persister;
mod letterbox_configuration;
mod root_device_state;
mod window_manager_thread_priority_booster;
mod display_window_settings_provider;
mod possible_display_info_mapper;

mod wms_first_block;
mod release_check;
mod task_snapshot_persister;
mod snapshot_controller;
use snapshot_controller::SnapshotController;
mod wms_instance;
pub(super) use wms_instance::{WindowManagerBootAnimationComplete, WindowManagerService};
#[allow(dead_code)] // The same WMS Arc supplies the Binder only after its constructor returns.
mod window_manager_binder;
#[allow(dead_code)] // Original openSession/WindowState producers are not paired yet.
mod session;
mod window_animator;
mod input_manager_callback;
#[allow(dead_code)] // Later registered by DisplayContent's PointerEventDispatcher.
mod mouse_position_tracker;
mod pointer_event_dispatcher;
mod task_tap_pointer_event_listener;
mod root_window_container;
#[allow(dead_code)] // Consumed when Root.setWindowManager constructs DisplayContent.
mod display_area;
#[allow(dead_code)] // Same Task Arc is retained by TDA.mChildren and HOME cache on Root attach.
mod task;
mod task_launch_params_modifier;
#[allow(dead_code)] // Published only after ActivityRecord's original constructor completes.
mod activity_record;
mod activity_service_connections_holder;
mod animating_activity_registry;
#[allow(dead_code)] // ActivityRecord owns its original LetterboxUiController constructor state.
mod letterbox_ui_controller;
#[allow(dead_code)] // Constructed at ActivityRecord's original late-constructor slot.
mod activity_record_input_sink;
mod input_window_handle_wrapper;
mod input_config_adapter;
mod window_frames;
mod window_state;
mod window_state_animator;
mod window_surface_controller;
#[allow(dead_code)] // ActivityRecord owns this WindowToken superclass on the same Task tree.
mod window_token;
mod wallpaper_window_token;
#[allow(dead_code)] // ActivityRecord's first constructor owns this process-static value.
mod constrain_display_apis;
#[allow(dead_code)] // Root construction consumes the final DisplayContent Arc later.
mod display_content;
mod async_rotation_controller;
#[allow(dead_code)] // DisplayFrames consumes the same mState after base display info.
mod insets_state_controller;
#[allow(dead_code)] // Retained by DisplayContent; later layout reads are still gated.
mod display_frames;
#[allow(dead_code)] // Retained by DisplayContent after DMI's original nullable query.
mod display_window_policy_controller_helper;
#[allow(dead_code)] // Constructed at DisplayContent's original constructor-body slot.
mod wallpaper_controller;
mod wallpaper_visibility_listeners;
mod blast_sync_engine;
mod window_container_sync;
mod transition_participants;
mod window_surface_placer;
mod window_tracing;
mod app_transition_notifier;
#[allow(dead_code)] // DisplayContent ctor retains its legacy transition owner.
mod app_transition;
#[allow(dead_code)] // DisplayContent ctor reaches this before ATMS legacy registration.
mod app_transition_controller;
#[allow(dead_code)] // Constructed in DisplayContent before Input.monitorInput.
mod unknown_app_visibility_controller;
#[allow(dead_code)] // Constructed in DisplayContent with ATMS's same transition Arc.
mod physical_display_switch_transition_launcher;
#[allow(dead_code)] // Constructed in DisplayContent before its InputChannel.
mod remote_display_change_controller;
mod keyguard_disable_handler;
mod rotation_watcher_controller;
mod display_window_listener_controller;
mod window_context_listener_controller;
mod display_window_settings;
mod task_system_bars_listener_controller;
mod wms_handler;
mod settings_observer;
mod surface_animation_runner;
mod window_animation_spec;
mod dimmer;
mod local_animation_adapter;
mod surface_animator;
mod task_positioning_controller;
mod drag_drop_controller;
pub(crate) mod window_manager_local_service;
pub(crate) mod ime_target_visibility_policy;
mod embedded_window_controller;
mod display_area_policy_provider;
#[allow(dead_code)] // Consumed when configureSurfaces instantiates the default hierarchy.
mod display_area_policy;
mod display_hash_controller;
mod anr_controller;
mod splash_screen_exception_list;
mod starting_surface_controller;
mod task_fps_callback_controller;
mod blur_controller;
mod accessibility_controller;
mod accessibility_windows_populator;
#[allow(dead_code)] // Reached when DisplayContent constructs its per-display Policy.
mod display_policy;
#[allow(dead_code)] // DisplayPolicy shares this listener with both transition registries.
mod display_policy_app_transition_listener;
#[allow(dead_code)] // DisplayContent's default display creates the same per-display rotation.
mod display_rotation;
#[allow(dead_code)] // Retained by DisplayPolicy at its RefreshRatePolicy slot.
mod refresh_rate_policy;
#[allow(dead_code)] // Retained by DisplayPolicy at its ImmersiveModeConfirmation slot.
mod immersive_mode_confirmation;
#[allow(dead_code)] // Registered only with real Policy callbacks and borrowed MotionEvent.
mod system_gestures_pointer_event_listener;
#[allow(dead_code)] // DisplayRotation's four-URI observer and synchronous settings read.
mod display_rotation_settings_observer;
#[allow(dead_code)] // Default-display sensor choice and later screen-on callbacks.
mod window_orientation_listener;
#[allow(dead_code)] // Sensor-event algorithm, reached only after original enable gate.
mod window_orientation_accel_judge;
#[allow(dead_code)] // Default-orientation-sensor DeviceConfig constructor and event owner.
mod window_orientation_sensor_judge;
#[allow(dead_code)] // DisplayPolicy posts its two independent UiThread observers.
mod display_policy_settings_observers;
#[allow(dead_code)] // DisplayContent constructs the per-display PiP controller.
mod pinned_task_controller;
#[allow(dead_code)] // DisplayContent's rotation-override slot.
mod display_rotation_reversion_controller;
mod input_monitor;
mod insets_policy;

/// The Java class's nonconstant static fields in declaration order. A failed initializer
/// stays failed in this process, as Java class initialization does.
static CLASS: OnceCell<Result<WindowManagerClassState, String>> = OnceCell::new();

/// WMS's one process-local class state, shared by its constructor and later methods.
struct WindowManagerClassState {
    /// `MY_PID`, captured once when the class is initialized.
    pub pid: i32,
    /// `MY_UID`, captured at the same original static declaration.
    pub uid: i32,
    /// `sEnableShellTransitions`, not a live property view.
    pub shell_transitions_enabled: bool,
    /// `ENABLE_FIXED_ROTATION_TRANSFORM`, not a live property view.
    pub fixed_rotation_transform_enabled: bool,
    priority_booster: WindowManagerThreadPriorityBooster,
}

impl WindowManagerClassState {
    /// The original mutable static booster, shared by WMS lock users.
    pub fn priority_booster(&self) -> &WindowManagerThreadPriorityBooster {
        &self.priority_booster
    }
}

/// Active use of WindowManagerService first evaluates this one class initializer.
/// Neither static property is re-read when device configuration later changes.
fn initialize_class() -> Result<&'static WindowManagerClassState, &'static str> {
    CLASS.get_or_init(|| {
        let pid = unsafe { libc::getpid() };
        let uid = unsafe { libc::getuid() } as i32;
        let shell_transitions_enabled = native_framework::native_system_properties::get_boolean(
            "persist.wm.debug.shell_transit", true).map_err(|error| error.to_string())?;
        let fixed_rotation_transform_enabled = native_framework::native_system_properties::get_boolean(
            "persist.wm.fixed_rotation_transform", true).map_err(|error| error.to_string())?;
        let priority_booster = WindowManagerThreadPriorityBooster::new()
            .map_err(|error| error.to_string())?;
        Ok(WindowManagerClassState { pid, uid, shell_transitions_enabled,
            fixed_rotation_transform_enabled, priority_booster })
    }).as_ref().map_err(String::as_str)
}

/// The original `main` call owns its five evaluated arguments while it constructs the
/// default DisplayWindowSettingsProvider. The Surface factories are stateless Java method
/// references and are consumed when the later DisplayThread constructor asks for them.
#[allow(dead_code)] // The DisplayThread constructor consumes this same retained call state.
pub(super) struct MainPrefix<C, I, P, A> {
    context: C,
    input_manager: I,
    show_boot_messages: bool,
    policy: P,
    activity_task_manager: A,
    display_window_settings_provider: DisplayWindowSettingsProvider,
}

/// Failures preserve the original class-initialization versus provider-I/O boundary.
#[derive(Debug)]
pub(super) enum MainError {
    /// WMS class initialization failed before its `main` body was entered.
    ClassInitialization(&'static str),
    /// DisplayWindowSettingsProvider's constructor or its AtomicFile reads failed.
    DisplaySettings(io::Error),
}

impl fmt::Display for MainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClassInitialization(error) => write!(formatter, "WMS class initialization: {error}"),
            Self::DisplaySettings(error) => write!(formatter, "WMS display settings: {error}"),
        }
    }
}
impl Error for MainError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self { Self::ClassInitialization(_) => None, Self::DisplaySettings(error) => Some(error) }
    }
}

/// Entry after SystemServer has evaluated all arguments: initialize WMS statics, then enter
/// WMS.main's original provider constructor before posting to DisplayThread.
pub(super) fn begin_main<C, I, P, A>(context: C, input_manager: I, show_boot_messages: bool,
    policy: P, activity_task_manager: A) -> Result<MainPrefix<C, I, P, A>, MainError> {
    initialize_class().map_err(MainError::ClassInitialization)?;
    let display_window_settings_provider = DisplayWindowSettingsProvider::construct()
        .map_err(MainError::DisplaySettings)?;
    Ok(MainPrefix { context, input_manager, show_boot_messages, policy,
        activity_task_manager, display_window_settings_provider })
}
