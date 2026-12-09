// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/PhoneWindowManager.java
// Copyright (C) 2006 The Android Open Source Project

//! Android 14 PhoneWindowManager's implicit constructor and its retained policy state.
//!
//! This constructor runs as WMS.main's fourth argument, before WMS class initialization.
//! The Java field initializers do not register the HDMI observer, Binder VR listener,
//! broadcasts, or Handler callbacks. Those operations belong to `init` and later policy
//! methods and must use the same retained owner; constructing this value is not readiness.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
use native_framework::native_log_decelerate_interpolator::LogDecelerateInterpolator;
use native_framework::native_accessibility_shortcut_controller::AccessibilityShortcutController;
#[cfg(native_services_image)]
use crate::native_activity_task_manager::{
    ActivityTaskManagerLocalServiceLease as ActivityTaskManagerInternal, SleepTokenAcquirer,
};
#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::{ActivityTaskManagerInternal, SleepTokenAcquirer};
use native_framework::native_content_settings_client::{NativeAccessibilityShortcutSettingsClient,
    NativePolicySettingsClient, SettingsNamespace};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextVibrator};
use native_framework::native_bundle_object::BundleReference;
use native_framework::native_configuration::Configuration;
use native_framework::native_display_client::Display;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler};
use native_framework::native_local_services::{self, DuplicateService, LocalService};
use binder::FromIBinder;
use crate::wallpaper::WallpaperManagerService;
use crate::window_manager::window_manager_local_service::WindowManagerInternal;
use crate::native_input_configuration::InputManagerInternal;
use native_framework::native_intent::{ComponentName, Intent, IntentFilter};
use native_framework::native_power_manager_client::PowerWakeLock;
use native_framework::native_lock_pattern_utils_constructor::LockPatternUtils;
use native_monitor_client::Monitor;
use native_framework::native_metrics_logger_client::MetricsLogger;
use native_framework::native_vibration_attributes::VibrationAttributes;
use native_framework::native_uevent_owner::UEventObserver;
use native_framework::native_strictmode_runtime::NativeStrictMode;
use once_cell::sync::OnceCell;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::collections::{BTreeMap, BTreeSet};

mod resources { include!(concat!(env!("OUT_DIR"), "/phone_window_policy_resource_ids.rs")); }
mod policy_handler;
mod modifier_shortcut_manager;
mod global_key_manager;
mod side_fps_event_handler;
mod key_combination_manager;
mod single_key_gesture_detector;
mod policy_app_transition_listener;
pub use policy_app_transition_listener::PolicyAppTransitionListener;
mod keyguard_service_delegate;
mod keyguard_service_wrapper;
mod settings_observer;
mod wake_gesture_listener;
mod display_fold_duration_logger;
mod display_fold_controller;
mod window_layer_policy;
mod motion_policy;
mod key_policy;
mod power_key;
mod haptic_feedback;
mod home_key;
use policy_handler::PolicyHandler;
use modifier_shortcut_manager::ModifierShortcutManager;
use global_key_manager::GlobalKeyManager;
use side_fps_event_handler::SideFpsEventHandler;
use key_combination_manager::{CombinationAction, KeyCombinationManager,
    TwoKeysCombinationRule};
use single_key_gesture_detector::{SingleKeyAction, SingleKeyGestureDetector, SingleKeyRule};
use keyguard_service_delegate::KeyguardServiceDelegate;
use settings_observer::SettingsObserver;
use wake_gesture_listener::WakeGestureListener;
use display_fold_controller::DisplayFoldController;

const LOCAL_SERVICE_NAME: &str = "com.android.server.policy.WindowManagerPolicy";
// android.view.KeyEvent key codes used by PhoneWindowManager's registered rules.
const KEYCODE_BACK: i32 = 4;
const KEYCODE_DPAD_DOWN: i32 = 20;
const KEYCODE_DPAD_CENTER: i32 = 23;
const KEYCODE_VOLUME_UP: i32 = 24;
const KEYCODE_VOLUME_DOWN: i32 = 25;
const KEYCODE_POWER: i32 = 26;
const KEYCODE_STEM_PRIMARY: i32 = 264;

// The anonymous mDockReceiver is allocated with the Policy object, before init's receiver
// registration. Its eventual callback must reach the same Policy Arc and WMS DisplayPolicy;
// until B publishes that consumer this original field is intentionally never registered.
struct DockReceiver {
    policy: Arc<Mutex<Option<Weak<PhoneWindowManager>>>>,
}

struct MultiuserReceiver {
    policy: Arc<Mutex<Option<Weak<PhoneWindowManager>>>>,
}

impl NativeBroadcastReceiver for MultiuserReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some("android.intent.action.USER_SWITCHED") {
            return Ok(());
        }
        let policy = self.policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(||
                ReceiverCallbackError::Diagnostic("Policy user receiver has no live owner".to_owned()))?;
        // The original anonymous receiver tickles the existing observer synchronously;
        // USER_CURRENT remains a Settings provider operation, not this Intent's user extra.
        let observer = policy.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        observer.on_change()?;
        let rotation = policy.default_display_rotation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        rotation.on_user_switch()?;
        policy.window_manager_funcs()?.on_user_switched()?;
        Ok(())
    }
}

impl NativeBroadcastReceiver for DockReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let policy = self.policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(||
                ReceiverCallbackError::Diagnostic("Policy dock receiver has no live owner".to_owned()))?;
        if delivery.intent.action.as_deref() == Some("android.intent.action.DOCK_EVENT") {
            // Intent.getIntExtra supplies 0 only when the EXTRA_DOCK_STATE key is absent.
            let dock_state = delivery.intent.extra_dock_state.unwrap_or(0);
            let display_policy = policy.default_display_policy.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| ReceiverCallbackError::Diagnostic(
                    "Policy dock receiver has no default DisplayPolicy".to_owned()))?;
            display_policy.set_dock_mode(dock_state);
        } else {
            match native_framework::native_ui_mode_manager_interface::get_current_mode_type_live() {
                Ok(mode) => policy.init_state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).ui_mode = mode,
                Err(error) if error.is_remote_method_exception() => {
                    // Original catch(RemoteException) leaves mUiMode unchanged, then rotates.
                }
                Err(error) => return Err(ReceiverCallbackError::Diagnostic(error.to_string())),
            }
        }
        let funcs = policy.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .funcs.as_ref().and_then(Weak::upgrade).ok_or_else(||
                ReceiverCallbackError::Diagnostic(
                    "Policy dock receiver ran without its live WindowManagerFuncs owner".to_owned()))?;
        funcs.update_rotation(true, false).map_err(ReceiverCallbackError::Original)?;
        let rotation = policy.default_display_rotation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| ReceiverCallbackError::Diagnostic(
                "Policy dock receiver has no default DisplayRotation".to_owned()))?;
        rotation.update_orientation_listener()
            .map_err(ReceiverCallbackError::Original)
    }
}

/// WMS's original WindowManagerFuncs receiver. WMS implements this on its same retained
/// instance; Policy never constructs a replacement WMS or host-local command proxy.
pub trait WindowManagerFuncs: Send + Sync + 'static {
    /// Stops app switches through the original ATMS admission state.
    fn stop_app_switches_for_home(&self) -> Result<(), CallbackFailure>;
    /// Closes original system dialogs for the Home key on the Policy Handler.
    fn close_system_dialogs_for_home_key(&self) -> Result<(), CallbackFailure>;
    /// Starts the original Home on this display as its assigned user.
    fn start_home_on_display_from_key(&self, display_id: i32) -> Result<(), CallbackFailure>;
    /// Original WindowManagerFuncs.enableScreenIfNeeded after the completed Policy barrier.
    fn enable_screen_if_needed(&self) -> Result<(), CallbackFailure>;
    /// Original InputManagerService camera switch read, not a cached Policy default.
    fn get_camera_lens_cover_state(&self) -> Result<i32, CallbackFailure>;
    /// Original local getLidState reads the same WMS InputManagerService switch state.
    fn get_lid_state(&self) -> Result<i32, CallbackFailure>;
    /// Original updateRotation(alwaysSendConfiguration, forceRelayout).
    fn update_rotation(&self, always_send_configuration: bool, force_relayout: bool)
        -> Result<(), CallbackFailure>;
    /// Original onUserSwitched updates system-UI settings, then resets every display policy.
    fn on_user_switched(&self) -> Result<(), CallbackFailure>;
    /// Original lockDeviceNow invoked by the lid behavior's LOCK branch.
    fn lock_device_now(&self) -> Result<(), CallbackFailure>;
    /// Captures enabled task snapshots before the original screen-off callback.
    fn screen_turning_off(&self, display_id: i32, listener: Arc<dyn ScreenOffListener>)
        -> Result<(), CallbackFailure>;
    /// KeyguardStateMonitor.StateCallback.onTrustedChanged on the same WMS instance.
    fn notify_keyguard_trusted_changed(&self) -> Result<(), CallbackFailure>;
    /// KeyguardStateMonitor.StateCallback.onShowingChanged on the same WMS instance.
    fn on_keyguard_showing_and_not_occluded_changed(&self) -> Result<(), CallbackFailure>;
    /// Original default-display app-transition state used by the keyguard unoccluding gate.
    fn is_app_transition_state_idle(&self) -> Result<bool, CallbackFailure>;
    /// Original notification of actual per-display immersive power gestures.
    fn on_power_key_down(&self, screen_on: bool) -> Result<(), CallbackFailure>;
    /// Original DisplayPolicy.onUserActivityEventTouch for the default display.
    fn on_user_activity_event_touch(&self) -> Result<(), CallbackFailure>;
}
/// Reached member of the original WindowManagerPolicy.WindowState interface.
/// The caller supplies the actual WM window, not a package/PID lookup substitute.
pub trait PolicyWindowState: Send + Sync {
    /// Original WindowState owning package, retaining nullable Java String units.
    fn owning_package(&self) -> Option<Vec<u16>>;
}

/// Injector.getGlobalActionsFactory captures the same Context and WMS funcs but does not
/// construct GlobalActions until a later showGlobalActions call.
#[allow(dead_code)]
struct GlobalActionsFactory {
    context: NativeApplicationContext,
    funcs: Weak<dyn WindowManagerFuncs>,
}

#[allow(dead_code)]
struct PolicyInitState {
    context: Option<NativeApplicationContext>,
    funcs: Option<Weak<dyn WindowManagerFuncs>>,
    window_manager_internal: Option<Arc<WindowManagerInternal>>,
    activity_manager_internal: Option<ActivityManagerInternal>,
    activity_task_manager_internal: Option<ActivityTaskManagerInternal>,
    input_manager_internal: Option<InputManagerInternal>,
    dream_manager_internal: Option<Arc<crate::native_dream_manager_service::internal::DreamManagerInternal>>,
    power_manager_internal: Option<crate::native_power::PowerManagerInternal>,
    app_ops_manager: Option<native_framework::native_context_impl::NativeContextAppOpsManager>,
    sensor_privacy_manager: Option<native_framework::SensorPrivacyManager>,
    display_manager: Option<native_framework::native_context_impl::NativeContextDisplayManager>,
    display_manager_internal: Option<crate::display_service::local_service::DisplayManagerInternal>,
    user_manager_internal: Option<native_user_manager_internal_client::UserManagerInternal>,
    package_manager: Option<native_framework::native_context_impl::NativeContextPackageManager>,
    has_feature_watch: bool,
    has_feature_leanback: bool,
    has_feature_auto: bool,
    has_feature_hdmi_cec: bool,
    accessibility_shortcut_controller: Option<Arc<AccessibilityShortcutController>>,
    global_actions_factory: Option<Arc<GlobalActionsFactory>>,
    lock_pattern_utils: Option<LockPatternUtils>,
    logger: Option<MetricsLogger>,
    screen_off_sleep_token_acquirer: Option<Arc<SleepTokenAcquirer>>,
    wake_on_dpad_key_press: bool,
    wake_on_assist_key_press: bool,
    wake_on_back_key_press: bool,
    burn_in_protection_enabled: bool,
    burn_in_protection_dev_mode: bool,
    handler: Option<PolicyHandler>,
    wake_gesture_listener: Option<Arc<WakeGestureListener>>,
    settings_observer: Option<Arc<SettingsObserver>>,
    modifier_shortcut_manager: Option<ModifierShortcutManager>,
    display_fold_controller: Option<Arc<DisplayFoldController>>,
    accessibility_manager: Option<native_framework::AccessibilityManager>,
    vibrator: Option<NativeContextVibrator>,
    safe_mode_enabled_vibe_pattern: Option<Vec<i64>>,
    global_key_manager: Option<GlobalKeyManager>,
    pending_keyguard_occluded: bool,
    keyguard_occluded_changed: bool,
    keyguard_drawn_timeout: i32,
    keyguard_delegate: Option<Arc<KeyguardServiceDelegate>>,
    key_combination_manager: Option<Arc<KeyCombinationManager>>,
    single_key_gesture_detector: Option<Arc<Mutex<SingleKeyGestureDetector>>>,
    side_fps_event_handler: Option<Arc<SideFpsEventHandler>>,
    ui_mode: i32,
    home_intent: Option<Intent>,
    enable_car_dock_home_capture: bool,
    car_dock_intent: Option<Intent>,
    desk_dock_intent: Option<Intent>,
    vr_headset_home_intent: Option<Intent>,
    power_manager: Option<native_framework::native_context_impl::NativeContextPowerManager>,
    broadcast_wake_lock: Option<PowerWakeLock>,
    power_key_wake_lock: Option<Arc<PowerWakeLock>>,
    enable_shift_menu_bug_reports: bool,
    have_built_in_keyboard: bool,
    lid_keyboard_accessibility: i32,
    lid_navigation_accessibility: i32,
    allow_theater_mode_wake_from_key: bool,
    allow_theater_mode_wake_from_power_key: bool,
    allow_theater_mode_wake_from_motion: bool,
    allow_theater_mode_wake_from_motion_when_not_dreaming: bool,
    allow_theater_mode_wake_from_camera_lens: bool,
    allow_theater_mode_wake_from_lid_switch: bool,
    allow_theater_mode_wake_from_wake_gesture: bool,
    go_to_sleep_on_button_press_theater_mode: bool,
    support_long_press_power_when_non_interactive: bool,
    long_press_on_back_behavior: i32,
    short_press_on_power_behavior: i32,
    double_press_on_power_behavior: i32,
    power_double_press_target_activity: Option<ComponentName>,
    triple_press_on_power_behavior: i32,
    short_press_on_sleep_behavior: i32,
    allow_start_activity_for_long_press_on_power_during_setup: bool,
    haptic_text_handle_enabled: bool,
    use_tv_routing: bool,
    handle_volume_keys_in_wm: bool,
    wake_up_to_last_state_timeout: i32,
    search_key_behavior: i32,
    search_key_target_activity: Option<ComponentName>,
    long_press_on_home_behavior: i32,
    double_tap_on_home_behavior: i32,
    short_press_on_window_behavior: i32,
    short_press_on_stem_primary_behavior: i32,
    long_press_on_stem_primary_behavior: i32,
    double_press_on_stem_primary_behavior: i32,
    triple_press_on_stem_primary_behavior: i32,
    endcall_behavior: i32,
    incall_power_behavior: i32,
    incall_back_behavior: i32,
    system_navigation_keys_enabled: bool,
    wake_gesture_enabled_setting: bool,
    lock_screen_timeout: i32,
    has_soft_input: bool,
    long_press_on_power_behavior: i32,
    very_long_press_on_power_behavior: i32,
    long_press_on_power_assistant_timeout_ms: i64,
    power_vol_up_behavior: i32,
    ringer_toggle_chord: i32,
    power_button_suppression_delay_millis: i32,
    stylus_buttons_enabled: bool,
}

impl PolicyInitState {
    fn new() -> Self {
        Self { context: None, funcs: None, window_manager_internal: None,
            activity_manager_internal: None, activity_task_manager_internal: None,
            input_manager_internal: None, dream_manager_internal: None,
            power_manager_internal: None, app_ops_manager: None,
            sensor_privacy_manager: None, display_manager: None,
            display_manager_internal: None, user_manager_internal: None, package_manager: None,
            has_feature_watch: false, has_feature_leanback: false, has_feature_auto: false,
            has_feature_hdmi_cec: false, accessibility_shortcut_controller: None,
            global_actions_factory: None, lock_pattern_utils: None, logger: None,
            screen_off_sleep_token_acquirer: None,
            wake_on_dpad_key_press: false, wake_on_assist_key_press: false,
            wake_on_back_key_press: false, burn_in_protection_enabled: false,
            burn_in_protection_dev_mode: false, handler: None,
            wake_gesture_listener: None, settings_observer: None,
            modifier_shortcut_manager: None, display_fold_controller: None,
            accessibility_manager: None, vibrator: None,
            safe_mode_enabled_vibe_pattern: None,
            global_key_manager: None,
            pending_keyguard_occluded: false, keyguard_occluded_changed: false,
            keyguard_drawn_timeout: 0, keyguard_delegate: None,
            key_combination_manager: None, single_key_gesture_detector: None,
            side_fps_event_handler: None,
            ui_mode: 0, home_intent: None, enable_car_dock_home_capture: true,
            car_dock_intent: None, desk_dock_intent: None, vr_headset_home_intent: None,
            power_manager: None, broadcast_wake_lock: None, power_key_wake_lock: None,
            enable_shift_menu_bug_reports: false, have_built_in_keyboard: false,
            lid_keyboard_accessibility: 0,
            lid_navigation_accessibility: 0,
            allow_theater_mode_wake_from_key: false,
            allow_theater_mode_wake_from_power_key: false,
            allow_theater_mode_wake_from_motion: false,
            allow_theater_mode_wake_from_motion_when_not_dreaming: false,
            allow_theater_mode_wake_from_camera_lens: false,
            allow_theater_mode_wake_from_lid_switch: false,
            allow_theater_mode_wake_from_wake_gesture: false,
            go_to_sleep_on_button_press_theater_mode: false,
            support_long_press_power_when_non_interactive: false,
            long_press_on_back_behavior: 0, short_press_on_power_behavior: 0,
            double_press_on_power_behavior: 0,
            power_double_press_target_activity: None, triple_press_on_power_behavior: 0,
            short_press_on_sleep_behavior: 0,
            allow_start_activity_for_long_press_on_power_during_setup: false,
            haptic_text_handle_enabled: false,
            use_tv_routing: false,
            handle_volume_keys_in_wm: false, wake_up_to_last_state_timeout: 0,
            search_key_behavior: 0, search_key_target_activity: None,
            long_press_on_home_behavior: 0, double_tap_on_home_behavior: 0,
            short_press_on_window_behavior: 0,
            short_press_on_stem_primary_behavior: 0, long_press_on_stem_primary_behavior: 0,
            double_press_on_stem_primary_behavior: 0, triple_press_on_stem_primary_behavior: 0,
            endcall_behavior: 0, incall_power_behavior: 0, incall_back_behavior: 0,
            system_navigation_keys_enabled: false, wake_gesture_enabled_setting: false,
            lock_screen_timeout: 0, has_soft_input: false,
            long_press_on_power_behavior: 0, very_long_press_on_power_behavior: 0,
            long_press_on_power_assistant_timeout_ms: 0, power_vol_up_behavior: 0,
            ringer_toggle_chord: 0, power_button_suppression_delay_millis: 800,
            stylus_buttons_enabled: true }
    }
}

/// The three original static `VibrationAttributes.createForUsage` values. They
/// are class state, not copies owned by each PhoneWindowManager instance.
pub struct PhoneWindowManagerClassState {
    /// TOUCH_VIBRATION_ATTRIBUTES.
    pub touch_vibration_attributes: VibrationAttributes,
    /// PHYSICAL_EMULATION_VIBRATION_ATTRIBUTES.
    pub physical_emulation_vibration_attributes: VibrationAttributes,
    /// HARDWARE_FEEDBACK_VIBRATION_ATTRIBUTES.
    pub hardware_feedback_vibration_attributes: VibrationAttributes,
}

static CLASS: OnceCell<PhoneWindowManagerClassState> = OnceCell::new();

/// PhoneWindowManager's retained DisplayPolicy identity from DisplayRotation, not a copied
/// policy snapshot. The implementation remains with the original WMS DisplayPolicy owner.
pub trait DefaultDisplayPolicy: Send + Sync + 'static {
    /// Original mAwake writer on this same display policy.
    fn set_awake(&self, value: bool) -> Result<(), CallbackFailure>;
    /// Reads this same display's nullable ScreenOnListener, retaining its actual allocation.
    fn screen_on_listener(&self) -> Option<Arc<dyn ScreenOnListener>>;
    /// Original screenTurnedOn(listener), resetting both draw gates in the same owner.
    fn screen_turning_on(&self, listener: Option<Arc<dyn ScreenOnListener>>);
    /// Clears the current draw gates and retires the last screen-on listener.
    fn screen_turned_off(&self);
    /// Original guard and mKeyguardDrawComplete publication under the DP monitor.
    fn finish_keyguard_drawn(&self) -> bool;
    /// Original guard and mWindowManagerDrawComplete publication.
    fn finish_windows_drawn(&self) -> bool;
    /// Original all-gates check, mScreenOnFully publication and listener clearing.
    fn finish_screen_turning_on(&self) -> Result<bool, CallbackFailure>;
    /// Retains the original volatile DisplayPolicy.mLidState value.
    fn set_lid_state(&self, lid_state: i32);
    /// Reads that same retained lid state for PhoneWindowManager.isHidden.
    fn lid_state(&self) -> i32;
    /// Reads the original default DisplayPolicy.mAwake, not WMS display readiness.
    fn is_awake(&self) -> bool;
    /// Reads this default DisplayPolicy's live mScreenOnEarly, not display readiness.
    fn is_screen_on_early(&self) -> bool;
    /// Reads the same live completion gate after Keyguard and window draw barriers.
    fn is_screen_on_fully(&self) -> bool;
    /// Same volatile DisplayPolicy.mKeyguardDrawComplete observed by boot animation dismissal.
    fn is_keyguard_draw_complete(&self) -> bool;
    /// Original DisplayPolicy.setDockMode retains the live dock mode on this object.
    fn set_dock_mode(&self, dock_mode: i32);
    /// Original setHdmiPlugged stores the state, rotates, then sends the sticky Intent.
    fn set_hdmi_plugged(&self, plugged: bool, force: bool) -> Result<(), CallbackFailure>;
}

/// Original WindowManagerPolicy.ScreenOnListener, supplied by the actual DisplayPower owner.
pub trait ScreenOnListener: Send + Sync {
    /// May fail with the original Throwable; Policy does not manufacture a drawn acknowledgement.
    fn on_screen_on(&self) -> Result<(), CallbackFailure>;
}
/// Original WindowManagerPolicy.ScreenOffListener supplied by the DisplayPower owner.
pub trait ScreenOffListener: Send + Sync {
    /// Enqueues the unblock for this exact pending DPC request.
    fn on_screen_off(&self) -> Result<(), CallbackFailure>;
}

/// The original nullable boot ProgressDialog; its positive creation path is separate.
pub trait BootMessageDialog: Send + Sync {
    /// Original Dialog.dismiss before Policy clears its field.
    fn dismiss(&self) -> Result<(), CallbackFailure>;
}

struct KeyguardDrawn(Weak<PhoneWindowManager>);
impl keyguard_service_delegate::DrawnListener for KeyguardDrawn {
    fn on_drawn(&self) -> Result<(), CallbackFailure> {
        let policy = self.0.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Keyguard drawn enclosing Policy retired")))?;
        policy.send_policy_message(5, 0)
    }
}

/// PhoneWindowManager's retained default DisplayRotation identity. Its policy getter returns
/// the same Arc stored by the corresponding WMS DisplayContent.
pub trait DefaultDisplayRotation: Send + Sync + 'static {
    /// Original DisplayRotation.getDisplayPolicy, evaluated after storing the rotation field.
    fn display_policy(&self) -> Result<Arc<dyn DefaultDisplayPolicy>, String>;
    /// The dock receiver invokes this after WMS.updateRotation on the same display.
    fn update_orientation_listener(&self) -> Result<(), CallbackFailure>;
    /// Original onUserSwitch invokes the same nullable SettingsObserver, synchronously.
    fn on_user_switch(&self) -> Result<(), CallbackFailure>;
}

/// The narrow original DisplayContentInfo argument of setDefaultDisplay; WMS implements this
/// on the actual default DisplayContent, not an ATMS or host-local projection.
pub trait DefaultDisplayContentInfo: Send + Sync + 'static {
    /// Returns the Display held by this same DisplayContent.
    fn display(&self) -> Result<Display, String>;
    /// Returns its one DisplayRotation Arc.
    fn display_rotation(&self) -> Result<Arc<dyn DefaultDisplayRotation>, String>;
}

/// Active use of the policy class creates its three immutable attributes once.
pub fn initialize_class() -> &'static PhoneWindowManagerClassState {
    CLASS.get_or_init(|| PhoneWindowManagerClassState {
        touch_vibration_attributes: VibrationAttributes::create_for_usage(18),
        physical_emulation_vibration_attributes: VibrationAttributes::create_for_usage(34),
        hardware_feedback_vibration_attributes: VibrationAttributes::create_for_usage(50),
    })
}

/// Original nonzero/default-sentinel fields. Other Java field allocations are
/// local VM objects until their policy method or registration is reached.
#[derive(Debug)]
pub struct InitialPolicyState {
    /// mNavBarVirtualKeyHapticFeedbackEnabled.
    pub nav_bar_virtual_key_haptic_feedback_enabled: AtomicBool,
    /// mPendingWakeKey = PENDING_KEY_NULL.
    pub pending_wake_key: i32,
    /// mCameraLensCoverState = CAMERA_LENS_COVER_ABSENT.
    pub camera_lens_cover_state: i32,
    /// mStylusButtonsEnabled; overwritten by the Settings observer.
    pub stylus_buttons_enabled: bool,
    /// mRingerToggleChord = VOLUME_HUSH_OFF.
    pub ringer_toggle_chord: i32,
    /// Live volatile mTopFocusedDisplayId, initially Display.INVALID_DISPLAY.
    pub top_focused_display_id: AtomicI32,
    /// mPowerButtonSuppressionDelayMillis.
    pub power_button_suppression_delay_millis: i32,
    /// mKeyguardDrawnTimeout.
    pub keyguard_drawn_timeout_millis: i32,
}

/// One policy object, not a host-owned policy cache. Locks remain distinct:
/// `mLock`, `mServiceAcquireLock`, and the `mScreenLockTimeout` monitor have
/// separate Java identities and different call/lock-order contracts.
#[allow(dead_code)] // Later original policy methods consume these retained constructor fields.
pub struct PhoneWindowManager {
    lock: Monitor,
    service_acquire_lock: Monitor,
    log_decelerate_interpolator: LogDecelerateInterpolator,
    screen_lock_timeout_lock: Monitor,
    screen_lock_state: Mutex<ScreenLockState>,
    initial: InitialPolicyState,
    safe_mode: AtomicBool,
    camera_lens_cover_state: AtomicI32,
    boot_animation_dismissable: AtomicBool,
    // Original mKeyguardDrawnOnce, guarded by the same mLock as its draw callback.
    keyguard_drawn_once: AtomicBool,
    // Original mLockAfterAppTransitionFinished, guarded by mLock.
    lock_after_app_transition_finished: AtomicBool,
    keyguard_bound: AtomicBool,
    system_booted: AtomicBool,
    pending_wake_key: AtomicI32,
    power_key_handled: AtomicBool,
    preloaded_recent_apps: AtomicBool,
    recents_visible: AtomicBool,
    home_button_handlers: Mutex<BTreeMap<i32, home_key::DisplayHomeButtonHandler>>,
    recent_apps_held_modifiers: AtomicI32,
    status_bar_manager_internal: Mutex<Option<crate::native_statusbar::internal::StatusBarManagerInternal>>,
    fallback_actions: Mutex<BTreeMap<i32, (i32, i32)>>,
    system_ready: AtomicBool,
    camera_gesture_triggered: AtomicBool,
    camera_gesture_triggered_during_sleep: AtomicBool,
    boot_message_needs_hiding: AtomicBool,
    boot_message_dialog: Mutex<Option<Arc<dyn BootMessageDialog>>>,
    screen_on_listeners: Mutex<BTreeMap<i32, Option<Arc<dyn ScreenOnListener>>>>,
    wallpaper_manager_internal: Mutex<Option<Arc<WallpaperManagerService>>>,
    vr_manager_internal: Mutex<Option<Arc<LocalService>>>,
    ui_mode_manager: Mutex<Option<binder::Strong<dyn native_framework::native_ui_mode_manager_interface::UiModeManagerBinder>>>,
    autofill_manager_internal: Mutex<Option<LocalService>>,
    gesture_launcher_service: Mutex<Option<LocalService>>,
    #[allow(dead_code)] // Original volatile default-display power state; power-key readers are separate.
    requested_or_sleeping_default_display: AtomicBool,
    // Original volatile mDismissImeOnBackKeyPressed, shared with back-key interception.
    dismiss_ime_on_back_key_pressed: AtomicBool,
    // Original volatile global-device sleep state, separate from default-display readiness.
    device_going_to_sleep: AtomicBool,
    init_state: Mutex<PolicyInitState>,
    dock_receiver: NativeBroadcastReceiverObject,
    dock_receiver_policy: Arc<Mutex<Option<Weak<PhoneWindowManager>>>>,
    multiuser_receiver: NativeBroadcastReceiverObject,
    hdmi_observer: Mutex<UEventObserver>,
    default_display: Mutex<Option<Display>>,
    default_display_rotation: Mutex<Option<Arc<dyn DefaultDisplayRotation>>>,
    default_display_policy: Mutex<Option<Arc<dyn DefaultDisplayPolicy>>>,
}

/// Policy's original per-display lockscreen allowance and independent timeout monitor state.
struct ScreenLockState {
    allowed_displays: BTreeSet<i32>,
    lock_now_pending: bool,
    timer_active: bool,
    callback: CallbackToken,
    options: Option<BundleReference>,
}

impl PhoneWindowManager {
    pub(in crate::native_phone_window_manager) fn on_app_transition_cancelled(&self, keyguard_going_away_cancelled: bool)
        -> Result<(), CallbackFailure> {
        let redo = self.apply_keyguard_occlusion_change()?;
        if redo == 0 && keyguard_going_away_cancelled {
            self.start_keyguard_exit_animation(
                native_framework::native_system_clock_client::uptime_millis())?;
        }
        let _lock = self.lock.enter();
        self.lock_after_app_transition_finished.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Original init listener: read and clear the request under the policy lock
    /// before reentering the lockNow path.
    pub(in crate::native_phone_window_manager) fn on_app_transition_finished(&self) -> Result<(), CallbackFailure> {
        {
            let _lock = self.lock.enter();
            if !self.lock_after_app_transition_finished.load(Ordering::Relaxed) {
                return Ok(());
            }
            self.lock_after_app_transition_finished.store(false, Ordering::Relaxed);
        }
        self.lock_now(None)
    }
    /// Original setTopFocusedDisplay assigns this Policy's one volatile field.
    pub fn set_top_focused_display(&self, display_id: i32) {
        self.initial.top_focused_display_id.store(display_id, Ordering::SeqCst);
    }

    /// Original isScreenOn reads the constructor-retained default DisplayPolicy live value.
    pub fn is_screen_on(&self) -> Result<bool, CallbackFailure> {
        let display = self.default_display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(display.is_screen_on_early())
    }

    /// Original okToAnimate preserves ignoreScreenOn's short circuit before the sleep read.
    pub fn ok_to_animate(&self, ignore_screen_on: bool) -> Result<bool, CallbackFailure> {
        Ok((ignore_screen_on || self.is_screen_on()?)
            && !self.device_going_to_sleep.load(Ordering::SeqCst))
    }

    /// The original ignoreScreenOn=true branch does not dereference DisplayPolicy.
    pub fn ok_to_animate_ignoring_screen_on(&self) -> bool {
        !self.device_going_to_sleep.load(Ordering::SeqCst)
    }

    /// Original Notifier userActivity call, on the same Policy object. Only
    /// default-display TOUCH enters the display-policy doze-animation branch.
    pub fn user_activity(&self, group: i32, event: i32) -> Result<(), CallbackFailure> {
        if group == 0 && event == 2 {
            self.window_manager_funcs()?.on_user_activity_event_touch()?;
        }
        let _monitor = self.screen_lock_timeout_lock.enter();
        let active = {
            let state = self.screen_lock_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.timer_active.then_some(state.callback)
        };
        if let Some(token) = active {
            let handler = self.policy_handler()?;
            handler.handler().remove_callbacks(token, None);
            self.post_screen_lock_timeout(&handler, self.screen_lock_timeout_ms(), token)?;
        }
        Ok(())
    }

    /// Original Notifier global sleep-start callback; not the per-display sleep flag.
    pub fn started_going_to_sleep_global(&self, _reason: i32) {
        self.device_going_to_sleep.store(true, Ordering::SeqCst);
    }

    /// Original Notifier global sleep-finish callback clears that same volatile field.
    pub fn finished_going_to_sleep_global(&self, _reason: i32) {
        self.device_going_to_sleep.store(false, Ordering::SeqCst);
    }

    /// Original checkAddPermission's type and internal-window permission preflight.
    /// Nullable/raw package units are retained for the alert-window AppOps/PM suffix.
    pub fn check_add_permission(&self, window_type: i32, rounded_corner_overlay: bool,
        _package: Option<&[u16]>, out_app_op: &mut [i32; 1])
        -> Result<i32, CallbackFailure> {
        let internal_permission = || -> Result<bool, CallbackFailure> {
            let context = self.init_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).context.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            context.check_calling_or_self_permission("android.permission.INTERNAL_SYSTEM_WINDOW")
                .map(|result| result == 0)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        };
        if rounded_corner_overlay && !internal_permission()? { return Ok(-8); }
        out_app_op[0] = -1;
        if !((1..=99).contains(&window_type) || (1000..=1999).contains(&window_type)
            || (2000..=2999).contains(&window_type)) { return Ok(-10); }
        if !(2000..=2999).contains(&window_type) { return Ok(0); }
        if !matches!(window_type, 2002 | 2003 | 2006 | 2007 | 2010 | 2038) {
            match window_type {
                2005 => { out_app_op[0] = 45; return Ok(0); },
                2011 | 2013 | 2037 | 2030 | 2031 | 2032 | 2035 | 2024 => return Ok(0),
                _ => return Ok(if internal_permission()? { 0 } else { -8 }),
            }
        }
        out_app_op[0] = 24;
        let uid = native_framework::native_binder_process::calling_uid();
        if native_framework::native_user_handle::get_app_id(uid as i32) == 1000 { return Ok(0); }
        // There is no system-alert writer in this selected Home path. The actual
        // nullable UTF16 Package/attribution/AppOps overload is not yet paired;
        // this is an unfinished positive branch, not ADD_PERMISSION_DENIED or
        // a fabricated package, mode, permission or successful token.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "PhoneWindowManager alert-window Package/AppOps suffix is not paired")))
    }

    /// WMS LocalService's original assignment; no Handler or policy lock is added.
    pub fn set_dismiss_ime_on_back_key_pressed(&self, value: bool) {
        self.dismiss_ime_on_back_key_pressed.store(value, Ordering::SeqCst);
    }
    fn default_policy(&self) -> Result<Arc<dyn DefaultDisplayPolicy>, CallbackFailure> {
        self.default_display_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn policy_handler(&self) -> Result<PolicyHandler, CallbackFailure> {
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .handler.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn window_manager_funcs(&self) -> Result<Arc<dyn WindowManagerFuncs>, CallbackFailure> {
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .funcs.as_ref().and_then(Weak::upgrade).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "Policy WMS owner retired")))
    }

    fn cached_window_manager_internal(&self) -> Result<Arc<WindowManagerInternal>, CallbackFailure> {
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager_internal.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original isKeyguardHostWindow reads TYPE_NOTIFICATION_SHADE from the same attrs.
    pub fn is_keyguard_host_window(&self, window_type: i32) -> bool { window_type == 2040 }

    fn keyguard_delegate(&self) -> Option<Arc<KeyguardServiceDelegate>> {
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone()
    }

    fn send_policy_message(&self, what: i32, arg1: i32) -> Result<(), CallbackFailure> {
        let handler = self.policy_handler()?;
        let message = handler.obtain_message(what, arg1, 0)?;
        // Original sendMessage ignores false when the UiThread queue has quit.
        message.send_to_handler(&message.target().expect("Policy target")).map(|_| ())
    }

    fn handle_policy_message(self: &Arc<Self>, what: i32, arg1: i32)
        -> Result<(), CallbackFailure> {
        match what {
            5 => self.finish_keyguard_drawn(),
            6 => {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "WindowManager",
                    "Keyguard drawn timeout. Setting mKeyguardDrawComplete");
                self.finish_keyguard_drawn()
            },
            7 => {
                native_framework::native_trace_client::async_trace_end(1 << 5,
                    Some("waitForAllWindowsDrawn"), arg1);
                self.finish_windows_drawn(arg1)
            },
            11 => self.handle_hide_boot_message(),
            // Only messages admitted by existing Policy producers reach these arms; this
            // does not implement the still-unpaired input/global-actions message producers.
            _ => Ok(()),
        }
    }

    fn finish_keyguard_drawn(&self) -> Result<(), CallbackFailure> {
        if !self.default_policy()?.finish_keyguard_drawn() { return Ok(()); }
        {
            let _lock = self.lock.enter();
            if self.keyguard_delegate().is_some() {
                self.policy_handler()?.handler().remove_messages(6);
            }
        }
        native_framework::native_trace_client::async_trace_begin(1 << 5,
            Some("waitForAllWindowsDrawn"), -1);
        let message = self.policy_handler()?.obtain_message(7, -1, 0)?;
        self.cached_window_manager_internal()?
            .wait_for_all_windows_drawn(&message, 1000, -1)
    }

    fn get_keyguard_drawn_timeout(&self) -> Result<i64, CallbackFailure> {
        let boot_completed = crate::native_system_service::SystemServiceBootState::original_local_is_boot_completed()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if boot_completed {
            Ok(i64::from(self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .keyguard_drawn_timeout))
        } else { Ok(5000) }
    }

    fn report_screen_to_wallpaper(&self, display: i32, turning_on: bool)
        -> Result<(), CallbackFailure> {
        let service = {
            let mut slot = self.wallpaper_manager_internal.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if slot.is_none() {
                *slot = WallpaperManagerService::get_local_service();
            }
            slot.clone()
        };
        if let Some(service) = service {
            service.screen_event(display, turning_on)?;
        }
        Ok(())
    }

    /// Original screenTurningOn retains the supplied callback on the same DisplayPolicy,
    /// then admits actual Keyguard/WindowManager callbacks on the existing Policy UiH.
    pub fn screen_turning_on(self: &Arc<Self>, display: i32,
        listener: Option<Arc<dyn ScreenOnListener>>) -> Result<(), CallbackFailure> {
        self.report_screen_to_wallpaper(display, true)?;
        if display == 0 {
            native_framework::native_trace_client::async_trace_begin(1 << 5, Some("screenTurningOn"), 0);
            let acquirer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .screen_off_sleep_token_acquirer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            acquirer.release(0)?;
            self.default_policy()?.screen_turning_on(listener);
            self.boot_animation_dismissable.store(false, Ordering::Relaxed);
            let _lock = self.lock.enter();
            match self.keyguard_delegate() {
                Some(delegate) if delegate.has_keyguard() => {
                    let handler = self.policy_handler()?;
                    handler.handler().remove_messages(6);
                    handler.send_delayed(6, self.get_keyguard_drawn_timeout()?)?;
                    delegate.on_screen_turning_on(Arc::new(KeyguardDrawn(Arc::downgrade(self))))?;
                },
                _ => self.send_policy_message(5, 0)?,
            }
        } else {
            let previous = self.screen_on_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(display, listener);
            drop(previous);
            native_framework::native_trace_client::async_trace_begin(1 << 5,
                Some("waitForAllWindowsDrawn"), display);
            let message = self.policy_handler()?.obtain_message(7, display, 0)?;
            self.cached_window_manager_internal()?
                .wait_for_all_windows_drawn(&message, 1000, display)?;
        }
        Ok(())
    }

    /// Original screenTurnedOn reports wallpaper first, then the same Keyguard and VR owner.
    pub fn screen_turned_on(&self, display: i32) -> Result<(), CallbackFailure> {
        self.report_screen_to_wallpaper(display, false)?;
        if display != 0 { return Ok(()); }
        {
            let _lock = self.lock.enter();
            if let Some(delegate) = self.keyguard_delegate() { delegate.on_screen_turned_on()?; }
        }
        self.report_screen_state_to_vr_manager(true)
    }

    fn report_screen_state_to_vr_manager(&self, _screen_on: bool) -> Result<(), CallbackFailure> {
        let vr = self.vr_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if vr.is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "VrManagerInternal screen-state callback is not paired")));
        }
        Ok(())
    }

    /// DPC's original screen-off prefix. Snapshot work belongs to WMS.
    pub fn screen_turning_off(&self, display: i32, listener: Arc<dyn ScreenOffListener>)
        -> Result<(), CallbackFailure> {
        self.window_manager_funcs()?.screen_turning_off(display, listener)?;
        if display == 0 {
            self.requested_or_sleeping_default_display.store(true, Ordering::SeqCst);
            let _lock = self.lock.enter();
            if let Some(delegate) = self.keyguard_delegate() { delegate.on_screen_turning_off()?; }
        }
        Ok(())
    }

    /// DPC's original default-display confirmation. It does not report draw readiness.
    pub fn screen_turned_off(&self, display: i32, swapping: bool) -> Result<(), CallbackFailure> {
        if display != 0 { return Ok(()); }
        let acquirer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .screen_off_sleep_token_acquirer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        acquirer.acquire(display, swapping)?;
        self.requested_or_sleeping_default_display.store(false, Ordering::SeqCst);
        self.default_policy()?.screen_turned_off();
        {
            let _lock = self.lock.enter();
            if let Some(delegate) = self.keyguard_delegate() { delegate.on_screen_turned_off()?; }
        }
        let rotation = self.default_display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        rotation.update_orientation_listener()?;
        self.report_screen_state_to_vr_manager(false)
    }

    fn finish_windows_drawn(&self, display: i32) -> Result<(), CallbackFailure> {
        if display != 0 && display != -1 {
            let listener = self.screen_on_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&display).flatten();
            if let Some(listener) = listener { listener.on_screen_on()?; }
            return Ok(());
        }
        if !self.default_policy()?.finish_windows_drawn() { return Ok(()); }
        self.finish_screen_turning_on()
    }

    fn finish_screen_turning_on(&self) -> Result<(), CallbackFailure> {
        let rotation = self.default_display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        rotation.update_orientation_listener()?;
        let listener = self.default_policy()?.screen_on_listener();
        if !self.default_policy()?.finish_screen_turning_on()? { return Ok(()); }
        native_framework::native_trace_client::async_trace_end(1 << 5, Some("screenTurningOn"), 0);
        self.enable_screen(listener, true)
    }

    fn enable_screen(&self, listener: Option<Arc<dyn ScreenOnListener>>, report: bool)
        -> Result<(), CallbackFailure> {
        let awake = self.default_policy()?.is_awake();
        let enable = {
            let _lock = self.lock.enter();
            if !self.keyguard_drawn_once.load(Ordering::Relaxed) && awake {
                self.keyguard_drawn_once.store(true, Ordering::Relaxed);
                if self.boot_message_needs_hiding.load(Ordering::Relaxed) {
                    self.boot_message_needs_hiding.store(false, Ordering::Relaxed);
                    self.send_policy_message(11, 0)?;
                }
                true
            } else { false }
        };
        if report { if let Some(listener) = listener { listener.on_screen_on()?; } }
        if enable { self.window_manager_funcs()?.enable_screen_if_needed()?; }
        Ok(())
    }

    /// Original hideBootMessages sends MSG_HIDE_BOOT_MESSAGE on the same UiThread Handler.
    pub fn hide_boot_messages(&self) -> Result<(), CallbackFailure> {
        self.send_policy_message(11, 0)
    }

    fn handle_hide_boot_message(&self) -> Result<(), CallbackFailure> {
        {
            let _lock = self.lock.enter();
            if !self.keyguard_drawn_once.load(Ordering::Relaxed) {
                self.boot_message_needs_hiding.store(true, Ordering::Relaxed);
                return Ok(());
            }
        }
        let dialog = self.boot_message_dialog.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(dialog) = dialog {
            dialog.dismiss()?;
            let previous = self.boot_message_dialog.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
        Ok(())
    }

    /// The first reached screen-enable transition binds the actual SystemUI Keyguard service
    /// before evaluating default-display power state; binding is not a drawn acknowledgement.
    pub fn system_booted(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.bind_keyguard()?;
        {
            let _lock = self.lock.enter();
            self.system_booted.store(true, Ordering::Relaxed);
            if self.system_ready.load(Ordering::Relaxed) {
                self.keyguard_delegate().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .on_boot_completed()?;
            }
        }
        let side_fps = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .side_fps_event_handler.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        side_fps.on_fingerprint_sensor_ready()?;
        self.started_waking_up(0, 0)?;
        self.finished_waking_up(0, 0)?;
        let manager = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display = manager.get_display(0).map_err(CallbackFailure::new)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display_on = display.state().map_err(CallbackFailure::new)? == 2;
        // The first listener read is unconditional, followed by the original second read.
        let turning_on = self.default_policy()?.screen_on_listener().is_some();
        if display_on || turning_on {
            self.screen_turning_on(0, self.default_policy()?.screen_on_listener())?;
            self.screen_turned_on(0)?;
        } else {
            self.boot_animation_dismissable.store(true, Ordering::Relaxed);
            self.enable_screen(None, false)?;
        }
        Ok(())
    }

    /// Original WindowManagerPolicy.onSystemUiStarted, before systemBooted's fallback.
    pub fn on_system_ui_started(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.bind_keyguard()
    }

    fn bind_keyguard(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        use native_framework::native_system_properties::get_boolean;
        let core_recovery = get_boolean("ro.boot.native_core_diagnostic", false)
            .map_err(CallbackFailure::new)? || get_boolean("ro.boot.native_core_diagnostic_ams_ready", false)
            .map_err(CallbackFailure::new)?;
        // The SystemUI validation profile exercises the original KeyguardService bind.
        if core_recovery && !get_boolean("ro.boot.native_systemui_validation", false)
            .map_err(CallbackFailure::new)? {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "WindowManager",
                "Core recovery diagnostic defers KeyguardService binding/start; normal Keyguard remains unfinished; no bound, security or drawn state is synthesized");
            return Ok(());
        }
        {
            let _lock = self.lock.enter();
            if self.keyguard_bound.load(Ordering::Relaxed) { return Ok(()); }
            self.keyguard_bound.store(true, Ordering::Relaxed);
        }
        let context = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.keyguard_delegate().ok_or_else(native_throwable_sdk::null_pointer_failure)?.bind_service(&context)
    }

    /// Original policy systemReady runs before services readiness; it does not bind here.
    pub fn system_ready(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.keyguard_delegate().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_system_ready()?;
        let vr = LocalService::get("com.android.server.vr.VrManagerInternal").map(Arc::new);
        let old = std::mem::replace(&mut *self.vr_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), vr);
        drop(old);
        if self.vr_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "VrManagerInternal persistent listener is not paired")));
        }
        let lens = self.window_manager_funcs()?.get_camera_lens_cover_state()?;
        self.camera_lens_cover_state.store(lens, Ordering::Relaxed);
        self.update_ui_mode_for_keyguard()?;
        let rotation = self.default_display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            ;
        rotation.update_orientation_listener()?;
        {
            let _lock = self.lock.enter();
            self.system_ready.store(true, Ordering::Relaxed);
            let policy = Arc::clone(self);
            let source = self.window_manager_funcs()?;
            let handler = self.policy_handler()?;
            match native_framework::native_handler_runtime::HandlerExecutor::new(handler.handler())
                .execute_fallible(move || {
                    let _source = source;
                    let observer = policy.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    policy.update_settings(&observer.settings())
                }) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {},
                Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
            if self.system_booted.load(Ordering::Relaxed) {
                self.keyguard_delegate().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_boot_completed()?;
            }
        }
        let old = std::mem::replace(&mut *self.autofill_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
            LocalService::get("android.view.autofill.AutofillManagerInternal"));
        drop(old);
        let old = std::mem::replace(&mut *self.gesture_launcher_service.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
            LocalService::get("com.android.server.GestureLauncherService"));
        drop(old);
        Ok(())
    }

    fn update_ui_mode_for_keyguard(&self) -> Result<(), CallbackFailure> {
        if self.ui_mode_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            let service = native_framework::native_framework_service_manager::get_service("uimode")
                .map_err(CallbackFailure::new)?;
            let typed = service.map(|binder| <dyn native_framework::native_ui_mode_manager_interface::UiModeManagerBinder>
                ::try_from(binder).map_err(|status| native_framework::native_binder_death::failure
                    ::status_to_callback_failure(binder::Status::from(status)))).transpose()?;
            let old = std::mem::replace(&mut *self.ui_mode_manager.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), typed);
            drop(old);
        }
        let service = self.ui_mode_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match service.get_current_mode_type()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure) {
            Ok(mode) => self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ui_mode = mode,
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {},
            Err(failure) => return Err(failure),
        }
        Ok(())
    }

    /// Original synchronous wake prefix, without posting or changing the Notifier caller.
    pub fn started_waking_up(&self, group: i32, reason: i32) -> Result<(), CallbackFailure> {
        if group != 0 { return Ok(()); }
        native_framework::native_event_log_client::write_event_int32(70000, 1);
        self.default_policy()?.set_awake(true)?;
        {
            let _lock = self.lock.enter();
            let observer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.update_wake_gesture_listener_lp(&observer.settings())?;
            self.update_lock_screen_timeout()?;
        }
        let rotation = self.default_display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            ;
        rotation.update_orientation_listener()?;
        if let Some(delegate) = self.keyguard_delegate() {
            delegate.on_started_waking_up(reason, self.camera_gesture_triggered.load(Ordering::Relaxed))?;
        }
        self.camera_gesture_triggered.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Original wake-finish suffix retains the same optional Fold controller.
    pub fn finished_waking_up(&self, group: i32, _reason: i32) -> Result<(), CallbackFailure> {
        if group != 0 { return Ok(()); }
        if let Some(delegate) = self.keyguard_delegate() { delegate.on_finished_waking_up()?; }
        let fold = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_fold_controller.clone();
        if let Some(fold) = fold { fold.finished_waking_up(); }
        Ok(())
    }

    /// Original Notifier start callback for the default display group.
    pub fn started_going_to_sleep(&self, group: i32, reason: i32) -> Result<(), CallbackFailure> {
        if group != 0 { return Ok(()); }
        self.requested_or_sleeping_default_display.store(true, Ordering::Relaxed);
        if let Some(delegate) = self.keyguard_delegate() { delegate.on_started_going_to_sleep(reason)?; }
        Ok(())
    }

    /// Runs before Notifier releases its original wake-lock window.
    pub fn finished_going_to_sleep(&self, group: i32, reason: i32) -> Result<(), CallbackFailure> {
        if group != 0 { return Ok(()); }
        native_framework::native_event_log_client::write_event_int32(70000, 0);
        MetricsLogger::histogram("screen_timeout", self.screen_lock_timeout_ms() / 1000)
            .map_err(CallbackFailure::new)?;
        self.requested_or_sleeping_default_display.store(false, Ordering::Relaxed);
        self.default_policy()?.set_awake(false)?;
        {
            let _lock = self.lock.enter();
            let observer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.update_wake_gesture_listener_lp(&observer.settings())?;
            self.update_lock_screen_timeout()?;
        }
        let rotation = self.default_display_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        rotation.update_orientation_listener()?;
        if let Some(delegate) = self.keyguard_delegate() {
            delegate.on_finished_going_to_sleep(reason, self.camera_gesture_triggered_during_sleep.load(Ordering::Relaxed))?;
        }
        let fold = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_fold_controller.clone();
        if let Some(fold) = fold { fold.finished_going_to_sleep().map_err(CallbackFailure::new)?; }
        self.camera_gesture_triggered_during_sleep.store(false, Ordering::Relaxed);
        self.camera_gesture_triggered.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// WMS calls this only after SurfaceFlinger bootFinished, input enable and the synchronous
    /// AMS callback. The lid-switch branch requires its original Power/Settings consumers.
    pub fn enable_screen_after_boot(&self) -> Result<(), CallbackFailure> {
        self.default_policy()?.set_lid_state(self.window_manager_funcs()?.get_lid_state()?);
        self.apply_lid_switch_state()?;
        self.window_manager_funcs()?.update_rotation(true, false)
    }

    fn apply_lid_switch_state(&self) -> Result<(), CallbackFailure> {
        if self.default_policy()?.lid_state() == 0 {
            let observer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match observer.settings().global_int_original("lid_behavior", 0)? {
                2 => self.window_manager_funcs()?.lock_device_now()?,
                1 => {
                    let when = native_framework::native_handler_runtime::uptime_millis() as i64;
                    self.sleep_default_display(when, 3, 1)?;
                },
                _ => {},
            }
        }
        {
            let _lock = self.lock.enter();
            let observer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.update_wake_gesture_listener_lp(&observer.settings())?;
        }
        Ok(())
    }

    /// WindowManagerPolicy.canDismissBootAnimation reads the original two independent policy
    /// states. Neither an installed callback nor a default-display constructor implies drawn.
    pub fn can_dismiss_boot_animation(&self) -> Result<bool, String> {
        let display = self.default_display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("PhoneWindowManager default DisplayPolicy is null")?;
        Ok(display.is_keyguard_draw_complete()
            || self.boot_animation_dismissable.load(Ordering::Relaxed))
    }

    /// Original isKeyguardDrawnLw, independent of showing/secure/default-display readiness.
    pub fn is_keyguard_drawn_lw(&self) -> bool {
        let _lock = self.lock.enter();
        self.keyguard_drawn_once.load(Ordering::Relaxed)
    }

    /// Reports whether the retained KeyguardServiceDelegate is showing without occlusion.
    /// A missing delegate is not showing, as on the initial display-ready path.
    pub fn is_keyguard_showing_and_not_occluded(&self) -> bool {
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.as_ref().map_or(false, |delegate|
                delegate.is_showing() && !delegate.is_occluded())
    }
    /// Original isKeyguardShowing, independently of the delegate's occlusion.
    pub fn is_keyguard_showing(&self) -> bool {
        let delegate = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone();
        delegate.map_or(false, |delegate| delegate.is_showing())
    }
    /// Original Policy getter: absent delegate is false; otherwise the same retained
    /// delegate owns both its cached secure state and any bound wrapper query.
    pub fn is_keyguard_secure(&self, user: i32) -> Result<bool, CallbackFailure> {
        let delegate = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone();
        match delegate { Some(delegate) => delegate.is_secure(user), None => Ok(false) }
    }
    /// WindowManagerPolicy.enableKeyguard: the original nullable delegate owns the live
    /// wrapper transaction and cached enabled value, including later service reconnect replay.
    pub fn enable_keyguard(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let delegate = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone();
        if let Some(delegate) = delegate { delegate.set_keyguard_enabled(enabled)?; }
        Ok(())
    }

    /// Forwards the actual WMS callback to the original delegate, when connected.
    pub fn exit_keyguard_securely(&self,
        result: impl Fn(bool) -> Result<(), CallbackFailure> + Send + Sync + 'static)
        -> Result<(), CallbackFailure> {
        if let Some(delegate) = self.keyguard_delegate() { delegate.verify_unlock(result)?; }
        Ok(())
    }

    /// Original callback from WM to the currently connected KeyguardService.
    pub fn start_keyguard_exit_animation(&self, start_time: i64) -> Result<(), CallbackFailure> {
        if let Some(delegate) = self.keyguard_delegate() {
            delegate.start_keyguard_exit_animation(start_time)?;
        }
        Ok(())
    }
    /// Original isKeyguardTrustedLw reads the same nullable delegate and StateMonitor.
    pub fn is_keyguard_trusted(&self) -> bool {
        let delegate = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone();
        delegate.map_or(false, |delegate| delegate.is_trusted())
    }
    /// Original onKeyguardOccludedChangedLw writes only while the delegate exists.
    pub fn on_keyguard_occluded_changed(&self, occluded: bool) {
        let mut state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.keyguard_delegate.is_some() {
            state.pending_keyguard_occluded = occluded;
            state.keyguard_occluded_changed = true;
        }
    }
    /// Original applyKeyguardOcclusionChange/setKeyguardOccludedLw. DEBUG_KEYGUARD=false
    /// in this baseline; committed fields precede the remote call and are not rolled back.
    pub fn apply_keyguard_occlusion_change(&self) -> Result<i32, CallbackFailure> {
        let (delegate, occluded) = {
            let mut state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let occluded = state.pending_keyguard_occluded;
            state.keyguard_occluded_changed = false;
            state.pending_keyguard_occluded = occluded;
            (state.keyguard_delegate.clone(), occluded)
        };
        let delegate = delegate.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        delegate.set_occluded(occluded, true)?;
        Ok(if delegate.is_showing() { 1 | 4 } else { 0 })
    }
    /// Original dismissKeyguardLw's reached null callback/message overload.
    pub fn dismiss_keyguard_for_activity(&self) -> Result<(), CallbackFailure> {
        let delegate = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone();
        if let Some(delegate) = delegate.filter(|delegate| delegate.is_showing()) {
            delegate.dismiss_for_activity()?;
        }
        Ok(())
    }
    /// Original keyguardOn: showing-and-not-occluded, then input-restricted.
    pub fn is_keyguard_locked(&self) -> bool {
        if self.is_keyguard_showing_and_not_occluded() { return true; }
        let delegate = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone();
        delegate.map_or(false, |delegate| delegate.is_input_restricted())
    }
    /// Original live nullable KeyguardServiceDelegate occluded read.
    pub fn is_keyguard_occluded(&self) -> bool {
        let delegate = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard_delegate.clone();
        delegate.map_or(false, |delegate| delegate.is_occluded())
    }
    /// Original locked-keyguard short circuit followed by the same WMS transition read.
    pub fn is_keyguard_unoccluding(&self) -> Result<bool, CallbackFailure> {
        if !self.is_keyguard_locked() { return Ok(false); }
        let funcs = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .funcs.as_ref().and_then(Weak::upgrade)
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        Ok(!funcs.is_app_transition_state_idle()?)
    }
    /// Notifies the original optional display-fold controller of default-display focus.
    pub fn on_default_display_focus_changed(&self, window: Option<&dyn PolicyWindowState>) {
        let controller = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).display_fold_controller.clone();
        if let Some(controller) = controller {
            controller.on_default_display_focus_changed(window.and_then(|window| window.owning_package()));
        }
    }
    /// DisplayPolicy.finishPostLayoutPolicyLw calls this even with no WindowState. A false
    /// request removes only this display ID, then evaluates the original timeout monitor.
    pub fn set_allow_lockscreen_when_on(&self, display_id: i32, allow: bool)
        -> Result<(), String> {
        {
            let mut state = self.screen_lock_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if allow { state.allowed_displays.insert(display_id); }
            else { state.allowed_displays.remove(&display_id); }
        }
        self.update_lock_screen_timeout().map_err(|error| error.to_string())
    }

    /// Original WindowManagerPolicy.lockNow permission and same screen-lock Runnable.
    pub fn lock_now(&self, options: Option<BundleReference>) -> Result<(), CallbackFailure> {
        const PERMISSION: &str = "android.permission.DEVICE_POWER";
        let context = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let allowed = context.check_calling_or_self_permission(PERMISSION)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if allowed != 0 {
            let uid = binder::ThreadState::get_calling_uid();
            return Err(native_throwable_sdk::security_message(Some(
                &format!("Neither user {uid} nor current process has {PERMISSION}.")
                    .encode_utf16().collect::<Vec<_>>())));
        }
        let _monitor = self.screen_lock_timeout_lock.enter();
        let handler = self.policy_handler()?;
        let token = self.screen_lock_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callback;
        handler.handler().remove_callbacks(token, None);
        if let Some(options) = options {
            let retired = self.screen_lock_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).options.replace(options);
            drop(retired);
        }
        let accepted = self.post_screen_lock_timeout(&handler, 0, token)?;
        self.screen_lock_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .lock_now_pending = accepted;
        Ok(())
    }

    fn screen_lock_timeout_ms(&self) -> i32 {
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lock_screen_timeout
    }

    fn post_screen_lock_timeout(&self, handler: &PolicyHandler, delay: i32, token: CallbackToken)
        -> Result<bool, CallbackFailure> {
        let posted = handler.post_screen_lock_timeout(delay, token);
        if !matches!(posted, Ok(true)) { self.clear_screen_lock_timeout(); }
        posted
    }

    fn clear_screen_lock_timeout(&self) {
        let options = {
            let mut state = self.screen_lock_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.timer_active = false;
            state.lock_now_pending = false;
            state.options.take()
        };
        drop(options);
    }

    fn run_screen_lock_timeout(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.screen_lock_timeout_lock.enter();
        let options = self.screen_lock_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .options.clone();
        let result = match self.keyguard_delegate() {
            Some(delegate) => delegate.do_keyguard_timeout(options.as_ref()),
            None => Ok(()),
        };
        self.clear_screen_lock_timeout();
        result
    }

    fn update_lock_screen_timeout(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.screen_lock_timeout_lock.enter();
        let (pending, has_allowed, active, token) = {
            let state = self.screen_lock_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.lock_now_pending, !state.allowed_displays.is_empty(), state.timer_active,
                state.callback)
        };
        if pending {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "WindowManager", "lockNow pending, ignore updating lockscreen timeout");
            return Ok(());
        }
        let enable = if has_allowed && self.default_policy()?.is_awake() {
            match self.keyguard_delegate() {
                Some(delegate) => delegate.is_secure_for_current_user()?,
                None => false,
            }
        } else { false };
        if active == enable { return Ok(()); }
        let handler = self.policy_handler()?;
        handler.handler().remove_callbacks(token, None);
        let active = if enable {
            self.post_screen_lock_timeout(&handler, self.screen_lock_timeout_ms(), token)?
        } else { false };
        self.screen_lock_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timer_active = active;
        Ok(())
    }
    /// PhoneWindowManager.adjustConfigurationLw keeps the repeated resource reads, lid switch
    /// query and hidden-state decisions on this one Policy instance in original order.
    pub fn adjust_configuration_lw(&self, config: &mut Configuration,
        keyboard_presence: i32, navigation_presence: i32) -> Result<(), String> {
        const PRESENCE_INTERNAL: i32 = 1;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .have_built_in_keyboard = (keyboard_presence & PRESENCE_INTERNAL) != 0;
        let context = {
            let state = self.init_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.context.clone().ok_or("PhoneWindowManager mContext is null")?
        };
        self.read_configuration_dependent_behaviors(&context)?;
        let policy = self.default_display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("PhoneWindowManager default DisplayPolicy is null")?;
        let funcs = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .funcs.as_ref().and_then(Weak::upgrade)
            .ok_or("PhoneWindowManager mWindowManagerFuncs is null")?;
        let lid_state = funcs.get_lid_state().map_err(|error| error.to_string())?;
        policy.set_lid_state(lid_state);
        let (lid_keyboard, lid_navigation, has_soft_input) = {
            let state = self.init_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.lid_keyboard_accessibility, state.lid_navigation_accessibility,
                state.has_soft_input)
        };
        if config.keyboard == 1 || (keyboard_presence == PRESENCE_INTERNAL &&
            Self::is_hidden_by_lid(lid_keyboard, policy.lid_state())) {
            config.hard_keyboard_hidden = 2; // HARDKEYBOARDHIDDEN_YES
            if !has_soft_input { config.keyboard_hidden = 2; } // KEYBOARDHIDDEN_YES
        }
        if config.navigation == 1 || (navigation_presence == PRESENCE_INTERNAL &&
            Self::is_hidden_by_lid(lid_navigation, policy.lid_state())) {
            config.navigation_hidden = 2; // NAVIGATIONHIDDEN_YES
        }
        Ok(())
    }

    fn is_hidden_by_lid(accessibility_mode: i32, lid_state: i32) -> bool {
        match accessibility_mode {
            1 => lid_state == 0, // LID_CLOSED
            2 => lid_state == 1, // LID_OPEN
            _ => false,
        }
    }

    /// WMS.detectSafeMode calls the same Policy after all Input/property side effects.
    /// A safe-mode haptic must traverse performHapticFeedback; it cannot be omitted.
    pub fn set_safe_mode(&self, safe_mode: bool) -> Result<(), String> {
        self.safe_mode.store(safe_mode, Ordering::Relaxed);
        if safe_mode {
            self.perform_system_haptic_feedback(10001, true, "Safe Mode Enabled")
                .map_err(|failure| failure.to_string())?;
        }
        Ok(())
    }

    /// Original lid transition on the same default-display Policy. Subsequent
    /// failures retain the new lid state and the already-performed side effects.
    pub fn notify_lid_switch_changed(&self, _when_nanos: i64, lid_open: bool)
        -> Result<(), CallbackFailure> {
        let next = i32::from(lid_open);
        if next == self.default_policy()?.lid_state() { return Ok(()); }
        self.default_policy()?.set_lid_state(next);
        self.apply_lid_switch_state()?;
        self.window_manager_funcs()?.update_rotation(true, false)?;
        if lid_open {
            let when = native_framework::native_handler_runtime::uptime_millis() as i64;
            let allow = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .allow_theater_mode_wake_from_lid_switch;
            self.wake_up(when, allow, 9, "android.policy:LID")?;
        } else {
            let observer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if observer.settings().global_int_original("lid_behavior", 0)? != 1 {
                let power = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .power_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                power.user_activity(native_framework::native_handler_runtime::uptime_millis() as i64, false)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            }
        }
        Ok(())
    }

    fn wake_up(&self, when: i64, allow_theater: bool, reason: i32, details: &str)
        -> Result<bool, CallbackFailure> {
        let observer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let settings = observer.settings();
        let theater = settings.global_int_original("theater_mode_on", 0)? == 1;
        if !allow_theater && theater { return Ok(false); }
        if theater { let _ = settings.global_put_int_original("theater_mode_on", 0)?; }
        let power = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .power_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        power.wake_up(when, reason, details)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        Ok(true)
    }

    /// Input's camera-cover switch calls Policy directly. The resource gate precedes the
    /// state assignment in AOSP; a disabled gate leaves the previous state untouched.
    pub fn notify_camera_lens_cover_switch_changed(&self, _when_nanos: i64,
        lens_covered: bool) -> Result<(), String> {
        const CAMERA_LENS_COVERED: i32 = 1;
        const CAMERA_LENS_UNCOVERED: i32 = 0;
        let next = if lens_covered { CAMERA_LENS_COVERED } else { CAMERA_LENS_UNCOVERED };
        let previous = self.camera_lens_cover_state.load(Ordering::Relaxed);
        if previous == next { return Ok(()); }
        let context = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.clone().ok_or("PhoneWindowManager mContext is null")?;
        if !context.context_boolean_classified(
            resources::CONFIG_LAUNCHCAMERAONCAMERALENSCOVERTOGGLE)
            .map_err(|error| error.to_string())? {
            return Ok(());
        }
        if previous == CAMERA_LENS_COVERED && next == CAMERA_LENS_UNCOVERED {
            return Err("PhoneWindowManager camera-cover wake/activity launch is unfinished".into());
        }
        self.camera_lens_cover_state.store(next, Ordering::Relaxed);
        Ok(())
    }

    fn on_wake_up_from_gesture(&self) -> Result<(), CallbackFailure> {
        // SettingsObserver connects the original trigger registration. A delivered sensor
        // event still needs Policy haptic, theater-mode Settings and Power wakeUp consumers.
        let _lock = self.lock.enter();
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "Policy wake gesture haptic/power consumer is unfinished")))
    }

    /// Implicit AOSP constructor: no service lookup, event registration or
    /// extra thread is permitted here. The instance is passed through WMS.main.
    pub fn construct() -> Self {
        let _class = initialize_class();
        let dock_receiver_policy: Arc<Mutex<Option<Weak<PhoneWindowManager>>>> =
            Arc::new(Mutex::new(None));
        let hdmi_owner = Arc::clone(&dock_receiver_policy);
        // The anonymous mHDMIObserver is allocated with the Policy field initializers.
        // Its match is installed only if the legacy HDMI switch exists during init.
        let hdmi_observer = UEventObserver::new(move || {
            hdmi_owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().and_then(Weak::upgrade)
        }, |policy, event| {
            let display_policy = policy.default_display_policy.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, "HDMI event before default DisplayPolicy")))?;
            display_policy.set_hdmi_plugged(event.get("SWITCH_STATE").as_deref() == Some("1"), false)
        });
        Self {
            lock: Monitor::new(),
            service_acquire_lock: Monitor::new(),
            log_decelerate_interpolator: LogDecelerateInterpolator::new(100, 0),
            screen_lock_timeout_lock: Monitor::new(),
            screen_lock_state: Mutex::new(ScreenLockState {
                allowed_displays: BTreeSet::new(), lock_now_pending: false,
                timer_active: false, callback: CallbackToken::new(), options: None,
            }),
            initial: InitialPolicyState {
                nav_bar_virtual_key_haptic_feedback_enabled: AtomicBool::new(true),
                pending_wake_key: -1,
                camera_lens_cover_state: -1,
                stylus_buttons_enabled: true,
                ringer_toggle_chord: 0,
                top_focused_display_id: AtomicI32::new(-1),
                power_button_suppression_delay_millis: 800,
                keyguard_drawn_timeout_millis: 1000,
            },
            safe_mode: AtomicBool::new(false),
            camera_lens_cover_state: AtomicI32::new(-1),
            boot_animation_dismissable: AtomicBool::new(false),
            keyguard_drawn_once: AtomicBool::new(false),
            lock_after_app_transition_finished: AtomicBool::new(false),
            keyguard_bound: AtomicBool::new(false),
            system_booted: AtomicBool::new(false),
            pending_wake_key: AtomicI32::new(-1),
            power_key_handled: AtomicBool::new(false),
            preloaded_recent_apps: AtomicBool::new(false),
            recents_visible: AtomicBool::new(false),
            home_button_handlers: Mutex::new(BTreeMap::new()),
            recent_apps_held_modifiers: AtomicI32::new(0),
            status_bar_manager_internal: Mutex::new(None),
            fallback_actions: Mutex::new(BTreeMap::new()),
            system_ready: AtomicBool::new(false),
            camera_gesture_triggered: AtomicBool::new(false),
            camera_gesture_triggered_during_sleep: AtomicBool::new(false),
            boot_message_needs_hiding: AtomicBool::new(false),
            boot_message_dialog: Mutex::new(None),
            screen_on_listeners: Mutex::new(BTreeMap::new()),
            wallpaper_manager_internal: Mutex::new(None),
            vr_manager_internal: Mutex::new(None),
            ui_mode_manager: Mutex::new(None),
            autofill_manager_internal: Mutex::new(None),
            gesture_launcher_service: Mutex::new(None),
            requested_or_sleeping_default_display: AtomicBool::new(false),
            dismiss_ime_on_back_key_pressed: AtomicBool::new(false),
            device_going_to_sleep: AtomicBool::new(false),
            init_state: Mutex::new(PolicyInitState::new()),
            dock_receiver: NativeBroadcastReceiverObject::new(Box::new(DockReceiver {
                policy: Arc::clone(&dock_receiver_policy),
            })),
            multiuser_receiver: NativeBroadcastReceiverObject::new(Box::new(MultiuserReceiver {
                policy: Arc::clone(&dock_receiver_policy),
            })),
            hdmi_observer: Mutex::new(hdmi_observer),
            dock_receiver_policy,
            default_display: Mutex::new(None),
            default_display_rotation: Mutex::new(None),
            default_display_policy: Mutex::new(None),
        }
    }

    /// Original setDefaultDisplay stores Display, then Rotation, then Rotation's Policy.
    /// Each field keeps the WMS-owned object identity; a later getter failure leaves the
    /// preceding assignments in place, matching Java's partial method effects.
    pub fn set_default_display(&self, content: &dyn DefaultDisplayContentInfo)
        -> Result<(), String> {
        let display = content.display()?;
        *self.default_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(display);
        let rotation = content.display_rotation()?;
        *self.default_display_rotation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&rotation));
        let policy = rotation.display_policy()?;
        *self.default_display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(policy);
        Ok(())
    }

    pub(crate) fn get_local_service() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(LOCAL_SERVICE_NAME)
            .map(|owner| owner.downcast::<Self>().expect("WindowManagerPolicy provider type"))
    }

    /// WMS constructor's `LocalServices.addService(WindowManagerPolicy.class, mPolicy)` slot.
    /// The registry retains this exact instance even if the subsequent constructor fails.
    pub(crate) fn publish_local_service(self: &Arc<Self>) -> Result<(), DuplicateService> {
        if native_local_services::add_typed_service(LOCAL_SERVICE_NAME, self.clone()) != 0 {
            return Err(DuplicateService);
        }
        Ok(())
    }

    /// WMS.initPolicy invokes this full Policy.init synchronously on UiThread after WMS.main.
    /// Each assignment, registration and resource read remains visible if a later step fails;
    /// event consumers not reached by init retain explicit failure boundaries.
    pub fn init(self: &Arc<Self>, context: NativeApplicationContext, funcs: Arc<dyn WindowManagerFuncs>,
        settings: NativeAccessibilityShortcutSettingsClient,
        policy_settings: NativePolicySettingsClient, ui_thread_handler: Handler,
        activity_thread: &Arc<NativeSystemActivityThread>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        *self.dock_receiver_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::downgrade(self));
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).context = Some(context.clone());
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).funcs =
            Some(Arc::downgrade(&funcs));
        let wm = WindowManagerInternal::get();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_manager_internal = wm;
        let am = ActivityManagerInternal::get();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).activity_manager_internal = am;
        let atm = ActivityTaskManagerInternal::get();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).activity_task_manager_internal = atm;
        let input = crate::native_input_configuration::get_input_manager_internal();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_manager_internal = input;
        let dream = crate::native_dream_manager_service::internal::DreamManagerInternal::get().map(Arc::new);
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dream_manager_internal = dream;
        let power = crate::native_power::PowerManagerInternal::get();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).power_manager_internal = power;
        let app_ops = context.appops_manager().map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_ops_manager = app_ops;
        let sensor_privacy = context.sensor_privacy_manager().map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sensor_privacy_manager = Some(sensor_privacy);
        let display = context.display_manager().map_err(|error| format!("{error:?}"))?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_manager = Some(display);
        let display_internal = crate::display_service::local_service::DisplayManagerInternal::get();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_manager_internal = display_internal;
        let user_internal = native_user_manager_internal_client::UserManagerInternal::get();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user_manager_internal = user_internal;
        let package = context.package_manager().map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).package_manager = package.clone();
        let package = package.ok_or("PhoneWindowManager.init mPackageManager is null")?;
        let watch = package.has_system_feature(Some("android.hardware.type.watch"), 0)
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_feature_watch = watch;
        let leanback = package.has_system_feature(Some("android.software.leanback"), 0)
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_feature_leanback = leanback;
        let auto = package.has_system_feature(Some("android.hardware.type.automotive"), 0)
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_feature_auto = auto;
        let hdmi_cec = package.has_system_feature(Some("android.hardware.hdmi.cec"), 0)
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_feature_hdmi_cec = hdmi_cec;
        let shortcut = AccessibilityShortcutController::new(context.clone(),
            ui_thread_handler.create_handler(false, false), 0, settings)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_shortcut_controller = Some(shortcut);
        let global_actions_factory = Arc::new(GlobalActionsFactory {
            context: context.clone(), funcs: Arc::downgrade(&funcs),
        });
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).global_actions_factory = Some(global_actions_factory);
        let lock_pattern_utils = LockPatternUtils::new(&context.manager_outer_reference())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lock_pattern_utils = Some(lock_pattern_utils);
        let logger = MetricsLogger::new();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).logger = Some(logger);
        let atm = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_task_manager_internal.clone()
            .ok_or("PhoneWindowManager.init mActivityTaskManagerInternal is null")?;
        #[cfg(native_services_image)]
        let acquirer = atm.create_sleep_token_acquirer("ScreenOff");
        #[cfg(not(native_services_image))]
        let acquirer = atm.create_sleep_token_acquirer("ScreenOff")
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).screen_off_sleep_token_acquirer = Some(Arc::new(acquirer));
        let wake_dpad = context.system_context_boolean(resources::CONFIG_WAKEONDPADKEYPRESS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wake_on_dpad_key_press = wake_dpad;
        let wake_assist = context.system_context_boolean(resources::CONFIG_WAKEONASSISTKEYPRESS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wake_on_assist_key_press = wake_assist;
        let wake_back = context.system_context_boolean(resources::CONFIG_WAKEONBACKKEYPRESS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wake_on_back_key_press = wake_back;
        let burn_in = context.system_context_boolean(resources::CONFIG_ENABLEBURNINPROTECTION)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).burn_in_protection_enabled = burn_in;
        let dev_burn_in = native_framework::native_system_properties::get_boolean("persist.debug.force_burn_in", false)
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).burn_in_protection_dev_mode = dev_burn_in;
        if burn_in || dev_burn_in {
            return Err("PhoneWindowManager.init BurnInProtectionHelper receiver/alarm/display/animator path is unfinished".into());
        }
        let policy_handler = PolicyHandler::new(self, &ui_thread_handler);
        let wake_handler = policy_handler.handler().clone();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).handler = Some(policy_handler);
        let wake_gesture = WakeGestureListener::new(&context, wake_handler.clone(), self)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wake_gesture_listener = Some(wake_gesture);
        let stem_settings = policy_settings.clone();
        let observer = SettingsObserver::new(self, wake_handler, &context, policy_settings)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).settings_observer = Some(observer.clone());
        observer.observe()?;
        let modifier_shortcuts = ModifierShortcutManager::new(context.clone(), resources::BOOKMARKS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .modifier_shortcut_manager = Some(modifier_shortcuts);
        let ui_mode = context.context_integer(resources::CONFIG_DEFAULTUIMODETYPE)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ui_mode = ui_mode;
        let home = home_intent("android.intent.category.HOME");
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).home_intent = Some(home);
        let capture = context.system_context_boolean(resources::CONFIG_ENABLECARDOCKHOMELAUNCH)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .enable_car_dock_home_capture = capture;
        let car = home_intent("android.intent.category.CAR_DOCK");
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).car_dock_intent = Some(car);
        let desk = home_intent("android.intent.category.DESK_DOCK");
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).desk_dock_intent = Some(desk);
        let vr = home_intent("android.intent.category.VR_HOME");
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .vr_headset_home_intent = Some(vr);
        let power = context.power_manager().map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .power_manager = power.clone();
        let power = power.ok_or("PhoneWindowManager.init PowerManager service is null")?;
        let broadcast = power.new_wake_lock(1, "PhoneWindowManager.mBroadcastWakeLock")
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .broadcast_wake_lock = Some(broadcast);
        let power_key = power.new_wake_lock(1, "PhoneWindowManager.mPowerKeyWakeLock")
            .map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .power_key_wake_lock = Some(Arc::new(power_key));
        let debuggable = native_framework::native_system_properties::get("ro.debuggable")
            .map_err(|error| error.to_string())? == "1";
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .enable_shift_menu_bug_reports = debuggable;
        let lid_keyboard = context.context_integer(resources::CONFIG_LIDKEYBOARDACCESSIBILITY)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .lid_keyboard_accessibility = lid_keyboard;
        let lid_navigation = context.context_integer(resources::CONFIG_LIDNAVIGATIONACCESSIBILITY)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .lid_navigation_accessibility = lid_navigation;
        let wake_key = context.system_context_boolean(resources::CONFIG_ALLOWTHEATERMODEWAKEFROMKEY)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_theater_mode_wake_from_key = wake_key;
        let wake_power_key = wake_key || context.system_context_boolean(
            resources::CONFIG_ALLOWTHEATERMODEWAKEFROMPOWERKEY)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_theater_mode_wake_from_power_key = wake_power_key;
        let wake_motion = context.system_context_boolean(resources::CONFIG_ALLOWTHEATERMODEWAKEFROMMOTION)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_theater_mode_wake_from_motion = wake_motion;
        let wake_motion_nondreaming = context.system_context_boolean(
            resources::CONFIG_ALLOWTHEATERMODEWAKEFROMMOTIONWHENNOTDREAMING)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_theater_mode_wake_from_motion_when_not_dreaming = wake_motion_nondreaming;
        let wake_camera = context.system_context_boolean(resources::CONFIG_ALLOWTHEATERMODEWAKEFROMCAMERALENS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_theater_mode_wake_from_camera_lens = wake_camera;
        let wake_lid = context.system_context_boolean(resources::CONFIG_ALLOWTHEATERMODEWAKEFROMLIDSWITCH)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_theater_mode_wake_from_lid_switch = wake_lid;
        let wake_gesture = context.system_context_boolean(resources::CONFIG_ALLOWTHEATERMODEWAKEFROMGESTURE)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_theater_mode_wake_from_wake_gesture = wake_gesture;
        let sleep_theater = context.system_context_boolean(
            resources::CONFIG_GOTOSLEEPONBUTTONPRESSTHEATERMODE)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .go_to_sleep_on_button_press_theater_mode = sleep_theater;
        let long_noninteractive = context.system_context_boolean(
            resources::CONFIG_SUPPORTLONGPRESSPOWERWHENNONINTERACTIVE)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .support_long_press_power_when_non_interactive = long_noninteractive;
        let long_back = context.context_integer(resources::CONFIG_LONGPRESSONBACKBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .long_press_on_back_behavior = long_back;
        let short_power = context.context_integer(resources::CONFIG_SHORTPRESSONPOWERBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .short_press_on_power_behavior = short_power;
        let long_power = context.context_integer(resources::CONFIG_LONGPRESSONPOWERBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .long_press_on_power_behavior = long_power;
        let long_assistant = context.context_integer(resources::CONFIG_LONGPRESSONPOWERDURATIONMS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .long_press_on_power_assistant_timeout_ms = i64::from(long_assistant);
        let very_long_power = context.context_integer(resources::CONFIG_VERYLONGPRESSONPOWERBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .very_long_press_on_power_behavior = very_long_power;
        let double_power = context.context_integer(resources::CONFIG_DOUBLEPRESSONPOWERBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .double_press_on_power_behavior = double_power;
        let double_target = context.system_context_string(resources::CONFIG_DOUBLEPRESSONPOWERTARGETACTIVITY)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .power_double_press_target_activity = ComponentName::unflatten(&double_target);
        let triple_power = context.context_integer(resources::CONFIG_TRIPLEPRESSONPOWERBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .triple_press_on_power_behavior = triple_power;
        let short_sleep = context.context_integer(resources::CONFIG_SHORTPRESSONSLEEPBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .short_press_on_sleep_behavior = short_sleep;
        let start_during_setup = context.system_context_boolean(
            resources::CONFIG_ALLOWSTARTACTIVITYFORLONGPRESSONPOWERINSETUP)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_start_activity_for_long_press_on_power_during_setup = start_during_setup;
        let haptic_text_handle = context.system_context_boolean(resources::CONFIG_ENABLEHAPTICTEXTHANDLE)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .haptic_text_handle_enabled = haptic_text_handle;
        let platform = native_framework::native_audio_system_client::get_platform_type(
            || context.telephony_manager().map_err(|error| error.to_string())?
                .ok_or_else(|| "PhoneWindowManager.init TelephonyManager is null".to_owned())?
                .is_voice_capable(),
            || context.package_manager().map_err(|error| error.to_string())?
                .ok_or_else(|| "PhoneWindowManager.init PackageManager is null".to_owned())?
                .has_system_feature(Some("android.software.leanback"), 0)
                .map_err(|error| error.to_string()))?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .use_tv_routing = platform == native_framework::native_audio_system_client::PLATFORM_TELEVISION;
        let volume_wm = context.system_context_boolean(resources::CONFIG_HANDLEVOLUMEKEYSINWINDOWMANAGER)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .handle_volume_keys_in_wm = volume_wm;
        let wake_timeout = context.context_integer(resources::CONFIG_WAKEUPTOLASTSTATETIMEOUTMILLIS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wake_up_to_last_state_timeout = wake_timeout;
        let search_behavior = context.context_integer(resources::CONFIG_SEARCHKEYBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .search_key_behavior = search_behavior;
        let search_target = context.system_context_string(resources::CONFIG_SEARCHKEYTARGETACTIVITY)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .search_key_target_activity = ComponentName::unflatten(&search_target);
        self.read_configuration_dependent_behaviors(&context)?;
        let fold = DisplayFoldController::create(&context, 0,
            resources::CONFIG_FOLDEDAREA, resources::CONFIG_FOLDEDDEVICESTATES)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_fold_controller = Some(fold);
        // The original Context CachedServiceFetcher returns the process AccessibilityManager
        // singleton here. AccessibilityManagerService is started later; absence of its Binder
        // is not a new Policy.init readiness gate.
        let accessibility = context.accessibility_manager().map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_manager = accessibility;
        let mut dock_filter = IntentFilter::default();
        dock_filter.add_action("android.app.action.ENTER_CAR_MODE");
        dock_filter.add_action("android.app.action.EXIT_CAR_MODE");
        dock_filter.add_action("android.app.action.ENTER_DESK_MODE");
        dock_filter.add_action("android.app.action.EXIT_DESK_MODE");
        dock_filter.add_action("android.intent.action.DOCK_EVENT");
        let dock_receiver = activity_thread.broadcast_receiver_in_context(
            &context, &self.dock_receiver, None).map_err(|error| error.to_string())?;
        let sticky = dock_receiver.register_filter(ReceiverRegistrationSpec {
            filter: dock_filter,
            package_name: context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id_for_object(
                "com.android.server.policy.PhoneWindowManager$mDockReceiver",
                self.dock_receiver.identity_hash_code())),
            required_permission: None,
            user_id: context.registration_user_id(),
            flags: 0,
        }).map_err(|error| error.to_string())?;
        if let Some(sticky) = sticky {
            let policy = self.default_display_policy.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("PhoneWindowManager has no default DisplayPolicy")?;
            policy.set_dock_mode(sticky.intent.extra_dock_state.unwrap_or(0));
        }

        let mut user_filter = IntentFilter::default();
        user_filter.add_action("android.intent.action.USER_SWITCHED");
        let user_receiver = activity_thread.broadcast_receiver_in_context(
            &context, &self.multiuser_receiver, None).map_err(|error| error.to_string())?;
        let _sticky = user_receiver.register_filter(ReceiverRegistrationSpec {
            filter: user_filter,
            package_name: context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id_for_object(
                "com.android.server.policy.PhoneWindowManager$mMultiuserReceiver",
                self.multiuser_receiver.identity_hash_code())),
            required_permission: None,
            user_id: context.registration_user_id(),
            flags: 0,
        }).map_err(|error| error.to_string())?;
        let vibrator = context.vibrator().map_err(|error| error.to_string())?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .vibrator = Some(vibrator);
        let pattern = context.context_int_array(resources::CONFIG_SAFEMODEENABLEDVIBEPATTERN)
            .map_err(|error| error.to_string())?
            .into_iter().map(i64::from).collect();
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .safe_mode_enabled_vibe_pattern = Some(pattern);
        let global_keys = GlobalKeyManager::new(&context, resources::GLOBAL_KEYS)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .global_key_manager = Some(global_keys);
        self.initialize_hdmi_state()?;
        if !power.is_interactive().map_err(|error| format!("{error:?}"))? {
            return Err("PhoneWindowManager.init started/finishedGoingToSleep for a noninteractive screen is unfinished".into());
        }
        let wm = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager_internal.as_ref().cloned()
            .ok_or("PhoneWindowManager.mWindowManagerInternal is null at transition registration")?;
        let listener = Arc::new(PolicyAppTransitionListener::new(Arc::downgrade(self)));
        // The LocalService retains this exact listener Arc in both WMS and ATMS registries.
        wm.register_app_transition_listener(listener)
            .map_err(|error| error.to_string())?;
        let timeout = context.context_integer(resources::CONFIG_KEYGUARDDRAWNTIMEOUT)?;
        let delegate = KeyguardServiceDelegate::new(context.clone(), ui_thread_handler.clone(),
            Arc::clone(activity_thread), Arc::downgrade(&funcs));
        {
            let mut state = self.init_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.keyguard_drawn_timeout = timeout;
            state.keyguard_delegate = Some(delegate);
        }
        self.init_key_combination_rules(&context)?;
        self.init_single_key_gesture_rules(&context, &ui_thread_handler, &stem_settings)?;
        let handler = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).handler.as_ref()
            .ok_or("PhoneWindowManager.mHandler is null before SideFps")?
            .handler().clone();
        let side_fps = SideFpsEventHandler::new(context, handler, power, activity_thread,
            resources::CONFIG_SIDEFPSTOASTTIMEOUT)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .side_fps_event_handler = Some(side_fps);
        Ok(())
    }

    fn init_key_combination_rules(self: &Arc<Self>, context: &NativeApplicationContext)
        -> Result<(), String> {
        // Policy.mHandler is a distinct synchronous Handler on the UiThread. Java stores
        // the manager field before reading the first resource or adding any rule.
        let handler = self.init_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).handler.as_ref()
            .ok_or("PhoneWindowManager.mHandler is null before key combinations")?
            .handler().clone();
        let manager = Arc::new(KeyCombinationManager::new(handler));
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .key_combination_manager = Some(Arc::clone(&manager));
        let screenshot = context.context_boolean_classified(
            resources::CONFIG_ENABLESCREENSHOTCHORD).map_err(|error| error.to_string())?;
        let (watch, leanback) = {
            let state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.has_feature_watch, state.has_feature_leanback)
        };
        let add = |key_code_1, key_code_2, action| manager.add_rule(
            TwoKeysCombinationRule { key_code_1, key_code_2, action,
                owner: Arc::downgrade(self) });
        if screenshot {
            add(KEYCODE_VOLUME_DOWN, KEYCODE_POWER, CombinationAction::Screenshot)?;
            if watch { add(KEYCODE_POWER, KEYCODE_STEM_PRIMARY, CombinationAction::Screenshot)?; }
        }
        add(KEYCODE_VOLUME_DOWN, KEYCODE_VOLUME_UP, CombinationAction::Accessibility)?;
        add(KEYCODE_VOLUME_UP, KEYCODE_POWER, CombinationAction::PowerVolumeUp)?;
        if leanback {
            add(KEYCODE_BACK, KEYCODE_DPAD_DOWN, CombinationAction::TvAccessibility)?;
            add(KEYCODE_DPAD_CENTER, KEYCODE_BACK, CombinationAction::TvBugreport)?;
        }
        Ok(())
    }

    fn init_single_key_gesture_rules(self: &Arc<Self>, context: &NativeApplicationContext,
        ui_thread_handler: &Handler, settings: &NativePolicySettingsClient)
        -> Result<(), String> {
        // SingleKeyGestureDetector.get first constructs its own synchronous KeyHandler on
        // the current UiThread Looper, then assigns static timeouts in resource-read order.
        // ViewConfiguration reads the Settings.Secure core-setting value at class init.
        let multi_press_timeout = settings.int_for_user(
            SettingsNamespace::Secure, "multi_press_timeout", 300, -2)?;
        let detector = Arc::new(Mutex::new(SingleKeyGestureDetector::new(
            ui_thread_handler.create_handler(false, false), i64::from(multi_press_timeout))));
        let long = context.context_integer(resources::CONFIG_GLOBALACTIONSKEYTIMEOUT)?;
        SingleKeyGestureDetector::set_default_long_press_timeout(long);
        let very_long = context.context_integer(resources::CONFIG_VERYLONGPRESSTIMEOUT)?;
        SingleKeyGestureDetector::set_default_very_long_press_timeout(very_long);
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .single_key_gesture_detector = Some(Arc::clone(&detector));
        let add = |key_code, action| detector.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).add_rule(SingleKeyRule {
                key_code, action, owner: Arc::downgrade(self),
            });
        add(KEYCODE_POWER, SingleKeyAction::Power)?;
        let (long_back, triple_stem, double_stem, long_stem, short_stem) = {
            let state = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.long_press_on_back_behavior,
                state.triple_press_on_stem_primary_behavior,
                state.double_press_on_stem_primary_behavior,
                state.long_press_on_stem_primary_behavior,
                state.short_press_on_stem_primary_behavior)
        };
        if long_back != 0 { add(KEYCODE_BACK, SingleKeyAction::Back)?; }
        let triple_enabled = if triple_stem == 1 {
            settings.int_for_user(SettingsNamespace::System,
                "wear_accessibility_gesture_enabled", 0, -2)? == 1
        } else { false };
        if triple_enabled || double_stem != 0 || long_stem != 0 || short_stem != 0 {
            add(KEYCODE_STEM_PRIMARY, SingleKeyAction::StemPrimary)?;
        }
        Ok(())
    }

    fn initialize_hdmi_state(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Original allowThreadDiskReadsMask / finally setThreadPolicyMask(oldMask), including
        // the initial LAX UiThread case. The lease restores on every exit from this method.
        let _disk_reads = NativeStrictMode::allow_thread_disk_reads_mask();
        let mut plugged = false;
        if Path::new("/sys/devices/virtual/switch/hdmi/state").exists() {
            self.hdmi_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .start_observing("DEVPATH=/devices/virtual/switch/hdmi")?;
            let filename = "/sys/class/switch/hdmi/state";
            let result = std::fs::File::open(filename).and_then(|mut file| {
                let mut buffer = [0_u8; 15];
                let count = file.read(&mut buffer)?;
                Ok((buffer, count))
            });
            match result {
                Ok((buffer, count)) if count > 1 => {
                    match std::str::from_utf8(&buffer[..count - 1])
                        .ok().and_then(|value| value.parse::<i32>().ok()) {
                        Some(state) => plugged = state != 0,
                        None => { native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                            "WindowManager", &format!("Couldn't read hdmi state from {filename}: invalid number")); }
                    }
                }
                Ok(_) => {}
                Err(error) => { native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "WindowManager", &format!("Couldn't read hdmi state from {filename}: {error}")); }
            }
        } else if let Some(hdmi) = crate::extcon::hdmi_infos().into_iter().next() {
            // ExtconStateObserver.parseStateFromFile precedes startObserving, and a missing
            // state file only logs and leaves the default false. The first Extcon is used.
            match std::fs::read_to_string(hdmi.state_path()) {
                Ok(state) => plugged = state.trim_matches(|ch: char| ch <= ' ').contains("HDMI=1"),
                Err(error) => { native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "WindowManager", &format!("Couldn't read HDMI Extcon state: {error}")); }
            }
            let observer_owner = Arc::clone(&self.dock_receiver_policy);
            let observer = UEventObserver::new(move || {
                observer_owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().and_then(Weak::upgrade)
            }, |policy, event| {
                let state = event.get("STATE").ok_or_else(||
                    native_throwable_sdk::null_pointer_message(None))?;
                let display_policy = policy.default_display_policy.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().cloned().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Other, "HDMI Extcon event before default DisplayPolicy")))?;
                display_policy.set_hdmi_plugged(state.contains("HDMI=1"), false)
            });
            if let Some(path) = hdmi.device_path() {
                observer.start_observing(&format!("DEVPATH={path}"))?;
            } else {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "ExtconUEventObserver",
                    "Unable to start observing HDMI because the device path is null", None);
            }
            *self.hdmi_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = observer;
        }
        let display_policy = self.default_display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("PhoneWindowManager has no default DisplayPolicy")?;
        display_policy.set_hdmi_plugged(plugged, true).map_err(Into::into)
    }

    /// The constructor defaults later policy init and input callbacks must retain.
    pub fn initial_state(&self) -> &InitialPolicyState {
        &self.initial
    }

    fn read_configuration_dependent_behaviors(&self, context: &NativeApplicationContext)
        -> Result<(), String> {
        let long_home = context.context_integer(resources::CONFIG_LONGPRESSONHOMEBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .long_press_on_home_behavior = if (0..=3).contains(&long_home) { long_home } else { 0 };
        let double_home = context.context_integer(resources::CONFIG_DOUBLETAPONHOMEBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .double_tap_on_home_behavior = if (0..=2).contains(&double_home) { double_home } else { 0 };
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .short_press_on_window_behavior = 0;
        let package = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .package_manager.clone().ok_or("PhoneWindowManager mPackageManager is null")?;
        if package.has_system_feature(Some("android.software.picture_in_picture"), 0)
            .map_err(|error| error.to_string())? {
            self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .short_press_on_window_behavior = 1;
        }
        let short_stem = context.context_integer(resources::CONFIG_SHORTPRESSONSTEMPRIMARYBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .short_press_on_stem_primary_behavior = short_stem;
        let long_stem = context.context_integer(resources::CONFIG_LONGPRESSONSTEMPRIMARYBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .long_press_on_stem_primary_behavior = long_stem;
        let double_stem = context.context_integer(resources::CONFIG_DOUBLEPRESSONSTEMPRIMARYBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .double_press_on_stem_primary_behavior = double_stem;
        let triple_stem = context.context_integer(resources::CONFIG_TRIPLEPRESSONSTEMPRIMARYBEHAVIOR)?;
        self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .triple_press_on_stem_primary_behavior = triple_stem;
        Ok(())
    }
}

fn home_intent(category: &str) -> Intent {
    let mut intent = Intent::with_action("android.intent.action.MAIN");
    intent.add_category(category);
    intent.add_flags(0x10000000 | 0x00200000);
    intent
}

// Existing String-only Policy dependencies denote Native wiring/implementation failures.
// This adapter never projects them into an Android Throwable class or catch membership.
fn native_policy_failure(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

/// Original WindowManagerPolicy.userRotationModeToString, including unknown values.
pub fn user_rotation_mode_to_string(mode:i32)->String{
    match mode{0=>"USER_ROTATION_FREE".to_owned(),1=>"USER_ROTATION_LOCKED".to_owned(),_=>mode.to_string()}
}

/// Original WindowManagerFuncs.lidStateToString; no policy/state lookup occurs.
pub fn lid_state_to_string(lid:i32)->String{
    match lid{-1=>"LID_ABSENT".to_owned(),0=>"LID_CLOSED".to_owned(),1=>"LID_OPEN".to_owned(),_=>lid.to_string()}
}
