// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayManagerService construction, startup adapter messages and phase-100 wait.
//! onStart publishes the same authority through Binder/LocalService. Registration only queues
//! the original asynchronous work; readiness is tested against Mapper and the actual adapter,
//! never inferred from construction or enqueuing. SystemServer construction is now connected.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;
use native_framework::native_system_properties::WriteError;

use crate::display_service::{SyncRoot, config_resources as r, display_device_config::{Result, resource, failure},
    display_device_repository::DisplayDeviceRepository, persistent_data_store::PersistentDataStore,
    logical_display::LogicalDisplay, logical_display_mapper::{LogicalDisplayMapper, Listener},
    mode::DisplayModeDirector};
use crate::display_service::{display_adapter::RegisteredAdapter, local_display_adapter::LocalDisplayAdapter,
    virtual_display_adapter::VirtualDisplayAdapter};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_display_info::DisplayInfo;
use crate::device_state_service::DeviceStateManagerService;
use native_framework::native_device_state_framework::DeviceStateCallback;
use native_framework::native_activity_manager_framework_client::UidImportanceListener;
use crate::native_input_configuration::{DisplayViewport, InputManagerInternal};
use native_framework::native_display_manager_internal::DisplayProperties;
use native_framework::native_surface_control_client::BorrowedTransaction;
use crate::window_manager::window_manager_local_service::WindowManagerInternal;
use native_framework::native_brightness_conversion::BrightnessSynchronizer;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextActivityManager,
    NativeContextDeviceStateManager};
use native_device_config_read::DeviceConfigInterface;
use native_framework::native_display_curve::Curve;
use crate::native_display_thread::DisplayThread;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor, TypedHandler, TypedEventDispatcher,
    CallbackFailure, HandlerError, MessageOptions};
use native_framework::native_display_manager_interface::NativeDisplayManagerCallback;
use native_framework::native_binder_death::BinderDeathRecipient;
use native_framework::{ControlPoints, NativeSpline as Spline};
use crate::native_ui_thread::UiThread;
use once_cell::sync::OnceCell;
use std::{collections::{BTreeMap, BTreeSet}, sync::{Arc, Weak, Mutex, MutexGuard,
    atomic::{AtomicU64, Ordering}}};
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
const TAG: &str = "DisplayManagerService";
mod system_ready;

/// Exhaustive failures of the reached display-query path. Keep producer errors intact until
/// the actual Binder or LocalService boundary: a cache failure is not a missing display, and
/// rethrowFromSystemServer is not equivalent to an arbitrary IllegalStateException reply.
#[derive(Debug)]
pub enum DisplayQueryError {
    FrameRateOverridesNull(binder::Status),
    Status(binder::Status),
    Cache(WriteError),
    Access(native_framework::native_display_client::AccessError),
}
impl std::fmt::Display for DisplayQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FrameRateOverridesNull(error) => std::fmt::Display::fmt(error, f),
            Self::Status(error) => std::fmt::Display::fmt(error, f),
            Self::Cache(error) => std::fmt::Display::fmt(error, f),
            Self::Access(error) => std::fmt::Display::fmt(error, f),
        }
    }
}
impl std::error::Error for DisplayQueryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::FrameRateOverridesNull(error) => Some(error),
            Self::Status(error) => Some(error), Self::Cache(error) => Some(error),
            Self::Access(error) => Some(error),
        }
    }
}
impl From<binder::Status> for DisplayQueryError {
    fn from(error: binder::Status) -> Self { Self::Status(error) }
}
impl From<WriteError> for DisplayQueryError {
    fn from(error: WriteError) -> Self { Self::Cache(error) }
}
impl From<native_framework::native_display_client::AccessError> for DisplayQueryError {
    fn from(error: native_framework::native_display_client::AccessError) -> Self { Self::Access(error) }
}
pub type DisplayQueryResult<T> = std::result::Result<T, DisplayQueryError>;

fn null_frame_rate_overrides() -> DisplayQueryError {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    use native_throwable_text_abi::Description;
    use std::ffi::c_void;
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
        root_view: None, get_cause: None, unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout {
        describe: None, ..READOUT
    };
    // Original enhanced-for first reads array.length (common_throws.cc ARRAY_LENGTH).
    // Construct at that read under mSyncRoot, not after Binder restores caller identity.
    let message = "Attempt to get length of null array";
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8("java.lang.NullPointerException", Some(message));
    let readout = if description.code() == 0 { &READOUT } else { &INCOMPLETE };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    DisplayQueryError::FrameRateOverridesNull(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some(message)).with_local_exception(original))
}

// Original callbacks/registrations are DMS-owned; the temporary delivery list and the
// cached-UID pending list have independent monitors, as in the Java service.
struct CallbackRecord { pid: i32, uid: i32, callback: binder::Strong<dyn NativeDisplayManagerCallback>,
    mask: AtomicU64, _death: BinderDeathRecipient }
#[derive(Default)]
struct State {
    ready: system_ready::ReadyState,
    window_manager_internal: Option<Arc<WindowManagerInternal>>,
    input_manager_internal: Option<InputManagerInternal>,
    activity_manager_internal: Option<ActivityManagerInternal>,
    activity_manager: Option<NativeContextActivityManager>,
    device_state_manager: Option<Arc<DeviceStateManagerService>>,
    device_state_client: Option<NativeContextDeviceStateManager>,
    device_state_callback: Option<Arc<dyn DeviceStateCallback>>,
    pending_traversal: bool,
    viewports: Vec<DisplayViewport>,
    temp_viewports: Vec<DisplayViewport>,
    minimal_post_processing_allowed: bool,
    controllers: BTreeMap<i32, Arc<crate::display_service::display_power_controller2::DisplayPowerController2>>,
    power_callbacks: Option<native_framework::native_display_manager_internal::DisplayPowerCallbacksHandle>,
    sensor_manager: Option<native_framework::native_display_manager_internal::SensorManagerReference>,
    power_handler: Option<Handler>,
    brightness_tracker: Option<Arc<crate::display_service::brightness_tracker::BrightnessTracker>>,
    boot_completed: bool,
    stable_size: (i32, i32),
    display_states: BTreeMap<i32, i32>,
    brightnesses: BTreeMap<i32, (f32, f32)>,
    callbacks: BTreeMap<i32, Arc<CallbackRecord>>,
    temporary_callbacks: Vec<Arc<CallbackRecord>>,
    group_listeners: Vec<Arc<native_framework::native_display_manager_internal::DisplayGroupListenerHandle>>,
    adapters: Vec<Arc<dyn RegisteredAdapter>>,
    virtual_adapter: Option<Arc<VirtualDisplayAdapter>>,
    display_access_uids: BTreeMap<i32, Arc<Mutex<Vec<i32>>>>,
}
enum Message { RegisterDefaults(Arc<NativeSystemActivityThread>),
    Display(i32, i32), Group(i32, i32), FrameRate(i32), LoadBrightnessConfigurations,
    RequestTraversal, ReceivedDeviceState(i32), UpdateViewport, RegisterAdditional }
struct Dispatch(Weak<DisplayManagerService>);
impl TypedEventDispatcher<Message> for Dispatch {
    fn dispatch(&self, message: Message) { if let Err(error) = self.try_dispatch(message) { panic!("{error}"); } }
    fn try_dispatch(&self, message: Message) -> std::result::Result<(), CallbackFailure> {
        self.0.upgrade().ok_or_else(|| failure("DMS lifetime contract", "Handler outlived service"))
            .and_then(|owner| owner.handle_message(message)).map_err(|error| {
                match error.downcast::<CallbackFailure>() {
                    Ok(original) => *original,
                    Err(error) => CallbackFailure::from_boxed(error),
                }
            })
    }
}
impl native_framework::native_handler_runtime_owner::RustMessageDispatcher for Dispatch {
    fn class_name(&self) -> &'static str {
        "com.android.server.display.DisplayManagerService$DisplayManagerHandler"
    }
    unsafe fn handle_message(&self, message: *const std::ffi::c_void)
        -> std::result::Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        let what = native_framework::native_message::native_message_scalars(message).what;
        if what != 2 { return Ok(()); }
        self.0.upgrade().expect("same queued DMS Handler source")
            .register_additional_display_adapters().map_err(|original|
                native_framework::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                    crate::display_service::mode::callback_error(original).into_owned_handle()))
    }
}

pub struct DisplayManagerService {
    self_reference: Weak<Self>,
    blanker_monitor: native_monitor_client::Monitor,
    sync_root: Arc<SyncRoot>,
    context: NativeApplicationContext,
    persistent_data_store: Arc<PersistentDataStore>,
    hbm_metadata: crate::display_service::high_brightness_mode_metadata::HighBrightnessModeMetadataMapper,
    device_config: Arc<native_device_config_system_server::SystemServerDeviceConfig>,
    settings: native_framework::native_content_settings_client::NativeDisplaySettingsClient,
    // Constructor-only cell solves the original outer/inner Listener backreference without
    // a strong Arc cycle. No instance escapes and no event is posted before successful set.
    construction: OnceCell<Construction>,
    state: Mutex<State>,
    // Original mPendingCallbackSelfLocked is independent of mSyncRoot. A callback can enter
    // Binder while this monitor is held, so the data Mutex is never held across that call.
    pending_callback_monitor: native_monitor_client::Monitor,
    pending_callbacks: Mutex<BTreeMap<i32, PendingCallback>>,
    uid_importance_listener: Arc<dyn UidImportanceListener>,
    idle_receiver: native_framework::native_context_sdk::NativeBroadcastReceiverObject,
}
struct PendingCallback {
    record: Arc<CallbackRecord>,
    events: Vec<(i32, i32)>,
}
struct DisplayUidImportanceListener(Weak<DisplayManagerService>);
impl UidImportanceListener for DisplayUidImportanceListener {
    fn on_uid_importance(&self, uid: i32, importance: i32) -> binder::Result<()> {
        let owner = self.0.upgrade().ok_or(binder::StatusCode::DEAD_OBJECT)?;
        owner.on_uid_importance(uid, importance).map_err(|error| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(&error.to_string())))
    }
}
struct DisplayDeviceStateListener {
    owner: Weak<DisplayManagerService>,
    base_state: Mutex<i32>,
}
impl DeviceStateCallback for DisplayDeviceStateListener {
    fn on_base_state_changed(&self, state: i32) -> Result<()> {
        *lock(&self.base_state) = state;
        Ok(())
    }
    fn on_state_changed(&self, state: i32) -> Result<()> {
        let owner = self.owner.upgrade().ok_or_else(|| failure(
            "DMS lifetime contract", "DeviceState callback outlived service"))?;
        owner.on_device_state_changed(state, state != *lock(&self.base_state))
    }
}
struct Construction {
    handler: TypedHandler<Message>,
    _ui_handler: Handler,
    // Repository must remain alive while Mapper is callable; Mapper weakly refers back to it.
    repository: Arc<DisplayDeviceRepository>,
    mapper: Arc<LogicalDisplayMapper>,
    director: DisplayModeDirector,
    _brightness_synchronizer: BrightnessSynchronizer,
    default_color_mode: i32,
    _minimum_brightness_curve: Curve,
    _minimum_brightness_spline: Spline,
    _current_user: i32,
    _wide_color_space: native_framework::native_color_space_client::NamedColorSpace,
    _overlay_properties: Option<Arc<native_framework::OverlayProperties>>,
}
impl DisplayManagerService {
    pub(in crate::display_service) fn on_early_interactivity_change(&self, interactive: bool) -> Result<()> {
        self.fields().mapper.on_early_interactivity_change(interactive)
    }

    pub(in crate::display_service) fn get_brightness(&self, id: i32) -> binder::Result<f32> {
        self.context.enforce_calling_or_self_permission("android.permission.CONTROL_DISPLAY_BRIGHTNESS",
            Some("Permission required to set the display's brightness"))?;
        let _identity = BinderCallingIdentity::clear();
        let _root = self.sync_root.enter();
        let controller = lock(&self.state).controllers.get(&id).cloned();
        Ok(controller.map_or(f32::NAN, |controller| controller.screen_brightness_setting()))
    }
    pub(in crate::display_service) fn set_brightness(&self, id: i32, value: f32) -> binder::Result<()> {
        self.context.enforce_calling_or_self_permission("android.permission.CONTROL_DISPLAY_BRIGHTNESS",
            Some("Permission required to set the display's brightness"))?;
        if !(0.0..=1.0).contains(&value) {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Attempted to set invalid brightness{}", native_float_client::to_string(value)));
            return Ok(());
        }
        let _identity = BinderCallingIdentity::clear();
        let _root = self.sync_root.enter();
        let controller = lock(&self.state).controllers.get(&id).cloned();
        if let Some(controller) = controller {
            controller.set_brightness(value).map_err(|error| native_framework::native_binder_failure_sdk::callback_failure_to_status(
                crate::display_service::mode::callback_error(error)))?;
        }
        self.persistent_data_store.save_if_needed().map_err(|error|
            native_framework::native_binder_failure_sdk::callback_failure_to_status(crate::display_service::mode::callback_error(error)))
    }
    pub(in crate::display_service) fn refresh_rate_for_display_and_sensor(&self, id: i32, name: Option<&str>, kind: Option<&str>)
        -> Result<Option<native_framework::native_display_info::RefreshRateRange>> {
        let sensors = {
            let _root = self.sync_root.enter();
            lock(&self.state).sensor_manager.clone()
        };
        let Some(sensors) = sensors else { return Ok(None); };
        let named = name.map_or(false, |value| !value.is_empty());
        let typed = kind.map_or(false, |value| !value.is_empty());
        let found = (named || typed) && sensors.all_sensors().iter().any(|sensor|
            (!named || sensor.matches_name(name.expect("specified sensor name")))
                && (!typed || sensor.matches_type(kind.expect("specified sensor type"))));
        if !found { return Ok(None); }
        let _root = self.sync_root.enter();
        let Some(display) = self.fields().mapper.display(id, false) else { return Ok(None); };
        let Some(device) = display.primary_device() else { return Ok(None); };
        Ok(device.display_device_config()?.proximity_refresh_rate(name, kind))
    }
    pub(in crate::display_service) fn refresh_rate_limitations(&self, id: i32)
        -> Result<Option<Arc<Vec<native_framework::native_display_manager_internal::RefreshRateLimitation>>>> {
        let config = {
            let _root = self.sync_root.enter();
            let Some(display) = self.fields().mapper.display(id, false) else { return Ok(None); };
            let Some(device) = display.primary_device() else { return Ok(None); };
            device.display_device_config()?
        };
        Ok(Some(config.refresh_rate_limitations()))
    }
    /// Original BinderService.getBrightnessInfo: permission before clearing identity, then
    /// the same SyncRoot, enabled logical display and cached controller value.
    pub(in crate::display_service) fn get_brightness_info(&self, id: i32) -> binder::Result<Option<
        native_framework::native_display_manager_interface::BrightnessInfo>> {
        self.context.enforce_calling_or_self_permission(
            "android.permission.CONTROL_DISPLAY_BRIGHTNESS",
            Some("Permission required to read the display's brightness info."))?;
        let _identity = BinderCallingIdentity::clear();
        let _root = self.sync_root.enter();
        let Some(display) = self.fields().mapper.display(id, false) else { return Ok(None); };
        if !display.is_enabled() { return Ok(None); }
        let controller = lock(&self.state).controllers.get(&id).cloned();
        Ok(controller.map(|controller| controller.brightness_info()))
    }
    /// Original phase-1000 order. Controller messages are sent under SyncRoot; the
    /// Director and Mapper callbacks run only after that monitor has been released.
    pub(in crate::display_service) fn on_boot_completed(&self) -> Result<()> {
        {
            let _root = self.sync_root.enter();
            lock(&self.state).boot_completed = true;
            let mut index = 0;
            while index < lock(&self.state).controllers.len() {
                let controller = lock(&self.state).controllers.values().nth(index)
                    .expect("DMS controller index").clone();
                controller.on_boot_completed()?;
                index += 1;
            }
        }
        self.fields().director.on_boot_completed()?;
        self.fields().mapper.on_boot_completed()
    }
    /// Original LocalService.getRefreshRateSwitchingType forwards to the same
    /// DisplayModeDirector; it does not acquire mSyncRoot or clear Binder identity.
    pub fn refresh_rate_switching_type(&self) -> i32 {
        self.fields().director.mode_switching_type()
    }
    /// Original second-stage handoff, under the one DMS SyncRoot. Each field is assigned at
    /// its Java source position; a later exception does not roll earlier assignments back.
    pub fn window_manager_and_input_ready(&self) -> Result<()> {
        let _root = self.sync_root.enter();
        lock(&self.state).window_manager_internal = WindowManagerInternal::get();
        lock(&self.state).input_manager_internal = crate::native_input_configuration::get_input_manager_internal();
        lock(&self.state).activity_manager_internal = ActivityManagerInternal::get();
        let activity_manager = self.context.activity_manager()?;
        lock(&self.state).activity_manager = Some(activity_manager.clone());
        activity_manager.add_on_uid_importance_listener(self.uid_importance_listener.clone(), 400)?;
        lock(&self.state).device_state_manager = DeviceStateManagerService::get_local_service();
        let device_state_client = self.context.device_state_manager()?;
        lock(&self.state).device_state_client = Some(device_state_client.clone());
        let callback: Arc<dyn DeviceStateCallback> = Arc::new(DisplayDeviceStateListener {
            owner: self.self_reference.clone(), base_state: Mutex::new(-1),
        });
        device_state_client.register_callback(callback.clone(),
            HandlerExecutor::new(self.fields().handler.handler()))
            .map_err(|error| failure("DeviceStateManager callback", error))?;
        lock(&self.state).device_state_callback = Some(callback);
        self.schedule_traversal_locked(false)
    }
    fn schedule_traversal_locked(&self, in_traversal: bool) -> Result<()> {
        let mut state = lock(&self.state);
        if !state.pending_traversal && state.window_manager_internal.is_some() {
            state.pending_traversal = true;
            drop(state);
            if !in_traversal { self.send(Message::RequestTraversal, 4)?; }
        }
        Ok(())
    }
    // Use the same original Log verbosity switch as the placement callers.
    fn placement_diagnostics_enabled() -> bool {
        native_framework::native_log_output::is_loggable("NativeWindowDiag", 2)
    }

    // The existing DMS Result is Box<dyn Error>; inspect only its actual type and
    // borrowed CF metadata, before LocalService::outcome transfers the same error.
    // No Display, message, source-chain traversal, conversion or replacement here.
    fn placement_call<T>(&self, diagnostics: bool, operation: &'static str, display: Option<i32>,
        call: impl FnOnce() -> Result<T>) -> Result<T> {
        if diagnostics {
            native_framework::native_log_output::info_record(3, "NativeWindowDiag",
                &format!("DIAG placement owner=DisplayManagerService operation={operation} phase=enter dms=0x{:x} display={display:?} local_identity=true status=enter",
                    self as *const Self as usize));
        }
        let result = call();
        if diagnostics || result.is_err() {
            let fields = match result.as_ref().err() {
                None => "status=ok".to_owned(),
                Some(error) => {
                    let source_present = error.source().is_some();
                    match error.downcast_ref::<CallbackFailure>() {
                        None => format!("status=error native_type=UNKNOWN cf_available=false source_present={source_present} throwable=UNKNOWN original_failure_preserved=true payload=REDACTED"),
                        Some(failure) => {
                            let readout = native_framework::native_throwable_sdk::borrowed_readout(failure);
                            let root = readout.as_ref().and_then(|readout| unsafe { readout.root() });
                            let class = root.as_ref().and_then(|root| unsafe { root.description.as_ref() })
                                .and_then(|description| description.resolved_class_name()).unwrap_or("UNKNOWN");
                            format!("status=error native_type=CallbackFailure cf_available=true source_present={source_present} readout_available={} throwable={class} runtime_exception_flag={:?} java_error_flag={:?} thread_death_flag={:?} membership={:?} original_failure_preserved=true payload=REDACTED",
                                readout.is_some(),
                                readout.as_ref().map(|readout| readout.operations.runtime_exception),
                                readout.as_ref().map(|readout| readout.operations.java_error),
                                readout.as_ref().map(|readout| readout.operations.thread_death),
                                native_framework::native_throwable_sdk::catch_membership(failure))
                        },
                    }
                },
            };
            native_framework::native_log_output::info_record(3, "NativeWindowDiag",
                &format!("DIAG placement owner=DisplayManagerService operation={operation} phase=return dms=0x{:x} display={display:?} local_identity=true {fields}",
                    self as *const Self as usize));
        }
        result
    }

    /// Original LocalService.performTraversalInternal. The same borrowed WMS transaction is
    /// configured under mSyncRoot; the viewport notification remains on DMS's Handler.
    pub fn perform_traversal(&self, transaction: &mut BorrowedTransaction<'_>) -> Result<()> {
        let _root = self.sync_root.enter();
        let diagnostics = Self::placement_diagnostics_enabled();
        self.placement_call(diagnostics, "performTraversal", None, || {
        {
            let mut state = lock(&self.state);
            if !state.pending_traversal { return Ok(()); }
            state.pending_traversal = false;
            state.viewports.clear();
        }
        self.placement_call(diagnostics, "LogicalDisplayMapper.forEach", None, ||
            self.fields().mapper.for_each(true, |display| {
            let Some(device) = display.primary_device() else { return Ok(()); };
            let reference = self.placement_call(diagnostics, "DisplayDevice.displayDeviceInfo", Some(display.id()), ||
                device.display_device_info())?;
            let info = lock(&reference).clone();
            let Some(mapped) = self.fields().mapper.display_for_device(&device, true) else {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Missing logical display to use for physical display device: {info}"));
                return Ok(());
            };
            self.placement_call(diagnostics, "LogicalDisplay.configureDisplay", Some(mapped.id()), ||
                mapped.configure_display(transaction, &device, info.state == 1))?;
            let viewport_type = match info.touch {
                1 => Some(1), 2 => Some(2),
                3 if info.unique_id.as_ref().map_or(false, |value| !value.is_empty()) => Some(3),
                _ => None,
            };
            if let Some(viewport_type) = viewport_type {
                let mut viewport = DisplayViewport { display_id: mapped.id(), orientation: 0,
                    logical_frame: [0; 4], physical_frame: [0; 4], device_width: 0,
                    device_height: 0, is_active: matches!(info.state, 2 | 5),
                    unique_id: info.unique_id.unwrap_or_default(), physical_port: None,
                    viewport_type };
                self.placement_call(diagnostics, "DisplayDevice.populateViewport", Some(mapped.id()), ||
                    device.populate_viewport(&mut viewport))?;
                let mut state = lock(&self.state);
                if let Some(existing) = state.viewports.iter_mut().find(|value|
                    value.viewport_type == viewport_type && value.unique_id == viewport.unique_id) {
                    *existing = viewport;
                } else { state.viewports.push(viewport); }
            }
            self.placement_call(diagnostics, "DisplayDevice.performTraversal", Some(mapped.id()), ||
                device.perform_traversal(transaction))
        }))?;
        if lock(&self.state).input_manager_internal.is_some() {
            self.placement_call(diagnostics, "Handler.sendUpdateViewport", None, ||
                self.send(Message::UpdateViewport, 5))?;
        }
        Ok(())
        })
    }
    /// Applies WMS's traversal-time content, mode, and minimal-post-processing requests
    /// to the existing logical display under DMS mSyncRoot.
    pub fn set_display_properties(&self, request: &DisplayProperties) -> Result<()> {
        let _root = self.sync_root.enter();
        let diagnostics = Self::placement_diagnostics_enabled();
        self.placement_call(diagnostics, "setDisplayProperties", Some(request.display_id), || {
        let Some(display) = self.fields().mapper.display(request.display_id, true) else {
            return Ok(());
        };
        let mut schedule = false;
        if display.has_content() != request.has_content {
            display.set_has_content(request.has_content);
            schedule = true;
        }
        let mut requested_mode_id = request.requested_mode_id;
        if requested_mode_id == 0 && request.requested_refresh_rate != 0.0 {
            let info = self.placement_call(diagnostics, "LogicalDisplay.displayInfo", Some(request.display_id), ||
                display.display_info().map_err(Into::into))?;
            let default = info.supported_modes.iter().find(|mode| mode.id() == info.default_mode_id);
            if let Some(mode) = default {
                requested_mode_id = info.supported_modes.iter().find(|candidate|
                    candidate.width() == mode.width() && candidate.height() == mode.height()
                        && candidate.refresh_rate() == request.requested_refresh_rate)
                    .map_or(0, |candidate| candidate.id());
            }
            if requested_mode_id == 0 {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Couldn't find a mode for the requestedRefreshRate: {} on Display: {}",
                        request.requested_refresh_rate, request.display_id));
            }
        }
        self.placement_call(diagnostics, "DisplayModeDirector.setAppRequest", Some(request.display_id), ||
            self.fields().director.set_app_request(request.display_id, requested_mode_id,
                request.requested_min_refresh_rate, request.requested_max_refresh_rate))?;
        let minimal = lock(&self.state).minimal_post_processing_allowed
            && request.prefer_minimal_post_processing;
        let mut disable_for_latency = false;
        if display.requested_minimal_post_processing() != minimal {
            display.set_requested_minimal_post_processing(minimal);
            schedule = true;
            if minimal { disable_for_latency = self.hdr_conversion_introduces_latency(); }
        }
        if schedule {
            self.placement_call(diagnostics, "scheduleTraversalLocked", Some(request.display_id), ||
                self.schedule_traversal_locked(request.in_traversal))?;
        }
        let Some(mode) = lock(&self.state).ready.hdr else { return Ok(()); };
        let overridden = lock(&self.state).ready.hdr_override.is_some();
        if !overridden && (request.disable_hdr_conversion || disable_for_latency) {
            lock(&self.state).ready.hdr_override = Some(system_ready::HdrMode { mode: 1, preferred: -1 });
            self.set_hdr_mode(mode)?;
            self.changed(&display)?;
        } else if overridden && !request.disable_hdr_conversion && !disable_for_latency {
            lock(&self.state).ready.hdr_override = None;
            self.set_hdr_mode(mode)?;
            self.changed(&display)?;
        }
        Ok(())
        })
    }
    /// Resolves the original DisplayDevice mirror target for WMS traversal, returning
    /// INVALID_DISPLAY for an absent or own-content display.
    pub fn display_id_to_mirror(&self, id: i32) -> Result<i32> {
        let _root = self.sync_root.enter();
        let diagnostics = Self::placement_diagnostics_enabled();
        self.placement_call(diagnostics, "getDisplayIdToMirror", Some(id), || {
        let Some(display) = self.fields().mapper.display(id, true) else { return Ok(-1); };
        let Some(device) = display.primary_device() else {
            return Err(failure("NullPointerException", "LogicalDisplay primary DisplayDevice"));
        };
        let info = self.placement_call(diagnostics, "DisplayDevice.displayDeviceInfo", Some(id), ||
            device.display_device_info())?;
        if lock(&info).flags & (1 << 7) != 0 { return Ok(-1); }
        // The physical LocalDisplayDevice inherits DisplayDevice's default mirror ID 0.
        // Virtual devices with WMS-managed mirroring are outside this boot prefix.
        let mirror_id = 0;
        if self.fields().mapper.display(mirror_id, true).is_some() {
            Ok(mirror_id)
        } else { Ok(0) }
        })
    }
    fn on_device_state_changed(&self, device_state: i32, override_active: bool) -> Result<()> {
        let _root = self.sync_root.enter();
        self.send(Message::ReceivedDeviceState(device_state), 9)?;
        self.fields().mapper.set_device_state(device_state, override_active)
    }

    /// DisplayManagerInternal.getPossibleDisplayInfo, retaining the original DMS SyncRoot,
    /// nullable pre-second-stage DeviceState service and ArraySet value deduplication.
    pub fn possible_display_infos(&self, display_id: i32) -> Result<Vec<DisplayInfo>> {
        let _root = self.sync_root.enter();
        let manager = lock(&self.state).device_state_manager.clone();
        let Some(manager) = manager else {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG,
                "Can't get supported states since DeviceStateManager not ready");
            return Ok(Vec::new());
        };
        let mut infos: Vec<DisplayInfo> = Vec::new();
        for state in manager.get_supported_state_identifiers() {
            if let Some(info) = self.fields().mapper.display_info_for_state(state, display_id)? {
                // DisplayInfo.hashCode is constant zero. ArraySet tests the new value's equals
                // against prior entries and appends surviving values in encounter order.
                let mut duplicate = false;
                for existing in &infos {
                    if info.equals(existing)? { duplicate = true; break; }
                }
                if !duplicate { infos.push(info); }
            }
        }
        Ok(infos)
    }
    /// WindowManager's original LocalService call. Keep DMS SyncRoot across lookup, override
    /// mutation and the complete changed-display callback; an absent display is a void no-op.
    pub fn set_display_info_override_from_window_manager(&self, display_id: i32,
        info: Option<&DisplayInfo>) -> Result<()> {
        let _root = self.sync_root.enter();
        let Some(display) = self.fields().mapper.display(display_id, true) else {
            return Ok(());
        };
        if display.set_display_info_override(info)? {
            self.changed(&display)?;
        }
        Ok(())
    }
    /// The original LocalService query copies LogicalDisplay's base information under the
    /// DMS SyncRoot. Missing displays leave the caller's existing value unchanged; disabled
    /// displays remain visible to this internal query.
    pub(in crate::display_service) fn with_non_override_display_info(&self, display_id: i32,
        deliver: impl FnOnce(Option<DisplayInfo>)) {
        let _root = self.sync_root.enter();
        let info = self.fields().mapper.display(display_id, true)
            .map(|display| display.non_override_display_info());
        deliver(info);
    }
    /// Executes the real constructor's operations in order. `device_config` is the original
    /// shared DeviceConfigInterface view, not a DMS-owned connection/cache or constant source.
    /// Successful construction is NOT service publication or display readiness.
    pub fn new_unstarted(context: NativeApplicationContext,
        device_config: Arc<native_device_config_system_server::SystemServerDeviceConfig>,
        settings: native_framework::native_content_settings_client::NativeDisplaySettingsClient) -> Result<Arc<Self>> {
        // Original instance-field initializers execute before the constructor body.
        let sync_root = Arc::new(SyncRoot::new());
        let persistent_data_store = Arc::new(PersistentDataStore::new()?);
        let hbm_metadata = crate::display_service::high_brightness_mode_metadata::HighBrightnessModeMetadataMapper::new(sync_root.clone());
        let owner = Arc::new_cyclic(|weak| Self { self_reference: weak.clone(), blanker_monitor: native_monitor_client::Monitor::new(),
            sync_root, context, persistent_data_store, hbm_metadata, device_config, settings,
            construction: OnceCell::new(), state: Mutex::new(State::default()),
            pending_callback_monitor: native_monitor_client::Monitor::new(),
            pending_callbacks: Mutex::new(BTreeMap::new()),
            uid_importance_listener: Arc::new(DisplayUidImportanceListener(weak.clone())),
            idle_receiver: system_ready::new_idle_receiver(weak.clone()) });
        let handler = unsafe { Handler::from_owned_native_handle(
            native_framework::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                DisplayThread::process_shared()?.handler().queue().into_owned_native_handle(),
                true, Arc::new(Dispatch(Arc::downgrade(&owner))))) };
        let ui_handler = UiThread::process_shared()?.handler();
        let repository = Arc::new(DisplayDeviceRepository::new(owner.sync_root.clone(), owner.persistent_data_store.clone()));
        let mapper = LogicalDisplayMapper::new(&owner.context, &repository,
            Arc::new(LogicalDisplayListener(Arc::downgrade(&owner))), owner.sync_root.clone(), &handler)?;
        let director = DisplayModeDirector::new(owner.context.clone(), &handler,
            owner.device_config.clone(), owner.settings.clone())?;
        let brightness_synchronizer = BrightnessSynchronizer::new(owner.context.clone(), owner.settings.clone(),
            r::CONFIG_SCREENBRIGHTNESSSETTINGDEFAULTFLOAT)?;
        let default_color_mode = owner.context.context_integer(r::CONFIG_DEFAULTDISPLAYDEFAULTCOLORMODE)?;
        let default_top_inset = native_framework::native_system_properties::get_int("persist.sys.displayinset.top", -1)?;
        lock(&owner.state).ready.default_top_inset = default_top_inset;
        let lux = owner.context.context_numeric_float_array(r::CONFIG_MINIMUMBRIGHTNESSCURVELUX, f32::NAN).map_err(resource)?;
        let nits = owner.context.context_numeric_float_array(r::CONFIG_MINIMUMBRIGHTNESSCURVENITS, f32::NAN).map_err(resource)?;
        let curve = Curve::new(ControlPoints::new(&lux), ControlPoints::new(&nits));
        let spline = Spline::new(&curve.x, &curve.y)?;
        let current_user = 0;
        let colors = native_framework::native_surface_control_client::composition_color_spaces()?;
        let wide_color_space = colors[1];
        let overlay_properties = native_framework::native_surface_control_client::overlay_support().map(Arc::new);
        let fields = Construction { handler: handler.typed(Arc::new(Dispatch(Arc::downgrade(&owner)))), _ui_handler: ui_handler,
            repository, mapper, director,
            _brightness_synchronizer: brightness_synchronizer, default_color_mode,
            _minimum_brightness_curve: curve,
            _minimum_brightness_spline: spline, _current_user: current_user,
            _wide_color_space: wide_color_space, _overlay_properties: overlay_properties };
        // Only the constructor writes this cell; no atomic/readiness protocol is exported.
        assert!(owner.construction.set(fields).is_ok(), "DMS constructor sets fields once");
        Ok(owner)
    }
    fn fields(&self) -> &Construction { self.construction.get().expect("DMS constructor finished before events") }
    /// Original BinderService.getDisplayInfo entry order. Full Binder publication/error transport
    /// is still separate; this preserves the exact typed query error for that boundary to consume.
    pub fn get_display_info(&self, id: i32) -> DisplayQueryResult<Option<Arc<DisplayInfo>>> {
        let caller = BinderTransactionContext::capture();
        let uid = caller.calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        self.display_info_for_uid(id, uid)
    }
    /// BinderService.getDisplayIds captures the caller before clearing identity, then asks the
    /// same Mapper under SyncRoot. No process-local display inventory is substituted.
    pub fn get_display_ids(&self, include_disabled: bool) -> DisplayQueryResult<Vec<i32>> {
        let uid = BinderTransactionContext::capture().calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        let _root = self.sync_root.enter();
        self.fields().mapper.display_ids_for_uid(uid, include_disabled)
    }
    /// Original per-calling-PID registration. Re-registration changes only the mask; the first
    /// Binder callback identity, UID and death link remain retained in the record.
    pub fn register_callback_with_event_mask(self: &Arc<Self>,
        callback: binder::Strong<dyn NativeDisplayManagerCallback>, mask: i64) -> binder::Result<()> {
        let caller = BinderTransactionContext::capture();
        let pid = caller.calling_pid();
        let uid = caller.calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        let _root = self.sync_root.enter();
        if let Some(record) = lock(&self.state).callbacks.get(&pid).cloned() {
            record.mask.store(mask as u64, Ordering::SeqCst);
            return Ok(());
        }
        let weak = self.self_reference.clone();
        let death = BinderDeathRecipient::new(move |_| {
            if let Some(owner) = weak.upgrade() { owner.on_callback_died(pid); }
            Ok(())
        });
        // Keep the original SyncRoot, but no extra Rust data Mutex may be held while Binder
        // installs the death link: a death callback can re-enter on this same thread.
        death.link(&callback.as_binder()).map_err(|error| {
            if error.is_remote_failure() {
                // Java wraps only RemoteException in a non-Parcel-encodable RuntimeException.
                binder::Status::from(binder::StatusCode::UNKNOWN_TRANSACTION)
            } else { error.original_link_exception_status() }
        })?;
        lock(&self.state).callbacks.insert(pid, Arc::new(CallbackRecord {
            pid, uid, callback, mask: AtomicU64::new(mask as u64), _death: death,
        }));
        Ok(())
    }
    fn on_callback_died(&self, pid: i32) {
        let root = self.sync_root.enter();
        // At this reached endpoint, mWifiDisplayScanRequested is still false. The original
        // stopWifiDisplayScanLocked(record) has no side effect for this registration.
        let removed = lock(&self.state).callbacks.remove(&pid);
        drop(root);
        drop(removed);
    }
    /// Original internal query. CompatChanges retains its own shared static cache/service;
    /// neither DMS nor the host injects another connection or change-state cache.
    pub fn display_info_for_uid(&self, id: i32, uid: i32)
        -> DisplayQueryResult<Option<Arc<DisplayInfo>>> {
        let _root = self.sync_root.enter();
        let Some(display) = self.fields().mapper.display(id, true) else { return Ok(None); };
        // Original argument evaluation reads overrides before DisplayInfo (which may fill cache).
        let overrides = display.frame_rate_overrides();
        let info = display.display_info()?;
        let info = self.info_for_frame_rate(overrides.as_deref().map(Vec::as_slice), info, uid)?;
        if info.has_access(uid)? || self.is_uid_present_internal(uid, id) { Ok(Some(info)) } else { Ok(None) }
    }

    /// Original LocalService.getDisplayWindowPolicyController reads the DMS-owned map under
    /// mSyncRoot. That map is populated only by the virtual-display creation path, which has
    /// not reached this native product. Confirm null only for an actually nonvirtual display
    /// (or absent ID); a virtual/unknown kind cannot be misreported as a successful null.
    pub fn require_absent_display_window_policy_controller(&self, id: i32)
        -> crate::display_service::display_device_config::Result<()> {
        let _root = self.sync_root.enter();
        let Some(display) = self.fields().mapper.display(id, true) else { return Ok(()); };
        match display.non_override_display_info().kind {
            1..=4 => Ok(()),
            5 => Err(failure("DMS virtual display window policy controller",
                format!("display {id} needs the original createVirtualDisplay controller map"))),
            kind => Err(failure("DMS display window policy controller",
                format!("display {id} has uninitialized or unknown kind {kind}"))),
        }
    }
    fn info_for_frame_rate(&self, overrides: Option<&[Arc<native_framework::native_display_event_receiver::FrameRateOverride>]>,
        info: Arc<DisplayInfo>, uid: i32) -> DisplayQueryResult<Arc<DisplayInfo>> {
        let mut rate = info.render_frame_rate;
        for value in overrides.ok_or_else(null_frame_rate_overrides)? {
            if value.uid == uid { rate = value.frame_rate_hz; break; }
        }
        if rate == 0.0 { return Ok(info); }
        // AOSP evaluates this before mode lookup/divisor validation; retain the short circuit.
        let physical = uid < 10_000 || native_framework::native_compat_changes_client::is_change_enabled_by_uid(170_503_758, uid)?;
        let current = info.mode()?;
        let periods = current.refresh_rate() / rate;
        // f64 holds every f32 and the relevant half exactly. Saturating float-to-int conversion
        // gives Java Math.round(float)'s NaN/infinity/int-boundary results as well as finite ties.
        let rounded = ((f64::from(periods) + 0.5).floor() as i32) as f32;
        const THRESHOLD: f32 = 0.0009;
        if (periods - rounded).abs() > THRESHOLD { return Ok(info); }
        rate = current.refresh_rate() / rounded;
        let mut result = (*info).clone(); // copyFrom copies arrays, retains immutable references.
        for mode in &info.supported_modes {
            if mode.width() != current.width() || mode.height() != current.height() { continue; }
            if mode.refresh_rate() >= rate - THRESHOLD && mode.refresh_rate() <= rate + THRESHOLD {
                result.refresh_rate_override = mode.refresh_rate();
                if !physical { result.mode_id = mode.id(); }
                return Ok(Arc::new(result));
            }
        }
        result.refresh_rate_override = rate;
        if !physical {
            let mode = Arc::new(native_framework::native_display_mode::Mode::new(0xff, current.width(), current.height(),
                rate, &[], current.hdr_types()));
            result.mode_id = mode.id(); result.supported_modes.push(mode);
        }
        Ok(Arc::new(result))
    }
    /// Original LocalService setDisplayAccessUIDs copies the map, retaining each IntArray.
    /// Caller-owned array references remain shared; membership is not inferred from display flags.
    pub fn set_display_access_uids(&self, values: &BTreeMap<i32, Arc<Mutex<Vec<i32>>>>) {
        let _root = self.sync_root.enter(); let mut state = lock(&self.state);
        state.display_access_uids.clear();
        for (id, uids) in values.iter().rev() { state.display_access_uids.insert(*id, uids.clone()); }
    }
    fn is_uid_present_internal(&self, uid: i32, id: i32) -> bool {
        let _root = self.sync_root.enter();
        let uids = lock(&self.state).display_access_uids.get(&id).cloned();
        uids.map_or(false, |uids| lock(&uids).contains(&uid))
    }
    /// Original LocalService visits logical displays (including disabled) in Mapper order and
    /// emits the first occurrence of each group, not sorted group IDs from a second group store.
    pub fn display_group_ids(&self) -> Result<Vec<i32>> {
        let _root = self.sync_root.enter();
        let mut visited = BTreeSet::new(); let mut groups = Vec::new();
        self.fields().mapper.for_each(true, |display| {
            let id = self.fields().mapper.group_id(display.id());
            if visited.insert(id) { groups.push(id); }
            Ok(())
        })?;
        Ok(groups)
    }
    pub(in crate::display_service) fn register_display_group_listener(&self,
        listener: native_framework::native_display_manager_internal::DisplayGroupListenerHandle) {
        // Original CopyOnWriteArrayList.add, NOT addIfAbsent. It does not take mSyncRoot.
        lock(&self.state).group_listeners.push(Arc::new(listener));
    }
    pub(in crate::display_service) fn unregister_display_group_listener(&self,
        listener: &native_framework::native_display_manager_internal::DisplayGroupListenerHandle) {
        let removed = {
            let mut state = lock(&self.state);
            let index = state.group_listeners.iter().position(|entry| entry.same_listener(listener));
            index.map(|index| state.group_listeners.remove(index))
        };
        // Dropping a cross-owner capability can release arbitrary owner references. No DMS
        // data guard is held; an existing delivery snapshot retains its original entries.
        drop(removed);
    }
    /// Original onStart's final publication edge. It must follow Binder publication, never
    /// stand in for full onStart or phase 100. Both views must retain this same DMS instance.
    pub fn publish_local_service(self: &Arc<Self>) -> Result<()> {
        crate::display_service::local_service::publish(self.clone()).map_err(Into::into)
    }
    /// Original Binder entry's identity clear/restore; no query permission is added.
    pub fn is_uid_present_on_display(&self, uid: i32, id: i32) -> bool {
        let _identity = BinderCallingIdentity::clear(); self.is_uid_present_internal(uid, id)
    }
    /// Original constant-reference query still performs Binder identity clear/restore.
    pub fn preferred_wide_gamut_color_space_id(&self) -> i32 {
        let _identity = BinderCallingIdentity::clear(); self.fields()._wide_color_space.id()
    }
    /// Returns the same immutable overlay object, not a fresh SF query or a copied capability cache.
    pub fn overlay_support(&self) -> Option<Arc<native_framework::OverlayProperties>> {
        let _identity = BinderCallingIdentity::clear(); self.fields()._overlay_properties.clone()
    }
    fn send(&self, message: Message, what: i32) -> Result<()> {
        if let Message::RegisterAdditional = message {
            let target = unsafe { native_framework::native_handler_runtime_owner::handler_with_source_lease(
                self.fields().handler.handler().clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(
                    self.self_reference.upgrade().expect("same DMS process root"))) };
            let _ = unsafe { native_framework::native_handler_post_sdk_owner::send_empty_message_at_time(
                target, what, native_framework::native_system_clock_client::uptime_millis() as u64) }?;
            return Ok(());
        }
        match self.fields().handler.send(message, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()),
        }
    }
    fn send_display_event(&self, display: &LogicalDisplay, event: i32) -> Result<()> {
        if display.is_enabled() { self.send(Message::Display(display.id(), event), 3)?; }
        Ok(())
    }
    /// Original onStart's persistence pre-load, before MSG_REGISTER_DEFAULT_DISPLAY_ADAPTERS.
    /// Calling this alone does not register, publish or satisfy phase 100.
    pub fn load_startup_persistence(&self) -> Result<()> {
        let _root = self.sync_root.enter();
        self.persistent_data_store.load_if_needed()?;
        let size = self.persistent_data_store.stable_display_size()?;
        if size.0 > 0 && size.1 > 0 { lock(&self.state).stable_size = size; }
        else {
            let width = self.context.context_integer(r::CONFIG_STABLEDEVICEDISPLAYWIDTH)?;
            let height = self.context.context_integer(r::CONFIG_STABLEDEVICEDISPLAYHEIGHT)?;
            if width > 0 && height > 0 { self.set_stable_size(width, height)?; }
        }
        Ok(())
    }
    /// Original onStart's MSG_REGISTER_DEFAULT_DISPLAY_ADAPTERS, after persistence preload.
    /// The passed ActivityThread must be the existing system thread, not another Context host.
    /// This edge alone is not onStart: cache invalidation and service publication remain required.
    pub fn enqueue_default_display_adapters(&self, system_thread: Arc<NativeSystemActivityThread>) -> Result<()> {
        self.send(Message::RegisterDefaults(system_thread), 1)
    }
    fn register_adapter(&self, adapter: Arc<dyn RegisteredAdapter>) -> Result<()> {
        // Original retains a partially registered adapter even if registerLocked throws.
        lock(&self.state).adapters.push(adapter.clone());
        adapter.register()
    }
    fn register_default_display_adapters(&self, system_thread: Arc<NativeSystemActivityThread>) -> Result<()> {
        let _root = self.sync_root.enter();
        let fields = self.fields();
        let listener = fields.repository.adapter_listener();
        self.register_adapter(LocalDisplayAdapter::new(self.sync_root.clone(), self.context.clone(),
            fields.handler.handler(), listener.clone(), system_thread))?;
        // Same object in both original fields. Local registration precedes virtual construction;
        // there is no early notify or fabricated logical display to release the phase wait.
        let virtual_adapter = VirtualDisplayAdapter::new(self.sync_root.clone(), self.context.clone(),
            fields.handler.handler(), listener);
        lock(&self.state).virtual_adapter = Some(virtual_adapter.clone());
        self.register_adapter(virtual_adapter)
    }
    /// Original PHASE_WAIT_FOR_DEFAULT_DISPLAY body. Interrupted waits are consumed and retried
    /// against the same deadline. No data Mutex is held while the shared Monitor releases/reenters.
    pub fn wait_for_default_display(&self) -> Result<()> {
        let root = self.sync_root.enter();
        let timeout = (native_framework::native_handler_runtime::uptime_millis() as i64).wrapping_add(10_000);
        loop {
            let display = self.fields().mapper.display(0, true);
            let virtual_adapter = lock(&self.state).virtual_adapter.clone();
            if display.is_some() && virtual_adapter.is_some() { return Ok(()); }
            let delay = timeout.wrapping_sub(native_framework::native_handler_runtime::uptime_millis() as i64);
            if delay <= 0 {
                let display = display.map_or_else(|| "null".to_owned(), |d| format!("LogicalDisplay@{:p}", Arc::as_ptr(&d)));
                let adapter = virtual_adapter.map_or_else(|| "null".to_owned(), |a| format!("VirtualDisplayAdapter@{:p}", Arc::as_ptr(&a)));
                return Err(failure("RuntimeException", format!("Timeout waiting for default display to be initialized. DefaultDisplay={display}, mVirtualDisplayAdapter={adapter}")));
            }
            match root.wait(delay, 0) {
                Ok(()) | Err(native_monitor_client::WaitError::Interrupted) => {},
                Err(error) => return Err(error.into()),
            }
        }
    }
    fn set_stable_size(&self, width: i32, height: i32) -> Result<()> {
        lock(&self.state).stable_size = (width, height);
        let result = self.persistent_data_store.set_stable_display_size(width, height);
        self.persistent_data_store.save_if_needed()?;
        result
    }
    fn configure_preferred_mode(&self, display: &LogicalDisplay) -> Result<()> {
        let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
        let resolution = self.persistent_data_store.preferred_resolution(Some(device.as_ref()))?;
        let refresh = self.persistent_data_store.preferred_refresh_rate(Some(device.as_ref()))?;
        // Preserve the original short-circuit and null dereference rather than silently
        // treating an inconsistent null-resolution/non-NaN rate as an empty preference.
        let use_system = if resolution.is_none() && refresh.is_nan() { true } else {
            resolution.ok_or_else(|| failure("NullPointerException", "userPreferredResolution.equals"))? == (0, 0) && refresh == 0.0
        };
        if use_system {
            let Some(mode) = device.system_preferred_mode() else { return Ok(()); };
            let result = self.persistent_data_store.set_preferred_resolution(device.as_ref(), mode.width(), mode.height())
                .and_then(|_| self.persistent_data_store.set_preferred_refresh_rate(device.as_ref(), mode.refresh_rate())).map(|_| ());
            // Original finally: a save failure supersedes a preceding state/write failure.
            self.persistent_data_store.save_if_needed()?;
            result?;
            device.set_user_preferred_mode(Some(mode))?;
        } else {
            let (width, height) = resolution.unwrap_or((-1, -1));
            device.set_user_preferred_mode(Some(Arc::new(native_framework::native_display_mode::Mode::preference(width, height, refresh))))?;
        }
        Ok(())
    }
    fn added(&self, display: &Arc<LogicalDisplay>) -> Result<()> {
        let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
        let mut color = self.persistent_data_store.color_mode(device.as_ref())?;
        if color == -1 { color = if display.id() == 0 { self.fields().default_color_mode } else { 0 }; }
        display.set_requested_color_mode(color);
        if !lock(&self.state).ready.user_disabled_allowed {
            let types = lock(&self.state).ready.user_disabled.clone();
            display.set_user_disabled_hdr_types(types)?;
        }
        if display.id() == 0 {
            self.fields().director.default_display_device_updated_before_start(Some(device.display_device_config()?))?;
            let size = lock(&self.state).stable_size;
            if size.0 <= 0 && size.1 <= 0 {
                let info = display.display_info()?;
                let (width, height) = if info.rotation == 0 || info.rotation == 2 {
                    (info.logical_width, info.logical_height)
                } else { (info.logical_height, info.logical_width) };
                self.set_stable_size(width, height)?;
            }
            self.record_top_inset(Some(display))?;
        }
        let preferred = lock(&self.state).ready.user_preferred.clone();
        if let Some(preferred) = preferred { device.clone().set_user_preferred_mode(Some(preferred))?; }
        else { self.configure_preferred_mode(display)?; }
        self.add_display_power_controller_locked(display)?;
        let controller = lock(&self.state).controllers.get(&display.id()).cloned();
        if let Some(controller) = controller {
            self.update_controller_leader(&controller, display.lead())?;
            self.fields().mapper.for_each(true, |follower| {
                if follower.lead() == display.id() {
                    let controller = lock(&self.state).controllers.get(&follower.id()).cloned();
                    if let Some(controller) = controller { self.update_controller_leader(&controller, display.id())?; }
                }
                Ok(())
            })?;
        }
        lock(&self.state).display_states.insert(display.id(), 0);
        let brightness = display.display_info()?.brightness_default;
        lock(&self.state).brightnesses.insert(display.id(), (brightness, brightness));
        native_framework::native_display_manager_global::invalidate_display_info_cache()?;
        if display.id() == 0 { self.sync_root.enter().notify_all(); }
        self.send_display_event(display, 1)?;
        // This original caller still holds SyncRoot, unlike requestDisplayStateInternal.
        if let Some(work) = self.update_display_state_locked(device)? { work()?; }
        self.schedule_traversal_locked(false)
    }
    fn changed(&self, display: &Arc<LogicalDisplay>) -> Result<()> {
        let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
        let reference = device.display_device_info()?;
        let info = lock(&reference).clone();
        let viewport_type = match info.touch {
            1 => Some(1), 2 => Some(2),
            3 if info.unique_id.as_ref().map_or(false, |value| !value.is_empty()) => Some(3),
            _ => None,
        };
        if let Some(viewport_type) = viewport_type {
            let notify = {
                let mut state = lock(&self.state);
                for viewport in &mut state.viewports {
                    if viewport.viewport_type == viewport_type && info.unique_id.as_ref() == Some(&viewport.unique_id) {
                        viewport.is_active = matches!(info.state, 2 | 5);
                    }
                }
                state.input_manager_internal.is_some()
            };
            if notify { self.send(Message::UpdateViewport, 5)?; }
        }
        if display.id() == 0 {
            self.record_top_inset(Some(display))?;
        }
        self.send_display_event(display, 2)?;
        self.schedule_traversal_locked(false)?;
        self.persistent_data_store.save_if_needed()?;
        let controller = lock(&self.state).controllers.get(&display.id()).cloned();
        if let Some(controller) = controller {
            let lead = display.lead();
            self.update_controller_leader(&controller, lead)?;
            if let Some(hbm) = self.hbm_metadata.get(display) { controller.display_changed(hbm, lead)?; }
        }
        Ok(())
    }
    fn removed(&self, display: &LogicalDisplay) -> Result<()> {
        let controller = lock(&self.state).controllers.remove(&display.id());
        if let Some(controller) = controller {
            self.update_controller_leader(&controller, -1)?;
            controller.stop()?;
        }
        { let mut state = lock(&self.state); state.display_states.remove(&display.id()); state.brightnesses.remove(&display.id()); }
        native_framework::native_display_manager_global::invalidate_display_info_cache()?;
        self.send_display_event(display, 3)
        // Virtual-display window-policy removal remains unadmitted before virtual creation.
    }
    fn handle_message(&self, message: Message) -> Result<()> {
        match message {
            Message::RegisterDefaults(system_thread) => self.register_default_display_adapters(system_thread),
            Message::RegisterAdditional => self.register_additional_display_adapters(),
            Message::Display(id, event) => self.deliver_display_event(id, None, event),
            Message::Group(id, event) => {
                let listeners = lock(&self.state).group_listeners.clone();
                for listener in listeners { match event {
                    1 => listener.on_display_group_added(id)?, 2 => listener.on_display_group_changed(id)?,
                    3 => listener.on_display_group_removed(id)?, _ => {},
                } }
                Ok(())
            }
            Message::FrameRate(id) => {
                let uids = {
                    let _root = self.sync_root.enter();
                    let Some(display) = self.fields().mapper.display(id, true) else { return Ok(()); };
                    let pending = display.pending_frame_rate_uids();
                    display.clear_pending_frame_rate_uids();
                    pending
                };
                // clearPendingFrameRateOverrideUids replaces the original set; the message
                // retains the pre-clear object, it does not copy a subsequently emptied set.
                let values = lock(&uids).clone();
                self.deliver_display_event(id, Some(&values), 2)
            }
            Message::LoadBrightnessConfigurations => self.load_brightness_configurations(),
            Message::RequestTraversal => {
                let manager = lock(&self.state).window_manager_internal.clone()
                    .ok_or_else(|| failure("NullPointerException", "mWindowManagerInternal"))?;
                manager.request_traversal_from_display_manager()?;
                Ok(())
            }
            Message::ReceivedDeviceState(device_state) => {
                let manager = lock(&self.state).window_manager_internal.clone()
                    .ok_or_else(|| failure("NullPointerException", "mWindowManagerInternal"))?;
                manager.on_display_manager_received_device_state(device_state)?;
                Ok(())
            }
            Message::UpdateViewport => {
                let (input, viewports) = {
                    let _root = self.sync_root.enter();
                    let mut state = lock(&self.state);
                    if state.temp_viewports == state.viewports { return Ok(()); }
                    state.temp_viewports = state.viewports.clone();
                    (state.input_manager_internal.clone(), state.temp_viewports.clone())
                };
                if let Some(input) = input { input.set_display_viewports(&viewports)?; }
                Ok(())
            }
        }
    }
    pub(in crate::display_service) fn init_power_management(&self,
        callbacks: native_framework::native_display_manager_internal::DisplayPowerCallbacksHandle,
        handler: Handler, sensors: native_framework::native_display_manager_internal::SensorManagerReference)
        -> Result<()> {
        {
            let _root = self.sync_root.enter();
            // Original assignment order, before traversal. Drop replaced references outside
            // the short Rust guard: release may enter another owner, just like a callback.
            let old_callbacks = lock(&self.state).power_callbacks.replace(callbacks);
            drop(old_callbacks);
            let old_sensors = lock(&self.state).sensor_manager.replace(sensors);
            drop(old_sensors);
            let old_handler = lock(&self.state).power_handler.replace(handler);
            drop(old_handler);
            self.fields().mapper.for_each(true, |display| self.add_display_power_controller_locked(&display))?;
        }
        self.send(Message::LoadBrightnessConfigurations, 6)
    }
    fn add_display_power_controller_locked(&self, display: &Arc<LogicalDisplay>) -> Result<()> {
        // Original pre-init path creates nothing. initPowerManagement must not publish a
        // controller or brightness-load message when its constructor has not completed.
        if lock(&self.state).power_handler.is_none() { return Ok(()); }
        let create_tracker = lock(&self.state).brightness_tracker.is_none() && display.id() == 0;
        if create_tracker {
            let tracker = crate::display_service::brightness_tracker::BrightnessTracker::new(self.context.clone())?;
            lock(&self.state).brightness_tracker = Some(tracker);
        }
        let brightness_setting = crate::display_service::brightness_setting::BrightnessSetting::new(
            self.persistent_data_store.clone(), display.clone(), self.sync_root.clone())?;
        let Some(hbm) = self.hbm_metadata.get(display) else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                &format!("High Brightness Mode Metadata is null in DisplayManagerService for display: {}", display.id()), None);
            return Ok(());
        };
        let new_controller = self.device_config.get_boolean("display_manager",
            "use_newly_structured_display_power_controller", true)?;
        if !new_controller {
            return Err(failure("Unfinished Android path", "DisplayPowerController construction is not paired"));
        }
        // Pass the same original owners. DPC2 owns its Handler/proximity/controller state.
        let handler = lock(&self.state).power_handler.clone().expect("power initialization retains Handler");
        let callbacks = lock(&self.state).power_callbacks.clone().expect("power initialization retains callbacks");
        let sensors = lock(&self.state).sensor_manager.clone().expect("power initialization retains SensorManager");
        let tracker = lock(&self.state).brightness_tracker.clone();
        let boot_completed = lock(&self.state).boot_completed;
        // Original handleBrightnessChange: execute on the DPC Handler, enter the same DMS
        // SyncRoot, filter the captured logical display, then post to the DMS Handler.
        let event_handler = self.fields().handler.clone();
        let root = self.sync_root.clone();
        let changed_display = display.clone();
        let changed = Arc::new(move || {
            let _root = root.enter();
            if changed_display.is_enabled() {
                match event_handler.send(Message::Display(changed_display.id(), 4),
                    MessageOptions { what: 3, ..MessageOptions::default() }) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {}, Err(error) => return Err(error.into()),
                }
            }
            Ok(())
        });
        let controller = crate::display_service::display_power_controller2::DisplayPowerController2::new(
            self.context.clone(), self.settings.clone(), self.device_config.clone(), callbacks, &handler, sensors,
            display.clone(), tracker, brightness_setting, changed, hbm, boot_completed,
            crate::display_service::display_blanker::DisplayBlanker { owner: self.self_reference.upgrade().expect("DMS is alive") })?;
        let old = lock(&self.state).controllers.insert(display.id(), controller);
        drop(old);
        Ok(())
    }
    fn load_brightness_configurations(&self) -> Result<()> {
        let user = self.context.user_manager()?.ok_or_else(|| failure("NullPointerException", "UserManager"))?;
        let serial = user.serial_number_for_user(self.context.user_id() as i32)? as i32;
        let _root = self.sync_root.enter();
        self.fields().mapper.for_each(true, |display| {
            let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
            self.persistent_data_store.require_absent_brightness_configuration(device.unique_id(), serial)
        })
    }
    fn update_controller_leader(&self, controller: &Arc<crate::display_service::display_power_controller2::DisplayPowerController2>, lead: i32) -> Result<()> {
        if controller.lead() == lead { return Ok(()); }
        let previous = controller.lead();
        if previous != -1 {
            let owner = lock(&self.state).controllers.get(&previous).cloned();
            if let Some(owner) = owner { owner.remove_follower(controller.clone())?; }
        }
        if lead != -1 {
            let owner = lock(&self.state).controllers.get(&lead).cloned();
            if let Some(owner) = owner { owner.add_follower(controller.clone())?; }
        }
        Ok(())
    }
    pub(in crate::display_service) fn request_power_state(&self, group_id: i32,
        request: &native_framework::native_display_manager_internal::DisplayPowerRequest, wait: bool) -> Result<bool> {
        let _root = self.sync_root.enter();
        let Some(group) = self.fields().mapper.group(group_id) else { return Ok(true); };
        let mut ready = true;
        let size = group.size();
        for index in 0..size {
            let id = group.display_id(index);
            let display = self.fields().mapper.display(id, true).ok_or_else(|| failure("NullPointerException", "logical display"))?;
            let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
            let info = device.display_device_info()?;
            let flags = lock(&info).flags;
            if flags & (1 << 5) == 0 {
                let controller = lock(&self.state).controllers.get(&id).cloned()
                    .ok_or_else(|| failure("NullPointerException", "display power controller"))?;
                // Do not short-circuit: every non-NEVER_BLANK display receives the request.
                ready &= controller.request_power_state(request, wait)?;
            }
        }
        Ok(ready)
    }
    pub(in crate::display_service) fn proximity_sensor_available(&self) -> Result<bool> {
        let _root = self.sync_root.enter();
        let controller = lock(&self.state).controllers.get(&0).cloned()
            .ok_or_else(|| failure("NullPointerException", "default display power controller"))?;
        Ok(controller.proximity_available())
    }
    pub(in crate::display_service) fn ignore_proximity_until_changed(&self) -> Result<()> {
        // Original LocalService does not enter SyncRoot for this operation.
        let controller = lock(&self.state).controllers.get(&0).cloned()
            .ok_or_else(|| failure("NullPointerException", "default display power controller"))?;
        controller.ignore_proximity()
    }
    pub(in crate::display_service) fn blank_display(&self, id: i32, state: i32, brightness: f32, sdr: f32) -> Result<()> {
        let _blanker = self.blanker_monitor.enter();
        let (changed, inactive, off) = {
            let _root = self.sync_root.enter();
            let fields = lock(&self.state);
            let changed = fields.display_states.get(&id).map_or(false, |old| *old != state);
            let (mut inactive, mut off) = (true, true);
            if changed {
                for (display_id, old) in &fields.display_states {
                    let value = if *display_id == id { state } else { *old };
                    if value != 1 { off = false; }
                    if native_framework::native_display_client::is_active_state(value) { inactive = false; }
                    if !off && !inactive { break; }
                }
            }
            (changed, inactive, off)
        };
        if state == 1 { self.request_display_state_internal(id, state, brightness, sdr)?; }
        if changed {
            let callbacks = lock(&self.state).power_callbacks.clone()
                .ok_or_else(|| failure("NullPointerException", "mDisplayPowerCallbacks"))?;
            callbacks.on_display_state_change(inactive, off)?;
        }
        if state != 1 { self.request_display_state_internal(id, state, brightness, sdr)?; }
        Ok(())
    }
    fn request_display_state_internal(&self, id: i32, state: i32, brightness: f32, sdr: f32) -> Result<()> {
        let state = if state == 0 { 2 } else { state };
        let clamp = |value: f32| if state == 1 { -1.0 } else if value != -1.0 && value < 0.0 {
            f32::NAN
        } else if value > 1.0 { 1.0 } else { value };
        let brightness = clamp(brightness); let sdr = clamp(sdr);
        let work = {
            let _root = self.sync_root.enter();
            {
                let fields = lock(&self.state);
                let Some(old) = fields.display_states.get(&id) else { return Ok(()); };
                let pair = fields.brightnesses.get(&id).ok_or_else(|| failure("NullPointerException", "BrightnessPair"))?;
                if *old == state && pair.0 == brightness && pair.1 == sdr { return Ok(()); }
            }
            let track = format!("requestDisplayStateInternal:{id}");
            if crate::display_service::power_trace::enabled() {
                crate::display_service::power_trace::track_begin(&track, &format!("{}, brightness={}, sdrBrightness={}",
                    native_framework::native_display_client::state_to_string(state), native_float_client::to_string(brightness),
                    native_float_client::to_string(sdr)), id);
            }
            {
                let mut fields = lock(&self.state);
                fields.display_states.insert(id, state);
                fields.brightnesses.insert(id, (brightness, sdr));
            }
            // Original mutation is not rolled back if lookup/device work construction fails.
            let display = self.fields().mapper.display(id, true)
                .ok_or_else(|| failure("NullPointerException", "logical display"))?;
            let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
            let work = self.update_display_state_locked(device)?;
            // Original trace end is not in a finally block here.
            if crate::display_service::power_trace::enabled() { crate::display_service::power_trace::track_end(&track, id); }
            work
        };
        if let Some(work) = work { work()?; }
        Ok(())
    }
    fn update_display_state_locked(&self, device: Arc<dyn crate::display_service::display_device::DisplayDevice>)
        -> Result<Option<crate::display_service::display_device::DisplayStateWork>> {
        let info = device.display_device_info()?;
        if lock(&info).flags & (1 << 5) != 0 { return Ok(None); }
        let Some(display) = self.fields().mapper.display_for_device(&device, true) else { return Ok(None); };
        let (state, brightness, sdr) = {
            let fields = lock(&self.state);
            let state = fields.display_states.get(&display.id()).copied().unwrap_or(0);
            if state == 0 { return Ok(None); }
            let pair = fields.brightnesses.get(&display.id()).ok_or_else(|| failure("NullPointerException", "BrightnessPair"))?;
            (state, pair.0, pair.1)
        };
        device.request_display_state(state, brightness, sdr)
    }
    fn deliver_display_event(&self, id: i32, uids: Option<&BTreeSet<i32>>, event: i32) -> Result<()> {
        let prior = {
            let root = self.sync_root.enter(); let mut state = lock(&self.state);
            let prior = std::mem::take(&mut state.temporary_callbacks);
            state.temporary_callbacks = state.callbacks.values()
                .filter(|record| uids.map_or(true, |values| values.contains(&record.uid))).cloned().collect();
            drop(state);
            drop(root);
            prior
        };
        drop(prior); // Native final releases can re-enter; Java clear only removed references.
        // Delivery stays on H and outside SyncRoot. The internal UID state is read fresh for
        // each record, before entering the independent pending-callback monitor.
        let mut index = 0;
        loop {
            let record = lock(&self.state).temporary_callbacks.get(index).cloned();
            let Some(record) = record else { break; }; index += 1;
            if self.is_uid_cached(record.uid) {
                let _pending = self.pending_callback_monitor.enter();
                let mut pending = lock(&self.pending_callbacks);
                match pending.get_mut(&record.uid) {
                    Some(callback) => {
                        if callback.events.last() != Some(&(id, event)) {
                            callback.events.push((id, event));
                        }
                    }
                    None => { pending.insert(record.uid, PendingCallback {
                        record, events: vec![(id, event)],
                    }); }
                }
            } else {
                self.notify_display_event_async(&record, id, event)?;
            }
        }
        let prior = std::mem::take(&mut lock(&self.state).temporary_callbacks);
        drop(prior);
        Ok(())
    }
    fn is_uid_cached(&self, uid: i32) -> bool {
        let manager = lock(&self.state).activity_manager_internal.clone();
        manager.map_or(false, |manager| manager.uid_process_state(uid) >= 15)
    }
    fn on_uid_importance(&self, uid: i32, importance: i32) -> Result<()> {
        let pending_monitor = self.pending_callback_monitor.enter();
        if importance >= 1000 {
            let removed = lock(&self.pending_callbacks).remove(&uid);
            drop(pending_monitor);
            drop(removed);
            return Ok(());
        }
        if importance >= 400 { return Ok(()); }
        let pending = lock(&self.pending_callbacks).get(&uid).map(|entry|
            (entry.record.clone(), entry.events.clone()));
        if let Some((record, events)) = pending {
            for (id, event) in events {
                if !self.notify_display_event_async(&record, id, event)? { break; }
            }
            let removed = lock(&self.pending_callbacks).remove(&uid);
            drop(pending_monitor);
            drop(removed);
            return Ok(());
        }
        Ok(())
    }
    fn notify_display_event_async(&self, record: &CallbackRecord, id: i32, event: i32) -> Result<bool> {
        let mask = record.mask.load(Ordering::SeqCst);
        let bit = match event { 1 => 1, 2 => 4, 3 => 2, 4 => 8, 5 => 16, _ => {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, &format!("Unknown display event {event}"));
            0
        } };
        if bit != 0 && mask & bit == 0 { return Ok(true); }
        match record.callback.on_display_event(id, event) {
            Ok(()) => Ok(true),
            Err(error) if error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Failed to notify process {} that displays changed, assuming it died.: {error}", record.pid));
                let root = self.sync_root.enter();
                let removed = lock(&self.state).callbacks.remove(&record.pid);
                drop(root);
                drop(removed);
                Ok(false)
            }
            Err(error) => Err(error.into()),
        }
    }
}
struct LogicalDisplayListener(Weak<DisplayManagerService>);
impl LogicalDisplayListener {
    fn owner(&self) -> Result<Arc<DisplayManagerService>> {
        self.0.upgrade().ok_or_else(|| failure("DMS lifetime contract", "listener outlived service"))
    }
}
impl Listener for LogicalDisplayListener {
    fn source_root(&self) -> Result<Arc<DisplayManagerService>> { self.owner() }
    fn on_logical_display_event_locked(&self, display: Arc<LogicalDisplay>, event: i32) -> Result<()> {
        let owner = self.owner()?;
        match event {
            1 => owner.added(&display),
            2 => owner.changed(&display),
            3 => owner.removed(&display),
            4 => {
                owner.changed(&display)?;
                if display.id() == 0 {
                    let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
                    owner.fields().director.default_display_device_updated_before_start(Some(device.display_device_config()?))?;
                }
                owner.send(Message::LoadBrightnessConfigurations, 6)
            }
            5 => owner.send(Message::FrameRate(display.id()), 7),
            6 => {
                let controller = lock(&owner.state).controllers.get(&display.id()).cloned();
                if let Some(controller) = controller {
                    let lead = display.lead();
                    owner.update_controller_leader(&controller, lead)?;
                    if let Some(hbm) = owner.hbm_metadata.get(&display) { controller.display_changed(hbm, lead)?; }
                }
                Ok(())
            }
            7 => owner.send_display_event(&display, 5),
            _ => Ok(()),
        }
    }
    fn on_display_group_event_locked(&self, id: i32, event: i32) -> Result<()> {
        self.owner()?.send(Message::Group(id, event), 8)
    }
    fn on_traversal_requested(&self) -> Result<()> {
        let owner = self.owner()?;
        let _root = owner.sync_root.enter();
        // Before second-stage handoff the nullable WMS internal service leaves this unsent;
        // after handoff the same callback schedules the real WMS traversal message.
        owner.schedule_traversal_locked(false)
    }
}
