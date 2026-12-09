// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stable WMS identity for the instance constructor. The Arc is allocated after Java field
//! initializers on DisplayThread and before the first constructor-body statement. LockGuard
//! retains that exact object; no temporary builder address is registered as `this`.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::app_transition_notifier::AppTransitionNotifier;
use crate::window_manager::anr_controller::AnrController;
use crate::window_manager::accessibility_controller::AccessibilityController;
use crate::window_manager::blur_controller::BlurController;
use crate::window_manager::starting_surface_controller::StartingSurfaceController;
use crate::window_manager::task_fps_callback_controller::TaskFpsCallbackController;
use crate::window_manager::blast_sync_engine::BlastSyncEngine;
use crate::window_manager::display_window_listener_controller::DisplayWindowListenerController;
use crate::window_manager::window_context_listener_controller::WindowContextListenerController;
use crate::window_manager::display_window_settings::DisplayWindowSettings;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::display_area::{DisplayAreaObject, TaskDisplayAreaTask};
use crate::window_manager::display_area_policy_provider::DisplayAreaPolicyProvider;
use crate::window_manager::display_hash_controller::DisplayHashController;
use crate::window_manager::drag_drop_controller::DragDropController;
use crate::window_manager::embedded_window_controller::EmbeddedWindowController;
use crate::window_manager::input_manager_callback::InputManagerCallback;
use crate::window_manager::mouse_position_tracker::MousePositionTracker;
use crate::window_manager::keyguard_disable_handler::KeyguardDisableHandler;
use crate::window_manager::root_window_container::{RootWindowContainer, PlacementError};
#[path="wms_gesture_exclusion.rs"] mod gesture_exclusion;
use crate::window_manager::settings_observer::SettingsObserver;
use crate::window_manager::surface_animation_runner::SurfaceAnimationRunner;
use crate::window_manager::task_positioning_controller::TaskPositioningController;
use crate::window_manager::rotation_watcher_controller::RotationWatcherController;
use crate::window_manager::task_system_bars_listener_controller::TaskSystemBarsListenerController;
use crate::window_manager::window_animator::WindowAnimator;
use crate::window_manager::window_manager_local_service;
use crate::window_manager::window_manager_local_service::HardKeyboardStatusChangeListener;
use crate::window_manager::ime_target_visibility_policy::ImeTargetVisibilityPolicy;
use crate::window_manager::window_surface_placer::WindowSurfacePlacer;
use crate::window_manager::window_tracing::{TransitionTracer, WindowTracing};
use crate::window_manager::wms_first_block::FirstBlock;
use crate::window_manager::wms_handler::{WmsHandlerDispatcher, WmsMessage};
use crate::window_manager::{MainPrefix, SnapshotController};
use binder::{SpIBinder, WpIBinder};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_appops_framework_client::{
    receiver_id_for_object, ModeChangeListener, OP_SYSTEM_ALERT_WINDOW, OP_TOAST_WINDOW,
};
use crate::native_activity_task_manager::{
    ActivityTaskBackNavigationWindowManager, ActivityTaskManagerAuthority, CallerIdentity,
    WindowManagerGlobalLock,
    WindowManagerTaskSnapshotCleanup, WindowManagerLockTaskEndpoint, LockTaskModeState,
};
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::{
    ActivityTaskAppTransitionListener, ActivityTaskRootWindowManager,
    ActivityTaskSyncEngine, ActivityTaskTransitionSnapshotController,
    ActivityTaskTransitionTracer, ActivityTaskWindowManager,
};
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeSystemActivityThread, ReceiverCallbackError,
    ReceiverRegistrationSpec,
};
use crate::native_animation_thread::AnimationThread;
use native_framework::native_choreographer_client::Choreographer;
use native_framework::native_content_settings_client::{NativeSettingsIntClient, NativeWmDisplaySettingsClient};
use native_framework::native_configuration::Configuration;

pub(in crate::window_manager) fn fixed_rotation_transform_enabled() -> Result<bool, CallbackFailure> {
    crate::window_manager::initialize_class().map(|state| state.fixed_rotation_transform_enabled)
        .map_err(crate::window_manager::display_area::ordering_failure)
}
use native_framework::native_context_impl::{
    NativeApplicationContext, NativeContextAppOpsManager, NativeContextDisplayManager,
    NativeContextPowerManager,
};
use native_device_config_system_server::SystemServerDeviceConfig;
use crate::display_service::local_service::DisplayManagerInternal;
use crate::native_display_thread::DisplayThread;
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, HandlerExecutor, MessageOptions, TypedHandler,
};
use crate::native_input_configuration::{InputManagerService, WindowManagerCallbacks};
use native_framework::native_intent::IntentFilter;
use native_framework::native_latency_tracker_client::LatencyTracker;
use crate::native_phone_window_manager::{PhoneWindowManager, PolicyAppTransitionListener,
    ScreenOffListener, WindowManagerFuncs};
use native_package_manager_internal_client::PackageManagerInternal;
use native_framework::native_power_manager_client::PowerWakeLock;
use crate::native_power::{
    LowPowerModeListener, LowPowerState, PowerManagerInternal,
};
use native_framework::native_surface_control_client::{SurfaceControlBuilder, SurfaceCreateError, Transaction};
use native_framework::SurfaceSession;
use native_user_manager_internal_client::UserManagerInternal;
use crate::native_ui_thread::UiThread;
use native_framework::native_test_utility_service_client::TestUtilityService;
use crate::window_manager::display_window_settings_provider::DisplayWindowSettingsProvider;
use native_framework::native_window_manager_global_client::fix_scale;
use crate::window_manager::window_manager_constants::WindowManagerConstants;
use crate::window_manager::high_refresh_rate_denylist::HighRefreshRateDenylist;
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};

#[path="diagnostics/wms.rs"] pub(in crate::window_manager) mod anr_diagnostics;

type AnyError = Box<dyn Error + Send + Sync>;
const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;

/// WMS's own mIsIgnoreOrientationRequestDisabled/mOrientationMapping fields.
/// The shell policy mutation is not replaced by a display-local or Record-local map.
struct OrientationRequestPolicy {
    disabled: bool,
    mapping: BTreeMap<i32, i32>,
}

/// WMS's nullable mRecentsAnimationController. No controller is created before the initial
/// SystemServer displayReady pass; later recents startup must attach its same WMS-owned object.
#[allow(dead_code)]
pub(in crate::window_manager) trait RecentsAnimationControllerForDisplayChange: Send + Sync {
    fn target_app_main_window(&self) -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure>;
    fn should_ignore_for_accessibility(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<bool, CallbackFailure>;
    fn is_target_app(&self, activity: &crate::window_manager::activity_record::ActivityRecord)
        -> Result<bool, CallbackFailure>;
    fn cancel_animation_for_display_change(&self) -> Result<(), String>;
    fn cancel_animation_for_home_start(&self) -> Result<(), CallbackFailure>;
    fn check_animation_ready(&self) -> Result<(), String>;
    fn start_animation(&self) -> Result<(), CallbackFailure>;
    fn should_apply_input_consumer(&self, activity: Option<&crate::window_manager::activity_record::ActivityRecord>)
        -> Result<bool, CallbackFailure>;
    fn is_interesting_for_all_drawn(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<bool, CallbackFailure>;
}

/// The original in-process `IActivityManager.bootAnimationComplete()` call retained by WMS.
/// SystemServer installs its one AMS endpoint on this same WMS allocation. A local failure is
/// never classified as `RemoteException` by this contract, so it propagates to the caller.
pub(crate) trait WindowManagerBootAnimationComplete: Send + Sync {
    /// Synchronously enters AMS after WMS enables input and releases mGlobalLock.
    fn boot_animation_complete(&self) -> Result<(), CallbackFailure>;
    /// Another original IActivityManager method on that same AMS allocation.
    fn kill_pids_for_surface(&self, pids: &[i32], reason: Option<&str>, secure: bool)
        -> Result<bool, CallbackFailure>;
}

/// Original WMS WindowChangeListener. The same registered objects are shared by
/// the window-list and focus notifications; they do not own another window registry.
pub(in crate::window_manager) trait WindowChangeListener: Send + Sync {
    fn windows_changed(&self) -> Result<(), CallbackFailure>;
    fn focus_changed(&self) -> Result<(), CallbackFailure>;
}

// The generated table is also included by FirstBlock; this module consumes the later IDs.
#[allow(dead_code)]
pub(in crate::window_manager) mod resources {
    include!(concat!(
        env!("OUT_DIR"),
        "/wm_service_constructor_resource_ids.rs"
    ));
}

// One original waiting-for-drawn entry, retained until its normal finish/reset/timeout.
#[allow(dead_code)]
struct DrawnWindowCallback {
    container: crate::window_manager::root_window_container::DrawnWindowContainer,
    message: native_framework::native_message_client::Message,
}

// The original systemReady method-reference Runnable, on the existing UiThread.
// Its descriptor is resident metadata of this allocation, not a guessed Java lambda name.
struct LoadSettingsRoots {
    observer: Arc<SettingsObserver>,
    _owner: Arc<WindowManagerService>,
}
struct LoadSettingsTask {
    roots: Arc<LoadSettingsRoots>,
    token: native_framework::native_handler_runtime::CallbackToken,
    declaration_name: Vec<u16>,
}
impl native_framework::native_message::RustMessageCallback for LoadSettingsTask {
    fn identity(&self) -> native_framework::native_handler_runtime::CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { Some(self.declaration_name.clone()) }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.roots.observer.load_settings()
    }
}

/// The original WMS instance. Its constructor returns this same allocation before
/// SystemServer publishes the Binder and AMS synchronously attaches Root/DisplayContent.
/// A later constructor failure retains the allocation through the original registrations.
pub(crate) struct WindowManagerService {
    // Native promotion of the original captured WMS this for an escaping H message.
    self_reference: Weak<WindowManagerService>,
    handler: Handler,
    h_messages: TypedHandler<WmsMessage>,
    // Original mLastANRState: only the immutable text result survives the dump.
    last_anr_state: Mutex<Option<Arc<native_framework::native_fast_print_writer::StringWriterSnapshot>>>,
    animation_handler: Handler,
    sessions: Mutex<Vec<Arc<crate::window_manager::session::Session>>>,
    // Original non-volatile mShowAlertWindowNotifications, also read by Session's ctor.
    show_alert_window_notifications: AtomicBool,
    // The original mWindowMap, keyed by the actual IWindow Binder. addWindow and the
    // concrete WindowState producer are still unpaired; constructor emptiness is not
    // evidence that a running client has no WindowState.
    window_map: Mutex<Vec<(SpIBinder, crate::window_manager::window_state::WindowStateReference)>>,
    // Original WMS.mTransaction is allocated when first used by a paired client.
    transaction: std::sync::OnceLock<Mutex<Transaction>>,
    // Original mResizingWindows/mWindowsChanged, not a second window registry.
    // add/resize producers mutate this same list under the original global monitor.
    resizing_windows: Mutex<Vec<crate::window_manager::window_state::WindowStateReference>>,
    // Original mDestroySurface; destruction remains after resize reports and
    // freeze completion, not folded into resizing or the window registry.
    destroy_surface_windows: Mutex<Vec<crate::window_manager::window_state::WindowStateReference>>,
    // Original mForceRemoves. Leak recovery retains its actual windows until
    // WindowSurfacePlacer removes each entry before removeImmediately.
    force_removes: Mutex<Vec<crate::window_manager::window_state::WindowStateReference>>,
    windows_changed: AtomicBool,
    window_change_listeners: Mutex<Vec<Arc<dyn WindowChangeListener>>>,
    // Original independent RemoteCallbackList, including Binder deaths and active snapshots.
    keyguard_locked_state_listeners: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    dispatched_keyguard_locked_state: AtomicBool,
    pub(super) wallpaper_visibility_listeners: crate::window_manager::wallpaper_visibility_listeners::WallpaperVisibilityListeners,
    // Original ArrayList, retaining the actual WindowState until its shown-state
    // callback removes it. It is neither a second Window registry nor an ArraySet.
    hiding_non_system_overlay_windows: Mutex<Vec<crate::window_manager::window_state::WindowStateReference>>,
    input_to_window_map: Mutex<Vec<(Option<SpIBinder>, crate::window_manager::window_state::WindowStateReference)>>,
    // Original mFocusedInputTarget, assigned from the actual Input token maps,
    // not the separate DisplayContent.mCurrentFocus or a newly resolved window.
    focused_input_target: Mutex<Option<crate::window_manager::window_state::WindowStateReference>>,
    key_interception_info_for_token: Mutex<Vec<(Option<SpIBinder>, Arc<
        native_framework::native_key_interception_info::KeyInterceptionInfo>)>>,
    window_animation_scale_setting: AtomicU32,
    transition_animation_scale_setting: AtomicU32,
    animator_duration_scale_setting: AtomicU32,
    animations_disabled: AtomicBool,
    // Original nullable mTaskTransitionSpec. No current Native API issuer has
    // supplied a positive object; never fabricate one for app animation.
    task_transition_spec: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    vr_mode_enabled: AtomicBool,
    safe_mode: AtomicBool,
    display_ready: AtomicBool,
    focus_may_change: AtomicBool,
    transaction_sequence: AtomicI32,
    display_enabled: AtomicBool,
    event_dispatching_enabled: AtomicBool,
    force_display_enabled: AtomicBool,
    boot_animation_stopped: AtomicBool,
    boot_wait_for_windows_start_time: AtomicI64,
    display_frozen: AtomicBool,
    frozen_display_id: AtomicI32,
    display_freeze_time: AtomicI64,
    orientation_request_policy: Mutex<OrientationRequestPolicy>,
    windows_freezing_screen: AtomicI32,
    // Original Java-zeroed freeze bookkeeping. The positive client/app freeze
    // and stopFreezingDisplay owners remain explicit at their actual callers.
    client_freezing_screen: AtomicBool,
    apps_freezing_screen: AtomicI32,
    last_display_freeze_duration:AtomicI32,
    windows_insets_changed: AtomicI32,
    system_booted: AtomicBool,
    showing_boot_messages: AtomicBool,
    boot_animation_complete: Mutex<Option<Arc<dyn WindowManagerBootAnimationComplete>>>,
    // Original ArrayMap<WindowContainer, Message>: same container and same SDK message,
    // signed identity-hash order and equal-hash insertion, not a callback-token substitute.
    waiting_for_drawn_callbacks: Mutex<Vec<DrawnWindowCallback>>,
    system_ready: AtomicBool,
    is_touch_device: AtomicBool,
    is_fake_touch_device: AtomicBool,
    recents_animation_controller: Mutex<Option<Arc<dyn RecentsAnimationControllerForDisplayChange>>>,
    animation_transfer_map: Mutex<Vec<(Arc<dyn crate::window_manager::display_area::SurfaceAnimationAdapter>,
        Weak<dyn native_framework::native_window_container_token_client::WindowContainerIdentity>)>>,
    // Original Object slot: it may contain a diagnostic String or the same
    // escaping WindowState lease propagated from WindowAnimator through Root.
    last_finished_freeze_source: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    hard_keyboard_available: AtomicBool,
    hard_keyboard_status_change_listener:
        Mutex<Option<Arc<dyn HardKeyboardStatusChangeListener>>>,
    ime_target_change_listener:
        Mutex<Option<Arc<dyn crate::window_manager::window_manager_local_service::ImeTargetChangeListener>>>,
    has_wide_color_gamut_support: AtomicBool,
    has_hdr_support: AtomicBool,
    pointer_location_enabled: AtomicBool,
    vr2d_display_id: AtomicI32,
    current_user_id: AtomicI32,
    device_policy_receiver: NativeBroadcastReceiverObject,
    app_transition_notifier: Arc<AppTransitionNotifier>,
    input_callback: Arc<InputManagerCallback>,
    window_context_listener_controller: Arc<WindowContextListenerController>,
    binder: Mutex<Option<WpIBinder>>,
    mouse_position_tracker: Arc<MousePositionTracker>,
    first_block: Mutex<Option<FirstBlock>>,
    animator: Mutex<Option<Arc<WindowAnimator>>>,
    root: Mutex<Option<Arc<RootWindowContainer>>>,
    use_blast: Mutex<Option<bool>>,
    sync_engine: Mutex<Option<Arc<BlastSyncEngine>>>,
    window_placer: Mutex<Option<Arc<WindowSurfacePlacer>>>,
    snapshot_controller: Mutex<Option<Arc<SnapshotController>>>,
    window_tracing: Mutex<Option<Arc<WindowTracing>>>,
    transition_tracer: Mutex<Option<Arc<TransitionTracer>>>,
    display_manager: Mutex<Option<NativeContextDisplayManager>>,
    keyguard_disable_handler: Mutex<Option<Arc<KeyguardDisableHandler>>>,
    power_manager: Mutex<Option<Arc<NativeContextPowerManager>>>,
    power_manager_internal: Mutex<Option<Arc<PowerManagerInternal>>>,
    screen_frozen_lock: Mutex<Option<Arc<PowerWakeLock>>>,
    rotation_watcher_controller: Mutex<Option<Arc<RotationWatcherController>>>,
    // Original nullable controller, separate from its one death-recipient identity.
    display_change_controller: Mutex<Option<Arc<native_framework::native_display_change::Controller>>>,
    display_change_controller_death: native_framework::native_binder_death::BinderDeathRecipient,
    display_notification_controller: Mutex<Option<Arc<DisplayWindowListenerController>>>,
    display_ime_policy_cache: Mutex<Arc<BTreeMap<i32, i32>>>,
    task_system_bars_listener_controller: Mutex<Option<Arc<TaskSystemBarsListenerController>>>,
    activity_manager: Mutex<Option<SpIBinder>>,
    am_internal: Mutex<Option<ActivityManagerInternal>>,
    um_internal: Mutex<Option<UserManagerInternal>>,
    app_ops: Mutex<Option<Arc<NativeContextAppOpsManager>>>,
    pm_internal: Mutex<Option<PackageManagerInternal>>,
    test_utility_service: Mutex<Option<TestUtilityService>>,
    force_desktop_mode_on_external_displays: AtomicBool,
    display_window_settings_provider: Mutex<Option<Arc<Mutex<DisplayWindowSettingsProvider>>>>,
    display_window_settings: Mutex<Option<Arc<DisplayWindowSettings>>>,
    latency_tracker: Mutex<Option<LatencyTracker>>,
    maximum_obscuring_opacity_for_touch: AtomicU32,
    initializing_settings_observer: Mutex<Option<Arc<SettingsObserver>>>,
    settings_observer: Mutex<Option<Arc<SettingsObserver>>>,
    surface_animation_runner: Mutex<Option<Arc<SurfaceAnimationRunner>>>,
    allow_theater_mode_wake_from_layout: AtomicBool,
    task_positioning_controller: Mutex<Option<Arc<TaskPositioningController>>>,
    drag_drop_controller: Mutex<Option<Arc<DragDropController>>>,
    high_refresh_rate_denylist: Mutex<Option<Arc<HighRefreshRateDenylist>>>,
    constants: Mutex<Option<Arc<WindowManagerConstants>>>,
    embedded_window_controller: Mutex<Option<Arc<EmbeddedWindowController>>>,
    display_area_policy_provider: Mutex<Option<Arc<DisplayAreaPolicyProvider>>>,
    display_hash_controller: Mutex<Option<Arc<DisplayHashController>>>,
    anr_controller: Mutex<Option<Arc<AnrController>>>,
    starting_surface_controller: Mutex<Option<Arc<StartingSurfaceController>>>,
    blur_controller: Mutex<Option<Arc<BlurController>>>,
    task_fps_callback_controller: Mutex<Option<Arc<TaskFpsCallbackController>>>,
    accessibility_controller: Mutex<Option<Arc<AccessibilityController>>>,
    // Root.setWindowManager runs after WMS.main returns; its per-display constructors
    // use these same process/current-thread and Settings provider holders.
    system_thread: Arc<NativeSystemActivityThread>,
    display_settings_client: NativeWmDisplaySettingsClient,
    display_device_config: SystemServerDeviceConfig,
}

struct WmsAnimationLowPowerListener {
    service: std::sync::Weak<WindowManagerService>,
}

struct WindowHideTimeoutRoots {
    _window: crate::window_manager::window_state::WindowStateReference,
    _service: Arc<WindowManagerService>,
}
struct AccessibilityFocusRoots {
    _display: Arc<crate::window_manager::display_content::DisplayContent>,
    _controller: Arc<AccessibilityController>,
    _service: Arc<WindowManagerService>,
}

struct SuspendedPackagesReceiver {
    // The Java anonymous BroadcastReceiver holds its enclosing WMS strongly. ContextImpl's
    // LoadedApk dispatcher retains this object even if a later constructor operation fails.
    service: Arc<WindowManagerService>,
}

struct DevicePolicyStateReceiver {
    // This field initializer runs before LockGuard's first constructor-body statement.
    // LockGuard retains the WMS for process life even if a later constructor step fails.
    service: std::sync::Weak<WindowManagerService>,
}

impl NativeBroadcastReceiver for DevicePolicyStateReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        pending_result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref().ok_or_else(|| {
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, None::<&str>)
        })?;
        if action != "android.app.action.DEVICE_POLICY_MANAGER_STATE_CHANGED" {
            return Ok(());
        }
        let service = self.service.upgrade().ok_or_else(|| {
            ReceiverCallbackError::Diagnostic(
                "LockGuard released WMS while its device-policy receiver remained registered".to_owned(),
            )
        })?;
        let keyguard = service.keyguard_disable_handler.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| {
                ReceiverCallbackError::Diagnostic(
                    "WMS device-policy receiver fired before mKeyguardDisableHandler assignment".to_owned(),
                )
            })?;
        keyguard.update_keyguard_enabled(pending_result.sending_user_id())
            .map_err(Into::into)
    }
}

impl NativeBroadcastReceiver for SuspendedPackagesReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        let affected = delivery
            .intent
            .extra_changed_package_list
            .as_ref()
            .and_then(Option::as_ref);
        let suspended = delivery.intent.action.as_deref()
            == Some("android.intent.action.PACKAGES_SUSPENDED");
        // Arrays.asList(null) throws after the action comparison, before WMS takes mGlobalLock.
        let affected = affected.ok_or_else(|| {
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, None::<&str>)
        })?;
        // Root only calls ArraySet.contains; its hash-ordered iteration is never observed.
        let packages = affected.iter().cloned().collect::<Vec<_>>();
        self.service
            .update_hidden_while_suspended_state(&packages, suspended)
            .map_err(Into::into)
    }
}

impl LowPowerModeListener for WmsAnimationLowPowerListener {
    fn on_low_power_mode_changed(&self, state: LowPowerState) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| {
            CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "PowerManagerInternal callback after WMS release",
            ))
        })?;
        service.on_animation_low_power_mode_changed(state.battery_saver_enabled)
    }
}

impl
    MainPrefix<
        NativeApplicationContext,
        Arc<InputManagerService>,
        Arc<PhoneWindowManager>,
        Arc<ActivityTaskManagerAuthority>,
    >
{
    /// Enters the original synchronous DisplayThread constructor slot. A constructor exception
    /// stays on the DisplayThread's uncaught-failure path; a rejected post retains Java's null
    /// result. Root attachment and Policy initialization remain later SystemServer phases.
    pub(crate) fn construct_unpublished_on_display_thread(
        self,
        activity_thread: Arc<NativeSystemActivityThread>,
        device_config: SystemServerDeviceConfig,
        settings: NativeSettingsIntClient,
    ) -> Result<Option<Arc<WindowManagerService>>, AnyError> {
        let display_thread = DisplayThread::process_shared()?;
        let result = Arc::new(Mutex::new(None));
        let posted_result = Arc::clone(&result);
        let completed = display_thread.handler().run_with_scissors(move || {
            let instance = self.construct_through_local_services_on_display_thread(
                Arc::clone(&activity_thread), device_config, &settings,
            ).map_err(CallbackFailure::from_boxed)?;
            *posted_result.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(instance);
            Ok(())
        }, 0)?;
        if !completed {
            return Ok(None);
        }
        let instance = result.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        Ok(instance)
    }

    /// Constructs through AccessibilityController, the final Java constructor statement.
    /// This is kept on DisplayThread; SystemServer alone controls later publication.
    pub(in crate::window_manager) fn construct_through_local_services_on_display_thread(
        self,
        activity_thread: Arc<NativeSystemActivityThread>,
        device_config: SystemServerDeviceConfig,
        settings: &NativeSettingsIntClient,
    ) -> Result<Arc<WindowManagerService>, AnyError> {
        let display_thread = DisplayThread::process_shared()?;
        assert!(
            display_thread.handler().is_current_thread(),
            "WMS constructor must run on DisplayThread"
        );
        // `new H()` and `new Handler(AnimationThread.getHandler().getLooper())` are Java
        // instance field initializers, before LockGuard's constructor-body first statement.
        let handler = display_thread.queue().create_handler(false, false);
        let animation_handler = AnimationThread::process_shared()?
            .handler()
            .queue()
            .create_handler(false, false);
        let display_device_config = device_config.clone();
        let display_settings_client = settings.wm_display_settings();
        let owner = Arc::new_cyclic(|self_weak| WindowManagerService {
            self_reference: self_weak.clone(),
            handler: handler.clone(),
            h_messages: handler.typed(Arc::new(WmsHandlerDispatcher::new(self_weak.clone()))),
            last_anr_state: Mutex::new(None),
            animation_handler: animation_handler.clone(),
            sessions: Mutex::new(Vec::new()),
            show_alert_window_notifications: AtomicBool::new(true),
            window_map: Mutex::new(Vec::new()),
            transaction: std::sync::OnceLock::new(),
            resizing_windows: Mutex::new(Vec::new()),
            destroy_surface_windows: Mutex::new(Vec::new()),
            force_removes: Mutex::new(Vec::new()),
            windows_changed: AtomicBool::new(false),
            window_change_listeners: Mutex::new(Vec::new()),
            keyguard_locked_state_listeners: native_framework::native_remote_callback_list::RemoteCallbackList::new(),
            dispatched_keyguard_locked_state: AtomicBool::new(false),
            wallpaper_visibility_listeners: crate::window_manager::wallpaper_visibility_listeners::WallpaperVisibilityListeners::new(),
            hiding_non_system_overlay_windows: Mutex::new(Vec::new()),
            input_to_window_map: Mutex::new(Vec::new()),
            focused_input_target: Mutex::new(None),
            key_interception_info_for_token: Mutex::new(Vec::new()),
            window_animation_scale_setting: AtomicU32::new(1.0f32.to_bits()),
            transition_animation_scale_setting: AtomicU32::new(1.0f32.to_bits()),
            animator_duration_scale_setting: AtomicU32::new(1.0f32.to_bits()),
            animations_disabled: AtomicBool::new(false),
            task_transition_spec: Mutex::new(None),
            vr_mode_enabled: AtomicBool::new(false),
            safe_mode: AtomicBool::new(false),
            display_ready: AtomicBool::new(false),
            focus_may_change: AtomicBool::new(false),
            transaction_sequence: AtomicI32::new(0),
            display_enabled: AtomicBool::new(false),
            event_dispatching_enabled: AtomicBool::new(false),
            force_display_enabled: AtomicBool::new(false),
            boot_animation_stopped: AtomicBool::new(false),
            boot_wait_for_windows_start_time: AtomicI64::new(-1),
            display_frozen: AtomicBool::new(false),
            orientation_request_policy: Mutex::new(OrientationRequestPolicy {
                disabled: false, mapping: BTreeMap::new(),
            }),
            windows_freezing_screen: AtomicI32::new(0),
            client_freezing_screen:AtomicBool::new(false),
            apps_freezing_screen:AtomicI32::new(0),
            last_display_freeze_duration:AtomicI32::new(0),
            frozen_display_id: AtomicI32::new(-1),
            display_freeze_time: AtomicI64::new(0),
            windows_insets_changed: AtomicI32::new(0),
            system_booted: AtomicBool::new(false),
            showing_boot_messages: AtomicBool::new(false),
            boot_animation_complete: Mutex::new(None),
            waiting_for_drawn_callbacks: Mutex::new(Vec::new()),
            system_ready: AtomicBool::new(false),
            is_touch_device: AtomicBool::new(false),
            is_fake_touch_device: AtomicBool::new(false),
            recents_animation_controller: Mutex::new(None),
            animation_transfer_map: Mutex::new(Vec::new()),
            last_finished_freeze_source: Mutex::new(None),
            hard_keyboard_available: AtomicBool::new(false),
            hard_keyboard_status_change_listener: Mutex::new(None),
            ime_target_change_listener: Mutex::new(None),
            has_wide_color_gamut_support: AtomicBool::new(false),
            has_hdr_support: AtomicBool::new(false),
            pointer_location_enabled: AtomicBool::new(false),
            vr2d_display_id: AtomicI32::new(-1), // Display.INVALID_DISPLAY
            current_user_id: AtomicI32::new(0), // Java mCurrentUserId field default
            device_policy_receiver: NativeBroadcastReceiverObject::new(Box::new(
                DevicePolicyStateReceiver { service: self_weak.clone() },
            )),
            app_transition_notifier: Arc::new(AppTransitionNotifier::new(self_weak.clone())),
            input_callback: Arc::new(InputManagerCallback::new(self_weak.clone())),
            window_context_listener_controller: WindowContextListenerController::new(self_weak.clone()),
            binder: Mutex::new(None),
            mouse_position_tracker: Arc::new(MousePositionTracker::new()),
            first_block: Mutex::new(None),
            animator: Mutex::new(None),
            root: Mutex::new(None),
            use_blast: Mutex::new(None),
            sync_engine: Mutex::new(None),
            window_placer: Mutex::new(None),
            snapshot_controller: Mutex::new(None),
            window_tracing: Mutex::new(None),
            transition_tracer: Mutex::new(None),
            display_manager: Mutex::new(None),
            keyguard_disable_handler: Mutex::new(None),
            power_manager: Mutex::new(None),
            power_manager_internal: Mutex::new(None),
            screen_frozen_lock: Mutex::new(None),
            rotation_watcher_controller: Mutex::new(None),
            display_change_controller: Mutex::new(None),
            display_change_controller_death: native_framework::native_binder_death::BinderDeathRecipient::new_fallible({
                let service = self_weak.clone();
                move |_| {
                    if let Some(service) = service.upgrade() {
                        // Original death lambda does not take mGlobalLock. Last
                        // object/code release must remain outside the Rust borrow.
                        let retired = service.display_change_controller.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                        drop(retired);
                    }
                    Ok(())
                }
            }),
            display_notification_controller: Mutex::new(None),
            display_ime_policy_cache: Mutex::new(Arc::new(BTreeMap::new())),
            task_system_bars_listener_controller: Mutex::new(None),
            activity_manager: Mutex::new(None),
            am_internal: Mutex::new(None),
            um_internal: Mutex::new(None),
            app_ops: Mutex::new(None),
            pm_internal: Mutex::new(None),
            test_utility_service: Mutex::new(None),
            force_desktop_mode_on_external_displays: AtomicBool::new(false),
            display_window_settings_provider: Mutex::new(None),
            display_window_settings: Mutex::new(None),
            latency_tracker: Mutex::new(None),
            maximum_obscuring_opacity_for_touch: AtomicU32::new(0.8f32.to_bits()),
            initializing_settings_observer: Mutex::new(None),
            settings_observer: Mutex::new(None),
            surface_animation_runner: Mutex::new(None),
            allow_theater_mode_wake_from_layout: AtomicBool::new(false),
            task_positioning_controller: Mutex::new(None),
            drag_drop_controller: Mutex::new(None),
            high_refresh_rate_denylist: Mutex::new(None),
            constants: Mutex::new(None),
            embedded_window_controller: Mutex::new(None),
            display_area_policy_provider: Mutex::new(None),
            display_hash_controller: Mutex::new(None),
            anr_controller: Mutex::new(None),
            starting_surface_controller: Mutex::new(None),
            blur_controller: Mutex::new(None),
            task_fps_callback_controller: Mutex::new(None),
            accessibility_controller: Mutex::new(None),
            system_thread: Arc::clone(&activity_thread),
            display_settings_client,
            display_device_config,
        });
        crate::lock_guard::install_lock(&owner, crate::lock_guard::INDEX_WINDOW)?;
        // DeviceConfig is a stateless view over the same provider holder. Keep one reference
        // for LatencyTracker's later static getInstance slot; FirstBlock consumes the other.
        let latency_device_config = device_config.clone();
        let denylist_device_config = device_config.clone();
        let constants_device_config = device_config.clone();
        let starting_surface_device_config = device_config.clone();
        let first = FirstBlock::construct(
            self.context,
            self.input_manager,
            self.show_boot_messages,
            self.policy,
            self.activity_task_manager,
            &activity_thread,
            device_config,
            handler,
            animation_handler.clone(),
        )?;
        *owner
            .first_block
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(first);
        let animator = WindowAnimator::new(&owner, &animation_handler)?;
        *owner
            .animator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(animator);
        let root = RootWindowContainer::new(&owner)?;
        *owner
            .root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(root);
        let context = owner
            .first_block
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("WMS first block assigned before Root")
            .context
            .clone();
        let resolver = context
            .content_resolver()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if !settings.matches_resolver(&resolver) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "WMS Settings.Global reader does not use mContext's ContentResolver",
            )
            .into());
        }
        let use_blast = settings.global("use_blast_adapter_vr", 1)? == 1;
        *owner
            .use_blast
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(use_blast);
        let sync_engine = BlastSyncEngine::new(&owner, &owner.handler);
        *owner
            .sync_engine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sync_engine);
        let window_placer = WindowSurfacePlacer::new(&owner, &animation_handler);
        *owner
            .window_placer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(window_placer);
        let snapshots = Arc::new(SnapshotController::new(&context, &owner.handler)?);
        *owner
            .snapshot_controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(snapshots);
        let display_choreographer = Choreographer::get_instance()?;
        let tracing = WindowTracing::create_default_and_start_looper(
            &owner,
            display_choreographer,
            owner.global_lock_for_animator()?,
        );
        *owner
            .window_tracing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tracing);
        *owner
            .transition_tracer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(TransitionTracer::new()));
        let policy = owner
            .first_block
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("WMS policy assigned before LocalServices registration")
            .policy
            .clone();
        policy.publish_local_service()?;
        let display_manager = context.display_manager()?;
        *owner
            .display_manager
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(display_manager);
        let keyguard_disable_handler = KeyguardDisableHandler::create(policy, &owner.handler);
        *owner
            .keyguard_disable_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(keyguard_disable_handler);
        owner.construct_power_fields(&context)?;
        *owner
            .rotation_watcher_controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(RotationWatcherController::new(&owner));
        *owner
            .display_notification_controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(DisplayWindowListenerController::new(&owner));
        *owner
            .task_system_bars_listener_controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(TaskSystemBarsListenerController::new()?);
        *owner
            .activity_manager
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            native_framework::native_activity_manager_framework_client::get_service()?;
        *owner
            .am_internal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = ActivityManagerInternal::get();
        *owner
            .um_internal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = UserManagerInternal::get();
        // Context's cached AppOpsManager is assigned before the local listener is created.
        // The manager's mModeWatchers keeps the same listener/Binder callback for both calls.
        let app_ops = context.appops_manager()?.map(Arc::new);
        *owner
            .app_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = app_ops.clone();
        let app_ops = app_ops.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound,
            "NullPointerException: Context.APP_OPS_SERVICE returned null"))?;
        let callback_owner = Arc::clone(&owner);
        let listener = ModeChangeListener::new_internal(move |_, _| {
            callback_owner.update_app_ops_state()
        });
        app_ops.start_watching_mode(OP_SYSTEM_ALERT_WINDOW, None, &listener)?;
        app_ops.start_watching_mode(OP_TOAST_WINDOW, None, &listener)?;
        *owner
            .pm_internal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = PackageManagerInternal::get();
        *owner
            .test_utility_service
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = TestUtilityService::get();
        let mut suspend_packages_filter = IntentFilter::default();
        suspend_packages_filter.add_action("android.intent.action.PACKAGES_SUSPENDED");
        suspend_packages_filter.add_action("android.intent.action.PACKAGES_UNSUSPENDED");
        let receiver_object = NativeBroadcastReceiverObject::new(Box::new(
            SuspendedPackagesReceiver { service: Arc::clone(&owner) },
        ));
        let receiver = activity_thread.broadcast_receiver_in_context(
            &context, &receiver_object, None,
        )?;
        let package_name = context.package_name();
        let receiver_id = receiver_id_for_object(
            "com.android.server.wm.WindowManagerService$8",
            receiver_object.identity_hash_code(),
        );
        // UserHandle.ALL is -1. ContextImpl selects ActivityThread's main Handler when the
        // Java call passes a null scheduler; register_filter preserves local dispatcher state
        // when AMS registration fails. Its sticky result is ignored by the original caller.
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter: suspend_packages_filter,
            package_name,
            feature_id: None,
            receiver_id: Some(receiver_id),
            required_permission: None,
            user_id: -1,
            flags: 0,
        })?;
        // Each getter reads through mContext's same resolver; each result is fixed and assigned
        // before the next getter starts, preserving failure and partial-construction state.
        let window_scale = fix_scale(settings.global_float(
            "window_animation_scale",
            f32::from_bits(owner.window_animation_scale_setting.load(Ordering::Relaxed)),
        )?);
        owner.window_animation_scale_setting
            .store(window_scale.to_bits(), Ordering::Relaxed);
        // getTransitionAnimationScaleSetting evaluates the Resources default before entering
        // Settings.Global.getFloat, after the window-animation field has already been assigned.
        let transition_default = context.context_float(
            resources::CONFIG_APPTRANSITIONANIMATIONDURATIONSCALEDEFAULT,
        )?;
        let transition_scale = fix_scale(settings.global_float(
            "transition_animation_scale", transition_default,
        )?);
        owner.transition_animation_scale_setting
            .store(transition_scale.to_bits(), Ordering::Relaxed);
        let animator_scale = fix_scale(settings.global_float(
            "animator_duration_scale",
            f32::from_bits(owner.animator_duration_scale_setting.load(Ordering::Relaxed)),
        )?);
        // setAnimatorDurationScale assigns the WMS field before ValueAnimator notifies its
        // process-shared weak listeners synchronously on this DisplayThread.
        owner.animator_duration_scale_setting
            .store(animator_scale.to_bits(), Ordering::Relaxed);
        native_framework::native_value_animator::set_duration_scale(animator_scale)?;
        owner.force_desktop_mode_on_external_displays.store(
            settings.global("force_desktop_mode_on_external_displays", 0)? != 0,
            Ordering::Relaxed,
        );
        let display_settings_path = settings.global_string("wm_display_settings_path")?;
        let display_settings_provider = Arc::new(Mutex::new(
            self.display_window_settings_provider,
        ));
        *owner.display_window_settings_provider.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::clone(&display_settings_provider));
        if let Some(path) = display_settings_path.as_deref() {
            display_settings_provider.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_base_settings_file_path(Some(path))?;
        }
        *owner.display_window_settings.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(DisplayWindowSettings::new(&owner, &display_settings_provider)));
        let mut device_policy_filter = IntentFilter::default();
        device_policy_filter.add_action("android.app.action.DEVICE_POLICY_MANAGER_STATE_CHANGED");
        let receiver = activity_thread.broadcast_receiver_in_context(
            &context, &owner.device_policy_receiver, None,
        )?;
        let receiver_id = receiver_id_for_object(
            "com.android.server.wm.WindowManagerService$2",
            owner.device_policy_receiver.identity_hash_code(),
        );
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter: device_policy_filter,
            package_name: context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id),
            required_permission: None,
            user_id: -1,
            flags: 0,
        })?;
        let latency_tracker = LatencyTracker::get_instance(
            Some(activity_thread.application_context()), latency_device_config,
        )?;
        *owner.latency_tracker.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(latency_tracker);
        let observer = SettingsObserver::new(&owner, context.clone(), (*settings).clone())?;
        // The Java field assignment happens after its constructor returns. Retain a separate
        // construction reference so earlier successful resolver registrations survive a later
        // constructor exception while LockGuard still roots this same WMS object.
        *owner.initializing_settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer.clone());
        observer.register()?;
        *owner.settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer);
        owner.initializing_settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        // The outer SurfaceAnimationRunner constructor evaluates its Transaction supplier
        // before its own instance field initializers and before reading mPowerManagerInternal.
        let frame_transaction = Transaction::new();
        let power_manager_internal = owner.power_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let surface_animation_runner = SurfaceAnimationRunner::new(
            frame_transaction, power_manager_internal)?;
        *owner.surface_animation_runner.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(surface_animation_runner);
        owner.allow_theater_mode_wake_from_layout.store(
            context.context_boolean_classified(
                resources::CONFIG_ALLOWTHEATERMODEWAKEFROMWINDOWLAYOUT)?,
            Ordering::Relaxed,
        );
        *owner.task_positioning_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(TaskPositioningController::new(&owner));
        *owner.drag_drop_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(DragDropController::new(&owner, &owner.handler));
        *owner.high_refresh_rate_denylist.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(HighRefreshRateDenylist::create(
                &context, denylist_device_config)?));
        let atm = owner.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("WMS first block assigned before WindowManagerConstants")
            .atm.upgrade().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "ATMS released before WindowManagerConstants construction"))?;
        // The original Runnable captures the same WMS; DeviceConfig may retain it even if a
        // later constructor step fails. No Rust data Mutex is held while traversing displays.
        let callback_owner = Arc::clone(&owner);
        let update_displays = Arc::new(move || {
            let root = callback_owner.root.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
            root.update_system_gesture_exclusion_limits().map_err(CallbackFailure::new)
        });
        let constants = Arc::new(WindowManagerConstants::new(
            &atm, constants_device_config, update_displays));
        *owner.constants.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&constants));
        constants.start(HandlerExecutor::new(&owner.handler))?;
        window_manager_local_service::publish(&owner)?;
        ImeTargetVisibilityPolicy::publish(&owner)?;
        *owner.embedded_window_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(EmbeddedWindowController::new(&atm));
        *owner.display_area_policy_provider.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(
                DisplayAreaPolicyProvider::from_resources(&context,
                    resources::CONFIG_DEVICESPECIFICDISPLAYAREAPOLICYPROVIDER)?));
        *owner.display_hash_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(DisplayHashController::new(&context)?);
        owner.set_global_shadow_settings()?;
        *owner.anr_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(AnrController::new(&owner));
        let main_executor = HandlerExecutor::new(&context.main_thread_handler()?);
        *owner.starting_surface_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(StartingSurfaceController::new(&owner,
                starting_surface_device_config, main_executor)?);
        let power_manager = owner.power_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("WMS mPowerManager assigned before BlurController");
        let blur = BlurController::construct(context.clone(), power_manager,
            &activity_thread, (*settings).clone())?;
        *owner.blur_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(blur);
        *owner.task_fps_callback_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(TaskFpsCallbackController::new(context));
        *owner.accessibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(AccessibilityController::new(&owner, &owner.handler)?);
        Ok(owner)
    }
}

impl WindowManagerFuncs for WindowManagerService {
    fn on_user_activity_event_touch(&self) -> Result<(), CallbackFailure> {
        let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        display.display_policy_for_window_add()?.on_user_activity_event_touch()
    }

    fn on_power_key_down(&self, screen_on: bool) -> Result<(), CallbackFailure> {
        self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .for_all_display_policies(|policy| policy.on_power_key_down(screen_on))
    }

    fn stop_app_switches_for_home(&self) -> Result<(), CallbackFailure> {
        self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
            .stop_app_switches()
    }

    fn close_system_dialogs_for_home_key(&self) -> Result<(), CallbackFailure> {
        self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
            .close_system_dialogs_for_home_key()
    }

    fn start_home_on_display_from_key(&self, display_id: i32) -> Result<(), CallbackFailure> {
        let user_id = self.user_assigned_to_display_for_home(display_id)?;
        self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
            .start_home_on_display(user_id, display_id, "startDockOrHome", true, true)?;
        Ok(())
    }
    fn screen_turning_off(&self, display_id: i32, listener: Arc<dyn ScreenOffListener>)
        -> Result<(), CallbackFailure> {
        let owner = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let snapshots = self.snapshot_controller_for_activity()?;
        snapshots.task.screen_turning_off(owner, display_id, listener)
    }
    fn enable_screen_if_needed(&self) -> Result<(), CallbackFailure> {
        self.enable_screen_if_needed_for_placement()
    }
    fn get_camera_lens_cover_state(&self) -> Result<i32, CallbackFailure> {
        let input = self.input_manager_for_display_content().map_err(CallbackFailure::new)?;
        let switch = input.get_switch_state(-1, 0xffff_ff00, 9);
        Ok(match switch.cmp(&0) { std::cmp::Ordering::Greater => 1,
            std::cmp::Ordering::Equal => 0, std::cmp::Ordering::Less => -1 })
    }
    fn is_app_transition_state_idle(&self) -> Result<bool, CallbackFailure> {
        let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        Ok(display.app_transition_for_launch()?.is_idle())
    }
    fn get_lid_state(&self) -> Result<i32, CallbackFailure> {
        const SOURCE_ANY: u32 = 0xffff_ff00;
        const SW_LID: i32 = 0;
        let input = self.input_manager_for_display_content()
            .map_err(CallbackFailure::new)?;
        let switch_state = input.get_switch_state(-1, SOURCE_ANY, SW_LID);
        Ok(match switch_state.cmp(&0) {
            std::cmp::Ordering::Greater => 0, // LID_CLOSED
            std::cmp::Ordering::Equal => 1,   // LID_OPEN
            std::cmp::Ordering::Less => -1,   // LID_ABSENT
        })
    }

    fn update_rotation(&self, always_send_configuration: bool, force_relayout: bool)
        -> Result<(), CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(
                    io::Error::new(io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
            let children = root.display_children_for_rotation().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            let mut layout_needed = false;
            for child in children {
                let changed = child.update_rotation_unchecked_for_policy()?;
                if changed {
                    self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                        .task_change_notifications().notify_on_activity_rotation(child.display_id())?;
                    if child.rotation_configuration_deferred()? { continue; }
                }
                if force_relayout {
                    child.set_layout_needed_for_policy();
                    layout_needed = true;
                }
                if changed || always_send_configuration {
                    child.send_new_configuration_for_policy()
                        .map_err(PlacementError::into_callback_failure)?;
                }
            }
            if layout_needed {
                self.perform_surface_placement_locked()?;
            }
            Ok(())
        })
    }

    fn lock_device_now(&self) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "WMS lockDeviceNow DevicePolicy callback is unfinished")))
    }

    fn on_user_switched(&self) -> Result<(), CallbackFailure> {
        let observer = self.settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        observer.update_system_ui_settings(true)?;
        // updateSystemUiSettings has already released its own mGlobalLock.
        // The original second synchronized block resets each same live policy.
        self.global_lock_for_animator()?.with_lock(|| {
            self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .for_all_display_policies(|policy| policy.reset_system_bar_attributes())
        })
    }

    fn notify_keyguard_trusted_changed(&self) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            if self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .is_keyguard_showing_for_window(0) {
                self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                    .ensure_activity_visibility(None, 0, false, true)?;
            }
            Ok(())
        })
    }

    fn on_keyguard_showing_and_not_occluded_changed(&self)
        -> Result<(), CallbackFailure> {
        let owner = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "Native WMS retired before Keyguard Handler admission")))?;
        owner.post_keyguard_message(WmsMessage::RecomputeFocus { owner: owner.clone() }, 61)?;
        owner.post_keyguard_message(WmsMessage::DispatchKeyguardLockedState { owner: owner.clone() }, 0)
    }
}

impl WindowManagerService {
    fn post_keyguard_message(self: &Arc<Self>, event: WmsMessage, what: i32)
        -> Result<(), CallbackFailure> {
        let source: Arc<dyn Send + Sync> = self.clone();
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), source.clone()));
        match self.handler.typed(dispatcher).send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_recompute_focus(&self) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            self.update_focused_window_locked(0, true).map(|_| ())
        })
    }

    pub(super) fn broadcast_failure(failure: native_framework::native_remote_callback_list::BroadcastFailure)
        -> CallbackFailure {
        use native_framework::native_remote_callback_list::BroadcastFailure;
        match failure {
            BroadcastFailure::AlreadyBroadcasting => native_throwable_sdk::illegal_state_message(Some(&
                "beginBroadcast() called while already in a broadcast".to_utf16_vec())),
            BroadcastFailure::NotBroadcasting => native_throwable_sdk::illegal_state_message(Some(&
                "finishBroadcast() called outside of a broadcast".to_utf16_vec())),
            BroadcastFailure::LockPoisoned => CallbackFailure::new(failure),
        }
    }

    pub(in crate::window_manager) fn handle_dispatch_keyguard_locked_state(&self) -> Result<(), CallbackFailure> {
        let locked = self.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_showing();
        if self.dispatched_keyguard_locked_state.load(Ordering::Relaxed) == locked { return Ok(()); }
        let snapshot = self.keyguard_locked_state_listeners.begin_broadcast_explicit_typed()
            .map_err(Self::broadcast_failure)?;
        // Original has no finally: a non-Remote failure leaves the same active broadcast intact.
        for binder in snapshot.callbacks() {
            let callback = native_framework::native_keyguard_client::locked_state_listener_from_binder(binder.clone())
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            if let Err(failure) = callback.on_keyguard_locked_state_changed(locked) {
                if !failure.remote_exception { return Err(failure.failure); }
            }
        }
        snapshot.finish_typed().map_err(Self::broadcast_failure)?;
        self.dispatched_keyguard_locked_state.store(locked, Ordering::Relaxed);
        Ok(())
    }

    fn enforce_subscribe_to_keyguard_locked_state_permission(&self) -> Result<(), CallbackFailure> {
        const PERMISSION: &str = "android.permission.SUBSCRIBE_TO_KEYGUARD_LOCKED_STATE";
        self.context_for_display_content().map_err(CallbackFailure::new)?
            .enforce_calling_or_self_permission(PERMISSION, Some(
                "android.permission.SUBSCRIBE_TO_KEYGUARD_LOCKED_STATE permission required to subscribe to keyguard locked state changes"))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
    fn check_calling_permission_for_keyguard(&self, permission: &str, function: &str)
        -> Result<bool, CallbackFailure> {
        if binder::ThreadState::get_calling_pid() == std::process::id() as i32 { return Ok(true); }
        let granted = self.context_for_display_content().map_err(CallbackFailure::new)?
            .check_calling_permission(permission)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
        if granted { return Ok(true); }
        if native_framework::native_protolog_owner::wm_error_enabled() {
            let function: Vec<u16> = function.to_utf16_vec();
            let pid: Vec<u16> = i64::from(binder::ThreadState::get_calling_pid()).to_string().to_utf16_vec();
            let uid: Vec<u16> = i64::from(binder::ThreadState::get_calling_uid()).to_string().to_utf16_vec();
            let permission: Vec<u16> = permission.to_utf16_vec();
            // CodeUtils.hash(com/android/server/wm/WindowManagerService.java, ..., WARN,
            // WM_ERROR) = 1563755163. Text uses the original number spelling; proto's
            // still-unpaired positive receiver is not represented by string parameters.
            native_framework::native_protolog_owner::warn_wm_error_strings(1563755163,
                &"Permission Denial: %s from pid=%d, uid=%d requires %s".to_utf16_vec(),
                &[Some(&function), Some(&pid), Some(&uid), Some(&permission)])?;
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn set_recents_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        if !self.check_calling_permission_for_keyguard(
            "android.permission.STATUS_BAR", "setRecentsVisibility()")? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Requires STATUS_BAR permission".to_utf16_vec())));
        }
        self.global_lock_for_animator()?.with_lock(|| {
            self.policy_for_display_content().map_err(CallbackFailure::new)?
                .set_recents_visibility_lw(visible);
            Ok(())
        })
    }
    pub(in crate::window_manager) fn is_keyguard_secure_for_controller(&self, user: i32) -> Result<bool, CallbackFailure> {
        let calling_user = native_framework::native_user_handle::get_user_id(
            binder::ThreadState::get_calling_uid() as i32);
        if user != calling_user && !self.check_calling_permission_for_keyguard(
            "android.permission.INTERACT_ACROSS_USERS", "isKeyguardSecure")? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Requires INTERACT_ACROSS_USERS permission".to_utf16_vec())));
        }
        let _identity = BinderCallingIdentity::clear();
        self.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_secure(user)
    }

    /// Original IWindowManager query, also consumed by TrustManagerService in system_server.
    pub(crate) fn is_keyguard_locked(&self) -> Result<bool, CallbackFailure> {
        Ok(self.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_locked())
    }

    pub(in crate::window_manager) fn exit_keyguard_securely(&self,
        callback: Option<binder::Strong<dyn native_framework::native_keyguard_client::IOnKeyguardExitResult>>)
        -> Result<(), CallbackFailure> {
        let permission = self.context_for_display_content().map_err(CallbackFailure::new)?
            .check_calling_or_self_permission("android.permission.DISABLE_KEYGUARD")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if permission != 0 {
            return Err(native_throwable_sdk::security_message(Some(
                &"Requires DISABLE_KEYGUARD permission".to_utf16_vec())));
        }
        let callback = callback.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"callback == null".to_utf16_vec())))?;
        self.policy_for_display_content().map_err(CallbackFailure::new)?.exit_keyguard_securely(
            move |success| match callback.on_keyguard_exit_result(success) {
                Ok(()) => Ok(()),
                Err(failure) if failure.remote_exception => Ok(()),
                Err(failure) => Err(failure.failure),
            })
    }
    fn execute_app_transition_for_keyguard_controller(&self) -> Result<(), CallbackFailure> {
        if !self.check_calling_permission_for_keyguard("android.permission.MANAGE_APP_TOKENS",
            "executeAppTransition()")? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Requires MANAGE_APP_TOKENS permission".to_utf16_vec())));
        }
        self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?.execute_app_transition()
    }
    fn dismiss_keyguard_for_controller(&self) -> Result<(), CallbackFailure> {
        if !self.check_calling_permission_for_keyguard("android.permission.CONTROL_KEYGUARD", "dismissKeyguard")? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Requires CONTROL_KEYGUARD permission".to_utf16_vec())));
        }
        let service = self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if service.is_showing_dream_for_keyguard() { service.wake_up_for_launch("leaveDream")?; }
        self.global_lock_for_animator()?.with_lock(|| {
            self.policy_for_display_content().map_err(CallbackFailure::new)?.dismiss_keyguard_for_activity()
        })
    }

    /// IWindowManager.lockNow delegates to the same original Policy and preserves caller identity.
    pub(in crate::window_manager) fn lock_now(&self, options: Option<native_framework::native_bundle_object::BundleReference>)
        -> Result<(), CallbackFailure> {
        self.policy_for_display_content().map_err(CallbackFailure::new)?.lock_now(options)
    }

    pub(in crate::window_manager) fn add_keyguard_locked_state_listener(&self,
        listener: Option<&binder::Strong<dyn native_framework::native_keyguard_client::IKeyguardLockedStateListener>>)
        -> Result<(), CallbackFailure> {
        self.enforce_subscribe_to_keyguard_locked_state_permission()?;
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let registered = self.keyguard_locked_state_listeners.register(listener.as_binder())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if !registered {
            let mut message: Vec<u16> = "Failed to register listener: ".to_utf16_vec();
            message.extend(listener.original_object_to_string_utf16()?);
            native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM,
                5, crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
        }
        Ok(())
    }

    pub(in crate::window_manager) fn remove_keyguard_locked_state_listener(&self,
        listener: Option<&binder::Strong<dyn native_framework::native_keyguard_client::IKeyguardLockedStateListener>>)
        -> Result<(), CallbackFailure> {
        self.enforce_subscribe_to_keyguard_locked_state_permission()?;
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.keyguard_locked_state_listeners.unregister(&listener.as_binder())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure).map(|_| ())
    }

    /// SystemServer calls this after the original Context.startServiceAsUser returns.
    pub(crate) fn on_system_ui_started(&self) -> Result<(), CallbackFailure> {
        self.policy_for_display_content().map_err(CallbackFailure::new)?.on_system_ui_started()
    }

    /// Original WMS.systemReady prefix and deferred UiThread Settings load.
    /// Each field/publication stays committed if a later original call fails.
    pub(crate) fn system_ready(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.system_ready.store(true, Ordering::Relaxed);
        self.policy_for_display_content().map_err(CallbackFailure::new)?.system_ready()?;
        self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .for_all_display_policies(|policy| policy.system_ready())?;
        self.snapshot_controller_for_activity()?.system_ready()?;
        extern "C" {
            fn native_wm_query_wide_color_gamut_support() -> bool;
            fn native_wm_query_hdr_support() -> bool;
        }
        // SAFETY: These two synchronous original SurfaceFlinger properties/
        // configstore queries neither borrow Rust memory nor retain a callback.
        self.has_wide_color_gamut_support.store(
            unsafe { native_wm_query_wide_color_gamut_support() }, Ordering::Relaxed);
        self.has_hdr_support.store(
            unsafe { native_wm_query_hdr_support() }, Ordering::Relaxed);
        // Java evaluates UiThread.getHandler() before the method-reference receiver.
        let ui_thread = UiThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let ui_handler = ui_thread.handler();
        let observer = { self.settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone() };
        let observer = observer.ok_or_else(
            native_framework::native_throwable_sdk::null_pointer_failure)?;
        let roots = Arc::new(LoadSettingsRoots { observer, _owner: Arc::clone(self) });
        let task = Arc::new(LoadSettingsTask { roots: roots.clone(),
            token: native_framework::native_handler_runtime::CallbackToken::new(),
            declaration_name: std::any::type_name::<LoadSettingsTask>().to_utf16_vec(),
        });
        let message = native_framework::native_message::obtain_with_callback(Some(task));
        // Original UiThread.getHandler().post(mSettingsObserver::loadSettings):
        // post=false is ignored; the same Message owns callback/default fields and source.
        let posted = unsafe {
            let target = native_framework::native_handler_runtime_owner::handler_with_source_lease(
                ui_handler.into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(roots.clone()));
            native_framework::native_message::send_to_handler_delayed(message.as_raw(), target, 0)
        };
        posted.map(|_| ()).map_err(|failure| unsafe {
            CallbackFailure::from_owned_handle(failure)
        })?;
        // This is the real nullable ServiceManager query, not a cold value
        // standing in for the service. The existing SystemServer VR diagnostic
        // deferral is unchanged; a published service requires its real protocol.
        if native_framework::native_framework_service_manager::get_service("vrmanager")
            .map_err(CallbackFailure::new)?.is_some() {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "WMS.systemReady published IVrManager listener protocol is unfinished")));
        }
        Ok(())
    }
    /// Original mPmInternal captured by the WMS constructor. ActivityRecord's filtered
    /// referrer borrows this same service; it does not repeat LocalServices lookup.
    pub(in crate::window_manager) fn package_manager_internal_for_activity(&self)
        -> Result<PackageManagerInternal, native_framework::native_handler_runtime::CallbackFailure> {
        self.pm_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn user_assigned_to_display_for_home(&self, display_id: i32)
        -> Result<i32, CallbackFailure> {
        let user_manager = self.um_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::NotFound, "WMS UserManagerInternal was not acquired")))?;
        Ok(user_manager.get_user_assigned_to_display(display_id))
    }
    pub(in crate::window_manager) fn assistant_on_top_of_dream_for_ordering(&self) -> Result<bool, String> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.resources.assistant_on_top_of_dream)
            .ok_or_else(|| "WMS original resource field is not assigned".to_owned())
    }
    /// ActivityRecord.showToCurrentUser reads the same UserManagerInternal LocalService lease
    /// captured by WMS construction; it never substitutes AMS's current-user cache.
    pub(in crate::window_manager) fn is_user_visible(&self, user_id: i32) -> Result<bool, CallbackFailure> {
        let user_manager = self.um_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::NotFound, "WMS UserManagerInternal was not acquired")))?;
        user_manager.is_user_visible(user_id).map_err(CallbackFailure::new)
    }
    /// The AMS ProcessList.applyDisplaySize direct WMS call. AMS retains this same WMS Arc
    /// from setWindowManager and invokes the query under its own monitor; WMS then takes its
    /// original shared global monitor. None means the caller's fresh Point stays at (0, 0).
    pub(crate) fn get_base_display_size_for_ams(&self, display_id: i32)
        -> Result<Option<(i32, i32)>, String> {
        let global_lock = self.global_lock_for_animator()
            .map_err(|error| error.to_string())?;
        global_lock.with_lock(|| {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("WMS mRoot is not assigned")?;
            let Some(display) = root.display_content_for_base_size(display_id)? else {
                return Ok(None);
            };
            let caller_uid = binder::ThreadState::get_calling_uid() as i32;
            if !display.has_access_for_base_size(caller_uid)? { return Ok(None); }
            Ok(Some(display.base_display_size_for_policy()))
        })
    }

    /// WindowContainer.onConfigurationChanged reaches this same WMS animator after children
    /// have consumed their configuration. The caller already owns mGlobalLock.
    pub(in crate::window_manager) fn schedule_animation_locked(&self) -> Result<(), CallbackFailure> {
        let animator = self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::NotFound, "WMS mAnimator is not assigned")))?;
        animator.schedule_animation()
    }

    /// WindowManagerInternal.LocalService.registerAppTransitionListener: the default display's
    /// AppTransition list is updated first, then ATMS's legacy list, under the same global lock.
    pub(in crate::window_manager) fn register_policy_app_transition_listener(
        &self, listener: Arc<PolicyAppTransitionListener>,
    ) -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let root = self.root.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other, "WMS mRoot is null at Policy transition registration")))?;
            let display = root.default_display_content_for_policy_transition()
                .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            display.register_phone_policy_transition_listener(listener)
                .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))
        })
    }

    /// Java onInitReady runs only after AMS.setWindowManager has synchronously attached Root.
    /// UiThread policy initialization is first; Watchdog registration and the conditional
    /// watermark/emulator overlay checks follow on the caller thread in source order.
    pub(crate) fn on_init_ready(self: &Arc<Self>, settings: &NativeSettingsIntClient)
        -> Result<(), AnyError> {
        let _completed = self.on_init_ready_policy_prefix(settings)?;
        let watchdog = crate::native_watchdog::Watchdog::process_shared()?;
        let monitor: Arc<dyn crate::native_watchdog::Monitor> = self.clone();
        watchdog.add_monitor(monitor);
        self.create_watermark_if_present()?;
        self.show_emulator_display_overlay_if_needed()?;
        Ok(())
    }

    fn create_watermark_if_present(&self) -> Result<(), AnyError> {
        use std::io::Read;
        // FileInputStream open failures are caught as FileNotFoundException by Java. An empty
        // file has readLine()==null. DataInputStream.readLine terminates at CR or LF and
        // retains a present empty line. Java String.split("%") drops trailing empty tokens:
        // a line consisting only of '%' has zero tokens and does not create a Watermark.
        if let Ok(mut file) = std::fs::File::open("/system/etc/setup.conf") {
            let mut line = Vec::new();
            let mut has_line = false;
            loop {
                let mut next = [0_u8; 1];
                match file.read(&mut next) {
                    Ok(0) => break,
                    Ok(1) => {
                        has_line = true;
                        if next[0] == b'\r' || next[0] == b'\n' { break; }
                        line.push(next[0]);
                    }
                    Ok(_) => unreachable!("single-byte watermark read"),
                    Err(_) => return Ok(()), // Original caught IOException while reading.
                }
            }
            if has_line && line.iter().any(|byte| *byte != b'%') {
                return Err("WMS.createWatermark setup.conf Watermark/Surface owner is unfinished".into());
            }
            if has_line && line.is_empty() {
                return Err("WMS.createWatermark empty first line Watermark/Surface owner is unfinished".into());
            }
        }
        Ok(())
    }

    fn show_emulator_display_overlay_if_needed(&self) -> Result<(), AnyError> {
        let context = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.context.clone())
            .ok_or("WMS mContext is not assigned before emulator overlay check")?;
        if !context.context_boolean_classified(
            resources::CONFIG_WINDOWENABLECIRCULAREMULATORDISPLAYOVERLAY)? {
            return Ok(());
        }
        if !native_framework::native_system_properties::get_boolean("ro.emulator.circular", false)? {
            return Ok(());
        }
        if !native_framework::native_build_time::is_emulator()? {
            return Ok(());
        }
        // The original onInitReady only enqueues H.SHOW_EMULATOR_DISPLAY_OVERLAY here.
        // The Surface callback executes later on the existing DisplayThread Handler.
        let options = MessageOptions { what: 36, ..MessageOptions::default() };
        match self.h_messages.send(WmsMessage::ShowEmulatorDisplayOverlay, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub(in crate::window_manager) fn handle_show_emulator_display_overlay(&self)
        -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "WMS showEmulatorDisplayOverlay Surface branch is unfinished")))
    }

    /// SystemServer installs this exact constructor-field callback in the same InputManagerService
    /// after WMS.onInitReady. It is not a second WMS or Input callback allocation.
    pub(crate) fn input_manager_callback(&self) -> Arc<dyn WindowManagerCallbacks> {
        self.input_callback.clone()
    }

    pub(in crate::window_manager) fn pointer_display_id_for_input_callback(&self)
        -> Result<i32, CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            if !self.force_desktop_mode_on_external_displays() { return Ok(0); }
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
            root.pointer_display_id().map_err(|error| CallbackFailure::new(
                io::Error::new(io::ErrorKind::Other, error)))
        })
    }

    /// Original IWindowManager query: no permission, lock, policy or second cache is added.
    pub(crate) fn is_safe_mode_enabled(&self) -> bool { self.safe_mode.load(Ordering::Relaxed) }

    /// SystemServer calls this after Input.start and before the later displayReady phase.
    /// The initial one-second readiness wait may time out, but never substitutes key states.
    pub(crate) fn detect_safe_mode(&self, settings: &NativeSettingsIntClient)
        -> Result<bool, AnyError> {
        const SOURCE_ANY: u32 = 0xffff_ff00;
        const SOURCE_DPAD: u32 = 0x0000_0201;
        const SOURCE_TRACKBALL: u32 = 0x0001_0004;
        const REBOOT_SAFEMODE_PROPERTY: &str = "persist.sys.safemode";
        const RO_SAFEMODE_PROPERTY: &str = "ro.sys.safemode";
        if !self.input_callback.wait_for_input_devices_ready(1_000)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))? {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                "Devices still not ready after waiting 1000 milliseconds before attempting to detect safe mode.");
        }
        // SAFE_BOOT_DISALLOWED returns before any key query, property access or Policy call.
        if settings.policy().global_int("safe_boot_disallowed", 0)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))? != 0 {
            return Ok(false);
        }
        let input = self.input_manager_for_display_content()?;
        let menu = input.get_key_code_state(-1, SOURCE_ANY, 82);
        let s = input.get_key_code_state(-1, SOURCE_ANY, 47);
        let dpad = input.get_key_code_state(-1, SOURCE_DPAD, 23);
        let trackball = input.get_scan_code_state(-1, SOURCE_TRACKBALL, 0x110);
        let volume_down = input.get_key_code_state(-1, SOURCE_ANY, 25);
        let mut safe_mode = menu > 0 || s > 0 || dpad > 0 || trackball > 0 || volume_down > 0;
        self.safe_mode.store(safe_mode, Ordering::Relaxed);
        // The original try catches only IllegalArgumentException. A true reboot property
        // short-circuits the read of ro.sys.safemode, then clears the reboot property.
        let reboot = match native_framework::native_system_properties::get_int(REBOOT_SAFEMODE_PROPERTY, 0) {
            Ok(value) => Some(value),
            Err(native_framework::native_system_properties::Error::InvalidArgument(_)) => None,
            Err(error) => return Err(error.into()),
        };
        if let Some(reboot) = reboot {
            let ro = if reboot != 0 { Some(1) } else {
                match native_framework::native_system_properties::get_int(RO_SAFEMODE_PROPERTY, 0) {
                    Ok(value) => Some(value),
                    Err(native_framework::native_system_properties::Error::InvalidArgument(_)) => None,
                    Err(error) => return Err(error.into()),
                }
            };
            if matches!(ro, Some(value) if value != 0) {
                safe_mode = true;
                self.safe_mode.store(true, Ordering::Relaxed);
                match native_framework::native_system_properties_values_owner::SystemProperties::set_str(REBOOT_SAFEMODE_PROPERTY, "") {
                    Ok(()) => {},
                    Err(error) if matches!(error.kind(),
                        native_framework::native_system_properties::WriteErrorKind::InvalidArgument) => {},
                    Err(error) => return Err(error.into()),
                }
            }
        }
        if safe_mode && native_framework::native_system_properties::get_int(RO_SAFEMODE_PROPERTY, 0)? == 0 {
            native_framework::native_system_properties_values_owner::SystemProperties::set_str(RO_SAFEMODE_PROPERTY, "1")?;
        }
        self.policy_for_display_content()?.set_safe_mode(safe_mode)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        Ok(safe_mode)
    }

    /// WMS.displayReady's original call slot. The default-display reconfiguration and both
    /// PackageManager feature reads run under mGlobalLock; ATMS.updateConfiguration(null) is
    /// invoked only after leaving that monitor, as in the original SystemServer path.
    pub(crate) fn display_ready(&self, settings: &NativeSettingsIntClient)
        -> Result<(), AnyError> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| -> Result<(), AnyError> {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("WMS mRoot is null during displayReady")?;
            let display = root.default_display_content()?;
            let max_ui_width = self.first_block.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or("WMS mContext is null during displayReady")?
                .resources.max_ui_width;
            if max_ui_width > 0 {
                let children = root.display_children_for_rotation()?;
                if children.len() != 1 {
                    return Err("displayReady multi-display setMaxUiWidth traversal is unfinished".into());
                }
                display.set_max_ui_width_before_ready(max_ui_width)?;
            }
            self.apply_forced_properties_for_default_display(settings, &display)?;
            self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or("WMS mAnimator is null during displayReady")?.ready();
            self.display_ready.store(true, Ordering::Relaxed);
            for child in root.display_children_for_rotation()?.into_iter().rev() {
                child.reconfigure_display_locked(&root, self)?;
            }
            let context = self.first_block.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or("WMS mContext is null during displayReady feature queries")?
                .context.clone();
            let package_manager = context.package_manager()?.ok_or_else(||
                io::Error::new(io::ErrorKind::NotFound,
                    "Context.getPackageManager() returned null during displayReady"))?;
            self.is_touch_device.store(package_manager.has_system_feature(
                Some("android.hardware.touchscreen"), 0)?, Ordering::Relaxed);
            let is_fake_touch_device = package_manager.has_system_feature(
                Some("android.hardware.faketouch"), 0)?;
            self.is_fake_touch_device.store(is_fake_touch_device, Ordering::Relaxed);
            Ok(())
        })?;
        let atm = self.activity_task_manager_for_display_window_settings()?;
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity {
            uid: transaction.calling_uid(), pid: transaction.calling_pid(),
        };
        atm.update_configuration(caller, None)?;
        Ok(())
    }

    /// DisplayContent.sendNewConfiguration checks the same WMS field before computing its
    /// screen Configuration. The initial boot value is null; a later recents producer must
    /// attach its real controller rather than changing this early call into an empty action.
    pub(in crate::window_manager) fn cancel_recents_animation_for_display_change_if_active(&self)
        -> Result<(), String> {
        let controller = self.recents_animation_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(controller) = controller {
            controller.cancel_animation_for_display_change()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_last_finished_freeze_source(&self, source: &'static str) {
        self.replace_last_finished_freeze_source(Some(Arc::new(source)));
    }

    fn replace_last_finished_freeze_source(&self,
        source: Option<Arc<dyn std::any::Any + Send + Sync>>) {
        let previous = std::mem::replace(&mut *self.last_finished_freeze_source.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), source);
        // Dropping the previous whole-window/Record root can release owners and
        // original callbacks. Never perform that release under the slot guard.
        drop(previous);
    }

    fn apply_forced_properties_for_default_display(&self, settings: &NativeSettingsIntClient,
        display: &DisplayContent) -> Result<bool, AnyError> {
        let mut changed = false;
        let mut size = settings.global_string("display_size_forced")?;
        if size.as_ref().map_or(true, String::is_empty) {
            size = Some(native_framework::native_system_properties::get("ro.config.size_override")?);
        }
        if let Some(size) = size.filter(|value| !value.is_empty()) {
            if let Some(position) = size.find(',') {
                if position > 0 && size.rfind(',') == Some(position) {
                    let width = native_decimal_parse::i32_from_utf16(
                        &size[..position].to_utf16_vec());
                    let height = native_decimal_parse::i32_from_utf16(
                        &size[position + 1..].to_utf16_vec());
                    if let (Some(width), Some(height)) = (width, height) {
                        changed |= display.apply_forced_size_before_ready(width, height)?;
                    }
                }
            }
        }
        let user = self.current_user_id.load(Ordering::Relaxed);
        let policy_settings = settings.policy();
        let mut density = policy_settings.secure_string_for_user("display_density_forced", user)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if density.as_ref().map_or(true, String::is_empty) {
            density = Some(native_framework::native_system_properties::get("ro.config.density_override")?);
        }
        if let Some(density) = density.filter(|value| !value.is_empty()) {
            if let Some(value) = native_decimal_parse::i32_from_utf16(
                &density.to_utf16_vec()) {
                changed |= display.apply_forced_density(value);
            }
        }
        let mode = policy_settings.global_int("display_scaling_force", 0)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        changed |= display.apply_forced_scaling_mode(mode);
        Ok(changed)
    }

    /// InputReader's configuration callback dispatches every current DisplayContent while
    /// holding the original WMS global monitor, before the callback signals devices-ready.
    pub(in crate::window_manager) fn send_new_configuration_to_input_displays(&self)
        -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let root = self.root.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other, "WMS mRoot is not assigned for Input configuration")))?;
            for display in root.display_children_for_rotation().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))? {
                display.send_new_configuration_for_policy()
                    .map_err(PlacementError::into_callback_failure)?;
            }
            Ok(())
        })
    }

    /// The same system ActivityThread passed to the constructor; DisplayPolicy's later HDMI
    /// UEvent callback uses it for Context.sendStickyBroadcastAsUser, not a new dispatcher.
    pub(in crate::window_manager) fn system_thread_for_display_policy(&self) -> &NativeSystemActivityThread {
        &self.system_thread
    }

    /// WMS.onInitReady's first action is synchronous UiThread policy initialization.
    /// Java ignores runWithScissors' boolean result before continuing on the caller thread.
    pub(in crate::window_manager) fn on_init_ready_policy_prefix(self: &Arc<Self>,
        settings: &NativeSettingsIntClient) -> Result<bool, AnyError> {
        let context = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.context.clone())
            .ok_or("WMS mContext is not assigned before onInitReady")?;
        let policy = self.policy_for_display_content()?;
        let system_thread = Arc::clone(&self.system_thread);
        let shortcut_settings = settings.accessibility_shortcut();
        let policy_settings = settings.policy();
        let funcs: Arc<dyn WindowManagerFuncs> = Arc::clone(self) as Arc<dyn WindowManagerFuncs>;
        let ui_thread = UiThread::process_shared()?;
        let ui_handler = ui_thread.handler();
        let ui_policy_handler = ui_handler.clone();
        let ui_queue = ui_handler.queue();
        Ok(ui_handler.run_with_scissors(move || {
            native_framework::native_window_manager_policy_thread::set_current(ui_queue);
            policy.init(context, funcs, shortcut_settings, policy_settings,
                ui_policy_handler, &system_thread).map_err(|error| match error.downcast::<CallbackFailure>() {
                    Ok(original) => *original,
                    Err(diagnostic) => CallbackFailure::from_boxed(diagnostic),
                })
        }, 0)?)
    }

    /// The original mSurfaceControlFactory is `SurfaceControl.Builder::new`; its argument is
    /// DisplayContent's retained SurfaceSession, not the default libgui client.
    pub(in crate::window_manager) fn make_surface_builder(
        &self, session: Option<&SurfaceSession>,
    ) -> Result<SurfaceControlBuilder, SurfaceCreateError> {
        match session {
            Some(session) => SurfaceControlBuilder::new(session),
            None => Ok(SurfaceControlBuilder::new_without_session()),
        }
    }

    /// One IWindowManager Binder attached to this same WMS allocation. Construct only after
    /// the original WMS constructor has returned; repeated publication lookups preserve handle
    /// identity without a Binder/WMS native refcount cycle.
    pub(crate) fn binder_handle(self: &Arc<Self>) -> SpIBinder {
        if let Some(handle) = self.binder.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(WpIBinder::promote) {
            return handle;
        }
        // Binder owns WMS strongly, as the original Java Binder object does. WMS retains only
        // a weak Binder handle, preventing a native cycle if construction/publication fails.
        let mut created = crate::window_manager::window_manager_binder::new(Arc::clone(self));
        let weak = created.downgrade();
        let mut slot = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = slot.as_ref().and_then(WpIBinder::promote) {
            return existing;
        }
        *slot = Some(weak);
        created
    }

    /// The original mPolicy object passed to WMS.main, retained in FirstBlock.
    pub(in crate::window_manager) fn policy_for_display_content(&self) -> Result<Arc<PhoneWindowManager>, io::Error> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| Arc::clone(&fields.policy))
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS PhoneWindowManager is not assigned"))
    }

    /// The original constructor-owned AnrController, never a new callback instance.
    pub(in crate::window_manager) fn anr_controller_for_input(&self) -> Result<Arc<AnrController>, CallbackFailure> {
        let controller = self.anr_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        controller.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// DisplayPolicy.getCurrentUserResources uses the WMS constructor-retained
    /// ActivityManagerInternal LocalService, not a fresh lookup or cached user number.
    pub(in crate::window_manager) fn activity_manager_internal_for_policy(&self)
        -> Result<ActivityManagerInternal, io::Error> {
        self.am_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS mAmInternal is null during DisplayPolicy configuration"))
    }

    pub(in crate::window_manager) fn activity_task_manager_for_display_window_settings(&self)
        -> Result<Arc<ActivityTaskManagerAuthority>, io::Error> {
        let guard = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = guard.as_ref().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            "WMS first block is not assigned for DisplayWindowSettings"))?;
        fields.atm.upgrade().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            "ATMS released during DisplayWindowSettings application"))
    }

    pub(in crate::window_manager) fn is_pc_for_display_window_settings(&self) -> Result<bool, io::Error> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.resources.is_pc)
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS mIsPc is not assigned for DisplayWindowSettings"))
    }

    pub(in crate::window_manager) fn force_desktop_mode_on_external_displays(&self) -> bool {
        self.force_desktop_mode_on_external_displays.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn display_ready_for_display_content(&self) -> bool {
        self.display_ready.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn display_enabled_for_rotation(&self) -> bool {
        self.display_enabled.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn current_user_id_for_snapshot(&self) -> i32 {
        self.current_user_id.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn has_recents_animation_controller(&self) -> bool {
        self.recents_animation_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    pub(in crate::window_manager) fn cancel_recents_animation_for_home_start(&self) -> Result<(), CallbackFailure> {
        let controller = self.recents_animation_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(controller) = controller {
            controller.cancel_animation_for_home_start()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn recents_animation_controller_for_keep_clear(&self)
        -> Option<Arc<dyn RecentsAnimationControllerForDisplayChange>> {
        self.recents_animation_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn dispatch_keep_clear_areas_changed(&self, display_id: i32,
        restricted: &native_framework::native_display_window_listener::rect_set::RectArraySet,
        unrestricted: &native_framework::native_display_window_listener::rect_set::RectArraySet)
        -> Result<(), CallbackFailure> {
        let controller = self.display_notification_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.dispatch_keep_clear_areas_changed(display_id, restricted, unrestricted)
    }

    /// Root replaces the immutable per-display IME-policy snapshot after traversing its
    /// actual children. Readers retain the preceding snapshot until this assignment.
    pub(in crate::window_manager) fn replace_display_ime_policy_cache(&self, cache: BTreeMap<i32, i32>) {
        *self.display_ime_policy_cache.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(cache);
    }

    pub(in crate::window_manager) fn get_display_ime_policy(&self, display: i32) -> Result<i32, CallbackFailure> {
        // Original checkCallingPermission first admits an in-process caller. The IMMS
        // method reference is constructed without invoking this getter; selected subsequent
        // calls read this same WMS cache, not DisplayContent or an IMMS policy copy.
        if BinderTransactionContext::capture().calling_pid() != std::process::id() as i32 {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "WMS.getDisplayImePolicy external permission/ProtoLog branch is not yet paired")));
        }
        let cache = self.display_ime_policy_cache.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        cache.get(&display).copied().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Unsupported,
            "WMS.getDisplayImePolicy absent-display ProtoLog branch is not yet paired")))
    }

    pub(in crate::window_manager) fn dispatch_display_added_for_display_content(&self, display_id: i32)
        -> Result<(), CallbackFailure> {
        let controller = self.display_notification_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.dispatch_display_added(display_id)
    }

    pub(in crate::window_manager) fn dispatch_fixed_rotation(&self, display_id: i32, rotation: Option<i32>)
        -> Result<(), CallbackFailure> {
        let controller = self.display_notification_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match rotation {
            Some(rotation) => controller.dispatch_fixed_rotation_started(display_id, rotation),
            None => controller.dispatch_fixed_rotation_finished(display_id),
        }
    }

    pub(in crate::window_manager) fn dispatch_display_changed_for_content(&self,
        content: &crate::window_manager::display_content::DisplayContent,
        config: &native_framework::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        let controller = self.display_notification_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.dispatch_display_changed(content, config)
    }

    pub(in crate::window_manager) fn register_system_ui_window_context_for_display(&self,
        content: &Arc<crate::window_manager::display_content::DisplayContent>, token: SpIBinder)
        -> Result<(), CallbackFailure> {
        self.window_context_listener_controller.register_system_ui_context(
            token, content)
    }

    pub(in crate::window_manager) fn system_ready_for_display_content(&self) -> bool {
        self.system_ready.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn is_touch_device_for_configuration(&self) -> bool {
        self.is_touch_device.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn has_permanent_dpad_for_configuration(&self) -> Result<bool, String> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.resources.has_permanent_dpad)
            .ok_or("WMS mHasPermanentDpad is not assigned".into())
    }

    pub(in crate::window_manager) fn has_wide_color_gamut_support_for_configuration(&self)
        -> Result<bool, String> {
        if !self.has_wide_color_gamut_support.load(Ordering::Relaxed) {
            return Ok(false);
        }
        // AOSP hasWideColorGamutSupport reads the property only after the retained field.
        match native_framework::native_system_properties::get_int("persist.sys.sf.native_mode", 0) {
            Ok(mode) => Ok(mode != 1),
            Err(native_framework::native_system_properties::Error::InvalidArgument(_)) => Ok(true),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(in crate::window_manager) fn has_hdr_support_for_configuration(&self) -> Result<bool, String> {
        if !self.has_hdr_support.load(Ordering::Relaxed) { return Ok(false); }
        self.has_wide_color_gamut_support_for_configuration()
    }

    pub(in crate::window_manager) fn set_hard_keyboard_available_for_configuration(&self, available: bool)
        -> bool {
        self.hard_keyboard_available.swap(available, Ordering::Relaxed) != available
    }

    pub(in crate::window_manager) fn is_hard_keyboard_available(&self) -> Result<bool, CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| Ok(self.hard_keyboard_available.load(Ordering::Relaxed)))
    }

    pub(in crate::window_manager) fn post_hard_keyboard_status_change(&self) -> Result<(), CallbackFailure> {
        const REPORT_HARD_KEYBOARD_STATUS_CHANGE: i32 = 22;
        self.h_messages.handler().remove_messages(REPORT_HARD_KEYBOARD_STATUS_CHANGE);
        let options = MessageOptions {
            what: REPORT_HARD_KEYBOARD_STATUS_CHANGE, ..MessageOptions::default()
        };
        match self.h_messages.send(WmsMessage::ReportHardKeyboardStatusChange, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_report_hard_keyboard_status_change(&self)
        -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        let (listener, available) = global_lock.with_lock(|| {
            (self.hard_keyboard_status_change_listener.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned(),
                self.hard_keyboard_available.load(Ordering::Relaxed))
        });
        if let Some(listener) = listener {
            listener.on_hard_keyboard_status_change(available)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_on_hard_keyboard_status_change_listener(&self,
        listener: Option<Arc<dyn HardKeyboardStatusChangeListener>>)
        -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            // Retire the replaced listener after the extra Rust field borrow ends. The
            // original global monitor still covers assignment and any reentrant release.
            let previous = {
                let mut slot = self.hard_keyboard_status_change_listener.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::replace(&mut *slot, listener)
            };
            drop(previous);
        });
        // The original setter does not immediately notify the newly registered listener.
        Ok(())
    }

    pub(in crate::window_manager) fn set_input_method_target_change_listener(&self,
        listener: Option<Arc<dyn crate::window_manager::window_manager_local_service::ImeTargetChangeListener>>)
        -> Result<(), CallbackFailure> {
        let global = self.global_lock_for_animator()?;
        global.with_lock(|| {
            let previous = {
                let mut field = self.ime_target_change_listener.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::replace(&mut *field, listener)
            };
            // The original global lock remains, but no Rust field borrow crosses
            // release/reentry. Registration never synthesizes an initial notification.
            drop(previous);
        });
        Ok(())
    }

    pub(in crate::window_manager) fn dispatch_ime_target_overlay_visibility_changed(self: &Arc<Self>,
        token: Option<&SpIBinder>, window_type: i32, visible: bool, removed: bool)
        -> Result<(), CallbackFailure> {
        if self.ime_target_change_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_none() { return Ok(()); }
        // WindowManagerDebugConfig.DEBUG_INPUT_METHOD is the original false constant.
        // The Runnable captures WMS/token, not the listener: replacement before H
        // executes must be observed, and an actual later null must throw there.
        let event = WmsMessage::ImeTargetOverlayVisibilityChanged {
            owner: Arc::clone(self), token: token.cloned(), window_type, visible, removed,
        };
        match self.h_messages.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn dispatch_ime_input_target_visibility_changed(self: &Arc<Self>,
        token: Option<&SpIBinder>, visible: bool, removed: bool)
        -> Result<(), CallbackFailure> {
        if self.ime_target_change_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_none() { return Ok(()); }
        let event = WmsMessage::ImeInputTargetVisibilityChanged {
            owner: Arc::clone(self), token: token.cloned(), visible, removed,
        };
        match self.h_messages.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_ime_target_overlay_visibility_changed(&self,
        token: Option<&SpIBinder>, window_type: i32, visible: bool, removed: bool)
        -> Result<(), CallbackFailure> {
        let listener = self.ime_target_change_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original callback executes on WMS.mH, with neither global nor field lock held.
        listener.on_ime_target_overlay_visibility_changed(token, window_type, visible, removed)
    }

    pub(in crate::window_manager) fn handle_ime_input_target_visibility_changed(&self,
        token: Option<&SpIBinder>, visible: bool, removed: bool)
        -> Result<(), CallbackFailure> {
        let listener = self.ime_target_change_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        listener.on_ime_input_target_visibility_changed(token, visible, removed)
    }

    pub(in crate::window_manager) fn add_window_token(self: &Arc<Self>, token: &SpIBinder, window_type: i32, display_id: i32,
        options: Option<&native_framework::native_bundle_object::BundleReference>) -> Result<(), CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        if caller.calling_pid() != std::process::id() as i32 {
            const PERMISSION: &str = "android.permission.MANAGE_APP_TOKENS";
            let granted = self.context_for_display_content().map_err(CallbackFailure::new)?
                .check_calling_permission(PERMISSION)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
            if !granted {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("Permission Denial: addWindowToken() from pid={}, uid={} requires {PERMISSION}",
                        caller.calling_pid(), caller.calling_uid()));
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                        Some("Requires MANAGE_APP_TOKENS permission"))));
            }
        }
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let Some(display) = root.display_content_or_create_for_window(display_id)? else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("addWindowToken: Attempted to add token for non-exiting displayId={display_id}"));
                return Ok(());
            };
            if display.window_token_for_add(Some(token))?.is_some() {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("addWindowToken: Attempted to add binder token for already created window token displayId={display_id}"));
                return Ok(());
            }
            let atm = self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
            if window_type == 2013 {
                crate::window_manager::window_token::WindowToken::new_wallpaper(self, &atm, token.clone(), &display, options)?;
            } else {
                crate::window_manager::window_token::WindowToken::new(self, &atm, token.clone(), window_type, &display,
                    crate::window_manager::window_token::WindowTokenOptions::registered(options))?;
            }
            Ok(())
        })
    }

    /// LocalService calls the internal overload: no public Binder permission/clearIdentity wrapper.
    pub(in crate::window_manager) fn remove_window_token(&self, token: &SpIBinder, remove_windows: bool,
        animate_exit: bool, display_id: i32) -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let Some(display) = root.launch_display_content(display_id)? else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("removeWindowToken: Attempted to remove token for non-exiting displayId={display_id}"));
                return Ok(());
            };
            let Some(token) = display.remove_window_token(token, animate_exit)? else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                    "removeWindowToken: Attempted to remove non-existing token");
                return Ok(());
            };
            if remove_windows {
                crate::window_manager::window_token::remove_all_windows_if_possible(token.as_ref())?;
            }
            display.update_input_windows_after_token_removal()
        })
    }

    /// LocalService.shouldShowSystemDecorOnDisplay enters the same reentrant
    /// global monitor, then delegates to the original public WMS permission body.
    pub(in crate::window_manager) fn should_show_system_decors(&self, display: i32) -> Result<bool, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            if !self.check_calling_permission_for_keyguard(
                "android.permission.INTERNAL_SYSTEM_WINDOW", "shouldShowSystemDecors()")? {
                return Err(native_throwable_sdk::security_message(Some(
                    &"Requires INTERNAL_SYSTEM_WINDOW permission".to_utf16_vec())));
            }
            self.global_lock_for_animator()?.with_lock(|| {
                let content = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                    .display_for_drawn_wait(display)?;
                let Some(content) = content else {
                    if native_framework::native_protolog_owner::wm_error_enabled() {
                        native_framework::native_protolog_owner::warn_wm_error_int(11060725,
                            &"Attempted to get system decors flag of a display that does not exist: %d"
                                .to_utf16_vec(), display)?;
                    }
                    return Ok(false);
                };
                content.supports_system_decorations().map_err(crate::window_manager::display_area::ordering_failure)
            })
        })
    }

    /// WMS.LocalService.setWallpaperShowWhenLocked, no public Binder permission
    /// or identity wrapper. The subclass performs its own original partial commit.
    pub(in crate::window_manager) fn set_wallpaper_show_when_locked(&self, binder: &SpIBinder, value: bool)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let token = root.window_token_for_add(binder)?
                .and_then(|token| token.as_non_activity_window_token())
                .filter(|token| token.is_wallpaper_token());
            let Some(token) = token else {
                if native_framework::native_protolog_owner::wm_error_enabled() {
                    let text = if native_framework::native_framework_binder::is_original_plain_binder(binder) {
                        unsafe { native_framework::native_binder_death::plain_binder_object_to_string_utf16(binder) }
                    } else { native_framework::native_binder_death::binder_proxy_object_to_string_utf16(binder)
                        .ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                            "actual local Binder subclass diagnostic is not paired"))? };
                    native_framework::native_protolog_owner::warn_wm_error_strings(2043434284,
                        &"setWallpaperShowWhenLocked: non-existent wallpaper token: %s".to_utf16_vec(),
                        &[Some(&text)])?;
                }
                return Ok(());
            };
            token.set_show_when_locked(value)
        })
    }

    pub(in crate::window_manager) fn get_top_focused_display_ui_context(&self)
        -> Result<native_framework::native_context_impl::NativeApplicationContext, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .top_focused_display_content_for_ime()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .display_ui_context()
        })
    }

    pub(in crate::window_manager) fn get_top_focused_display_id(&self) -> Result<i32, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .top_focused_display_content_for_ime()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
                .map(|display| display.display_id_for_root())
        })
    }

    pub(in crate::window_manager) fn update_input_method_target_window(&self, _ime_token: &SpIBinder,
        target_window: &SpIBinder) -> Result<(), CallbackFailure> {
        // LocalService's original overload has no public permission/identity
        // wrapper and does not look up imeToken outside its disabled debug log.
        self.global_lock_for_animator()?.with_lock(|| {
            let target = self.window_for_client_token_locked(target_window);
            if let Some(target) = target {
                target.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .update_ime_input_and_control_target(Some(&target))?;
            } else if self.embedded_window_controller_for_activity()?
                .has_window_token(Some(target_window)) {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "Embedded InputTarget IME input/control receiver is not paired"));
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn post_report_ime_control(self: &Arc<Self>, token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let roots = Arc::new((self.clone(), token.cloned()));
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
        match self.handler.typed(dispatcher).send(WmsMessage::ReportImeControl {
            owner: Arc::clone(self), token: token.cloned(),
        }, MessageOptions {
            callback_token: Some(native_framework::native_handler_runtime::CallbackToken::new()),
            ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn post_ime_parent_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let roots = Arc::clone(self);
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
        match self.handler.typed(dispatcher).send(WmsMessage::ImeParentChanged { owner: Arc::clone(self) },
            MessageOptions { callback_token: Some(native_framework::native_handler_runtime::CallbackToken::new()),
                ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn has_input_method_client_focus(&self, token: Option<&SpIBinder>,
        uid: i32, pid: i32, display_id: i32) -> Result<i32, CallbackFailure> {
        if display_id == -1 { return Ok(-3); }
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
        let top = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .top_focused_display_content_for_ime()?;
        let target = token.and_then(|token| self.window_map.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .find(|(key, _)| key == token).map(|(_, window)| window.clone()));
        let Some(target) = target else {
            if self.embedded_window_controller_for_activity()?.has_window_token(token) {
                return Err(native_throwable_sdk::unsupported_operation_message(Some(
                    &"Embedded InputTarget IME focus is not implemented".to_utf16_vec())));
            }
            return Ok(-1);
        };
        let target_display = target.window.display_content_for_ime_focus()?;
        let token_display_id = target_display.display_id_for_root();
        if token_display_id != display_id {
            native_framework::native_log_output::record_utf16(
                native_framework::native_log_output::SYSTEM, 6,
                crate::window_manager::WINDOW_MANAGER_LOG_TAG,
                &format!("isInputMethodClientFocus: display ID mismatch. from client: {display_id} from window: {token_display_id}")
                    .to_utf16_vec());
            return Ok(-2);
        }
        let Some(top) = top else { return Ok(-3); };
        if top.display_id_for_root() != display_id || !top.has_access_for_window(uid)? {
            return Ok(-3);
        }
        if target.window.display_content_for_ime_focus()?.is_input_method_client_focus(uid, pid)? {
            return Ok(0);
        }
        if let Some(focus) = top.current_focus_for_window() {
            if focus.window.session.uid == uid && focus.window.session.pid == pid {
                return Ok(if focus.window.can_be_ime_target()? { 0 } else { -1 });
            }
        }
        Ok(-1)
        })
    }

    pub(in crate::window_manager) fn system_thread_for_policy(&self) -> Arc<NativeSystemActivityThread> {
        Arc::clone(&self.system_thread)
    }

    pub(in crate::window_manager) fn vr_mode_enabled_for_policy(&self) -> bool {
        self.vr_mode_enabled.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn pointer_location_enabled_for_policy(&self) -> bool {
        self.pointer_location_enabled.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn vr2d_display_id_for_display_content(&self) -> i32 {
        self.vr2d_display_id.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn high_refresh_denylist_for_policy(&self)
        -> Result<Arc<HighRefreshRateDenylist>, io::Error> {
        self.high_refresh_rate_denylist.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS high-refresh denylist is not assigned"))
    }

    pub(in crate::window_manager) fn settings_and_device_config_for_display_policy(&self)
        -> (NativeWmDisplaySettingsClient, SystemServerDeviceConfig) {
        (self.display_settings_client.clone(), self.display_device_config.clone())
    }

    /// ActivityRecord's first-constructor static ConstrainDisplayApisConfig uses the same
    /// system_server DeviceConfig owner already retained by this WMS instance.
    pub(in crate::window_manager) fn device_config_for_activity_record(&self) -> SystemServerDeviceConfig {
        self.display_device_config.clone()
    }

    pub(in crate::window_manager) fn immersive_rotation_compat_enabled_for_display(&self)
        -> Result<bool, io::Error> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.letterbox
                .is_display_rotation_immersive_compat_enabled_without_device_config())
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS LetterboxConfiguration is not assigned"))
    }

    pub(in crate::window_manager) fn camera_compat_treatment_enabled_for_display(&self)
        -> Result<bool, io::Error> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.letterbox
                .is_camera_compat_treatment_enabled_without_device_config())
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS LetterboxConfiguration is not assigned"))
    }

    /// Borrow the original WMS LetterboxConfiguration beyond the short first-block data lock.
    /// ActivityRecord's property Binder calls must not hold that Rust lock across reentry.
    #[allow(dead_code)] // Paired by the first real ActivityRecord constructor in this batch.
    pub(in crate::window_manager) fn letterbox_configuration_for_activity(&self)
        -> Result<Arc<crate::window_manager::letterbox_configuration::LetterboxConfiguration>, io::Error> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| Arc::clone(&fields.letterbox))
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS LetterboxConfiguration is not assigned"))
    }

    pub(in crate::window_manager) fn letterbox_background_color(&self) -> Result<i32, CallbackFailure> {
        self.letterbox_configuration_for_activity().map_err(CallbackFailure::new)?
            .background_color().map_err(native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)
    }

    pub(in crate::window_manager) fn letterbox_background_is_multi_colored(&self) -> Result<bool, CallbackFailure> {
        let configuration = self.letterbox_configuration_for_activity().map_err(CallbackFailure::new)?;
        match configuration.background_type() {
            0 => Ok(false),
            1..=3 => Ok(true),
            value => Err(native_throwable_sdk::assertion_error_message(
                &format!("Unexpected letterbox background type: {value}").encode_utf16().collect::<Vec<_>>())),
        }
    }

    pub(in crate::window_manager) fn handler_for_display_rotation(&self) -> Handler {
        self.handler.clone()
    }

    pub(in crate::window_manager) fn display_change_controller_for_rotation(&self)
        -> Option<Arc<native_framework::native_display_change::Controller>> {
        self.display_change_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn dispatch_applied_display_rotation(&self, display_id: i32, rotation: i32)
        -> Result<(), CallbackFailure> {
        self.rotation_watchers()?.dispatch_display_rotation_change(display_id, rotation)
    }
    pub(in crate::window_manager) fn cancel_wallpaper_draw_pending_timeout(
        &self, object: native_framework::native_handler_runtime::ObjectToken,
    ) -> Result<(), CallbackFailure> {
        self.handler.remove_messages_with_token(39, Some(object))
            .map(|_| ()).map_err(CallbackFailure::new)
    }

    pub(in crate::window_manager) fn schedule_wallpaper_draw_pending_timeout(
        self: &Arc<Self>,
        controller: Arc<crate::window_manager::wallpaper_controller::WallpaperController>,
        display: Arc<crate::window_manager::display_content::DisplayContent>,
        object: native_framework::native_handler_runtime::ObjectToken,
    ) -> Result<(), CallbackFailure> {
        let dispatcher = Arc::new(WmsHandlerDispatcher::new(Arc::downgrade(self)));
        let message = WmsMessage::WallpaperDrawPendingTimeout {
            owner: self.clone(),
            controller,
            _display: display,
        };
        match self.handler.typed(dispatcher).send_delayed(message, 500,
            MessageOptions { what: 39, object_token: Some(object), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_wallpaper_draw_pending_timeout(
        &self, controller: &crate::window_manager::wallpaper_controller::WallpaperController,
    ) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            if controller.process_wallpaper_draw_pending_timeout()? {
                self.perform_surface_placement_locked()?;
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn schedule_window_hide_timeout(self: &Arc<Self>, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        if self.handler.has_messages(52, Some(window.message_object())) { return Ok(()); }
        let roots = Arc::new(WindowHideTimeoutRoots { _window: window.clone(), _service: self.clone() });
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
        let timeout = window.attributes.hide_timeout_milliseconds.load(Ordering::Relaxed);
        match self.handler.typed(dispatcher).send_delayed(WmsMessage::WindowHideTimeout(window.clone()), timeout.max(0) as u64,
            MessageOptions { what: 52, object_token: Some(window.message_object()), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::window_manager) fn handle_window_hide_timeout(&self, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            window.attributes.flags.fetch_and(!0x80, Ordering::Relaxed);
            window.hide_permanently()?;
            window.set_display_layout_needed()?;
            self.perform_surface_placement_locked()
        })
    }
    pub(in crate::window_manager) fn schedule_accessibility_window_focus_changed(self: &Arc<Self>, display: Arc<crate::window_manager::display_content::DisplayContent>)
        -> Result<(), CallbackFailure> {
        let controller = self.accessibility_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let roots = Arc::new(AccessibilityFocusRoots { _display: display.clone(), _controller: controller.clone(), _service: self.clone() });
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
        match self.handler.typed(dispatcher).send(WmsMessage::AccessibilityWindowFocusChanged { display, controller },
            MessageOptions { callback_token: Some(native_framework::native_handler_runtime::CallbackToken::new()),
                ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::window_manager) fn remove_window_blast_sync_timeout(&self,
        window: &crate::window_manager::window_state::WindowState) -> Result<(), CallbackFailure> {
        // Original H.WINDOW_STATE_BLAST_SYNC_TIMEOUT removal compares the same
        // WindowState Message.obj, not its client Binder or a reconstructed key.
        self.h_messages.handler().remove_messages_with_token(64, Some(window.message_object()))
            .map(|_| ()).map_err(CallbackFailure::new)
    }
    pub(in crate::window_manager) fn schedule_window_blast_sync_timeout(self: &Arc<Self>,
        window: crate::window_manager::window_state::WindowStateReference) -> Result<(), CallbackFailure> {
        // Original H.sendNewMessageDelayed first cancels the old what/obj entry,
        // including its queued source, before it obtains/enqueues the replacement.
        // A refused new message must not restore the old timeout or its roots.
        let object = window.message_object();
        self.handler.remove_messages_with_token(64, Some(object)).map_err(CallbackFailure::new)?;
        let roots = Arc::new((self.clone(), window.clone()));
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
        match self.handler.clone().typed(dispatcher).send_delayed(
            WmsMessage::WindowBlastSyncTimeout(window), 5000,
            MessageOptions { what: 64, object_token: Some(object), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::window_manager) fn handle_window_blast_sync_timeout(&self,
        window: &crate::window_manager::window_state::WindowStateReference) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let mut message: Vec<u16> = "Blast sync timeout: ".to_utf16_vec();
            message.extend(window.diagnostic_string());
            native_framework::native_log_println::println_buffer(3, 4,
                crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
            window.immediately_notify_blast_sync()
        })
    }
    pub(in crate::window_manager) fn exclude_window_type_from_tap_out_task(window_type: i32) -> bool {
        matches!(window_type, 2000 | 2040 | 2019 | 2012 | 2020)
    }

    /// Original mapping read under the caller's WMS global monitor.
    pub(in crate::window_manager) fn map_orientation_request(&self, requested: i32) -> i32 {
        let policy = self.orientation_request_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !policy.disabled { return requested; }
        policy.mapping.get(&requested).copied().unwrap_or(requested)
    }

    /// Shared DisplayArea policy switch, separate from each area's captured flag.
    pub(in crate::window_manager) fn is_ignore_orientation_request_disabled(&self) -> Result<bool, CallbackFailure> {
        let disabled = self.orientation_request_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).disabled;
        if disabled { return Ok(true); }
        let letterbox = self.letterbox_configuration_for_activity().map_err(CallbackFailure::new)?;
        Ok(!letterbox.is_ignore_orientation_request_allowed())
    }

    pub(in crate::window_manager) fn animation_handler_for_input_monitor(&self) -> Handler {
        self.animation_handler.clone()
    }

    pub(in crate::window_manager) fn update_rotation_after_settings(&self) -> Result<(), CallbackFailure> {
        self.update_rotation(true, false)
    }

    /// Original OrientationListener calls updateRotation(false, false), not the
    /// SettingsObserver's always-send-configuration variant.
    pub(in crate::window_manager) fn update_rotation_from_orientation_listener(&self) -> Result<(), CallbackFailure> {
        self.update_rotation(false, false)
    }

    pub(in crate::window_manager) fn dispatch_proposed_rotation(&self, display: &Arc<DisplayContent>, rotation: i32)
        -> Result<(), CallbackFailure> {
        let controller = self.rotation_watcher_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if controller.has_proposed_rotation_listeners() {
            self.global_lock_for_animator()?.with_lock(|| controller.dispatch_proposed_rotation(display, rotation))?;
        }
        Ok(())
    }

    fn rotation_watchers(&self) -> Result<Arc<RotationWatcherController>, CallbackFailure> {
        self.rotation_watcher_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn display_for_watcher(&self, display_id: i32, event: &str)
        -> Result<Arc<DisplayContent>, CallbackFailure> {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.display_content_for_base_size(display_id).map_err(crate::window_manager::display_area::ordering_failure)?
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                &format!("Trying to register {event} event for invalid display: {display_id}")
                    .to_utf16_vec())))
    }

    pub(in crate::window_manager) fn watch_rotation(&self, watcher: Option<binder::SpIBinder>, display_id: i32)
        -> Result<i32, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let display = self.display_for_watcher(display_id, "rotation")?;
            self.rotation_watchers()?.register_display_rotation_watcher(watcher, display_id)?;
            display.rotation_for_relayout()
        })
    }

    pub(in crate::window_manager) fn default_display_rotation(&self) -> Result<i32, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?.rotation_for_relayout()
        })
    }

    pub(in crate::window_manager) fn preferred_options_panel_gravity(&self, display_id: i32)
        -> Result<i32, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            match root.launch_display_content(display_id)? {
                Some(display) => display.preferred_options_panel_gravity(),
                None => Ok(0x51), // Gravity.CENTER | Gravity.BOTTOM
            }
        })
    }

    pub(in crate::window_manager) fn freeze_display_rotation(&self, display_id: i32, rotation: i32)
        -> Result<(), CallbackFailure> {
        self.enforce_rotation_permission("freezeRotation()")?;
        if !(-1..=3).contains(&rotation) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Rotation argument must be -1 or a valid rotation constant.".to_utf16_vec())));
        }
        self.update_display_rotation_lock(display_id, Some(rotation))
    }

    pub(in crate::window_manager) fn thaw_display_rotation(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.enforce_rotation_permission("thawRotation()")?;
        self.update_display_rotation_lock(display_id, None)
    }

    pub(in crate::window_manager) fn set_fixed_to_user_rotation(&self, display_id: i32, mode: i32) -> Result<(), CallbackFailure> {
        self.enforce_rotation_permission("setFixedToUserRotation()")?;
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let Some(display) = self.lookup_display_for_rotation(display_id)? else {
                Self::warn_missing_display_for_rotation("Trying to set fixed to user rotation for a missing display.");
                return Ok(());
            };
            display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
                .set_fixed_to_user_rotation(mode)
        })
    }

    fn enforce_rotation_permission(&self, caller: &str) -> Result<(), CallbackFailure> {
        if !self.check_calling_permission_for_keyguard("android.permission.SET_ORIENTATION", caller)? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Requires SET_ORIENTATION permission".to_utf16_vec())));
        }
        Ok(())
    }

    fn update_display_rotation_lock(&self, display_id: i32, rotation: Option<i32>)
        -> Result<(), CallbackFailure> {
        let updated = {
            let _identity = BinderCallingIdentity::clear();
            self.global_lock_for_animator()?.with_lock(|| {
                let Some(display) = self.lookup_display_for_rotation(display_id)? else {
                    let operation = if rotation.is_some() { "freeze" } else { "thaw" };
                    Self::warn_missing_display_for_rotation(&format!("Trying to {operation} rotation for a missing display."));
                    return Ok(false);
                };
                let owner = display.display_rotation_for_configuration()
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                match rotation {
                    Some(rotation) => owner.freeze_rotation(rotation)?,
                    None => owner.thaw_rotation()?,
                }
                Ok(true)
            })?
        };
        if updated { self.update_rotation(false, false)?; }
        Ok(())
    }

    pub(in crate::window_manager) fn is_display_rotation_frozen(&self, display_id: i32) -> Result<bool, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let Some(display) = self.lookup_display_for_rotation(display_id)? else {
                Self::warn_missing_display_for_rotation("Trying to check if rotation is frozen on a missing display.");
                return Ok(false);
            };
            display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
                .is_rotation_frozen()
        })
    }

    fn lookup_display_for_rotation(&self, display_id: i32) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .display_content_for_base_size(display_id).map_err(crate::window_manager::display_area::ordering_failure)
    }

    fn warn_missing_display_for_rotation(message: &str) {
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
            "WindowManager", message);
    }

    pub(in crate::window_manager) fn remove_rotation_watcher(&self, watcher: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            self.rotation_watchers()?.remove_rotation_watcher(watcher)
        })
    }

    pub(in crate::window_manager) fn register_wallpaper_visibility_listener(&self, listener: Option<binder::SpIBinder>,
        display_id: i32) -> Result<bool, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let display = self.display_for_watcher(display_id, "visibility")?;
            self.wallpaper_visibility_listeners.register(display_id, listener)?;
            display.wallpaper_controller_for_window()?.is_wallpaper_visible_for_placement()
                .map_err(crate::window_manager::display_area::ordering_failure)
        })
    }

    pub(in crate::window_manager) fn unregister_wallpaper_visibility_listener(&self, listener: Option<&binder::SpIBinder>,
        display_id: i32) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            self.wallpaper_visibility_listeners.unregister(display_id, listener)
        })
    }

    /// DisplayPolicy's fling callback reads WMS.mPowerManagerInternal at event time. The
    /// original field is nullable and skips Boost.INTERACTION when it is absent.
    pub(in crate::window_manager) fn power_manager_internal_for_policy(&self)
        -> Option<Arc<PowerManagerInternal>> {
        self.power_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
    }

    /// IWindowManager.getCurrentAnimatorScale reads the same WMS fields under ATMS's global
    /// monitor, including the animation-disabled override. This is also the synchronous
    /// WindowManagerGlobal class-initialization query after ServiceManager returns our Binder.
    pub(in crate::window_manager) fn current_animator_scale(&self) -> binder::Result<f32> {
        let global_lock = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.global_lock.clone())
            .ok_or_else(|| binder::Status::from(binder::StatusCode::INVALID_OPERATION))?;
        Ok(global_lock.with_lock(|| {
            if self.animations_disabled.load(Ordering::Relaxed) {
                0.0
            } else {
                f32::from_bits(self.animator_duration_scale_setting.load(Ordering::Relaxed))
            }
        }))
    }

    /// Original IWindowManager.hasNavigationBar: same global monitor and live
    /// DisplayContent/DisplayPolicy. A genuinely missing display returns false.
    pub(in crate::window_manager) fn has_navigation_bar(&self, display_id: i32) -> binder::Result<bool> {
        let global = self.global_lock_for_animator().map_err(
            native_framework::native_binder_death::failure::callback_failure_to_status)?;
        global.with_lock(|| {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(|| native_framework::native_binder_death::failure::
                    callback_failure_to_status(native_throwable_sdk::null_pointer_failure()))?;
            let display = root.display_content_for_base_size(display_id).map_err(|detail|
                native_framework::native_binder_death::failure::callback_failure_to_status(
                    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, detail))))?;
            let Some(display) = display else { return Ok(false); };
            let policy = display.display_policy_for_insets().map_err(|detail|
                native_framework::native_binder_death::failure::callback_failure_to_status(
                    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, detail))))?;
            Ok(policy.has_navigation_bar_for_window_manager())
        })
    }

    /// IWindowManager.useBLAST returns the one constructor-time Settings.Global snapshot.
    pub(in crate::window_manager) fn refresh_screen_capture_disabled(&self) -> Result<(), CallbackFailure> {
        if native_framework::native_binder_process::calling_uid() != 1000 {
            return Err(native_throwable_sdk::security_message(Some(&
                "Only system can call refreshScreenCaptureDisabled.".to_utf16_vec())));
        }
        let global = self.global_lock_for_animator()?;
        global.with_lock(|| {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            root.refresh_secure_surface_state()
        })
    }

    pub(in crate::window_manager) fn open_surface_transaction(&self) {
        native_framework::native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER,
            Some("openSurfaceTransaction"));
        native_framework::native_surface_control_client::open_transaction();
        native_framework::native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
    }

    pub(in crate::window_manager) fn close_surface_transaction(&self, where_: &str) -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER,
            Some("closeSurfaceTransaction"));
        let outcome = (|| {
            native_framework::native_surface_control_client::close_transaction()
                .map_err(|_| native_throwable_sdk::null_pointer_failure())?;
            let tracing = self.window_tracing.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            tracing.log_state(where_)
        })();
        native_framework::native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        outcome
    }

    /// IWindowManager.useBLAST returns the one constructor-time Settings.Global snapshot.
    pub(in crate::window_manager) fn use_blast(&self) -> binder::Result<bool> {
        self.use_blast.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().copied()
            .ok_or_else(|| binder::Status::from(binder::StatusCode::INVALID_OPERATION))
    }

    /// The same optional DisplayManagerInternal lease captured by FirstBlock,
    /// cloned before the DisplayContent constructor makes an external query.
    pub(in crate::window_manager) fn display_manager_internal(&self) -> Option<Arc<DisplayManagerInternal>> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(|first| first.display_manager_internal.clone())
    }

    /// The one DisplayWindowSettings allocated during this WMS constructor. DisplayContent
    /// consumes it only after its own fullscreen WindowConfiguration override is applied.
    #[allow(dead_code)] // Reached by the DisplayContent constructor suffix.
    pub(in crate::window_manager) fn display_window_settings_for_display_content(
        &self,
    ) -> Result<Arc<DisplayWindowSettings>, io::Error> {
        self.display_window_settings.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS mDisplayWindowSettings is not assigned"))
    }

    /// DisplayContent's original `mConstants.mSystemGestureExclusionLimitDp`
    /// read, on the same already-constructed WMS constants object.
    pub(in crate::window_manager) fn system_gesture_exclusion_limit_dp(&self) -> i32 {
        let constants = self.constants.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("WMS constants assigned before DisplayContent");
        constants.exclusion_limit_dp()
    }

    pub(in crate::window_manager) fn system_gesture_exclusion_log_debounce_millis(&self) -> i64 {
        let constants = self.constants.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("WMS constants assigned before WindowState");
        constants.log_debounce_millis()
    }

    fn set_global_shadow_settings(&self) -> Result<(), AnyError> {
        let context = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("WMS mContext assigned before shadow settings")
            .context.clone();
        let mut attributes = context.obtain_styled_attributes_null(&[
            resources::LIGHTY,
            resources::LIGHTZ,
            resources::LIGHTRADIUS,
            resources::AMBIENTSHADOWALPHA,
            resources::SPOTSHADOWALPHA,
        ], 0, 0)?;
        let light_y = attributes.get_dimension(0, 0.0)?;
        let light_z = attributes.get_dimension(1, 0.0)?;
        let light_radius = attributes.get_dimension(2, 0.0)?;
        let ambient_shadow_alpha = attributes.get_float(3, 0.0)?;
        let spot_shadow_alpha = attributes.get_float(4, 0.0)?;
        attributes.recycle()?;
        native_framework::native_surface_control_client::set_global_shadow_settings(
            [0.0, 0.0, 0.0, ambient_shadow_alpha],
            [0.0, 0.0, 0.0, spot_shadow_alpha], light_y, light_z, light_radius)?;
        Ok(())
    }

    pub(in crate::window_manager) fn request_traversal_from_display_manager(&self)
        -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| self.request_traversal_locked())
    }

    /// Root/DisplayContent callers already hold mGlobalLock. This is the same placer
    /// identity consumed by DMS's WindowManagerInternal request, not a second queue.
    pub(in crate::window_manager) fn request_traversal_locked(&self) -> Result<(), CallbackFailure> {
        let placer = self.window_placer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "WMS mWindowPlacerLocked is not assigned")))?;
        placer.request_traversal()
    }

    /// Root.onDisplayChanged invalidates only the changed display's PossibleDisplayInfo
    /// entry after DisplayContent has consumed the event, while mGlobalLock is held.
    pub(in crate::window_manager) fn invalidate_possible_display_infos_locked(&self, display_id: i32)
        -> Result<(), CallbackFailure> {
        let fields = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.as_ref().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "WMS first block missing during display change")))?
            .possible_display_info_mapper.remove_possible_display_infos(display_id);
        Ok(())
    }

    /// Original IWindowManager.getPossibleDisplayInfo. Capture the caller before
    /// identity clearing, then retain the same global monitor through the ATMS
    /// Recents check, rejection log or same mapper call. RAII restores identity
    /// only after the monitor has unwound, including every owned failure.
    pub(in crate::window_manager) fn possible_display_info(&self,display_id:i32)
        ->Result<Vec<Arc<native_framework::native_display_info::DisplayInfo>>,CallbackFailure>{
        let calling_uid=binder::ThreadState::get_calling_uid() as i32;
        let _identity=BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(||{
            let atm=self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
            if !atm.is_caller_recents(calling_uid).map_err(CallbackFailure::new)?{
                native_framework::native_log_output::error_nullable(native_framework::native_log_output::SYSTEM,
                    Some(crate::window_manager::WINDOW_MANAGER_LOG_TAG),
                    Some(&format!("Unable to verify uid for getPossibleDisplayInfo on uid {calling_uid}")
                        .to_utf16_vec()))?;
                return Ok(Vec::new());
            }
            self.possible_display_info_locked(display_id)
        })
    }

    /// Original WMS.getPossibleDisplayInfoLocked, on the one constructor-issued
    /// mapper. Do not hold the Rust first-block borrow across the DMS callback.
    pub(in crate::window_manager) fn possible_display_info_locked(&self, display_id: i32)
        -> Result<Vec<Arc<native_framework::native_display_info::DisplayInfo>>, CallbackFailure> {
        let mapper = self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .possible_display_info_mapper.clone();
        mapper.get_possible_display_infos(display_id).map_err(|error| match error {
            crate::window_manager::possible_display_info_mapper::MapperError::DisplayManager(failure) => failure,
            crate::window_manager::possible_display_info_mapper::MapperError::MissingDisplayManager(status)
            | crate::window_manager::possible_display_info_mapper::MapperError::Equality(status) =>
                native_framework::native_binder_death::failure::status_to_callback_failure(status),
        })
    }

    /// DisplayContent's suspended-to-active callback uses the existing WMS controller;
    /// it does not synthesize WindowContext reports before a client is registered.
    pub(in crate::window_manager) fn dispatch_pending_window_context_configuration_locked(&self, display_id: i32)
        -> Result<(), CallbackFailure> {
        self.window_context_listener_controller
            .dispatch_pending_configuration_if_needed(display_id)
    }

    /// Callers already hold WMS.mGlobalLock, as in the original direct placer invocation.
    pub(in crate::window_manager) fn perform_surface_placement_locked(&self)
        -> Result<(), CallbackFailure> {
        // Placement reenters ATMS organizer dispatch, which queries this same WMS placer via
        // isLayoutDeferred. Keep only the original global monitor across the call, not the
        // Rust field-borrow mutex used to retrieve the retained placer identity.
        let placer = self.window_placer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "WMS mWindowPlacerLocked is not assigned")))?;
        placer.perform_surface_placement()
    }

    pub(in crate::window_manager) fn is_layout_deferred_for_window(&self) -> Result<bool, CallbackFailure> {
        let placer = self.window_placer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(placer.is_layout_deferred())
    }

    pub(in crate::window_manager) fn focus_may_change_for_placement(&self) -> bool {
        self.focus_may_change.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn clear_focus_may_change_for_placement(&self) {
        self.focus_may_change.store(false, Ordering::Relaxed);
    }

    pub(in crate::window_manager) fn drag_drop_active_for_input_monitor(&self) -> Result<bool, String> {
        self.drag_drop_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|controller| controller.drag_drop_active_locked())
            .ok_or("WMS mDragDropController is not assigned".into())
    }

    pub(in crate::window_manager) fn placement_atm(&self) -> Result<Arc<ActivityTaskManagerAuthority>, String> {
        self.activity_task_manager_for_display_window_settings().map_err(|error| error.to_string())
    }

    pub(in crate::window_manager) fn transition_animation_disabled(&self) -> Result<bool, CallbackFailure> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|block| block.resources.disable_transition_animation)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn has_task_transition_spec_for_app_animation(&self) -> bool {
        self.task_transition_spec.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    pub(in crate::window_manager) fn placement_sync_engine(&self) -> Result<Arc<BlastSyncEngine>, String> {
        self.sync_engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("WMS mSyncEngine is not assigned".into())
    }

    pub(in crate::window_manager) fn request_traversal_for_animator(&self) -> Result<(), CallbackFailure> {
        let placer = self.window_placer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "WMS mWindowPlacerLocked is not assigned")))?;
        placer.request_traversal()
    }

    pub(in crate::window_manager) fn placement_animator(&self) -> Result<Arc<WindowAnimator>, String> {
        self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("WMS mAnimator is not assigned".into())
    }

    pub(in crate::window_manager) fn root_for_animator(&self) -> Result<Arc<RootWindowContainer>, String> {
        self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("WMS mRoot is not assigned".into())
    }

    /// Original WMS.getImeDisplayId under its same global lock. The then-current
    /// top-focused display and its live policy decide the fallback, not an IMMS cache.
    pub(in crate::window_manager) fn get_ime_display_id(&self) -> Result<i32, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let display = self.root_for_animator()
                .map_err(crate::window_manager::display_area::ordering_failure)?
                .top_focused_display_content_for_ime()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let policy = crate::window_manager::root_window_container::RootDisplayChild::ime_policy(display.as_ref())
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            Ok(if policy == 0 { display.display_id_for_root() } else { 0 })
        })
    }

    /// Original getWindowInsets: identity clearing surrounds the same global
    /// monitor, token-associated display precedes the requested display, and
    /// the actual per-display InsetsPolicy fills the original caller's state.
    pub(in crate::window_manager) fn get_window_insets(&self, display_id: i32, token: Option<&SpIBinder>,
        output: &mut native_framework::InsetsState)
        -> Result<bool, CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let token_display = token.map(|token| root.window_token_for_add(token)).transpose()?.flatten();
            let display = match token_display {
                Some(token) => crate::window_manager::window_token::WindowTokenReference::from_container(token)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.display()?,
                None => root.display_content_or_create_for_window(display_id)?,
            }.ok_or_else(|| unsafe {
                native_core_oj::native_throwable_sdk::constructor_failure(
                    native_core_oj::native_throwable_sdk_owner::invalid_display_exception_string(
                        &format!("Display#{display_id}could not be found!").to_utf16_vec()))
            })?;
            let token = display.window_token_for_add(token)?
                .and_then(crate::window_manager::window_token::WindowTokenReference::from_container);
            display.insets_policy_for_window()?.get_insets_for_window_metrics(token.as_ref(), output)?;
            Ok(display.display_policy_for_window_add()?.are_system_bars_forced_consumed())
        })
    }

    /// Original checkCallingPermission(..., false), including its same-process
    /// shortcut. Read the original caller before clearing Binder identity.
    fn window_context_caller_can_manage_tokens(&self) -> Result<bool, CallbackFailure> {
        if binder::ThreadState::get_calling_pid() == std::process::id() as i32 { return Ok(true); }
        self.context_for_display_content().map_err(CallbackFailure::new)?
            .check_calling_permission("android.permission.MANAGE_APP_TOKENS")
            .map(|permission| permission == 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    pub(in crate::window_manager) fn attach_window_context_to_display_area(&self, client: Option<&SpIBinder>,
        window_type: i32, display_id: i32, options: Option<&native_framework::native_bundle_object::BundleReference>)
        -> Result<Option<native_framework::native_configuration::ConfigurationReference>, CallbackFailure> {
        let client = client.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"clientToken must not be null!".to_utf16_vec())))?;
        let can_manage = self.window_context_caller_can_manage_tokens()?;
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let Some(display) = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_or_create_for_window(display_id)? else {
                if native_framework::native_protolog_owner::wm_error_enabled() {
                    native_framework::native_protolog_owner::warn_wm_error_int(666937535,
                        &"attachWindowContextToDisplayArea: trying to attach to a non-existing display:%d"
                            .to_utf16_vec(), display_id)?;
                }
                return Ok(None);
            };
            let container = display.window_context_area_for_type(window_type, options, can_manage)?;
            self.window_context_listener_controller.register_window_container_listener(
                client.clone(), container.clone(), uid, window_type, options, false)?;
            container.configuration().map(Some)
        })
    }

    pub(in crate::window_manager) fn attach_window_context_to_window_token(&self, client: Option<&SpIBinder>, token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let can_manage = self.window_context_caller_can_manage_tokens()?;
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let container = token.map(|token| root.window_token_for_add(token)).transpose()?.flatten();
            let Some(container) = container else {
                if native_framework::native_protolog_owner::wm_error_enabled() {
                    let token_text = match token {
                        None => "null".to_utf16_vec(),
                        Some(token) if token.is_remote() => native_framework::native_binder_death::binder_proxy_object_to_string_utf16(token)
                            .ok_or_else(|| crate::window_manager::display_area::ordering_failure("BinderProxy diagnostic root missing"))?,
                        Some(_) => return Err(crate::window_manager::display_area::ordering_failure(
                            "Unregistered local WindowToken Binder subclass diagnostic is not paired")),
                    };
                    native_framework::native_protolog_owner::warn_wm_error_strings(1789321832,
                        &"Then token:%s is invalid. It might be removed".to_utf16_vec(), &[Some(&token_text)])?;
                }
                return Ok(());
            };
            let window_type = self.window_context_listener_controller.window_type(client);
            if window_type == -1 {
                let mut message = "The clientToken:".to_utf16_vec();
                message.extend(crate::window_manager::window_context_listener_controller::client_token_text(client)?);
                message.extend(" should have been attached.".encode_utf16());
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
            // Root returns the same inherited WindowToken for either concrete
            // allocation. Read its actual type before the original mismatch check.
            let window_token = container.clone().as_non_activity_window_token();
            let token_type = if let Some(token) = &window_token { token.window_type()? }
                else if let Some(activity) = container.as_activity_record() {
                    activity.window_type_for_context_attachment()?
                } else { return Err(crate::window_manager::display_area::ordering_failure(
                    "Root WindowToken object has no canonical WindowToken projection")); };
            if window_type != token_type {
                return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                    "The WindowToken's type should match the created WindowContext's type. WindowToken's type is {}, while WindowContext's is {}",
                    token_type, window_type).to_utf16_vec())));
            }
            if !self.window_context_listener_controller.assert_caller_can_modify_listener(client, can_manage, uid)? { return Ok(()); }
            let window_token = window_token.ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "Matching ActivityRecord WindowContext listener attachment is not paired"))?;
            let options = window_token.options()?;
            self.window_context_listener_controller.register_window_container_listener(
                client.ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone(),
                crate::window_manager::window_context_listener_controller::ListenerContainer::Token(window_token),
                uid, token_type, options.as_ref(), true)
        })
    }

    pub(in crate::window_manager) fn detach_window_context_from_window_container(&self, client: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let can_manage = self.window_context_caller_can_manage_tokens()?;
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            if !self.window_context_listener_controller.assert_caller_can_modify_listener(client, can_manage, uid)? { return Ok(()); }
            let container = self.window_context_listener_controller.container(client)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.window_context_listener_controller.unregister_window_container_listener(
                client.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
            if let crate::window_manager::window_context_listener_controller::ListenerContainer::Token(token) = container {
                if token.is_from_client()? {
                    let display = token.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    self.remove_window_token(&token.binder()?, false, true, display.display_id_for_root())?;
                }
            }
            Ok(())
        })
    }
    pub(in crate::window_manager) fn session_exists_for_surface(&self, session: &Arc<crate::window_manager::session::Session>) -> bool {
        self.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|entry| Arc::ptr_eq(entry, session))
    }

    pub(in crate::window_manager) fn set_windows_changed_for_token(&self) {
        self.windows_changed.store(true, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn add_force_remove_for_surface(&self, window: crate::window_manager::window_state::WindowStateReference) {
        self.force_removes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(window);
    }
    pub(in crate::window_manager) fn is_force_removed_for_surface(&self, window: &crate::window_manager::window_state::WindowStateReference) -> bool {
        self.force_removes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|entry| Arc::ptr_eq(&entry.window, &window.window))
    }
    pub(in crate::window_manager) fn pop_force_remove_for_surface(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let mut windows = self.force_removes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if windows.is_empty() { None } else { Some(windows.remove(0)) }
    }
    pub(in crate::window_manager) fn has_force_removes_for_surface(&self) -> bool {
        !self.force_removes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }
    pub(in crate::window_manager) fn activity_manager_kill_pids_for_surface(&self, pids: &[i32], reason: &str,
        secure: bool) -> Result<bool, CallbackFailure> {
        let endpoint = self.boot_animation_complete.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        endpoint.kill_pids_for_surface(pids, Some(reason), secure)
    }

    /// Original IWindowManager.setInTouchMode, under the same WM/ATM global
    /// monitor. Permission and caller identity are sampled before clearIdentity;
    /// each accepted native InputManager change precedes its Display field store.
    pub(crate) fn set_in_touch_mode(&self, in_touch: bool, display_id: i32) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display_id)?;
            if self.per_display_focus_enabled()? && (display.is_none()
                || display.as_ref().map_or(false, |display| display.is_in_touch_mode_for_window() == in_touch)) {
                return Ok(());
            }
            let own_mode = match display.as_ref() { Some(display) => display.has_own_focus_for_input()?, None => false };
            if own_mode && display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .is_in_touch_mode_for_window() == in_touch { return Ok(()); }
            let pid = binder::ThreadState::get_calling_pid();
            let uid = binder::ThreadState::get_calling_uid() as i32;
            let permission = "android.permission.MODIFY_TOUCH_MODE_STATE";
            let has_permission = if self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .instrumentation_source_has_permission(pid, permission)?
                || binder::ThreadState::get_calling_pid() == std::process::id() as i32 { true }
            else { self.context_for_display_content().map_err(CallbackFailure::new)?
                .check_calling_permission(permission)
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)? == 0 };
            let identity = BinderCallingIdentity::clear();
            let result = (|| {
                if self.per_display_focus_enabled()? || own_mode {
                    if self.input_manager_for_display_content().map_err(CallbackFailure::new)?
                        .set_in_touch_mode(in_touch, pid, uid, has_permission, display_id) {
                        display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .set_in_touch_mode_for_window(in_touch);
                    }
                } else {
                    let count = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                        .display_count_for_touch_mode()?;
                    for index in 0..count {
                        let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                            .display_for_touch_mode(index)?;
                        if display.is_in_touch_mode_for_window() == in_touch || display.has_own_focus_for_input()? { continue; }
                        if self.input_manager_for_display_content().map_err(CallbackFailure::new)?
                            .set_in_touch_mode(in_touch, pid, uid, has_permission, display.display_id_for_root()) {
                            display.set_in_touch_mode_for_window(in_touch);
                        }
                    }
                }
                Ok(())
            })();
            drop(identity);
            result
        })
    }

    pub(in crate::window_manager) fn per_display_focus_enabled(&self) -> Result<bool, CallbackFailure> {
        self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|fields| fields.resources.per_display_focus_enabled)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original accessibility consumer entry, called with the existing global
    /// monitor held. It queries the same Root hierarchy and passes the object
    /// unchanged; neither WMS nor WindowState maintains a second scale cache.
    #[allow(dead_code)] // Original accessibility entry; positive magnification remains unpaired.
    pub(in crate::window_manager) fn apply_magnification_spec_locked(&self, display_id: i32,
        specification: &Arc<native_framework::native_magnification_spec::MagnificationSpec>)
        -> Result<(), CallbackFailure> {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(display) = root.launch_display_content(display_id)? {
            display.apply_display_magnification_spec(specification)?;
        }
        self.accessibility_controller_for_windows()?.set_magnification_spec(display_id,
            [specification.scale(), specification.offset_x(), specification.offset_y()])
    }

    pub(in crate::window_manager) fn set_focused_display_for_root(&self, display_id: i32)
        -> Result<(), CallbackFailure> {
        self.input_manager_for_display_content().map_err(CallbackFailure::new)?
            .set_focused_display(display_id);
        self.policy_for_display_content().map_err(CallbackFailure::new)?
            .set_top_focused_display(display_id);
        let accessibility = self.accessibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        accessibility.set_focused_display(display_id);
        Ok(())
    }

    pub(in crate::window_manager) fn update_focused_window_locked(&self, mode: i32, update_input_windows: bool)
        -> Result<bool, CallbackFailure> {
        const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
        native_framework::native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER,
            Some("wmUpdateFocus"));
        let changed = self.root_for_animator().map_err(|error| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, error)))?
            .update_focused_window_locked(mode, update_input_windows)?;
        // Java's traceEnd is normal-only, not an exception finally.
        native_framework::native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(changed)
    }

    pub(in crate::window_manager) fn accessibility_has_callbacks_for_animator(&self) -> Result<bool, String> {
        self.accessibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|controller| controller.has_callbacks_for_animator())
            .ok_or("WMS mAccessibilityController is not assigned".into())
    }

    pub(in crate::window_manager) fn accessibility_has_display_magnifiers(&self) -> Result<bool, String> {
        self.accessibility_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|controller| controller.has_display_magnifiers())
            .ok_or("WMS mAccessibilityController is not assigned".into())
    }

    pub(in crate::window_manager) fn accessibility_controller_for_windows(&self)
        -> Result<Arc<crate::window_manager::accessibility_controller::AccessibilityController>, CallbackFailure> {
        self.accessibility_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn update_ime_visibility_for_accessibility(&self, display_id: i32, shown: bool)
        -> Result<(), CallbackFailure> {
        let controller = self.accessibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.update_ime_visibility_if_needed(display_id, shown)
    }

    pub(in crate::window_manager) fn check_recents_animation_ready_for_placement(&self) -> Result<(), String> {
        if let Some(controller) = self.recents_animation_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned() {
            controller.check_animation_ready()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn display_frozen_for_placement(&self) -> bool {
        self.display_frozen.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn windows_freezing_screen_for_animator(&self) -> i32 {
        self.windows_freezing_screen.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn make_window_freezing_screen_if_needed(self: &Arc<Self>,
        window: &crate::window_manager::window_state::WindowState) -> Result<(), CallbackFailure> {
        if self.frozen_display_id.load(Ordering::Relaxed) == -1 { return Ok(()); }
        if self.frozen_display_id.load(Ordering::Relaxed) != window.display()?
            .as_ref().map_or(-1, |display| display.display_id_for_root())
            || self.windows_freezing_screen.load(Ordering::Relaxed) == 2 { return Ok(()); }
        if window.is_visible_requested() { window.set_orientation_changing(true)?; }
        if self.windows_freezing_screen.load(Ordering::Relaxed) == 0 {
            self.windows_freezing_screen.store(1, Ordering::Relaxed);
            let display = window.display()?;
            let event = WmsMessage::WindowFreezeTimeout { owner: Arc::clone(self), display };
            match self.h_messages.send_delayed(event, 2_000,
                MessageOptions { what: 11, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => (),
                Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn handle_window_freeze_timeout(&self, display: Option<&Arc<DisplayContent>>)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            display.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .on_window_freeze_timeout()
        })
    }

    pub(in crate::window_manager) fn set_windows_freezing_screen_timed_out(&self) {
        self.windows_freezing_screen.store(2, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn display_freeze_time_for_window(&self) -> i64 {
        self.display_freeze_time.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn finish_freezing_for_placement(&self,
        freeze_source: Option<Arc<dyn std::any::Any + Send + Sync>>) -> Result<(), String> {
        if self.windows_freezing_screen.swap(0, Ordering::Relaxed) != 0 {
            self.replace_last_finished_freeze_source(freeze_source);
            self.handler.remove_messages(11);
        }
        if self.display_frozen_for_placement() {
            return Err("WMS stopFreezingDisplayLocked is unfinished".into());
        }
        Ok(())
    }

    /// Original LocalService.waitForAllWindowsDrawn. The target check and container
    /// selection precede mGlobalLock, then traversal/cancel/map/post/check retain their order.
    pub(in crate::window_manager) fn wait_for_all_windows_drawn(self: &Arc<Self>,
        message: &native_framework::native_message_client::Message, timeout: i64, display: i32)
        -> Result<(), CallbackFailure> {
        use crate::window_manager::root_window_container::DrawnWindowContainer;
        let target = message.target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        let container = if display == -1 { Some(DrawnWindowContainer::Root(root)) }
            else { root.display_for_drawn_wait(display)?.map(DrawnWindowContainer::Display) };
        let Some(container) = container else { return message.send_to_handler(&target).map(|_| ()); };
        let all_drawn = self.global_lock_for_animator()?.with_lock(|| {
            container.request_draws()?;
            self.request_traversal_for_animator()?;
            let object = container.with_state(|state| state.message_object)?;
            self.handler.remove_messages_with_token(24, Some(object)).map_err(CallbackFailure::new)?;
            if container.with_state(|state| state.windows.is_empty())? { return Ok(true); }
            if native_framework::native_trace_client::is_tag_enabled(1 << 5) {
                let count = container.with_state(|state| state.windows.len())?;
                for index in 0..count {
                    let window = Self::drawn_wait_window_at(&container, index)?;
                    native_framework::native_trace_client::async_trace_begin_utf16(1 << 5,
                        Some(&window.drawn_wait_trace_name()), 0);
                }
            }
            let old = {
                let mut callbacks = self.waiting_for_drawn_callbacks.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(index) = callbacks.iter().position(|entry| entry.container.same_container(&container)) {
                    Some(std::mem::replace(&mut callbacks[index].message, message.clone()))
                } else {
                    let hash = container.identity_hash();
                    let index = callbacks.partition_point(|entry| entry.container.identity_hash() <= hash);
                    callbacks.insert(index, DrawnWindowCallback { container: container.clone(), message: message.clone() });
                    None
                }
            };
            drop(old);
            let roots = Arc::new((self.clone(), container.clone()));
            let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
            match self.handler.typed(dispatcher).send_delayed(WmsMessage::WaitingForDrawnTimeout(container.clone()),
                timeout.max(0) as u64, MessageOptions { what: 24, object_token: Some(object),
                    ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
            self.check_drawn_windows_locked()?;
            Ok(false)
        })?;
        if all_drawn { message.send_to_handler(&target)?; }
        Ok(())
    }

    fn drawn_wait_window_at(container: &crate::window_manager::root_window_container::DrawnWindowContainer,
        index: usize) -> Result<Arc<crate::window_manager::window_state::WindowState>, CallbackFailure> {
        container.with_state(|state| state.windows.get(index).cloned())?
            .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "WindowContainer waiting-for-drawn index changed during the live traversal")))
    }

    fn check_drawn_windows_locked(&self) -> Result<(), CallbackFailure> {
        let count = self.waiting_for_drawn_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let container = self.waiting_for_drawn_callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index)
                .map(|entry| entry.container.clone()).ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other, "WMS drawn-callback index changed during traversal")))?;
            let count = container.with_state(|state| state.windows.len())?;
            for window_index in (0..count).rev() {
                let window = Self::drawn_wait_window_at(&container, window_index)?;
                if native_framework::native_protolog_owner::wm_debug_screen_on_enabled() {
                    // Original generated evaluation order and hash/mask 892244061/508.
                    let description = window.description_utf16();
                    let removed = window.removed_for_input().to_string().to_utf16_vec();
                    let visible = window.is_visible().to_string().to_utf16_vec();
                    let surface = window.has_surface().to_string().to_utf16_vec();
                    let state = i64::from(window.window_animator()?.draw_state()).to_string()
                        .to_utf16_vec();
                    native_framework::native_protolog_owner::log_wm_screen_on(4, 892244061,
                        &[Some(&description), Some(&removed), Some(&visible), Some(&surface), Some(&state)])?;
                }
                let aborted = window.removed_for_input() || !window.has_surface()
                    || !window.visible_by_policy_for_drawn_wait();
                let drawn = if aborted { false } else { window.has_drawn() };
                if aborted || drawn {
                    if native_framework::native_protolog_owner::wm_debug_screen_on_enabled() {
                        let description = window.description_utf16();
                        native_framework::native_protolog_owner::log_wm_screen_on(
                            if aborted { 5 } else { 3 }, if aborted { 463993897 } else { 1401700824 },
                            &[Some(&description)])?;
                    }
                    // ArrayList.remove(win) removes its first identical occurrence, not j.
                    let removed = container.with_state(|state| state.windows.iter()
                        .position(|entry| Arc::ptr_eq(entry, &window)).map(|at| state.windows.remove(at)))?;
                    drop(removed);
                    if native_framework::native_trace_client::is_tag_enabled(1 << 5) {
                        native_framework::native_trace_client::async_trace_end_utf16(1 << 5,
                            Some(&window.drawn_wait_trace_name()), 0);
                    }
                }
            }
            if container.with_state(|state| state.windows.is_empty())? {
                if native_framework::native_protolog_owner::wm_debug_screen_on_enabled() {
                    native_framework::native_protolog_owner::log_wm_screen_on(3, 665256544, &[])?;
                }
                let object = container.with_state(|state| state.message_object)?;
                self.handler.remove_messages_with_token(24, Some(object)).map_err(CallbackFailure::new)?;
                let callback = self.waiting_for_drawn_callbacks.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).remove(index);
                let target = callback.message.target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                callback.message.send_to_handler(&target)?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn handle_waiting_for_drawn_timeout(&self,
        container: &crate::window_manager::root_window_container::DrawnWindowContainer) -> Result<(), CallbackFailure> {
        let callback = self.global_lock_for_animator()?.with_lock(|| {
            if native_framework::native_protolog_owner::wm_error_enabled() {
                let mut list = "[".to_utf16_vec();
                let count = container.with_state(|state| state.windows.len())?;
                for index in 0..count {
                    if index != 0 { list.extend(", ".encode_utf16()); }
                    list.extend(Self::drawn_wait_window_at(container, index)?.description_utf16());
                }
                list.extend("]".encode_utf16());
                native_framework::native_protolog_owner::warn_wm_error_strings(-1526645239,
                    &"Timeout waiting for drawn: undrawn=%s".to_utf16_vec(), &[Some(&list)])?;
            }
            if native_framework::native_trace_client::is_tag_enabled(1 << 5) {
                let count = container.with_state(|state| state.windows.len())?;
                for index in 0..count {
                    let window = Self::drawn_wait_window_at(container, index)?;
                    native_framework::native_trace_client::async_trace_end_utf16(1 << 5,
                        Some(&window.drawn_wait_trace_name()), 0);
                }
            }
            let windows = container.with_state(|state| std::mem::take(&mut state.windows))?;
            drop(windows);
            let callback = {
                let mut callbacks = self.waiting_for_drawn_callbacks.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                callbacks.iter().position(|entry| entry.container.same_container(container))
                    .map(|index| callbacks.remove(index))
            };
            Ok::<_, CallbackFailure>(callback)
        })?;
        if let Some(callback) = callback {
            let target = callback.message.target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            callback.message.send_to_handler(&target)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn check_drawn_windows_for_placement(&self) -> Result<(), CallbackFailure> {
        self.check_drawn_windows_locked()
    }

    pub(in crate::window_manager) fn has_waiting_for_drawn_callbacks_for_placement(&self) -> bool {
        !self.waiting_for_drawn_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    pub(in crate::window_manager) fn enable_screen_if_needed_for_placement(&self) -> Result<(), CallbackFailure> {
        if self.display_enabled.load(Ordering::Relaxed) { return Ok(()); }
        if !self.system_booted.load(Ordering::Relaxed)
            && !self.showing_boot_messages.load(Ordering::Relaxed) { return Ok(()); }
        // Handler.sendEmptyMessage's false return after queue shutdown is ignored by Java.
        let owner = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::BrokenPipe, "WMS retired during enableScreenIfNeeded")))?;
        let source: Arc<dyn Send + Sync> = owner.clone();
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(&owner), source.clone()));
        match self.handler.typed(dispatcher).send(WmsMessage::EnableScreen,
            MessageOptions { what: 16, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// AMS→ATMS LocalService enters WMS.enableScreenAfterBoot synchronously. The global monitor
    /// protects mSystemBooted, boot-message state and H.BOOT_TIMEOUT admission; Policy and the
    /// immediate performEnableScreen call occur only after that monitor is released.
    pub(in crate::window_manager) fn enable_screen_after_boot(&self) -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        let first = global_lock.with_lock(|| {
            if self.system_booted.load(Ordering::Relaxed) { return Ok(false); }
            self.system_booted.store(true, Ordering::Relaxed);
            if self.showing_boot_messages.swap(false, Ordering::Relaxed) {
                self.policy_for_display_content().map_err(CallbackFailure::new)?.hide_boot_messages()?;
            }
            match self.h_messages.send_delayed(WmsMessage::BootTimeout, 30_000,
                MessageOptions { what: 23, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(true),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        })?;
        if !first { return Ok(()); }
        self.policy_for_display_content().map_err(CallbackFailure::new)?
            .system_booted()?;
        self.perform_enable_screen()
    }

    /// WMS.setEventDispatching first applies its local-process caller exception to the
    /// MANAGE_APP_TOKENS check, then writes the original field under mGlobalLock.
    pub(in crate::window_manager) fn set_event_dispatching(&self, enabled: bool)
        -> Result<(), CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        if caller.calling_pid() != std::process::id() as i32 {
            const MANAGE_APP_TOKENS: &str = "android.permission.MANAGE_APP_TOKENS";
            let context = self.context_for_display_content().map_err(CallbackFailure::new)?;
            let granted = context.check_calling_permission(MANAGE_APP_TOKENS)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
            if !granted {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("Permission Denial: setEventDispatching() from pid={}, uid={} requires {MANAGE_APP_TOKENS}",
                        caller.calling_pid(), caller.calling_uid()));
                return Err(CallbackFailure::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::SECURITY,
                    Some("Requires MANAGE_APP_TOKENS permission"))));
            }
        }
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            self.event_dispatching_enabled.store(enabled, Ordering::Relaxed);
            if self.display_enabled.load(Ordering::Relaxed) {
                self.input_callback.set_event_dispatching_lw(enabled).map_err(|error|
                    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn perform_boot_timeout(&self) -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        let force = global_lock.with_lock(|| {
            if self.display_enabled.load(Ordering::Relaxed) { return false; }
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                "***** BOOT TIMEOUT: forcing display enabled");
            self.force_display_enabled.store(true, Ordering::Relaxed);
            true
        });
        if force { self.perform_enable_screen() } else { Ok(()) }
    }

    /// H.ENABLE_SCREEN and the boot-animation poll share the original WMS global monitor.
    /// Waiting for Policy, windows or bootanim is a normal return, not an idle/readiness signal.
    pub(in crate::window_manager) fn perform_enable_screen(&self) -> Result<(), CallbackFailure> {
        const WM_BOOT_ANIMATION_DONE: i32 = 31007;
        const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
        let global_lock = self.global_lock_for_animator()?;
        let enabled = global_lock.with_lock(|| {
            if self.display_enabled.load(Ordering::Relaxed) { return Ok(false); }
            let (booted, showing) = self.boot_screen_flags_for_display();
            if !booted && !showing { return Ok(false); }
            let policy = self.policy_for_display_content().map_err(CallbackFailure::new)?;
            if !showing && !policy.can_dismiss_boot_animation().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))? {
                return Ok(false);
            }
            if !self.force_display_enabled.load(Ordering::Relaxed) {
                if self.boot_wait_for_windows_start_time.load(Ordering::Relaxed) < 0 {
                    self.boot_wait_for_windows_start_time.store(
                        native_framework::native_system_clock_client::elapsed_realtime(), Ordering::Relaxed);
                }
                let root = self.root.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
                if root.should_wait_for_system_decor_windows_on_boot()? {
                    return Ok(false);
                }
                let started = self.boot_wait_for_windows_start_time.swap(-1, Ordering::Relaxed);
                let wait = native_framework::native_system_clock_client::elapsed_realtime().wrapping_sub(started);
                if wait > 10 {
                    native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "WindowManager",
                        &format!("performEnableScreen: Waited {wait}ms for all windows to be drawn"));
                }
            }
            if !self.boot_animation_stopped.load(Ordering::Relaxed) {
                native_framework::native_trace_client::async_trace_begin(TRACE_TAG_WINDOW_MANAGER,
                    Some("Stop bootanim"), 0);
                native_framework::native_system_properties_values_owner::SystemProperties::set_str("service.bootanim.exit", "1")
                    .map_err(CallbackFailure::new)?;
                self.boot_animation_stopped.store(true, Ordering::Relaxed);
            }
            if !self.force_display_enabled.load(Ordering::Relaxed)
                && native_framework::native_os_system_service::SystemService::is_running(
                    Some(&"bootanim".encode_utf16().collect::<Vec<_>>()))? {
                self.h_messages.handler().remove_messages(37);
                match self.h_messages.send_delayed(WmsMessage::CheckBootAnimationFinished, 50,
                    MessageOptions { what: 37, ..MessageOptions::default() }) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {},
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
                return Ok(false);
            }
            if !native_framework::native_surface_control_client::boot_finished() {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                    "performEnableScreen: bootFinished() failed.");
                return Ok(false);
            }
            let _ = native_framework::native_event_log_client::write_event_int64(WM_BOOT_ANIMATION_DONE,
                native_framework::native_handler_runtime::uptime_millis() as i64);
            native_framework::native_trace_client::async_trace_end(TRACE_TAG_WINDOW_MANAGER,
                Some("Stop bootanim"), 0);
            self.display_enabled.store(true, Ordering::Relaxed);
            self.input_callback.set_event_dispatching_lw(
                self.event_dispatching_enabled.load(Ordering::Relaxed))
                .map_err(|error| CallbackFailure::new(
                    io::Error::new(io::ErrorKind::Other, error)))?;
            Ok(true)
        })?;
        if !enabled { return Ok(()); }
        let endpoint = self.boot_animation_complete.lock()
            .map_err(|_| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "WMS boot animation completion slot poisoned")))?
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::NotFound, "WMS ActivityManager bootAnimationComplete endpoint missing")))?;
        match endpoint.boot_animation_complete() {
            Ok(()) => {},
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {},
            Err(failure) => return Err(failure),
        }
        self.policy_for_display_content().map_err(CallbackFailure::new)?
            .enable_screen_after_boot()?;
        self.update_rotation(false, false)?;
        global_lock.with_lock(|| {
            self.placement_atm().map_err(|error| CallbackFailure::new(
                io::Error::new(io::ErrorKind::Other, error)))?
                .get_transition_controller().clear_waiting_for_display_enabled();
            Ok(())
        })
    }

    pub(in crate::window_manager) fn boot_screen_flags_for_display(&self) -> (bool, bool) {
        (self.system_booted.load(Ordering::Relaxed),
            self.showing_boot_messages.load(Ordering::Relaxed))
    }

    /// Installs the one AMS completion endpoint before finishBooting can drive screen enable.
    /// The same WMS object later calls it synchronously after enabling input, never from a new
    /// Host-owned queue or a duplicate ActivityManager callback authority.
    pub(crate) fn attach_boot_animation_completion(
        &self, endpoint: Arc<dyn WindowManagerBootAnimationComplete>,
    ) -> Result<(), String> {
        let mut slot = self.boot_animation_complete.lock()
            .map_err(|_| "WMS boot-animation completion slot is poisoned")?;
        if slot.is_some() {
            return Err("WMS boot-animation completion endpoint already attached".into());
        }
        *slot = Some(endpoint);
        Ok(())
    }

    pub(in crate::window_manager) fn advance_transaction_sequence_for_placement(&self) {
        self.transaction_sequence.fetch_add(1, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn transaction_sequence_for_window(&self) -> i64 {
        self.transaction_sequence.load(Ordering::Relaxed) as i64
    }
    pub(in crate::window_manager) fn post_notify_activity_drawn(self: &Arc<Self>, activity: Arc<crate::window_manager::activity_record::ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let roots = Arc::new((self.clone(), activity.clone()));
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
        match self.handler.typed(dispatcher).send(WmsMessage::NotifyActivityDrawn(activity),
            MessageOptions { what: 32, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::window_manager) fn handle_notify_activity_drawn(&self, activity: &Arc<crate::window_manager::activity_record::ActivityRecord>)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            if crate::window_manager::display_area::DisplayAreaObject::is_attached(activity.as_ref())? {
                activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?
                    .notify_activity_drawn_for_window(activity)?;
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn perform_root_surface_placement_prefix(&self)
        -> Result<(), CallbackFailure> {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
        root.perform_surface_placement_prefix().map_err(|error|
            error.into_callback_failure())
    }

    pub(in crate::window_manager) fn root_is_layout_needed_for_placement(&self)
        -> Result<bool, CallbackFailure> {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.is_layout_needed()
    }

    pub(in crate::window_manager) fn windows_changed_for_placement(&self) -> bool {
        self.windows_changed.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn has_window_change_listeners_for_placement(&self) -> bool {
        !self.window_change_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    #[allow(dead_code)] // Original ViewServer registration, not a Home placement prerequisite.
    pub(in crate::window_manager) fn add_window_change_listener(&self, listener: Arc<dyn WindowChangeListener>)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            // Original ArrayList.add, including repeated registration of the same object.
            self.window_change_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).push(listener);
            Ok(())
        })
    }

    #[allow(dead_code)] // Paired original ViewServer removal; preserve the registration contract.
    pub(in crate::window_manager) fn remove_window_change_listener(&self, listener: &Arc<dyn WindowChangeListener>)
        -> Result<(), CallbackFailure> {
        let removed = self.global_lock_for_animator()?.with_lock(|| {
            let mut listeners = self.window_change_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // ViewServer's listener has no equals override: compare the same
            // allocation, not a trait projection's potentially distinct vtable.
            Ok(listeners.iter().position(|entry|
                Arc::as_ptr(entry).cast::<()>() == Arc::as_ptr(listener).cast::<()>())
                .map(|index| listeners.remove(index)))
        })?;
        drop(removed);
        Ok(())
    }

    fn window_change_listener_snapshot(&self)
        -> Result<Vec<Arc<dyn WindowChangeListener>>, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            Ok(self.window_change_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone())
        })
    }

    pub(in crate::window_manager) fn schedule_report_windows_change(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        self.handler.remove_messages(19);
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(
            Arc::downgrade(self), self.clone()));
        match self.handler.typed(dispatcher).send(
            WmsMessage::ReportWindowsChange { owner: self.clone() },
            MessageOptions { what: 19, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) =>
                Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_report_windows_change(&self) -> Result<(), CallbackFailure> {
        // The first original mWindowsChanged read is outside mGlobalLock. Reset,
        // then take the independently locked notification snapshot at the original call.
        if self.windows_changed.load(Ordering::Relaxed) {
            self.global_lock_for_animator()?.with_lock(|| {
                self.windows_changed.store(false, Ordering::Relaxed);
                Ok(())
            })?;
            for listener in self.window_change_listener_snapshot()? {
                listener.windows_changed()?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn clear_root_wallpaper_action_pending_after_placement(&self)
        -> Result<(), CallbackFailure> {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
        root.clear_wallpaper_action_pending_after_placement();
        Ok(())
    }

    /// The placer reads the same default DisplayContent retained by Root, under
    /// the caller's WMS global monitor; it must not consult a fresh DMS display.
    pub(in crate::window_manager) fn default_display_waiting_for_config(&self)
        -> Result<bool, CallbackFailure> {
        let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
        let content = root.default_display_content().map_err(|error|
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
        Ok(content.is_waiting_for_config())
    }

    pub(in crate::window_manager) fn on_display_manager_received_device_state(
        self: &Arc<Self>, state: i32,
    ) -> Result<(), CallbackFailure> {
        let owner = Arc::clone(self);
        // The LocalService posts to mH and returns before acquiring mGlobalLock; the
        // DeviceStateController callback runs later on DisplayThread in that monitor.
        match HandlerExecutor::new(&self.handler).execute_fallible(move || {
            let global_lock = owner.global_lock_for_animator()?;
            global_lock.with_lock(|| {
                let root = owner.root.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other, "WMS mRoot is not assigned")))?;
                root.on_display_manager_received_device_state(state)
                    .map_err(CallbackFailure::new)
            })
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn new_settings_observer_handler(&self) -> Handler {
        self.handler.create_handler(false, false)
    }

    pub(in crate::window_manager) fn new_app_transition_handler(&self) -> Handler {
        // AppTransition uses new Handler(mH.getLooper()), not the mH object.
        self.handler.create_handler(false, false)
    }

    pub(in crate::window_manager) fn context_for_display_content(&self)
        -> Result<NativeApplicationContext, io::Error> {
        self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|first| first.context.clone()).ok_or_else(|| io::Error::new(
                io::ErrorKind::Other, "WMS mContext is null before DisplayContent construction"))
    }

    pub(in crate::window_manager) fn app_ops_for_window(&self)
        -> Result<Arc<NativeContextAppOpsManager>, CallbackFailure> {
        self.app_ops.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn show_alert_window_notifications(&self) -> bool {
        self.show_alert_window_notifications.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn maximum_obscuring_opacity_for_window(&self) -> f32 {
        f32::from_bits(self.maximum_obscuring_opacity_for_touch.load(Ordering::SeqCst))
    }

    /// Original WMS.updateNonSystemOverlayWindowsVisibilityIfNeeded. The caller
    /// already owns mGlobalLock; all additional Rust field borrows end before
    /// a live WindowState predicate, a virtual traversal or the last root release.
    pub(in crate::window_manager) fn update_non_system_overlay_windows_visibility_if_needed(&self,
        window: &crate::window_manager::window_state::WindowStateReference, shown: bool)
        -> Result<(), CallbackFailure> {
        let contains = || self.hiding_non_system_overlay_windows.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .any(|entry| Arc::ptr_eq(&entry.window, &window.window));
        if !window.hide_non_system_overlay_windows_when_visible() && !contains() {
            return Ok(());
        }
        let previously_hidden = !self.hiding_non_system_overlay_windows.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
        if shown && window.hide_non_system_overlay_windows_when_visible() {
            if !contains() {
                self.hiding_non_system_overlay_windows.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).push(window.clone());
            }
        } else {
            let previous = {
                let mut windows = self.hiding_non_system_overlay_windows.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                windows.iter().position(|entry| Arc::ptr_eq(&entry.window, &window.window))
                    .map(|index| windows.remove(index))
            };
            drop(previous);
        }
        let hide = !self.hiding_non_system_overlay_windows.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
        if previously_hidden == hide { return Ok(()); }
        self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .for_all_windows_bottom_to_top_callback(&mut |current| {
                current.retained_window_reference()
                    .set_force_hide_non_system_overlay_window_if_needed(hide)?;
                Ok(false)
            })?;
        Ok(())
    }

    pub(in crate::window_manager) fn set_focus_may_change(&self, value: bool) {
        self.focus_may_change.store(value, Ordering::Relaxed);
    }

    /// WMS.java:5694 has no extra permission, identity clear, global lock or
    /// readiness gate: construction itself applies Session's original checks.
    pub(in crate::window_manager) fn open_session(self: &Arc<Self>,
        callback: Option<native_framework::native_window_session_client::WindowSessionCallback>)
        -> Result<SpIBinder, CallbackFailure> {
        use native_framework::native_window_session_client::BnWindowSession;
        let session = crate::window_manager::session::Session::new(self, callback)?;
        let receiver = crate::window_manager::session::SessionBinderReceiver::for_session(session)?;
        Ok(BnWindowSession::new_binder(receiver, binder::BinderFeatures::default()).as_binder())
    }

    pub(in crate::window_manager) fn drag_drop_controller_for_session(&self) -> Option<Arc<DragDropController>> {
        self.drag_drop_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
    }

    pub(in crate::window_manager) fn app_transition_notifier_for_display(&self)
        -> Arc<AppTransitionNotifier> {
        Arc::clone(&self.app_transition_notifier)
    }

    pub(in crate::window_manager) fn mouse_position_tracker_for_display(&self)
        -> Arc<MousePositionTracker> {
        Arc::clone(&self.mouse_position_tracker)
    }

    pub(in crate::window_manager) fn input_manager_for_display_content(&self)
        -> Result<Arc<InputManagerService>, io::Error> {
        self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|first| Arc::clone(&first.input)).ok_or_else(|| io::Error::new(
                io::ErrorKind::Other,
                "WMS mInputManager is null before DisplayContent monitorInput"))
    }

    pub(in crate::window_manager) fn power_manager_for_display_content(&self)
        -> Result<Arc<NativeContextPowerManager>, io::Error> {
        self.power_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "WMS mPowerManager is null before DisplayContent WakeLock construction"))
    }
    pub(in crate::window_manager) fn register_cross_window_blur_listener(&self,listener:Option<binder::SpIBinder>)->binder::Result<bool>{
        let controller=self.blur_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(||native_framework::native_binder_failure_sdk::callback_failure_to_status(
                native_throwable_sdk::null_pointer_failure()))?;
        controller.register_listener(listener)
    }
    pub(in crate::window_manager) fn unregister_cross_window_blur_listener(&self,listener:Option<&binder::SpIBinder>)->binder::Result<()>{
        let controller=self.blur_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(||native_framework::native_binder_failure_sdk::callback_failure_to_status(
                native_throwable_sdk::null_pointer_failure()))?;
        controller.unregister_listener(listener)
    }
    pub(in crate::window_manager) fn blur_enabled_for_window(&self) -> Result<bool, CallbackFailure> {
        let controller = self.blur_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(controller.get_blur_enabled())
    }
    pub(in crate::window_manager) fn on_accessibility_window_transition(&self,
        window: &crate::window_manager::window_state::WindowState, transition: i32) -> Result<(), CallbackFailure> {
        let controller = self.accessibility_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.on_window_transition(window, transition)
    }

    #[allow(clippy::manual_range_contains)] // Java's NaN branch differs from Range::contains.
    pub(in crate::window_manager) fn update_maximum_obscuring_opacity_for_touch(
        &self, settings: &NativeSettingsIntClient,
    ) -> Result<(), CallbackFailure> {
        const DEFAULT: f32 = 0.8;
        let value = settings.global_float("maximum_obscuring_opacity_for_touch", DEFAULT)?;
        // Java's volatile field is assigned once before its out-of-range check. NaN passes
        // both comparisons and therefore remains observable rather than becoming the default.
        self.maximum_obscuring_opacity_for_touch.store(value.to_bits(), Ordering::SeqCst);
        if value < 0.0 || value > 1.0 {
            self.maximum_obscuring_opacity_for_touch
                .store(DEFAULT.to_bits(), Ordering::SeqCst);
        }
        Ok(())
    }

    pub(in crate::window_manager) fn post_update_animation_scale(&self, mode: u8) -> Result<(), CallbackFailure> {
        let options = MessageOptions { what: 51, ..MessageOptions::default() };
        match self.h_messages.send(WmsMessage::UpdateAnimationScale(mode), options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn update_system_ui_settings(&self, settings: &NativeSettingsIntClient,
        handle_change: bool)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let changed = if handle_change {
                self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                    .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?
                    .display_policy_for_window_add()?.on_system_ui_settings_changed()?
            } else {
                crate::window_manager::immersive_mode_confirmation::ImmersiveModeConfirmation::load_setting(
                    self.current_user_id.load(Ordering::Relaxed), settings)?;
                false
            };
            if changed {
                self.request_traversal_locked()?;
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn update_pointer_location_from_settings(&self, settings: &NativeSettingsIntClient)
        -> Result<(), CallbackFailure> {
        let enabled = settings.policy().int_for_user_original(
            native_framework::native_content_settings_client::SettingsNamespace::System,
            "pointer_location", 0, -2)? != 0;
        if self.pointer_location_enabled.load(Ordering::Relaxed) == enabled { return Ok(()); }
        self.pointer_location_enabled.store(enabled, Ordering::Relaxed);
        self.global_lock_for_animator()?.with_lock(|| {
            self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .for_all_display_policies(|policy| policy.set_pointer_location_enabled(enabled))
        })
    }

    pub(in crate::window_manager) fn handle_update_animation_scale(&self, mode: u8)
        -> Result<(), CallbackFailure> {
        let observer = self.settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "WMS mSettingsObserver is not assigned")))?;
        let settings = observer.scalar_settings();
        match mode {
            0 => {
                let fallback = f32::from_bits(
                    self.window_animation_scale_setting.load(Ordering::Relaxed));
                let scale = fix_scale(settings.global_float("window_animation_scale", fallback)?);
                self.window_animation_scale_setting.store(scale.to_bits(), Ordering::Relaxed);
            }
            1 => {
                let context = self.first_block.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().map(|first| first.context.clone()).ok_or_else(||
                        CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                            "WMS mContext is not assigned")))?;
                let fallback = context.context_float(
                    resources::CONFIG_APPTRANSITIONANIMATIONDURATIONSCALEDEFAULT)
                    .map_err(CallbackFailure::new)?;
                let scale = fix_scale(settings.global_float("transition_animation_scale", fallback)?);
                self.transition_animation_scale_setting.store(scale.to_bits(), Ordering::Relaxed);
            }
            2 => {
                let fallback = f32::from_bits(
                    self.animator_duration_scale_setting.load(Ordering::Relaxed));
                let scale = fix_scale(settings.global_float("animator_duration_scale", fallback)?);
                self.animator_duration_scale_setting.store(scale.to_bits(), Ordering::Relaxed);
                self.dispatch_new_animator_scale_locked()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn update_hidden_while_suspended_state(
        &self,
        packages: &[Option<String>],
        suspended: bool,
    ) -> binder::Result<()> {
        let global_lock = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("WMS mGlobalLock assigned before package receiver")
            .global_lock.clone();
        global_lock.with_lock(|| {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().expect("WMS mRoot assigned before package receiver");
            root.update_hidden_while_suspended_state(packages, suspended)
        })
    }

    fn update_app_ops_state(&self) -> binder::Result<()> {
        let global_lock = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("WMS mGlobalLock assigned before AppOps listener")
            .global_lock.clone();
        global_lock.with_lock(|| {
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().expect("WMS mRoot assigned before AppOps listener");
            root.update_app_ops_state()
        })
    }

    fn construct_power_fields(
        self: &Arc<Self>,
        context: &NativeApplicationContext,
    ) -> Result<(), AnyError> {
        // Context's original cached PowerManager is fetched before the nullable LocalService.
        let power_manager = context.power_manager()?.map(Arc::new);
        *self
            .power_manager
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = power_manager.clone();
        let power_internal = PowerManagerInternal::get().map(Arc::new);
        *self
            .power_manager_internal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = power_internal.clone();
        if let Some(internal) = power_internal {
            let listener: Arc<dyn LowPowerModeListener> = Arc::new(WmsAnimationLowPowerListener {
                service: Arc::downgrade(self),
            });
            // ServiceType.ANIMATION is 3; registration appends without an initial callback.
            internal.register_low_power_mode_observer(3, listener)?;
            self.animations_disabled.store(
                internal.get_low_power_state(3)?.battery_saver_enabled,
                Ordering::Relaxed,
            );
        }
        // Java reaches its mPowerManager dereference only after the LocalService branch.
        let power_manager = power_manager.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Other,
                "WMS mPowerManager is null before newWakeLock",
            )
        })?;
        let screen_frozen_lock = Arc::new(power_manager.new_wake_lock(1, "SCREEN_FROZEN")?);
        *self
            .screen_frozen_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::clone(&screen_frozen_lock));
        screen_frozen_lock.set_reference_counted(false);
        Ok(())
    }

    fn on_animation_low_power_mode_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let allow_animations = self
                .first_block
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .expect("WMS resource fields assigned before Power listener")
                .resources
                .allow_animations_in_low_power_mode;
            let previous = self.animations_disabled.load(Ordering::Relaxed);
            if previous != enabled && !allow_animations {
                self.animations_disabled.store(enabled, Ordering::Relaxed);
                self.dispatch_new_animator_scale_locked()?;
            }
            Ok(())
        })
    }

    fn dispatch_new_animator_scale_locked(&self) -> Result<(), CallbackFailure> {
        self.dispatch_new_animator_scale_for_session_locked(None)
    }

    pub(in crate::window_manager) fn dispatch_new_animator_scale_for_session_locked(&self,
        session: Option<Arc<crate::window_manager::session::Session>>) -> Result<(), CallbackFailure> {
        let message = MessageOptions {
            what: 34, // H.NEW_ANIMATOR_SCALE
            ..MessageOptions::default()
        };
        match self.h_messages.send(WmsMessage::NewAnimatorScale(session), message) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Session posts the original H.SET_HAS_OVERLAY_UI message, including kill's false value.
    pub(in crate::window_manager) fn post_set_has_overlay_ui(self: &Arc<Self>, pid: i32, shown: bool)
        -> Result<(), CallbackFailure> {
        let event = WmsMessage::SetHasOverlayUi { owner: Arc::clone(self), pid, shown };
        let message = MessageOptions { what: 58, ..MessageOptions::default() };
        match self.h_messages.send(event, message) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_set_has_overlay_ui(&self, pid: i32, shown: bool)
        -> Result<(), CallbackFailure> {
        // WMS H does not take mGlobalLock or clear the caller identity here.
        let internal = self.am_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        internal.set_has_overlay_ui(pid, shown)
    }

    /// Original WMS-owned controller on this same service allocation.
    pub(in crate::window_manager) fn starting_surface_controller_for_activity(&self)
        -> Result<Arc<StartingSurfaceController>, CallbackFailure> {
        self.starting_surface_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original WMS.mCurrentUserId read by starting-window AttributeCache.
    /// The caller holds the same ATMS/WMS global monitor as ActivityRecord.
    pub(in crate::window_manager) fn current_user_id_for_starting_window(&self) -> i32 {
        self.current_user_id.load(Ordering::Relaxed)
    }

    /// WindowState.notifyInsetsChanged runs under the original global monitor.
    /// Increment, remove H66 and enqueue are distinct original side effects.
    pub(in crate::window_manager) fn post_insets_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.windows_insets_changed.fetch_add(1, Ordering::Relaxed);
        self.h_messages.handler().remove_messages(66);
        let event = WmsMessage::InsetsChanged { owner: Arc::clone(self) };
        match self.h_messages.send(event, MessageOptions { what: 66, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_insets_changed(&self) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            if self.windows_insets_changed.load(Ordering::Relaxed) > 0 {
                self.windows_insets_changed.store(0, Ordering::Relaxed);
                self.perform_surface_placement_locked()?;
            }
            Ok(())
        })
    }
    pub(in crate::window_manager) fn decrement_windows_insets_changed_for_resize(&self) {
        if self.windows_insets_changed.fetch_sub(1, Ordering::Relaxed).wrapping_sub(1) == 0 {
            self.h_messages.handler().remove_messages(66);
        }
    }
    pub(in crate::window_manager) fn add_resizing_window(&self, window: crate::window_manager::window_state::WindowStateReference) {
        let mut windows = self.resizing_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !windows.iter().any(|candidate| Arc::ptr_eq(&candidate.window, &window.window)) {
            windows.push(window);
            return;
        }
        drop(windows);
        drop(window);
    }
    pub(in crate::window_manager) fn has_resizing_window(&self, window: &Arc<crate::window_manager::window_state::WindowState>) -> bool {
        self.resizing_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|candidate| Arc::ptr_eq(&candidate.window, window))
    }
    pub(in crate::window_manager) fn handle_resizing_windows_for_placement(&self) -> Result<(), CallbackFailure> {
        let count = self.resizing_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let window = self.resizing_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if window.is_app_freezing() || window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .is_waiting_for_config() { continue; }
            window.report_resized()?;
            let retired = {
                let mut windows = self.resizing_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= windows.len() { return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
                windows.remove(index)
            };
            drop(retired);
        }
        Ok(())
    }
    #[allow(dead_code)] // Original no-ActivityRecord exit-animation producer; Home has an AR token.
    pub(in crate::window_manager) fn add_destroy_surface_window(&self, window: crate::window_manager::window_state::WindowStateReference) {
        self.destroy_surface_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(window);
    }

    pub(in crate::window_manager) fn on_container_animation_finished(&self) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.notify_all();
        Ok(())
    }

    pub(in crate::window_manager) fn is_recents_animation_target(&self, activity: &crate::window_manager::activity_record::ActivityRecord)
        -> Result<bool, CallbackFailure> {
        let controller = self.recents_animation_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match controller { Some(controller) => controller.is_target_app(activity), None => Ok(false) }
    }
    pub(in crate::window_manager) fn destroy_surfaces_for_placement(&self) -> Result<(), CallbackFailure> {
        let count = self.destroy_surface_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let window = self.destroy_surface_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            window.set_destroying(false);
            let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if display.is_input_method_window(&window) {
                display.set_input_method_window(None)?;
            }
            if display.wallpaper_controller_for_window()?.is_wallpaper_target(&window) {
                display.add_pending_layout_changes(4);
            }
            window.destroy_surface_unchecked()?;
        }
        let retired = std::mem::take(&mut *self.destroy_surface_windows.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
        Ok(())
    }

    pub(in crate::window_manager) fn post_update_multi_window_stacks(self: &Arc<Self>,
        display: Option<Arc<DisplayContent>>) -> Result<(), CallbackFailure> {
        let event = WmsMessage::UpdateMultiWindowStacks { owner: Arc::clone(self), display };
        match self.h_messages.send(event, MessageOptions { what: 41, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_update_multi_window_stacks(&self, display: Option<&Arc<DisplayContent>>)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            if let Some(display) = display { display.adjust_for_ime_if_needed()?; }
            Ok(())
        })
    }

    /// Handles H.NEW_ANIMATOR_SCALE on mH's DisplayThread without a second queue.
    pub(in crate::window_manager) fn handle_new_animator_scale(&self, session: Option<Arc<crate::window_manager::session::Session>>)
        -> Result<(), CallbackFailure> {
        // H first calls getCurrentAnimatorScale, which takes the global lock itself.
        let global_lock = self.global_lock_for_animator()?;
        let scale = global_lock.with_lock(|| {
            if self.animations_disabled.load(Ordering::Relaxed) {
                0.0
            } else {
                f32::from_bits(self.animator_duration_scale_setting.load(Ordering::Relaxed))
            }
        });
        native_framework::native_value_animator::set_duration_scale(scale)?;
        // msg.obj remains a whole Session root until handleMessage returns,
        // including a callback failure. Do not move/drop it while collecting
        // the callback; the all-sessions branch retains only its original list.
        let callbacks = match &session {
            Some(session) => vec![session.animator_scale_callback()],
            None => global_lock.with_lock(|| {
                self.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter().map(|session| session.animator_scale_callback()).collect()
            }),
        };
        for callback in callbacks {
            let callback = callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Err(error) = callback.on_animator_scale_changed(scale) {
                if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                    return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error));
                }
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn add_session_locked(&self, session: Arc<crate::window_manager::session::Session>) {
        let mut sessions = self.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if sessions.iter().any(|current| Arc::ptr_eq(current, &session)) { return; }
        // ArraySet stores by signed hash and inserts after an existing collision run.
        let hash = session.identity_hash();
        let index = sessions.partition_point(|current| current.identity_hash() <= hash);
        sessions.insert(index, session);
    }

    pub(in crate::window_manager) fn remove_session_locked(&self, session: &crate::window_manager::session::Session) {
        let removed = {
            let mut sessions = self.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            sessions.iter().position(|current| std::ptr::eq(current.as_ref(), session))
                .map(|index| sessions.remove(index))
        };
        drop(removed);
    }

    /// Original registerPinnedTaskListener: permission denial/unsupported PiP
    /// returns before display/listener evaluation. Identity is not cleared.
    pub(in crate::window_manager) fn register_pinned_task_listener(&self, display: i32,
        listener: Option<Arc<native_framework::native_pinned_task_listener::Listener>>)
        -> Result<(), CallbackFailure> {
        if !self.check_calling_permission_for_keyguard("android.permission.REGISTER_WINDOW_MANAGER_LISTENERS",
            "registerPinnedTaskListener()")? { return Ok(()); }
        let (_, _, atm, _) = self.root_constructor_inputs().map_err(CallbackFailure::from_boxed)?;
        if !atm.windowing_capabilities().map_err(|original| original.into_callback_failure())?
            .supports_picture_in_picture { return Ok(()); }
        self.global_lock_for_animator()?.with_lock(|| {
            let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            display.pinned_controller_for_activity()?.register_pinned_task_listener(listener)
        })
    }

    /// Original WMS entry has no permission check or identity clear. The
    /// existing global monitor protects display lookup and the complete update.
    pub(in crate::window_manager) fn update_static_privacy_indicator_bounds(&self, display: i32,
        bounds: native_framework::native_privacy_indicator_bounds::StaticBounds)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let content = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display)?;
            if let Some(content) = content { content.update_privacy_indicator_bounds(bounds)?; }
            else { native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager", &format!(
                "updateStaticPrivacyIndicatorBounds with invalid displayId={display}")); }
            Ok(())
        })
    }

    /// Original STATUS_BAR permission check before the global-policy mutation.
    pub(in crate::window_manager) fn set_nav_bar_virtual_key_haptic_feedback_enabled(&self, enabled: bool)
        -> Result<(), CallbackFailure> {
        const PERMISSION: &str = "android.permission.STATUS_BAR";
        let permission = self.context_for_display_content().map_err(CallbackFailure::new)?
            .check_calling_or_self_permission(PERMISSION)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        if permission != 0 {
            return Err(native_throwable_sdk::security_message(Some(
                &"Caller does not hold permission android.permission.STATUS_BAR".to_utf16_vec())));
        }
        self.global_lock_for_animator()?.with_lock(|| {
            self.policy_for_display_content().map_err(CallbackFailure::new)?
                .set_nav_bar_virtual_key_haptic_feedback_enabled(enabled);
            Ok(())
        })
    }

    /// Original permission -> clear identity -> list/global monitor -> restore.
    pub(in crate::window_manager) fn set_display_window_insets_controller(&self, display: i32,
        controller: Option<Arc<native_framework::native_display_window_insets::Controller>>)
        -> Result<(), CallbackFailure> {
        const PERMISSION: &str = "android.permission.MANAGE_APP_TOKENS";
        let permission = self.context_for_display_content().map_err(CallbackFailure::new)?
            .check_calling_or_self_permission(PERMISSION)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        if permission != 0 { return Err(native_throwable_sdk::security_message(Some(
            &format!("Must hold permission {PERMISSION}").to_utf16_vec()))); }
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display)?;
            if let Some(display) = display { display.set_remote_insets_controller(controller)?; }
            Ok(())
        })
    }

    /// Original updateDisplayWindowRequestedVisibleTypes permission/identity/global-lock
    /// order. Missing display/target return; the live target is committed before notify.
    pub(in crate::window_manager) fn update_display_window_requested_visible_types(&self, display: i32, types: i32)
        -> Result<(), CallbackFailure> {
        const PERMISSION: &str = "android.permission.MANAGE_APP_TOKENS";
        let permission = self.context_for_display_content().map_err(CallbackFailure::new)?
            .check_calling_or_self_permission(PERMISSION)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        if permission != 0 { return Err(native_throwable_sdk::security_message(Some(
            &format!("Must hold permission {PERMISSION}").to_utf16_vec()))); }
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display)?;
            let Some(display) = display else { return Ok(()); };
            let Some(target) = display.remote_insets_control_target() else { return Ok(()); };
            target.set_requested_visible_types(types);
            display.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?
                .on_insets_modified(target.as_control_target().as_ref())
        })
    }

    /// Original permission -> clear identity -> list/global monitor -> restore.
    pub(in crate::window_manager) fn register_display_window_listener(&self,
        listener: Option<Arc<native_framework::native_display_window_listener::Listener>>)
        -> Result<Option<Vec<i32>>, CallbackFailure> {
        let (_, _, atm, _) = self.root_constructor_inputs().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                format!("NativeBoundary: WMS original ATMS reference: {error}"))))?;
        atm.enforce_task_permission("registerDisplayWindowListener")?;
        let _identity = BinderCallingIdentity::clear();
        let controller = self.display_notification_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.register_listener(listener).map(Some)
    }

    /// Original registration entry: permission precedes try/global monitor,
    /// old unlink precedes clear, new asBinder/link precede assignment.
    pub(in crate::window_manager) fn set_display_change_window_controller(&self,
        controller: Option<Arc<native_framework::native_display_change::Controller>>)
        -> Result<(), CallbackFailure> {
        let (_, global, atm, _) = self.root_constructor_inputs().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                format!("NativeBoundary: WMS original ATMS reference: {error}"))))?;
        atm.enforce_task_permission("setDisplayWindowRotationController")?;
        let result: Result<(), CallbackFailure> = global.with_lock(|| {
            let old = self.display_change_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(old) = old {
                let binder = old.as_binder()?;
                self.display_change_controller_death.unlink(&binder).map_err(|error|
                    native_framework::native_binder_failure_sdk::status_to_callback_failure(
                        error.unlink_exception_status()))?;
                let retired = self.display_change_controller.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(retired);
            }
            let controller = controller.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let binder = controller.as_binder()?;
            self.display_change_controller_death.link(&binder).map_err(|error|
                native_framework::native_binder_failure_sdk::status_to_callback_failure(
                    error.original_link_exception_status()))?;
            let retired = self.display_change_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).replace(controller);
            drop(retired);
            Ok(())
        });
        match result {
            Err(original) if native_framework::native_binder_death::is_remote_callback_failure(&original) => {
                let cause = native_throwable_sdk::retained_cause(&original)
                    .ok_or_else(|| original.clone())?;
                Err(native_throwable_sdk::runtime_exception_message_cause(
                    Some(&"Unable to set rotation controller".to_utf16_vec()), cause))
            }
            other => other,
        }
    }

    pub(in crate::window_manager) fn root_constructor_inputs(
        &self,
    ) -> Result<
        (
            NativeApplicationContext,
            WindowManagerGlobalLock,
            Arc<ActivityTaskManagerAuthority>,
            Handler,
        ),
        AnyError,
    > {
        let guard = self.first_block.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = guard.as_ref().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "Root before WMS first block"))?;
        let atm = fields.atm.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "ATMS released before Root construction"))?;
        Ok((fields.context.clone(), fields.global_lock.clone(), atm,
            self.handler.clone()))
    }

    pub(in crate::window_manager) fn global_lock_for_animator(
        &self,
    ) -> Result<WindowManagerGlobalLock, CallbackFailure> {
        self.first_block
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|fields| fields.global_lock.clone())
            .ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other,
                    "WindowAnimator invoked before WMS assigned mGlobalLock",
                ))
            })
    }

    pub(in crate::window_manager) fn snapshot_controller_for_activity(&self) -> Result<Arc<SnapshotController>, CallbackFailure> {
        self.snapshot_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original internal WMS getTaskSnapshot delegates the two boolean arguments
    /// in the controller's order. This is not the permission-enforcing Binder API.
    pub(in crate::window_manager) fn get_task_snapshot(&self, task_id: i32, user_id: i32,
        is_low_resolution: bool, restore_from_disk: bool)
        -> Result<Option<Arc<native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot>>, CallbackFailure> {
        self.snapshot_controller_for_activity()?.task.get_snapshot(task_id, user_id,
            restore_from_disk, is_low_resolution)
    }

    pub(in crate::window_manager) fn should_restore_ime_visibility(&self, token: Option<&SpIBinder>)
        -> Result<bool, CallbackFailure> {
        let Some(token) = token else { return Ok(false); };
        let target = self.global_lock_for_animator()?.with_lock(|| {
            let window = self.window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().find(|(key, _)| key == token).map(|(_, window)| window.clone());
            let Some(window) = window else { return Ok(None); };
            let Some(activity) = window.window.activity_record()? else { return Ok(None); };
            let task = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?;
            Ok(task.map(|task| (task, activity.user_id_for_task(), activity.last_ime_shown())))
        })?;
        let Some((task, user, last_shown)) = target else { return Ok(false); };
        if last_shown { return Ok(true); }
        Ok(self.get_task_snapshot(task.task_id_for_launch(), user, false, false)?
            .is_some_and(|snapshot| snapshot.has_ime_surface))
    }

    pub(in crate::window_manager) fn show_ime_post_layout(&self, token: Option<&SpIBinder>,
        stats: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure> {
        let Some(token) = token else { return Ok(()); };
        self.global_lock_for_animator()?.with_lock(|| {
            let window = self.window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().find(|(key, _)| key == token).map(|(_, window)| window.clone());
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let default = || root.default_display_content().map_err(crate::window_manager::display_area::ordering_failure);
            let target = if let Some(window) = window {
                window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .ime_host_or_fallback(&window.window)?
            } else {
                let embedded = self.embedded_window_controller_for_activity()?;
                if !embedded.has_window_token(Some(token)) { return Ok(()); }
                embedded.ime_control_target_for_window_token(token, default()?.as_ref())?
            };
            let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            native_framework::native_trace_client::async_trace_begin(1 << 5, Some("WMS.showImePostLayout"), 0);
            let display = match target.window() {
                Some(window) => window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
                None => default()?,
            };
            display.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?
                .schedule_show_ime_post_layout(target, stats)
        })
    }

    pub(in crate::window_manager) fn hide_ime(&self, token: Option<&SpIBinder>, display_id: i32,
        stats: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(1 << 5, Some("WMS.hideIme"));
        let result = (|| {
            self.global_lock_for_animator()?.with_lock(|| {
                let window = token.and_then(|token| self.window_map.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter().find(|(key, _)| key == token).map(|(_, window)| window.clone()));
                let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
                let mut display = root.display_content_for_window(display_id)?;
                if let Some(window) = window {
                    let control = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .ime_host_or_fallback(&window.window)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if let Some(control_window) = control.window() {
                        display = control_window.display()?;
                    }
                    display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?
                        .abort_show_ime_post_layout()?;
                }
                let log = native_framework::native_ime_tracker::for_logging()?;
                match display.as_ref().and_then(|display| display.ime_control_target_for_visibility()) {
                    Some(target) => {
                        log.on_progress(stats.as_deref(), 20)?;
                        target.request_ime_insets(false, stats)?;
                    }
                    None => log.on_failed(stats.as_deref(), 20)?,
                }
                if let Some(display) = display {
                    display.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?
                        .clear_ime_showing();
                }
                Ok(())
            })
        })();
        native_framework::native_trace_client::trace_end(1 << 5);
        result
    }

    pub(in crate::window_manager) fn surface_animation_runner_for_container(&self)
        -> Result<Arc<SurfaceAnimationRunner>, CallbackFailure> {
        self.surface_animation_runner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn transition_animation_scale_for_container(&self) -> f32 {
        if self.animations_disabled.load(Ordering::Relaxed) { 0.0 }
        else { f32::from_bits(self.transition_animation_scale_setting.load(Ordering::Relaxed)) }
    }
    pub(in crate::window_manager) fn window_animation_scale_locked(&self) -> f32 {
        if self.animations_disabled.load(Ordering::Relaxed) { 0.0 }
        else { f32::from_bits(self.window_animation_scale_setting.load(Ordering::Relaxed)) }
    }

    pub(in crate::window_manager) fn remove_animation_transfer(&self,
        animation: Option<&Arc<dyn crate::window_manager::display_area::SurfaceAnimationAdapter>>) {
        let Some(animation) = animation else { return; };
        let removed = {
            let mut entries = self.animation_transfer_map.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|(key, _)| std::ptr::eq(Arc::as_ptr(key).cast::<()>(), Arc::as_ptr(animation).cast::<()>()))
                .map(|index| entries.remove(index))
        };
        drop(removed);
    }
    pub(in crate::window_manager) fn take_animation_transfer_for_finish(&self,
        animation: &Arc<dyn crate::window_manager::display_area::SurfaceAnimationAdapter>) -> bool {
        let removed = {
            let mut entries = self.animation_transfer_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|(key, _)| std::ptr::eq(
                Arc::as_ptr(key).cast::<()>(), Arc::as_ptr(animation).cast::<()>()))
                .map(|index| entries.remove(index))
        };
        let present = removed.is_some();
        drop(removed);
        present
    }

    pub(in crate::window_manager) fn embedded_window_controller_for_activity(&self)
        -> Result<Arc<EmbeddedWindowController>, CallbackFailure> {
        self.embedded_window_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original WMS.removeWindow: one global monitor covers lookup and the actual
    /// WindowState/embedded removal. Extra Rust field borrows end before either callee.
    pub(in crate::window_manager) fn remove_window(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let global = self.global_lock_for_animator()?;
        global.with_lock(|| {
            // The IWindow overload dereferences client.asBinder while holding mGlobalLock.
            // A null IWindow is not the legitimate missing-window branch.
            let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(window) = self.window_for_client_locked(session, Some(client))? {
                window.window.remove_if_possible()?;
                return Ok(());
            }
            self.embedded_window_controller_for_activity()?.remove(client)
        })
    }

    /// Session.add* retains the same allocation through preflight, registration,
    /// focus/Input publication and mutation of the caller's original output objects.
    pub(in crate::window_manager) fn add_window(self: &Arc<Self>, session: &Arc<crate::window_manager::session::Session>,
        request: &native_framework::native_window_session_client::AddWindowRequest,
        request_user_id: i32,
        output: &mut native_framework::native_window_session_client::AddWindowOutputs<'_>)
        -> Result<i32, CallbackFailure> {
        use crate::window_manager::window_state::WindowStateReference;
        use crate::window_manager::window_token::{WindowToken, WindowTokenOptions, WindowTokenReference};

        output.active_controls.set(None);
        let attributes = request.attributes.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.attributes();
        let rounded = attributes.private_flags.load(Ordering::Relaxed) & (1 << 20) != 0;
        let mut app_op = [0];
        let policy = self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.policy.clone();
        let package = attributes.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let result = policy.check_add_permission(attributes.window_type.load(Ordering::Relaxed),
            rounded, package.as_deref(), &mut app_op)?;
        if result != 0 { return Ok(result); }
        let calling_uid = native_framework::native_binder_process::calling_uid() as i32;
        let calling_pid = native_framework::native_binder_process::calling_pid();
        // Java restores this identity only after the whole synchronized block
        // returns normally. Early result returns and exceptions do not run a new
        // native finally/RAII restore; remote Binder completion owns its cleanup.
        let original_identity = native_framework::native_binder_process::clear_calling_identity();
        let window_type = attributes.window_type.load(Ordering::Relaxed);
        let global = self.global_lock_for_animator()?;
        let mut completed_add = false;
        let mut add_stage = "displayAndClient";
        let mut attempt = |new_implicit_token: &mut Option<Arc<WindowToken>>,
            implicit_window: &mut Option<(WindowStateReference, bool)>| {
            if !self.display_ready.load(Ordering::Relaxed) {
                return Err(native_throwable_sdk::illegal_state_message(Some(&
                    "Display has not been initialialized".to_utf16_vec())));
            }
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let requested_token = attributes.token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let token_display = match requested_token.as_ref() {
                None => None,
                Some(token) => root.window_token_for_add(token)?,
            };
            let display = match token_display {
                Some(token) => {
                    crate::window_manager::window_token::WindowTokenReference::from_container(token)
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.display()?
                }
                None => root.display_content_or_create_for_window(request.display_id)?,
            };
            let Some(display) = display else { return Ok(-9); };
            if !display.has_access_for_window(session.uid)? { return Ok(-9); }
            let client = request.window.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if self.window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().any(|(key, _)| key == client) { return Ok(-5); }
            let parent = if (1000..=1999).contains(&window_type) {
                let parent = requested_token.as_ref().and_then(|key|
                    self.window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .iter().find(|(client, _)| client == key).map(|(_, window)| window.clone()));
                let Some(parent) = parent else { return Ok(-2); };
                if (1000..=1999).contains(&parent.window_type()) { return Ok(-2); }
                Some(parent)
            } else { None };
            if window_type == 2030 && display.display_for_window_add()?.flags() & (1 << 2) == 0 {
                return Ok(-8);
            }
            if window_type == 2037 && display.display_for_window_add()?.flags() &
                ((1 << 2) | (1 << 3)) != (1 << 3) { return Ok(-9); }
            let mut user_id = native_framework::native_user_handle::get_user_id(session.uid);
            if request_user_id != user_id {
                let am = self.am_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Err(failure) = am.handle_incoming_user_non_full(calling_pid,
                    calling_uid, request_user_id, None) {
                    if native_throwable_sdk::borrowed_readout(&failure).map_or(false,|readout|
                        !readout.operations.java_error && !readout.operations.thread_death
                        && readout.operations.runtime_exception) { return Ok(-11); }
                    return Err(failure);
                }
                user_id = request_user_id;
            }
            let token_key = match parent.as_ref() {
                None => requested_token.clone(),
                Some(parent) => parent.attributes.token.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            };
            add_stage = "resolveWindowToken";
            let token = display.window_token_for_add(token_key.as_ref())?;
            let root_type = parent.as_ref().map_or(window_type, |parent| parent.window_type());
            // The navigation panel uses the same non-persistent WindowToken builder.
            // DisplayPolicy still enforces the panel's separate recents/STATUS_BAR_SERVICE rule.
            let system_error_window = matches!(root_type, 2003 | 2010)
                && session.can_add_internal_system_window
                && native_framework::native_user_handle::get_app_id(calling_uid) == 1000;
            let implicit_token_supported = system_error_window || matches!(root_type, 2000 | 2019 | 2024 | 2040);
            add_stage = "validateWindowTokenType";
            let mut create_implicit_token = |binder, rounded_corner_overlay, from_client_token, options| {
                let atm = self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
                let token = WindowToken::new(self, &atm, binder, window_type, &display,
                    WindowTokenOptions {
                        persist_on_empty: false,
                        owner_can_manage_app_tokens: session.can_add_internal_system_window,
                        rounded_corner_overlay,
                        from_client_token,
                        options,
                    })?;
                *new_implicit_token = Some(token.clone());
                Ok(WindowTokenReference::Token(token))
            };
            let token = match token {
                None if (1..=99).contains(&root_type) || matches!(root_type, 2011 | 2031 | 2013) =>
                    return Ok(-1),
                None if implicit_token_supported => {
                    if let Some(parent) = parent.as_ref() {
                        parent.token.clone()
                    } else {
                        let context_token = attributes.window_context_token.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                        let listener = &self.window_context_listener_controller;
                        let from_client_token = listener.has_listener(context_token.as_ref());
                        let options = listener.options(context_token.as_ref());
                        let context_binder = if from_client_token { context_token } else { None };
                        let binder = requested_token.or(context_binder).unwrap_or_else(|| client.clone());
                        create_implicit_token(binder, rounded, from_client_token, options)?
                    }
                }
                None => return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Non-application WindowToken builder/window-context add branch is not paired"))),
                Some(token) if (1..=99).contains(&root_type) => {
                    let Some(activity) = token.as_activity_record() else { return Ok(-3); };
                    if !activity.has_parent() { return Ok(-4); }
                    if window_type == 3 {
                        if activity.starting_window_for_add().is_some() {
                            if native_framework::native_protolog_owner::wm_error_enabled() {
                                native_framework::native_protolog_owner::warn_wm_error_strings(-167822951,
                                    &"Attempted to add starting window to token with already existing starting window"
                                        .to_utf16_vec(), &[])?;
                            }
                            return Ok(-5); // ADD_DUPLICATE_ADD
                        }
                        if activity.starting_data_type_params().is_none() {
                            if native_framework::native_protolog_owner::wm_error_enabled() {
                                native_framework::native_protolog_owner::warn_wm_error_strings(1804245629,
                                    &"Attempted to add starting window to token but already cleaned"
                                        .to_utf16_vec(), &[])?;
                            }
                            return Ok(-5); // ADD_DUPLICATE_ADD
                        }
                    }
                    crate::window_manager::window_token::WindowTokenReference::Activity(activity)
                }
                Some(token) if matches!(root_type, 2011 | 2013) => {
                    let token = crate::window_manager::window_token::WindowTokenReference::from_container(token)
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if token.with_state(|state| state.window_type)? != root_type {
                        if root_type == 2011 && native_framework::native_protolog_owner::wm_error_enabled() {
                            let value = attributes.token.lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                            let text = match value {
                                None => "null".to_utf16_vec(),
                                Some(value) => if native_framework::native_framework_binder::is_original_plain_binder(&value) {
                                    unsafe { native_framework::native_binder_death::plain_binder_object_to_string_utf16(&value) }
                                } else { native_framework::native_binder_death::binder_proxy_object_to_string_utf16(&value)
                                    .ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                                        "actual local Binder subclass token diagnostic is not paired"))? },
                            };
                            native_framework::native_protolog_owner::warn_wm_error_strings(-1_949_279_037,
                                &"Attempted to add input method window with bad token %s.  Aborting."
                                    .to_utf16_vec(), &[Some(&text)])?;
                        }
                        return Ok(-1);
                    }
                    token
                }
                Some(token) if implicit_token_supported => {
                    let token = WindowTokenReference::from_container(token)
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if token.as_activity_record().is_some() {
                        let previous = attributes.token.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                        drop(previous);
                        create_implicit_token(client.clone(), false, false, None)?
                    } else {
                        token
                    }
                }
                Some(token) => {
                    if token.as_activity_record().is_some() {
                        let previous = attributes.token.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                        drop(previous);
                    }
                    return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                        "System WindowToken type/builder receiver is not paired")));
                }
            };
            add_stage = "WindowStateConstructor";
            let window = crate::window_manager::window_state::WindowState::new(self, session.clone(), client.clone(),
                &token, parent.as_ref().map(|parent| &parent.window), app_op[0], attributes,
                request.view_visibility, session.uid, user_id,
                session.can_add_internal_system_window)?;
            if implicit_token_supported {
                *implicit_window = Some((window.clone(), false));
            }
            if !window.has_death_recipient() { return Ok(-4); }
            if window.display()?.is_none() { return Ok(-9); }
            add_stage = "adjustAndValidateWindowAttributes";
            let display_policy = display.display_policy_for_window_add()?;
            display_policy.adjust_window_attributes_for_add(&window, &window.attributes)?;
            attributes.flags.store(self.sanitize_slippery_for_window(
                attributes.flags.load(Ordering::Relaxed), &window.name(), calling_uid, calling_pid)?,
                Ordering::Relaxed);
            attributes.input_features.store(self.sanitize_spy_for_window(
                attributes.input_features.load(Ordering::Relaxed), &window.name(),
                calling_uid, calling_pid)?, Ordering::Relaxed);
            window.set_requested_visible_types(request.requested_visible_types);
            let result = display_policy.validate_adding_window(attributes, calling_pid, calling_uid)?;
            if result != 0 { return Ok(result); }
            if output.input_channel.is_some()
                && attributes.input_features.load(Ordering::Relaxed) & 1 == 0 {
                add_stage = "openInputChannel";
                window.window.open_input_channel(output.input_channel)?;
            }
            add_stage = "toastAndWindowContext";
            if window_type == 2005 {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Toast per-UID add and original H hide-timeout receiver is not paired")));
            }
            let context_token = attributes.window_context_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if !window.is_child_window()
                && self.window_context_listener_controller.has_listener(context_token.as_ref()) {
                let context_type = self.window_context_listener_controller.window_type(context_token.as_ref());
                let options = self.window_context_listener_controller.options(context_token.as_ref());
                if window_type != context_type {
                    if native_framework::native_protolog_owner::wm_error_enabled() {
                        let actual_type = i64::from(window_type).to_string().to_utf16_vec();
                        let expected_type = i64::from(context_type).to_string().to_utf16_vec();
                        native_framework::native_protolog_owner::warn_wm_error_strings(0,
                            &"Window types in WindowContext and LayoutParams.type should match! Type from LayoutParams is %d, but type from WindowContext is %d"
                                .to_utf16_vec(), &[Some(&actual_type), Some(&expected_type)])?;
                    }
                    let provider = options.as_ref().map(|options| options.get_boolean(
                        "android.windowContext.isWindowProviderService", false)).transpose()?.unwrap_or(false);
                    if !provider { return Ok(-10); }
                } else {
                    let owner = token.as_non_activity().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                        "WindowContext association to an ActivityRecord is not paired"))?;
                    self.window_context_listener_controller.register_window_container_listener(
                        context_token.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
                        crate::window_manager::window_context_listener_controller::ListenerContainer::Token(owner.clone()),
                        calling_uid, window_type, options.as_ref(), true)?;
                }
            }
            let mut result = 0;
            if self.use_blast().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)? {
                result |= 8;
            }
            display.record_window_added_since_null_focus(&window);
            if matches!(window_type, 2000 | 2040 | 2019 | 2012 | 2020) {
                display.add_tap_excluded_window(&window);
            }
            add_stage = "attachAndInitAppOps";
            window.window.attach()?;
            let previous = {
                let mut windows = self.window_map.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some((_, entry)) = windows.iter_mut().find(|(key, _)| key == client) {
                    Some(std::mem::replace(entry, window.clone()))
                } else {
                    windows.push((client.clone(), window.clone()));
                    None
                }
            };
            drop(previous);
            if let Some((_, published)) = implicit_window {
                *published = true;
            }
            window.init_app_ops_state()?;
            let package = window.attributes.package_name.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let suspended = self.package_manager_internal_for_activity()?.is_package_suspended(
                package.as_deref(), native_framework::native_user_handle::get_user_id(window.owner_uid))?;
            window.set_hidden_while_suspended(suspended)?;
            let hide_overlays = !self.hiding_non_system_overlay_windows.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
            window.set_force_hide_non_system_overlay_window_if_needed(hide_overlays)?;
            add_stage = "attachTokenAndDisplayPolicy";
            token.add_window(&window)?;
            display_policy.add_window(&window, attributes)?;
            display_policy.set_drop_input_mode_policy(&window, &window.attributes)?;
            let mut ime_may_move = true;
            let starting_activity = if window_type == 3 { window.token.as_activity_record() } else { None };
            if let Some(activity) = starting_activity {
                activity.attach_starting_window(&window.window)?;
                if native_framework::native_protolog_owner::wm_debug_starting_window_enabled() {
                    native_framework::native_protolog_owner::verbose_wm_debug_starting_window_strings(150351993, &[
                        Some(&activity.diagnostic_string()?.to_utf16_vec()), Some(&window.diagnostic_string())])?;
                }
            } else if window_type == 2011 && attributes.flags.load(Ordering::Relaxed) & 0x10 == 0 {
                display.set_input_method_window(Some(&window))?;
                ime_may_move = false;
            } else if window_type == 2013 {
                display.wallpaper_controller_for_window()?.clear_last_wallpaper_timeout_time();
                display.add_pending_layout_changes(4);
            } else if window.has_wallpaper_for_window() ||
                display.wallpaper_controller_for_window()?.is_below_wallpaper_target(&window) {
                display.add_pending_layout_changes(4);
            }
            window.window_animator()?.mark_enter_animation_on_add();
            if display_policy.are_system_bars_forced_consumed() { result |= 4; }
            if display.is_in_touch_mode_for_window() { result |= 1; }
            if token.as_activity_record().map(|activity| activity.is_client_visible())
                .transpose()?.unwrap_or(true) { result |= 2; }
            add_stage = "focusAndImeTarget";
            let input_monitor = display.input_monitor_for_activity()
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            input_monitor.set_update_input_windows_needed();
            let mut focus_changed = false;
            if window.can_receive_keys(false)? {
                focus_changed = self.update_focused_window_locked(1, false)?;
                if focus_changed { ime_may_move = false; }
            }
            if ime_may_move {
                display.compute_ime_target(true)?;
                if window.is_ime_overlay_layering_target()? {
                    self.dispatch_ime_target_overlay_visibility_changed(Some(client),
                        window.window_type(), window.is_visible_requested_or_adding(), false)?;
                }
            }
            add_stage = "assignLayersAndInputWindows";
            window.assign_parent_child_layers()?;
            if focus_changed {
                input_monitor.set_input_focus(display.current_focus_for_window().as_ref(), false)?;
            }
            input_monitor.update_input_windows_lw(false)?;
            add_stage = "configurationAndInsets";
            let mut need_configuration = window.is_visible_requested_or_adding()
                && display.update_orientation_for_window()?;
            if window.provides_display_decor_insets()? {
                need_configuration |= display_policy.update_decor_insets_info()?;
            }
            if need_configuration { display.send_new_configuration_for_window()?; }
            display.insets_state_controller_for_policy()
                .map_err(crate::window_manager::display_area::ordering_failure)?.update_above_insets_state(false)?;
            let state = window.compat_insets_state()?;
            output.insets_state.set(&state.lock().unwrap_or_else(std::sync::PoisonError::into_inner), true);
            self.get_insets_source_controls(&window, output.active_controls)?;
            if window.layout_attached() {
                let parent = window.parent_window_for_layout()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                *output.attached_frame = parent.frame_for_policy();
                let scale = window.inverse_global_scale_for_window();
                if scale != 1.0 { output.attached_frame.scale(scale); }
            } else {
                *output.attached_frame = native_framework::native_rect::Rect {
                    left: 0, top: 0, right: -1, bottom: -1,
                };
            }
            add_stage = "outputSizeCompatScale";
            let scale = window.compat_scale_for_client()?;
            let scales = output.size_compat_scale.as_deref_mut()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
                    "Attempt to write to null array".to_utf16_vec())))?;
            let first = scales.get_mut(0).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&"length=0; index=0".to_utf16_vec())))?;
            *first = scale;
            completed_add = true;
            Ok(result)
        };
        let result = global.with_lock(|| {
            let mut new_implicit_token = None;
            let mut implicit_window = None;
            let result = attempt(&mut new_implicit_token, &mut implicit_window);
            if !matches!(&result, Ok(code) if *code >= 0) {
                if let Some((window, published)) = implicit_window {
                    let cleanup = if published {
                        window.window.remove_immediately()
                    } else {
                        window.window.discard_unpublished_window()
                    };
                    if let Err(failure) = cleanup {
                        native_framework::native_log_output::warning_record(3, "WindowManager",
                            &format!("Unable to remove window after add failure: {failure}"));
                    }
                }
                if let Some(token) = new_implicit_token {
                    if let Err(failure) = token.remove_empty_after_add_failure() {
                        native_framework::native_log_output::warning_record(3, "WindowManager",
                            &format!("Unable to remove empty implicit window token after add failure: {failure}"));
                    }
                }
            }
            result
        });
        if completed_add {
            native_framework::native_binder_process::restore_calling_identity(original_identity);
        }
        if let Err(failure) = &result {
            // Outside the original global monitor and every short field guard. The
            // original failure owns the borrowed declaration through this record.
            let root = native_throwable_sdk::borrowed_readout(failure)
                .and_then(|readout| unsafe { readout.root() });
            let class = root.as_ref().and_then(|root| unsafe { root.description.as_ref() })
                .and_then(|description| description.resolved_class_name()).unwrap_or("UNKNOWN");
            native_framework::native_log_output::warning_record(3, "NativeWindowDiag",
                &format!("DIAG add failure owner=WMS stage={add_stage} calling_uid={calling_uid} calling_pid={calling_pid} session_uid={} session_pid={} user={request_user_id} type={window_type} display={} throwable={class} membership={:?} original_failure_preserved=true payload=REDACTED",
                    session.uid, session.pid, request.display_id,
                    native_throwable_sdk::catch_membership(failure)));
            if matches!(window_type, 2000 | 2003 | 2010 | 2019 | 2024 | 2040) {
                let original = failure.clone().into_uncaught();
                if let Some(print) = original.print_stack.filter(|_| original.readout.context.is_null()) {
                    let tag = "NativeWindowDiag".to_utf16_vec();
                    let message = format!("DIAG add origin owner=WMS stage={add_stage} session_pid={} type={window_type}",
                        session.pid).to_utf16_vec();
                    if let Err(completion) = unsafe {
                        native_framework::native_log_output::printlns_native_with(3, 5, Some(&tag),
                            Some(&message), |target| print(original.error.payload, target))
                    } {
                        let secondary = native_framework::native_log_output::LogPrintFailure::into_callback_failure(completion);
                        native_framework::native_log_output::warning_record(3, "NativeWindowDiag",
                            &format!("WMS add origin print incomplete: {secondary}"));
                    }
                }
                unsafe { original.release(); }
            }
        }
        result
    }

    /// Original copy-for-return boundary. Provider controls and their leashes
    /// retain their identities; only the extra return copies receive flag 1.
    pub(in crate::window_manager) fn get_insets_source_controls(&self,
        window: &crate::window_manager::window_state::WindowStateReference,
        output: &native_framework::native_insets_source_control::Array)
        -> Result<(), CallbackFailure> {
        use native_framework::native_insets_source_control::{ControlList, InsetsSourceControl};
        let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controls = display.insets_state_controller_for_policy()
            .map_err(crate::window_manager::display_area::ordering_failure)?.get_controls_for_dispatch(window)?;
        if let Some(controls) = controls {
            let length = controls.len();
            let copies = Arc::new(ControlList::new(vec![None; length]));
            for index in 0..length {
                if unsafe { controls.get(index) }.is_some() {
                    let control = unsafe { controls.get(index) }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let copy = Arc::new(InsetsSourceControl::copy_of(&control)?);
                    copy.set_parcelable_flags(1);
                    unsafe { copies.set(index, Some(copy)); }
                }
            }
            output.set(Some(copies));
        }
        Ok(())
    }

    /// Original WMS.relayoutWindow. OUTs are nullable only for relayoutAsync;
    /// synchronous local calls mutate the caller's objects before an exception.
    /// Calling identity is restored only at the original normal/creation-catch exits.
    #[allow(clippy::too_many_arguments)] // Original Session relayout outputs, not a new bundled owner.
    pub(in crate::window_manager) fn relayout_window(self: &Arc<Self>, session: &crate::window_manager::session::Session,
        request: &native_framework::native_window_session_client::RelayoutWindowRequest,
        mut frames: Option<&mut native_framework::native_client_window_frames::ClientWindowFrames>,
        merged: Option<&native_framework::native_configuration::MergedConfiguration>,
        surface: Option<&native_framework::native_surface_control_client::SurfaceControl>,
        mut insets: Option<&mut native_framework::InsetsState>,
        controls: Option<&native_framework::native_insets_source_control::Array>,
        bundle: Option<&native_framework::native_bundle_object::BundleReference>)
        -> Result<i32, CallbackFailure> {
        use native_framework::native_trace_client::{is_tag_enabled, trace_begin, trace_begin_enabled_utf16, trace_end};
        if let Some(controls) = controls { controls.set(None); }
        let pid = binder::ThreadState::get_calling_pid();
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let identity = native_framework::native_binder_process::clear_calling_identity();
        let global = self.global_lock_for_animator()?;
        let mut restore_identity = false;
        let outcome = global.with_lock(|| {
            let client = request.window.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let client_binder = client.as_binder();
            let Some(window) = self.window_for_client_locked(session, Some(&client_binder))? else { return Ok(0); };
            if !window.accept_relayout_sequence(request.seq) { return Ok(0); }
            let mut result = 0;
            if window.cancel_and_redraw() && window.prepare_sync_sequence() <= request.last_sync_seq_id {
                result |= 1 << 4;
            }
            let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let policy = display.display_policy_for_window_add()?;
            let animator = window.window_animator()?;
            if request.view_visibility != 8 { window.set_requested_size(request.requested_width, request.requested_height); }
            let mut attr_changes = 0;
            let mut flag_changes = 0;
            let mut config_changed = false;
            if let Some(attributes) = request.attributes.as_ref() {
                let attributes = attributes.attributes();
                policy.adjust_window_attributes_for_add(&window, attributes)?;
                attributes.flags.store(self.sanitize_slippery_for_window(attributes.flags.load(Ordering::Relaxed),
                    &window.name(), uid, pid)?, Ordering::Relaxed);
                attributes.input_features.store(self.sanitize_spy_for_window(attributes.input_features.load(Ordering::Relaxed),
                    &window.name(), uid, pid)?, Ordering::Relaxed);
                let mut disabled = (attributes.system_ui_visibility.load(Ordering::Relaxed)
                    | attributes.subtree_system_ui_visibility.load(Ordering::Relaxed)) & 0x07ff_0000;
                if disabled != 0 {
                    let context = self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.context.clone();
                    if context.check_permission(Some("android.permission.STATUS_BAR"), pid, uid)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? != 0 {
                        disabled = 0;
                    }
                }
                window.set_disable_flags(disabled);
                if window.window_type() != attributes.window_type.load(Ordering::Relaxed) {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&
                        "Window type can not be changed after the window is added.".to_utf16_vec())));
                }
                Self::check_relayout_provided_insets(&window.attributes, attributes)?;
                flag_changes = window.attributes.flags.load(Ordering::Relaxed) ^ attributes.flags.load(Ordering::Relaxed);
                let private_flag_changes = window.attributes.private_flags.load(Ordering::Relaxed)
                    ^ attributes.private_flags.load(Ordering::Relaxed);
                attr_changes = window.attributes.copy_from(attributes)?;
                let layout_changed = attr_changes & 1 != 0;
                if layout_changed || attr_changes & (1 << 14) != 0 { window.mark_layout_needed(); }
                if layout_changed && window.provides_display_decor_insets()? {
                    config_changed = policy.update_decor_insets_info()?;
                }
                if let Some(activity) = window.token.as_activity_record() {
                    if flag_changes & (0x0008_0000 | 0x0040_0000) != 0 { activity.check_keyguard_flags_changed()?; }
                }
                if private_flag_changes & 0x0008_0000 != 0 {
                    self.update_non_system_overlay_windows_visibility_if_needed(&window, animator.get_shown()?)?;
                }
                if attr_changes & (1 << 17) != 0 {
                    animator.set_color_space_agnostic_locked(window.attributes.private_flags.load(Ordering::Relaxed) & (1 << 24) != 0)?;
                }
                if display.has_window_policy_controller()?
                    && (!window.relayout_called() || flag_changes != 0 || private_flag_changes != 0) {
                    return Err(crate::window_manager::display_area::ordering_failure(
                        "DisplayWindowPolicyController keepActivityOnWindowFlagsChanged receiver is not paired"));
                }
            }
            if attr_changes & (1 << 7) != 0 {
                animator.set_alpha_from_attributes(*request.attributes.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.attributes().alpha.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner));
            }
            let (width, height) = window.requested_size_for_layout();
            window.set_window_scale(width, height);
            if *window.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                != native_framework::native_rect::Rect::default() { animator.set_opaque_locked(false)?; }
            let old_visibility = window.view_visibility_for_relayout();
            let became_visible = matches!(old_visibility, 4 | 8) && request.view_visibility == 0;
            let mut ime_may_move = flag_changes & (0x0002_0000 | 8) != 0 || became_visible;
            let mut focus_may_change = old_visibility != request.view_visibility || flag_changes & 8 != 0 || !window.relayout_called();
            let wallpaper_may_move = (old_visibility != request.view_visibility && window.has_wallpaper_for_window())
                || flag_changes & 0x0010_0000 != 0;
            if flag_changes & 0x2000 != 0 && animator.has_surface_controller() {
                animator.surface_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .set_secure(window.is_secure_locked()?)?;
            }
            let was_visible = window.is_visible();
            window.begin_relayout(request.view_visibility, request.flags)?;
            let should_relayout = request.view_visibility == 0
                && match window.activity_record()? {
                    // Original mActivityRecord == null short-circuits before type
                    // and visibility reads. A WallpaperWindowToken is not an ActivityRecord.
                    None => true,
                    Some(activity) => window.window_type() == 3 || activity.is_client_visible()?,
                };
            if !should_relayout && animator.has_surface() && !window.is_animating_exit() {
                result |= 2;
                if wallpaper_may_move { display.wallpaper_controller_for_window()?.adjust_wallpaper_windows()?; }
                self.try_start_exiting_animation(&window, &animator)?;
            }
            if should_relayout {
                if let Some(surface) = surface {
                    match self.create_surface_control_for_relayout(surface, result, &window, &animator) {
                        Ok(value) => result = value,
                        Err(failure) => {
                            if !native_throwable_sdk::is_exception(&failure) { return Err(failure); }
                            display.input_monitor_for_activity().map_err(crate::window_manager::display_area::ordering_failure)?
                                .update_input_windows_lw(true)?;
                            if native_framework::native_protolog_owner::wm_error_enabled() {
                                // The original incoming IWindow argument, not the stored
                                // addWindow client, a BinderProxy or a WindowState description.
                                let client_text = client.object_to_string_utf16()?;
                                let title = window.attributes.get_title();
                                let error_text = native_throwable_sdk::callback_failure_to_string(&failure)?;
                                native_framework::native_protolog_owner::warn_wm_error_strings(-1750206390,
                                    &"Exception thrown when creating surface for client %s (%s). %s"
                                        .to_utf16_vec(),
                                    &[Some(&client_text), Some(&title), Some(&error_text)])?;
                            }
                            // Java's original catch restores inside mGlobalLock and returns
                            // before placement, configuration OUTs and the normal restore.
                            native_framework::native_binder_process::restore_calling_identity(identity);
                            return Ok(0);
                        }
                    }
                }
            }
            self.perform_surface_placement_for_relayout(true)?;
            if should_relayout {
                trace_begin(1 << 5, Some("relayoutWindow: viewVisibility_1"));
                result = window.relayout_visible_window(result)?;
                if result & 1 != 0 { focus_may_change = true; }
                if window.window_type() == 2011 && display.input_method_window_for_insets().is_none() {
                    display.set_input_method_window(Some(&window))?;
                }
                window.adjust_starting_window_flags()?;
                trace_end(1 << 5);
            } else {
                trace_begin(1 << 5, Some("relayoutWindow: viewVisibility_2"));
                animator.set_relayout_animation_state(Some(false), false);
                if let Some(surface) = surface {
                    if request.view_visibility == 0 && animator.has_surface() {
                        trace_begin(1 << 5, Some("relayoutWindow: getSurface"));
                        animator.surface_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .copy_surface_control_into(surface)?;
                        trace_end(1 << 5);
                    } else {
                        if is_tag_enabled(1 << 5) {
                            let mut name: Vec<u16> = "wmReleaseOutSurface_".to_utf16_vec();
                            name.extend(window.attributes.get_title());
                            trace_begin_enabled_utf16(1 << 5, Some(&name));
                        }
                        let release = surface.release();
                        trace_end(1 << 5);
                        release?;
                    }
                }
                trace_end(1 << 5);
            }
            if focus_may_change && self.update_focused_window_locked(0, true)? { ime_may_move = false; }
            let first_time = result & 1 != 0;
            if ime_may_move {
                display.compute_ime_target(true)?;
                if first_time { display.assign_window_layers(false)?; }
            }
            if wallpaper_may_move { display.add_pending_layout_changes(4); }
            if let Some(activity) = window.token.as_activity_record() {
                display.notify_unknown_app_relayouted(activity)?;
            }
            trace_begin(1 << 5, Some("relayoutWindow: updateOrientation"));
            config_changed |= display.update_orientation_for_window()?;
            trace_end(1 << 5);
            if first_time && window.window_type() == 2013 {
                display.wallpaper_controller_for_window()?.update_wallpaper_offset(&window, false)?;
            }
            if let Some(activity) = window.token.as_activity_record() {
                activity.update_reported_visibility_for_removal()?;
            }
            if policy.are_system_bars_forced_consumed() { result |= 8; }
            if !window.is_gone_for_layout()? { window.clear_resized_while_gone(); }
            if let (Some(frames), Some(merged)) = (frames.as_deref_mut(), merged) {
                window.fill_relayout_window_frames_and_configuration(frames, merged, false, should_relayout)?;
                window.on_resize_handled();
            }
            if let Some(insets) = insets.as_deref_mut() {
                let source = window.compat_insets_state()?;
                insets.set(&source.lock().unwrap_or_else(std::sync::PoisonError::into_inner), true);
            }
            window.end_relayout();
            let visible_changed = window.is_visible() != was_visible;
            if window.is_ime_overlay_layering_target()? && visible_changed {
                self.dispatch_ime_target_overlay_visibility_changed(Some(&client_binder), window.window_type(), window.is_visible(), false)?;
            }
            let current_display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if current_display.is_ime_input_target_window(&window) && visible_changed {
                self.dispatch_ime_input_target_visibility_changed(Some(&window.client), window.is_visible(), false)?;
            }
            if let Some(bundle) = bundle {
                // WMS.USE_BLAST_SYNC is the original compile-time true constant.
                let sync = if window.use_blast_sync() && request.view_visibility == 0 && window.sync_sequence() > request.last_sync_seq_id {
                    let sync = if window.should_sync_with_buffers()? { window.sync_sequence() } else { -1 };
                    window.mark_redraw_for_sync_reported();
                    sync
                } else { -1 };
                bundle.put_int(Some("seqid"), sync)?;
            }
            if config_changed {
                trace_begin(1 << 5, Some("relayoutWindow: postNewConfigurationToHandler"));
                display.send_new_configuration_for_window()?;
                trace_end(1 << 5);
            }
            if let Some(controls) = controls { self.get_insets_source_controls(&window, controls)?; }
            restore_identity = true;
            Ok(result)
        });
        if restore_identity { native_framework::native_binder_process::restore_calling_identity(identity); }
        outcome
    }

    fn check_relayout_provided_insets(old: &native_framework::native_window_manager_layout_params::WindowAttributes,
        new: &native_framework::native_window_manager_layout_params::WindowAttributes) -> Result<(), CallbackFailure> {
        let old = old.provided_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let new = new.provided_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if old.is_none() && new.is_none() { return Ok(()); }
        let mismatch = || native_throwable_sdk::illegal_argument_message(Some(&
            "Insets amount can not be changed after the window is added.".to_utf16_vec()));
        let (old, new) = (old.ok_or_else(mismatch)?, new.ok_or_else(mismatch)?);
        let old_length = old.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let new_length = new.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if old_length != new_length { return Err(mismatch()); }
        let length = new.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..length {
            let first = old.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let second = new.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !first.id_equals(&second) { return Err(native_throwable_sdk::illegal_argument_message(Some(&
                "Insets ID can not be changed after the window is added.".to_utf16_vec()))); }
            let (overrides, new_overrides) = (first.insets_size_overrides(), second.insets_size_overrides());
            if overrides.is_none() && new_overrides.is_none() { continue; }
            let message = "Insets override types can not be changed after the window is added.";
            let error = || native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()));
            let (overrides, new_overrides) = (overrides.ok_or_else(error)?, new_overrides.ok_or_else(error)?);
            let old_length = overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            let new_length = new_overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            if old_length != new_length { return Err(error()); }
            let length = overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in 0..length {
                let first = overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let second = new_overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if first.window_type != second.window_type { return Err(error()); }
            }
        }
        Ok(())
    }

    fn create_surface_control_for_relayout(&self, output: &native_framework::native_surface_control_client::SurfaceControl,
        mut result: i32, window: &crate::window_manager::window_state::WindowStateReference,
        animator: &Arc<crate::window_manager::window_state_animator::WindowStateAnimator>) -> Result<i32, CallbackFailure> {
        if !window.has_surface() { result |= 2; }
        native_framework::native_trace_client::trace_begin(1 << 5, Some("createSurfaceControl"));
        let controller = animator.create_surface_locked();
        native_framework::native_trace_client::trace_end(1 << 5);
        match controller? {
            Some(controller) => {
                controller.copy_surface_control_into(output)?;
                if native_framework::native_protolog_owner::wm_show_transactions_enabled() {
                    let description = output.description_utf16();
                    native_framework::native_protolog_owner::info_wm_show_transactions_strings(
                        -1257821162, &[Some(&description)])?;
                }
            },
            None => {
                if native_framework::native_protolog_owner::wm_error_enabled() {
                    let description = window.description_utf16();
                    native_framework::native_protolog_owner::warn_wm_error_strings(704998117,
                        &"Failed to create surface control for %s".to_utf16_vec(),
                        &[Some(&description)])?;
                }
                output.release()?;
            },
        }
        Ok(result)
    }
    pub(in crate::window_manager) fn perform_surface_placement_for_relayout(&self, force: bool) -> Result<(), CallbackFailure> {
        let placer = self.window_placer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        placer.perform_surface_placement_with_force(force)
    }
    pub(in crate::window_manager) fn remove_destroy_surface_window(&self, window: &crate::window_manager::window_state::WindowState) {
        let retired = {
            let mut windows = self.destroy_surface_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            windows.iter().position(|current| std::ptr::eq(current.window.as_ref(), window)).map(|index| windows.remove(index))
        };
        drop(retired);
    }
    fn try_start_exiting_animation(&self, window: &crate::window_manager::window_state::WindowStateReference,
        animator: &Arc<crate::window_manager::window_state_animator::WindowStateAnimator>) -> Result<(), CallbackFailure> {
        let transit = if window.window_type() == 3 { 5 } else { 2 };
        if window.is_visible() && window.is_displayed()?
            && window.cached_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.ok_to_animate_for_activity(false, false)? {
            let mut exiting = animator.apply_animation_locked(transit, false)?;
            if !exiting { exiting = window.is_self_animating(0, 16)?; }
            if !exiting {
                let controller = window.transition_controller_for_wallpaper();
                if controller.is_shell_transitions_enabled() {
                    if let Some(activity) = window.token.as_activity_record() {
                        if controller.is_container_in_transition(activity.as_ref())? {
                            controller.add_animating_exit_window(Arc::new(window.clone()));
                            exiting = true;
                        }
                    }
                } else { exiting = window.is_animating(2 | 1, 1 | 8)?; }
            }
            if exiting { window.set_animating_exit(true); }
        }
        if !window.is_animating_exit() {
            let stopped = window.token.as_activity_record().map_or(true, |activity| activity.is_app_stopped_for_window());
            window.set_destroying(true);
            window.destroy_surface_for_relayout_exit(stopped)?;
        }
        if self.accessibility_has_callbacks_for_animator().map_err(crate::window_manager::display_area::ordering_failure)? {
            self.on_accessibility_window_transition(window, transit)?;
        }
        Ok(())
    }

    /// Original sanitizeFlagSlippery reads permission only when the flag is set.
    /// Its warning consumes the raw window name; malformed UTF16 is not lossily
    /// converted or replaced by a package/UID diagnostic.
    fn sanitize_slippery_for_window(&self, flags: i32, name: &[u16], uid: i32, pid: i32)
        -> Result<i32, CallbackFailure> {
        const SLIPPERY: i32 = 0x2000_0000;
        if flags & SLIPPERY == 0 { return Ok(flags); }
        let context = self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.context.clone();
        let permission = context.check_permission(Some("android.permission.ALLOW_SLIPPERY_TOUCHES"), pid, uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if permission == 0 { return Ok(flags); }
        let mut text = "Removing FLAG_SLIPPERY from '".to_utf16_vec();
        text.extend_from_slice(name);
        text.extend("' because it doesn't have ALLOW_SLIPPERY_TOUCHES permission".encode_utf16());
        native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM,
            5, crate::window_manager::WINDOW_MANAGER_LOG_TAG, &text);
        Ok(flags & !SLIPPERY)
    }

    fn sanitize_spy_for_window(&self, features: i32, name: &[u16], uid: i32, pid: i32)
        -> Result<i32, CallbackFailure> {
        if features & 4 == 0 { return Ok(features); }
        let context = self.first_block.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.context.clone();
        let permission = context.check_permission(Some("android.permission.MONITOR_INPUT"), pid, uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if permission == 0 { return Ok(features); }
        let mut text = "Cannot use INPUT_FEATURE_SPY from '".to_utf16_vec();
        text.extend_from_slice(name);
        text.extend("' because it doesn't the have MONITOR_INPUT permission".encode_utf16());
        Err(native_throwable_sdk::illegal_argument_message(Some(&text)))
    }

    // The shared throwOnError=false overload. Missing and wrong-Session lookups
    // log before returning null, including before removeWindow's embedded fallback.
    // Debug.getCallers skips this actual direct diagnostic caller, not a synthetic
    // VM stack depth; preserve the original boundary in the optimized Native stack.
    #[inline(never)]
    pub(in crate::window_manager) fn window_for_client_locked(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>)
        -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        let window = client.and_then(|client| self.window_for_client_token_locked(client));
        if let Some(window) = window {
            if std::ptr::eq(Arc::as_ptr(&window.window.session), session) {
                return Ok(Some(window));
            }
        }
        // Use Soong's transformed WM_ERROR gate and argument order. This is not
        // a Slog substitute or a synthetic fixed call-chain string.
        if native_framework::native_protolog_owner::wm_error_enabled() {
            let session: Vec<u16> = session.description().to_utf16_vec();
            let callers = native_framework::native_debug_callers::get_callers(3)?;
            native_framework::native_protolog_owner::warn_wm_error_strings(-2101985723,
                &"Failed looking up window session=%s callers=%s".to_utf16_vec(),
                &[Some(&session), Some(&callers)])?;
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn window_for_client_token_locked(&self, client: &SpIBinder)
        -> Option<crate::window_manager::window_state::WindowStateReference> {
        self.window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(key, _)| key == client).map(|(_, window)| window.clone())
    }

    pub(in crate::window_manager) fn display_id_for_window(&self, client: &SpIBinder)
        -> Result<i32, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let Some(window) = self.window_for_client_token_locked(client) else { return Ok(-1); };
            let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok(display.display_id_for_root())
        })
    }

    pub(in crate::window_manager) fn accessibility_window_transform(&self, token: Option<&SpIBinder>)
        -> Result<([f32; 9], [f32; 3]), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let mut values = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            if let Some(window) = token.and_then(|token| self.window_for_client_token_locked(token)) {
                let mut matrix = native_framework::native_graphics_matrix_client::Matrix::new();
                window.transformation_matrix(&mut values, &mut matrix)?;
                if self.accessibility_controller_for_windows()?.has_display_magnifiers() {
                    return Err(crate::window_manager::display_area::ordering_failure(
                        "DisplayMagnifier.getMagnificationSpecForWindow is not paired"));
                }
            }
            Ok((values, [1.0, 0.0, 0.0]))
        })
    }

    pub(in crate::window_manager) fn focused_window_token_from_window_states(&self)
        -> Result<Option<SpIBinder>, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            Ok(root.top_focused_display_content_for_ime()?
                .and_then(|display| display.current_focus_for_window())
                .map(|window| window.client.clone()))
        })
    }

    pub(in crate::window_manager) fn window_owner_user_id(&self, token: &SpIBinder)
        -> Result<Option<i32>, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            Ok(self.window_for_client_token_locked(token).map(|window| window.show_user_id))
        })
    }

    pub(in crate::window_manager) fn set_accessibility_id_to_surface_metadata(&self, client: &SpIBinder,
        id: i32,
    ) -> Result<(), CallbackFailure> {
        const METADATA_ACCESSIBILITY_ID: i32 = 5;
        self.global_lock_for_animator()?.with_lock(|| {
            let Some(window) = self.window_for_client_token_locked(client) else {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                    "WindowManager", "Cannot find window which accessibility connection is added to");
                return Ok(());
            };
            let surface = window.window.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.transaction.get_or_init(|| Mutex::new(Transaction::new())).lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_metadata_int(&surface, METADATA_ACCESSIBILITY_ID, id)?.apply();
            Ok(())
        })
    }

    pub(in crate::window_manager) fn poke_draw_lock(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            // The false/throwOnError overload returns null for an absent token.
            let Some(window) = self.window_for_client_locked(session, client)?
                else { return Ok(()); };
            let timeout = self.first_block.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or_else(|| crate::window_manager::display_area::ordering_failure("WMS first block is not assigned"))?
                .resources.draw_lock_timeout_millis;
            window.poke_draw_lock(timeout as i64)
        })
    }

    /// The original throwOnError=true overload selected by reportKeepClearAreasChanged.
    /// Object.toString's VM identity spelling is replaced only by the mature Binder's
    /// already-shared identity hash; neither a wrapper allocation nor a handle is used.
    pub(in crate::window_manager) fn required_window_for_client_locked(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>) -> Result<crate::window_manager::window_state::WindowStateReference, CallbackFailure> {
        let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = self.window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(key, _)| key == client).map(|(_, window)| window.clone());
        if let Some(window) = window.as_ref() {
            if std::ptr::eq(Arc::as_ptr(&window.window.session), session) {
                return Ok(window.clone());
            }
        }
        // This actual Root client is a remote BinderProxy. The unreached local Binder
        // subclass diagnostic needs its original virtual class metadata before it can be
        // added; do not label an arbitrary local Stub as ViewRootImpl.W or BinderProxy.
        if !client.is_remote() {
            return Err(crate::window_manager::display_area::ordering_failure(
                "local Binder subclass Object.toString for required window lookup is not paired"));
        }
        let identity = native_framework::native_binder_death::object_identity_hash_code(client) as u32;
        let name = format!("android.os.BinderProxy@{identity:x}");
        let message = match window {
            None => format!("Requested window {name} does not exist"),
            Some(window) => format!("Requested window {name} is in session {}, not {}",
                window.window.session.description(), session.description()),
        };
        Err(native_throwable_sdk::illegal_argument_message(Some(
            &message.to_utf16_vec())))
    }

    pub(in crate::window_manager) fn report_system_gesture_exclusion_changed(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>,
        rects: Option<&native_framework::native_window_session_client::KeepClearRectList>)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let window = self.required_window_for_client_locked(session, client)?;
            if window.set_system_gesture_exclusion(rects)? {
                window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .update_system_gesture_exclusion()?;
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn report_keep_clear_areas_changed(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>,
        restricted: Option<&native_framework::native_window_session_client::KeepClearRectList>,
        unrestricted: Option<&native_framework::native_window_session_client::KeepClearRectList>)
        -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let window = self.required_window_for_client_locked(session, client)?;
            if window.set_keep_clear_areas(restricted, unrestricted)? {
                window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .update_keep_clear_areas()?;
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn cancel_draw(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>) -> Result<bool, CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok(self.window_for_client_locked(session, Some(client))?
                .map_or(false, |window| window.cancel_and_redraw()))
        })
    }

    /// Original setInsetsWindow. The saved caller uid is used only by the
    /// accessibility suffix; all window lookup/placement runs after clearIdentity
    /// under the same instrumented global monitor as relayout/removal.
    pub(in crate::window_manager) fn set_insets_window(&self, session: &crate::window_manager::session::Session,
        request: &native_framework::native_window_session_client::SetInsetsRequest)
        -> Result<(), CallbackFailure> {
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            // Original IWindow overload dereferences client.asBinder here.
            let client = request.window.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let Some(window) = self.window_for_client_locked(session, Some(client))?
                else { return Ok(()); };
            // DEBUG_LAYOUT is the original compile-time false constant. No
            // field borrow spans provider, placement, input or a11y callbacks.
            window.apply_given_insets(request.content_insets, request.visible_insets,
                request.touchable_region.as_ref(), request.touchable_insets)?;
            window.set_display_layout_needed()?;
            window.update_source_frame(window.frame_for_policy())?;
            self.perform_surface_placement_for_relayout(false)?;
            window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .input_monitor_for_activity().map_err(crate::window_manager::display_area::ordering_failure)?
                .update_input_windows_lw(true)?;
            let controller = self.accessibility_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if controller.has_callbacks_for_animator() {
                let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                controller.on_some_window_resized_or_moved_with_calling_uid(
                    uid, display.display_id_for_root())?;
            }
            Ok(())
        })
    }

    pub(in crate::window_manager) fn out_of_memory_window(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>) -> Result<bool, CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let Some(window) = self.window_for_client_locked(session, Some(client))? else {
                return Ok(false);
            };
            self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .reclaim_some_surface_memory(&window.window_animator()?, "from-client", false)
        })
    }

    pub(in crate::window_manager) fn finish_drawing_window(&self, session: &crate::window_manager::session::Session,
        client: Option<&SpIBinder>,
        transaction: Option<Arc<Mutex<native_framework::native_surface_control_client::Transaction>>>,
        sequence: i32) -> Result<(), CallbackFailure> {
        if let Some(transaction) = transaction.as_ref() {
            transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .sanitize(binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid() as i32);
        }
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.global_lock_for_animator()?.with_lock(|| {
            let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(window) = self.window_for_client_locked(session, Some(client))? {
                if window.finish_drawing(transaction.as_ref(), sequence)? {
                    if window.has_wallpaper_for_window() {
                        window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .add_pending_layout_changes(4);
                    }
                    window.set_display_layout_needed()?;
                    self.request_traversal_locked()?;
                }
            }
            Ok(())
        })
    }

    /// Original postWindowRemoveCleanupLocked. The caller's whole-window lease
    /// survives map removal, callbacks, placement and any owned failure. Each
    /// extra native field borrow ends before entering another original owner.
    pub(in crate::window_manager) fn post_window_remove_cleanup_locked(&self,
        window: &crate::window_manager::window_state::WindowStateReference) -> Result<(), CallbackFailure> {
        window.transition_controller_for_wallpaper().remove_animating_exit_window(
            Arc::as_ptr(&window.window) as usize);
        let removed = {
            let mut windows = self.window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            windows.iter().position(|(client, _)| client == &window.client)
                .map(|index| windows.remove(index))
        };
        drop(removed);

        let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
            .mark_for_seamless_rotation(window, false)?;
        window.reset_app_ops_state()?;
        display.record_window_removed_since_null_focus(window);
        self.embedded_window_controller_for_activity()?.on_window_removed(window.window.as_ref())?;
        let removed = {
            let mut windows = self.resizing_windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            windows.iter().position(|candidate| Arc::ptr_eq(&candidate.window, &window.window))
                .map(|index| windows.remove(index))
        };
        drop(removed);
        self.update_non_system_overlay_windows_visibility_if_needed(window, false)?;
        self.windows_changed.store(true, Ordering::Relaxed);

        // Java re-reads getDisplayContent after the preceding original callbacks.
        let current_display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if current_display.is_input_method_window(window) {
            current_display.set_input_method_window(None)?;
        }
        if window.token.window_token_empty_and_nonpersistent()? {
            window.token.remove_immediately_for_empty_window_token()?;
        }
        if let Some(activity) = window.token.as_activity_record() {
            activity.post_window_remove_starting_window_cleanup()?;
        }

        let wallpaper = display.wallpaper_controller_for_window()?;
        if window.window_type() == 2013 {
            wallpaper.clear_last_wallpaper_timeout_time();
            display.add_pending_layout_changes(4);
        } else if wallpaper.is_wallpaper_target(window) {
            display.add_pending_layout_changes(4);
        }
        let placer = self.window_placer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !placer.is_in_layout() {
            display.assign_window_layers(true)?;
            placer.perform_surface_placement()?;
            if let Some(activity) = window.token.as_activity_record() {
                activity.update_reported_visibility_for_removal()?;
            }
        }
        display.input_monitor_for_activity().map_err(crate::window_manager::display_area::ordering_failure)?
            .update_input_windows_lw(true)
    }

    pub(in crate::window_manager) fn put_input_window(&self, token: Option<SpIBinder>, window: &Arc<crate::window_manager::window_state::WindowState>)
        -> Result<(), CallbackFailure> {
        let reference = window.reference();
        let previous = {
            let mut entries = self.input_to_window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match entries.iter_mut().find(|(key, _)| key == &token) {
                Some((_, current)) => Some(std::mem::replace(current, reference)),
                None => { entries.push((token, reference)); None }
            }
        };
        drop(previous);
        Ok(())
    }

    /// Original PooledLambda Message: capture both nullable SAME Binder
    /// objects and WMS, on the existing mH/DisplayThread, with no global lock
    /// or Binder calling-identity replacement on the InputDispatcher thread.
    pub(in crate::window_manager) fn post_input_focus_changed(self: &Arc<Self>, old: Option<&SpIBinder>,
        new: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let roots = Arc::new((old.cloned(), new.cloned(), self.clone()));
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), roots.clone()));
        let event = WmsMessage::InputFocusChanged { old: old.cloned(), new: new.cloned() };
        match self.handler.typed(dispatcher).send(event, MessageOptions {
            callback_token: Some(native_framework::native_handler_runtime::CallbackToken::new()),
            ..MessageOptions::default()
        }) {
            // Java ignores Handler.sendMessage's false result. Rejection
            // retires this original Message's targets and source normally.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) =>
                Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn input_focus_target(&self, token: Option<&SpIBinder>)
        -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        let window = self.input_to_window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(key, _)| key.as_ref() == token).map(|(_, window)| window.clone());
        if window.is_some() { return Ok(window); }
        // Embedded registration is not issued by the selected product. A
        // present original map entry must never be turned into unknown/null.
        if self.embedded_window_controller_for_activity()?.has_input_token(token) {
            return Err(crate::window_manager::display_area::ordering_failure(
                "Embedded InputTarget focus receiver is not paired"));
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn notify_input_channel_broken(&self, token: &SpIBinder) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            // Original failure path uses ONLY mInputToWindowMap. It does not
            // reinterpret an EmbeddedWindow or a client IWindow Binder.
            let window = self.input_to_window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().find(|(key, _)| key.as_ref() == Some(token)).map(|(_, window)| window.clone());
            let Some(window) = window else { return Ok(()); };
            let mut message = "WINDOW DIED ".to_utf16_vec();
            message.extend(window.diagnostic_string());
            native_framework::native_log_output::record_utf16(
                native_framework::native_log_output::SYSTEM, 4,
                crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
            window.window.remove_if_possible()
        })
    }

    pub(in crate::window_manager) fn report_input_focus_changed(&self, old: Option<SpIBinder>, new: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        let tokens = Arc::new((old, new));
        let mut retired = None;
        let selected: Result<_, CallbackFailure> = self.global_lock_for_animator()?.with_lock(|| {
            let last = self.input_focus_target(tokens.0.as_ref())?;
            let new = self.input_focus_target(tokens.1.as_ref())?;
            if last.is_none() && new.is_none() {
                native_framework::native_log_output::record_utf16(
                    native_framework::native_log_output::SYSTEM, 2,
                    crate::window_manager::WINDOW_MANAGER_LOG_TAG,
                    &"Unknown focus tokens, dropping reportFocusChanged".to_utf16_vec());
                return Ok(None);
            }
            retired = std::mem::replace(&mut *self.focused_input_target.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), new.clone());
            let selected = Arc::new((last, new));
            let controller = self.accessibility_controller.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            controller.on_input_focus_changed(selected.0.as_ref(), selected.1.as_ref())?;
            if native_framework::native_protolog_owner::wm_debug_focus_light_enabled() {
                let last = selected.0.as_ref().map(|window| window.diagnostic_string());
                let new = selected.1.as_ref().map(|window| window.diagnostic_string());
                native_framework::native_protolog_owner::info_wm_debug_focus_light_strings(
                    &[last.as_deref(), new.as_deref()])?;
            }
            Ok(Some(selected))
        });
        // No final Window/parent/source destructor runs under storage/global
        // locks. Failure retains the committed mFocusedInputTarget prefix.
        drop(retired);
        let selected = selected?;
        let Some(selected) = selected else { return Ok(()); };
        let result: Result<(), CallbackFailure> = (|| {
            if let Some(window) = &selected.1 {
                if window.input_channel_token().as_ref() == tokens.1.as_ref() {
                    let anr = self.anr_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    anr.on_input_focus_changed(window)?;
                    window.report_focus_changed_serialized(true)?;
                    let listeners = self.window_change_listener_snapshot()?;
                    let callbacks: Result<(), CallbackFailure> = (|| {
                        for listener in &listeners { listener.focus_changed()?; }
                        Ok(())
                    })();
                    callbacks?;
                }
            }
            if let Some(window) = &selected.0 {
                if window.input_channel_token().as_ref() == tokens.0.as_ref() {
                    window.report_focus_changed_serialized(false)?;
                }
            }
            Ok(())
        })();
        let _roots = (selected, tokens);
        result
    }
    pub(in crate::window_manager) fn remove_input_window(&self, token: &SpIBinder) {
        let previous = {
            let mut entries = self.input_to_window_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|(key, _)| key.as_ref() == Some(token)).map(|index| entries.remove(index))
        };
        drop(previous);
    }
    pub(in crate::window_manager) fn remove_key_interception_info(&self, token: &SpIBinder) {
        let previous = {
            let mut entries = self.key_interception_info_for_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|(key, _)| key.as_ref() == Some(token)).map(|index| entries.remove(index))
        };
        drop(previous);
    }
    pub(in crate::window_manager) fn set_key_interception_info(&self, token: Option<SpIBinder>,
        info: Arc<native_framework::native_key_interception_info::KeyInterceptionInfo>) {
        let retired = {
            let mut entries = self.key_interception_info_for_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((_, previous)) = entries.iter_mut().find(|(key, _)| key == &token) {
                Some(std::mem::replace(previous, info))
            } else { entries.push((token, info)); None }
        };
        drop(retired);
    }

    /// WindowManagerInternal.getKeyInterceptionInfoFromToken. The returned
    /// immutable snapshot remains live after this map lock is released.
    pub(in crate::window_manager) fn key_interception_info(&self, token: Option<&SpIBinder>)
        -> Option<Arc<native_framework::native_key_interception_info::KeyInterceptionInfo>> {
        self.key_interception_info_for_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(key, _)| key.as_ref() == token).map(|(_, info)| Arc::clone(info))
    }

    /// WindowManagerService.LocalService.clearSnapshotCache. The original method neither
    /// clears Binder identity nor changes the activity-to-task index or persisted snapshots.
    pub(in crate::window_manager) fn clear_snapshot_cache(&self) -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let snapshots = self
                .snapshot_controller
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .cloned()
                .ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other,
                        "WMS constructor did not assign mTaskSnapshotController",
                    ))
                })?;
            snapshots.clear_snapshot_cache();
            Ok(())
        })
    }
}

impl crate::native_watchdog::Monitor for WindowManagerService {
    fn name(&self) -> &'static str {
        "com.android.server.wm.WindowManagerService"
    }

    fn monitor(&self) -> Result<(), CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| ());
        Ok(())
    }
}

impl WindowManagerTaskSnapshotCleanup for WindowManagerService {
    fn remove_snapshot_cache(&self,task_id:i32)->Result<(),CallbackFailure>{
        // ACC already owns our same global monitor; never clear Binder identity here.
        let snapshots=self.snapshot_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        snapshots.remove_snapshot_cache(task_id);Ok(())
    }
    fn remove_obsolete_task_files(
        &self,
        task_ids: &[i32],
        user_ids: &[i32],
    ) -> Result<(), CallbackFailure> {
        let global_lock = self
            .first_block
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|fields| fields.global_lock.clone())
            .ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other,
                    "WMS constructor did not assign mGlobalLock",
                ))
            })?;
        global_lock.with_lock(|| {
            let snapshots = self
                .snapshot_controller
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .cloned()
                .ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other,
                        "WMS constructor did not assign mTaskSnapshotController",
                    ))
                })?;
            snapshots.remove_obsolete_task_files(task_ids, user_ids);
            Ok(())
        })
    }
}

impl ActivityTaskBackNavigationWindowManager for WindowManagerService {
    fn predict_show_starting_surface(&self) -> Result<bool, String> {
        let context = self
            .first_block
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|fields| fields.context.clone())
            .ok_or_else(|| "WMS mContext has not been assigned".to_string())?;
        context
            .context_boolean_classified(resources::CONFIG_PREDICTSHOWSTARTINGSURFACE)
            .map_err(|error| error.to_string())
    }
}

impl WindowManagerLockTaskEndpoint for WindowManagerService {
    fn on_lock_task_state_changed(&self, _mode: LockTaskModeState) -> Result<(), String> {
        Err("WMS.onLockTaskStateChanged real policy/status-bar consumer is unfinished".into())
    }

    fn set_keyguard_state(&self, _mode: LockTaskModeState, _user_id: i32)
        -> Result<(), String> {
        Err("WMS LockTask keyguard state consumer is unfinished".into())
    }

    fn lock_keyguard_if_needed(&self, _user_id: i32) -> Result<(), String> {
        Err("WMS LockTask lockKeyguardIfNeeded consumer is unfinished".into())
    }
}

#[cfg(target_os = "android")]
impl ActivityTaskWindowManager for WindowManagerService {
    fn read_task_snapshot(&self, task: i32, user: i32, low_resolution: bool)
        -> Result<Option<Arc<native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot>>, CallbackFailure> {
        self.get_task_snapshot(task, user, low_resolution, true)
    }
    fn window_organizer_task(&self, token: &binder::SpIBinder)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::WindowOrganizerTask>>, CallbackFailure> {
        use native_framework::native_window_container_token_client::{RemoteToken, WindowContainerTokenWrongClass};
        match RemoteToken::from_binder::<crate::window_manager::task::Task>(token) {
            Ok(task) => Ok(task.map(|task| task as Arc<dyn crate::native_activity_task_manager::WindowOrganizerTask>)),
            Err(WindowContainerTokenWrongClass::RemoteToken) =>
                Err(native_throwable_sdk::class_cast_message(None)),
            Err(WindowContainerTokenWrongClass::Container) => Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "WOC transaction on this live non-Task WindowContainer class is not paired"))),
        }
    }
    fn window_organizer_display_area(&self, token: &binder::SpIBinder)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::WindowOrganizerDisplayArea>>, CallbackFailure> {
        use native_framework::native_window_container_token_client::{RemoteToken, WindowContainerTokenWrongClass};
        match RemoteToken::from_binder::<crate::window_manager::display_area::DisplayAreaNode>(token) {
            Ok(area) => Ok(area.map(|area| area as Arc<dyn crate::native_activity_task_manager::WindowOrganizerDisplayArea>)),
            Err(WindowContainerTokenWrongClass::RemoteToken) =>
                Err(native_throwable_sdk::class_cast_message(None)),
            Err(WindowContainerTokenWrongClass::Container) => Ok(None),
        }
    }

    fn request_task_organizer_traversal(&self) -> Result<(), CallbackFailure> {
        self.request_traversal_locked()
    }
    fn organizer_animation_handler(&self) -> Handler {
        self.animation_handler_for_input_monitor()
    }
    fn top_focusable_task_on_display(&self, display_id: i32) -> Result<Option<i32>, CallbackFailure> {
        let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        let Some(display) = root.display_content_for_window(display_id)? else { return Ok(None); };
        for task in display.leaf_tasks_top_down().map_err(crate::window_manager::display_area::ordering_failure)? {
            if task.is_top_activity_focusable()? {
                return Ok(Some(task.task_id_for_launch()));
            }
        }
        Ok(None)
    }
    fn organizer_existing_recents(&self,
        component: &native_framework::native_intent::ComponentName, activity_type: i32)
        -> Result<Option<crate::native_activity_task_manager::ExistingRecentsLaunch>, CallbackFailure> {
        let display = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .default_display_content()
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let service = self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if service.is_keyguard_locked_for_launch(display.display_id_for_root()) { return Ok(None); }
        display.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?
            .existing_recents_for_launch(&service, component, activity_type)
    }
    fn snapshot_for_sleeping_keyguard(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.snapshot_controller_for_activity()?.task.snapshot_for_sleeping(self, display_id)
    }

    fn perform_surface_placement_for_keyguard(&self) -> Result<(), CallbackFailure> {
        self.perform_surface_placement_locked()
    }
    fn keyguard_trusted_for_visibility(&self) -> Result<bool, CallbackFailure> {
        Ok(self.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_trusted())
    }
    fn keyguard_secure_for_visibility(&self, user: i32) -> Result<bool, CallbackFailure> {
        self.is_keyguard_secure_for_controller(user)
    }
    fn power_interactive_for_keyguard(&self) -> Result<bool, CallbackFailure> {
        self.power_manager_for_display_content().map_err(CallbackFailure::new)?.is_interactive()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
    fn on_keyguard_occluded_changed(&self, occluded: bool) -> Result<(), CallbackFailure> {
        self.policy_for_display_content().map_err(CallbackFailure::new)?.on_keyguard_occluded_changed(occluded);
        Ok(())
    }
    fn apply_keyguard_occlusion_change(&self) -> Result<(), CallbackFailure> {
        self.policy_for_display_content().map_err(CallbackFailure::new)?.apply_keyguard_occlusion_change().map(|_| ())
    }
    fn execute_app_transition_for_keyguard(&self) -> Result<(), CallbackFailure> {
        self.execute_app_transition_for_keyguard_controller()
    }
    fn dismiss_keyguard_for_activity(&self) -> Result<(), CallbackFailure> {
        self.dismiss_keyguard_for_controller()
    }

    fn enable_screen_after_boot(&self) -> Result<(), CallbackFailure> {
        WindowManagerService::enable_screen_after_boot(self)
    }

    fn set_event_dispatching(&self, enabled: bool) -> Result<(), CallbackFailure> {
        WindowManagerService::set_event_dispatching(self, enabled)
    }

    fn is_layout_deferred(&self) -> Result<bool, String> {
        let placer = self.window_placer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("WMS mWindowPlacerLocked is not assigned")?;
        Ok(placer.is_layout_deferred())
    }

    fn is_layout_deferred_for_launch(&self) -> Result<bool, CallbackFailure> {
        let placer = self.window_placer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "WMS mWindowPlacerLocked is not assigned")))?;
        Ok(placer.is_layout_deferred())
    }

    fn defer_layout_for_launch(&self) -> Result<(), CallbackFailure> {
        let placer = self.window_placer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "WMS mWindowPlacerLocked is not assigned")))?;
        placer.defer_layout();
        Ok(())
    }

    fn continue_layout_for_launch(&self, has_changes: bool) -> Result<(), CallbackFailure> {
        let placer = self.window_placer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "WMS mWindowPlacerLocked is not assigned")))?;
        placer.continue_layout(has_changes)
    }

    fn defer_layout(&self) -> Result<(), String> {
        let placer = self.window_placer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("WMS mWindowPlacerLocked is not assigned")?;
        placer.defer_layout();
        Ok(())
    }

    fn continue_layout(&self, has_changes: bool) -> Result<(), String> {
        let placer = self.window_placer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or("WMS mWindowPlacerLocked is not assigned")?;
        placer.continue_layout(has_changes).map_err(|error| error.to_string())
    }

    fn compute_new_configuration(&self, display_id: i32)
        -> Result<Option<Configuration>, CallbackFailure> {
        let global_lock = self.global_lock_for_animator()?;
        global_lock.with_lock(|| -> Result<Option<Configuration>, PlacementError> {
            if !self.display_ready.load(Ordering::Relaxed) { return Ok(None); }
            let root = self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or("WMS mRoot is not assigned")?;
            if display_id != 0 {
                return Err("WMS secondary-display computeNewConfiguration is unfinished".into());
            }
            let content = root.default_display_content()?;
            if content.display_id_for_root() != display_id {
                return Err("Root default DisplayContent ID differs from requested display".into());
            }
            let mut config = Configuration::default();
            content.compute_screen_configuration_for_initial_ready(&mut config)?;
            Ok(Some(config))
        }).map_err(PlacementError::into_callback_failure)
    }

    fn root_window_container(&self) -> Arc<dyn ActivityTaskRootWindowManager> {
        self.root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("WMS mRoot assigned before ATMS.setWindowManager")
    }

    fn transition_snapshot_controller(&self)
        -> Arc<dyn ActivityTaskTransitionSnapshotController> {
        self.snapshot_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("WMS mSnapshotController assigned before ATMS binding")
    }

    fn transition_tracer(&self) -> Arc<dyn ActivityTaskTransitionTracer> {
        self.transition_tracer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("WMS mTransitionTracer assigned before ATMS binding")
    }

    fn display_enabled(&self) -> bool {
        self.display_enabled.load(Ordering::Relaxed)
    }

    fn app_transition_notifier(&self) -> Arc<dyn ActivityTaskAppTransitionListener> {
        self.app_transition_notifier.clone()
    }

    fn sync_engine(&self) -> Arc<dyn ActivityTaskSyncEngine> {
        self.sync_engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().expect("WMS mSyncEngine assigned before ATMS binding")
    }
}

impl WindowManagerService {
    pub(in crate::window_manager) fn task_positioning_for_input(&self)->Result<Arc<TaskPositioningController>,CallbackFailure>{
        self.task_positioning_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn post_restore_pointer_icon(
        self: &Arc<Self>, display: Arc<DisplayContent>, x: i32, y: i32,
    ) -> Result<(), CallbackFailure> {
        let what = super::wms_handler::RESTORE_POINTER_ICON;
        self.handler.remove_messages(what);
        let source = Arc::new((self.clone(), display.clone()));
        let dispatcher = Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self), source));
        match self.handler.typed(dispatcher).send(WmsMessage::RestorePointerIcon { display, x, y },
            MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn handle_restore_pointer_icon(
        &self, display: &DisplayContent, x: i32, y: i32,
    ) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| self.restore_pointer_icon_locked(display, x as f32, y as f32))
    }

    pub(in crate::window_manager) fn restore_pointer_icon_locked(
        &self, display: &DisplayContent, x: f32, y: f32,
    ) -> Result<(), CallbackFailure> {
        if self.mouse_position_tracker.update_position(display.display_id_for_root(), x, y) {
            display.restore_pointer_icon(x, y)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn post_pointer_down_outside_focus(self:&Arc<Self>,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        let roots=Arc::new((token.cloned(),self.clone()));
        let dispatcher=Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self),roots.clone()));
        let object_token=token.map(native_framework::native_message::binder_object_token);
        match self.handler.typed(dispatcher).send(WmsMessage::PointerDownOutsideFocus{owner:self.clone(),token:token.cloned()},
            MessageOptions{what:62,object_token,..MessageOptions::default()}){
            Ok(())|Err(HandlerError::QueueClosed)=>Ok(()),
            Err(HandlerError::CallbackFailed(error))=>Err(error),
            Err(error)=>Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::window_manager) fn post_tap_outside_task(self:&Arc<Self>,controller:Arc<TaskPositioningController>,display:Arc<DisplayContent>,x:i32,y:i32)
        ->Result<(),CallbackFailure>{
        let roots=Arc::new((controller.clone(),display.clone(),self.clone()));
        let dispatcher=Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self),roots.clone()));
        match self.handler.typed(dispatcher).send(WmsMessage::TapOutsideTask{controller,display,x,y},MessageOptions{
            callback_token:Some(native_framework::native_handler_runtime::CallbackToken::new()),..MessageOptions::default()}){
            Ok(())|Err(HandlerError::QueueClosed)=>Ok(()),
            Err(HandlerError::CallbackFailed(error))=>Err(error),
            Err(error)=>Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::window_manager) fn handle_pointer_down_outside_focus(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        self.global_lock_for_animator()?.with_lock(||{
            let Some(target)=self.input_focus_target(token)? else{return Ok(());};
            self.pointer_down_outside_focus_locked(&target)
        })
    }

    pub(in crate::window_manager) fn request_window_focus(&self, token: &SpIBinder) -> Result<(), CallbackFailure> {
        self.global_lock_for_animator()?.with_lock(|| {
            if let Some(target) = self.window_for_client_token_locked(token) {
                return self.pointer_down_outside_focus_locked(&target);
            }
            if self.embedded_window_controller_for_activity()?.has_window_token(Some(token)) {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "Embedded InputTarget focus receiver is not paired"));
            }
            Ok(())
        })
    }

    fn pointer_down_outside_focus_locked(&self, target: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        if !target.can_receive_keys(true)?{return Ok(());}
        if let Some(recents) = self.recents_animation_controller_for_keep_clear() {
            if recents.target_app_main_window()?.is_some_and(|window| Arc::ptr_eq(&window.window, &target.window)) {
                return Ok(());
            }
        }
        let atm=self.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if let Some(activity)=target.activity_record()?{
            if let Some(task)=activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?{
                if atm.get_transition_controller().is_transient_hide(task.as_ref())?{return Ok(());}
            }
        }
        if native_framework::native_protolog_owner::wm_debug_focus_light_enabled(){
            native_framework::native_protolog_owner::info_wm_debug_focus_light_strings(&[Some(&target.diagnostic_string())])?;
        }
        let focused=self.focused_input_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(focused)=focused{
            if !Arc::ptr_eq(&focused.window,&target.window){focused.handle_tap_outside_focus_outside_self();}
        }
        atm.set_user_leaving_for_pointer(true);
        // Original WindowState.handleTapOutsideFocusInsideSelf order.
        let display=target.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.move_display_to_top_for_pointer(display.display_id_for_root())?;
        let record=target.activity_record()?;
        let task=record.as_ref().map(|record|record.task_for_info()).transpose()
            .map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
        if let Some(task)=task{
            let ignore_home=if task.activity_type()==2{
                let home_area=task.display_area_for_launch()?;
                let focused=self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                    .top_focused_display_content_for_ime()?.and_then(|display|display.focused_window_for_input());
                match (home_area,focused){(Some(area),Some(window))=>window.is_descendant_of_task_display_area(&area)?,_=>false}
            }else{false};
            if !ignore_home{
                atm.set_focused_task_for_pointer(task.task_id_for_launch(),record.map(|record|
                    record as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>))?;
            }
        }
        // Not a finally: a failed focus change leaves the original prefix.
        atm.set_user_leaving_for_pointer(false);
        Ok(())
    }
    fn move_display_to_top_for_pointer(&self,id:i32)->Result<(),CallbackFailure>{
        self.global_lock_for_animator()?.with_lock(||{
            let root=self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let Some(display)=root.display_content_for_window(id)? else{return Ok(());};
            if root.is_display_on_top_for_ordering(&display)?{return Ok(());}
            if display.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?.flags&0x1000!=0{return Ok(());}
            root.position_display_for_launch(&display,i32::MAX)
        })
    }
}
