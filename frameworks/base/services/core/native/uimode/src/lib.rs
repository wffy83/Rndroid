// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UiModeManagerService owner for onStart and projection-listener state.
//! Later car/dock/night-mode boot phases remain explicit, separate gates.
mod projection;
mod boot;
mod configuration;

use binder::{ExceptionCode, Status};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverRegistration,
    ContentUri, NativeContentObserverTransport};
use native_framework::native_content_settings_client::NativeUiModeSettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_monitor_client::Monitor;
use crate::native_twilight_manager_client::{TwilightListener, TwilightManager};
use crate::native_system_server_init_thread_pool::SystemServerInitThreadPool;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

mod r { include!(concat!(env!("OUT_DIR"), "/uimode_constructor_resource_ids.rs")); }

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn unfinished(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn original_failure(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    let error = match error.downcast::<CallbackFailure>() {
        Ok(failure) => return *failure,
        Err(error) => error,
    };
    let error = match error.downcast::<native_framework::native_content_runtime::ContentError>() {
        Ok(error) => return error.into_callback_failure(),
        Err(error) => error,
    };
    let error = match error.downcast::<Status>() {
        Ok(status) => return match native_framework::native_binder_death::proxy::into_uncaught_exception(*status) {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(status) => CallbackFailure::new(status),
        },
        Err(error) => error,
    };
    CallbackFailure::from_boxed(error)
}

#[allow(dead_code)] // Original fields are retained for the later phase-500 configuration path.
#[derive(Default)]
struct State {
    current_user: i32,
    setup_wizard_complete: bool,
    night_mode: i32,
    night_mode_custom_type: i32,
    override_night_mode_on: bool,
    override_night_mode_off: bool,
    custom_start_us: i64,
    custom_end_us: i64,
    computed_night_mode: bool,
    current_ui_mode: i32,
    configuration: native_framework::native_configuration::Configuration,
    set_ui_mode: i32,
    holding_configuration: bool,
    wait_for_screen_off: bool,
    vr_headset: bool,
    dock_state: i32,
    car_mode_enabled: bool,
    power_save: bool,
    charging: bool,
    system_ready: bool,
    contrasts: std::collections::BTreeMap<i32, f32>,
    projection: projection::ProjectionState,
}

#[allow(dead_code)] // Resource fields not yet reached by the phase-500 prefix stay original state.
#[derive(Clone, Copy)]
struct StartupResources {
    start_dream_immediately_on_dock: bool,
    dreams_disabled_by_ambient_suppression: bool,
    default_night_mode: i32,
    default_ui_mode_type: i32,
    car_dock_keeps_screen_on: bool,
    desk_dock_keeps_screen_on: bool,
    enable_car_dock_home_launch: bool,
    ui_mode_locked: bool,
    night_mode_locked: bool,
    television: bool,
    car: bool,
    watch: bool,
}

struct UiModeManagerService {
    context: NativeApplicationContext,
    settings: NativeUiModeSettingsClient,
    monitor: Monitor,
    state: Mutex<State>,
    // `new Handler()` in the original constructor is a distinct Handler on the system main Looper.
    handler: Handler,
    _setup_observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    setup_registration: Mutex<Option<ContentObserverRegistration>>,
    resources: Mutex<Option<StartupResources>>,
    twilight: Mutex<Option<Arc<TwilightManager>>>,
    twilight_listener: Mutex<Option<Arc<dyn TwilightListener>>>,
    system_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    boot: Mutex<boot::BootRefs>,
}

impl UiModeManagerService {
    fn new(context: NativeApplicationContext, settings: NativeUiModeSettingsClient,
        system_main_handler: Handler,
        system_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>) -> Arc<Self> {
        let owner = Arc::new(Self { context, settings, monitor: Monitor::new(),
            state: Mutex::new(State { night_mode_custom_type: -1,
                configuration: native_framework::native_configuration::Configuration::defaults(),
                custom_start_us: 22 * 60 * 60 * 1_000_000,
                custom_end_us: 6 * 60 * 60 * 1_000_000,
                ..State::default() }),
            handler: system_main_handler.queue().create_handler(false, false),
            _setup_observer: Mutex::new(None), setup_registration: Mutex::new(None),
            resources: Mutex::new(None), twilight: Mutex::new(None),
            twilight_listener: Mutex::new(None), system_thread,
            boot: Mutex::new(boot::BootRefs::default()) });
        *lock(&owner.twilight_listener) = Some(configuration::new_twilight_listener(&owner));
        owner
    }

    fn on_start(self: &Arc<Self>) -> Result<()> {
        self.verify_setup_wizard_completed()?;
        let resources = self.read_startup_resources()?;
        lock(&self.state).night_mode = resources.default_night_mode;
        *lock(&self.resources) = Some(resources);

        let owner = Arc::clone(self);
        // Original asynchronous update is submitted before either service publication. It
        // acquires the SAME service monitor; onStart does not wait for its completion.
        let _future = SystemServerInitThreadPool::submit("UiModeManagerService.onStart", move || {
            owner.update_initial_static_configuration().map_err(|error| {
                let message = error.to_string();
                crate::native_system_server_init_thread_pool::SystemServerInitTaskError::from_callback_failure(
                    message, original_failure(error))
            })
        })?;
        let binder = native_framework::native_ui_mode_manager_interface::new_ui_mode_service_binder(
            projection::UiModeBinder(Arc::clone(self)));
        native_framework::native_framework_service_manager::add_service("uimode", binder)?;
        unsafe {
            native_framework::native_local_services::add_service(
                "com.android.server.UiModeManagerInternal",
                Box::into_raw(Box::new(Arc::clone(self))).cast(),
                (&LOCAL_TABLE as *const UiModeInternalTable).cast(), release_local)?;
        }
        Ok(())
    }

    fn calling_user() -> i32 {
        // UserHandle.getCallingUserId, including the original Binder identity at the call site.
        (native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() / 100_000) as i32
    }

    fn verify_setup_wizard_completed(self: &Arc<Self>) -> Result<()> {
        let user = Self::calling_user();
        let complete = self.settings.secure_int_for_user("user_setup_complete", 0, user)? == 1;
        lock(&self.state).setup_wizard_complete = complete;
        if complete { return Ok(()); }
        let owner = Arc::clone(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.handler),
            Arc::new(move |change| owner.on_setup_wizard_changed(change.self_change)))
            .map_err(|error| error.into_callback_failure())?;
        // Original ContentObserver identity lives in a field even if registration throws.
        *lock(&self._setup_observer) = Some(Arc::clone(&observer));
        let uri = ContentUri::parse("content://settings/secure/user_setup_complete")
            .map_err(|error| error.into_callback_failure())?;
        let registration = self.context.content_resolver()?.register_content_observer(
            native_framework::native_content_adapter::framework_content_service()?, &uri, false,
            observer, user, self.context.application_target_sdk()?)
            .map_err(|error| error.into_callback_failure())?;
        *lock(&self.setup_registration) = registration;
        Ok(())
    }

    fn on_setup_wizard_changed(&self, self_change: bool) -> std::result::Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let user = Self::calling_user();
        let complete = self.settings.secure_int_for_user("user_setup_complete", 0, user)
            .map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)? == 1;
        if !complete || self_change { return Ok(()); }
        lock(&self.state).setup_wizard_complete = complete;
        let registration = { lock(&self.setup_registration).take() };
        if let Some(registration) = registration {
            registration.unregister()
                .map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)?;
        }
        self.update_night_mode_from_settings_locked(user).map_err(original_failure)?;
        self.update_locked(0, 0).map_err(original_failure)
    }

    fn read_startup_resources(&self) -> Result<StartupResources> {
        let start_dream_immediately_on_dock = self.context.context_boolean_classified(r::CONFIG_STARTDREAMIMMEDIATELYONDOCK)?;
        let dreams_disabled_by_ambient_suppression = self.context.context_boolean_classified(r::CONFIG_DREAMSDISABLEDBYAMBIENTMODESUPPRESSIONCONFIG)?;
        let default_night_mode = self.context.context_integer_classified(r::CONFIG_DEFAULTNIGHTMODE)?;
        let default_ui_mode_type = self.context.context_integer_classified(r::CONFIG_DEFAULTUIMODETYPE)?;
        let car_dock_keeps_screen_on = self.context.context_integer_classified(r::CONFIG_CARDOCKKEEPSSCREENON)? == 1;
        let desk_dock_keeps_screen_on = self.context.context_integer_classified(r::CONFIG_DESKDOCKKEEPSSCREENON)? == 1;
        let enable_car_dock_home_launch = self.context.context_boolean_classified(r::CONFIG_ENABLECARDOCKHOMELAUNCH)?;
        let ui_mode_locked = self.context.context_boolean_classified(r::CONFIG_LOCKUIMODE)?;
        let night_mode_locked = self.context.context_boolean_classified(r::CONFIG_LOCKDAYNIGHTMODE)?;
        let pm = self.context.package_manager()?.ok_or_else(|| Status::new_exception_str(
            ExceptionCode::NULL_POINTER, Some("UiModeManagerService PackageManager is null")))?;
        let television = pm.has_system_feature(Some("android.hardware.type.television"), 0)?
            || pm.has_system_feature(Some("android.software.leanback"), 0)?;
        let car = pm.has_system_feature(Some("android.hardware.type.automotive"), 0)?;
        let watch = pm.has_system_feature(Some("android.hardware.type.watch"), 0)?;
        Ok(StartupResources { start_dream_immediately_on_dock,
            dreams_disabled_by_ambient_suppression, default_night_mode, default_ui_mode_type,
            car_dock_keeps_screen_on, desk_dock_keeps_screen_on,
            enable_car_dock_home_launch, ui_mode_locked, night_mode_locked,
            television, car, watch })
    }

    fn update_initial_static_configuration(&self) -> Result<()> {
        let _monitor = self.monitor.enter();
        let twilight = TwilightManager::get().map(Arc::new);
        *lock(&self.twilight) = twilight;
        self.update_night_mode_from_settings_locked(Self::calling_user())?;
        self.update_system_properties()
    }

    fn update_night_mode_from_settings_locked(&self, user: i32) -> Result<()> {
        let car = {
            let resources = lock(&self.resources);
            resources.as_ref().ok_or("UiMode startup resources missing")?.car
        };
        let read_settings = {
            let state = lock(&self.state);
            state.setup_wizard_complete && !state.car_mode_enabled && !car
        };
        if read_settings {
            let default_night_mode = self.context.context_integer_classified(r::CONFIG_DEFAULTNIGHTMODE)?;
            let night_mode = self.settings.secure_int_for_user(
                "ui_night_mode", default_night_mode, user)?;
            lock(&self.state).night_mode = night_mode;
            let custom_type = self.settings.secure_int_for_user(
                "ui_night_mode_custom_type", -1, user)?;
            lock(&self.state).night_mode_custom_type = custom_type;
            let override_on = self.settings.secure_int_for_user(
                "ui_night_mode_override_on", 0, user)? != 0;
            lock(&self.state).override_night_mode_on = override_on;
            let override_off = self.settings.secure_int_for_user(
                "ui_night_mode_override_off", 0, user)? != 0;
            lock(&self.state).override_night_mode_off = override_off;
            let custom_start_us = self.settings.secure_long_for_user(
                "dark_theme_custom_start_time", 22 * 60 * 60 * 1_000_000, user)?;
            if !(0..86_400_000_000).contains(&custom_start_us) {
                return Err(Box::new(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("Invalid custom night mode LocalTime"))));
            }
            lock(&self.state).custom_start_us = custom_start_us;
            let custom_end_us = self.settings.secure_long_for_user(
                "dark_theme_custom_end_time", 6 * 60 * 60 * 1_000_000, user)?;
            if !(0..86_400_000_000).contains(&custom_end_us) {
                return Err(Box::new(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("Invalid custom night mode LocalTime"))));
            }
            lock(&self.state).custom_end_us = custom_end_us;
            if night_mode == 0 {
                let computed = self.settings.secure_int_for_user(
                    "ui_night_mode_last_computed", 0, user)? != 0;
                lock(&self.state).computed_night_mode = computed;
            }
        }
        Ok(())
    }

    fn update_system_properties(&self) -> Result<()> {
        let default_mode = lock(&self.state).night_mode;
        let mut mode = self.settings.secure_int_for_user("ui_night_mode", default_mode, 0)?;
        if mode == 0 || mode == 3 { mode = 2; }
        native_framework::native_system_properties_values_owner::SystemProperties::set_str("persist.sys.theme", &mode.to_string())?;
        Ok(())
    }

    fn contrast_locked(&self) -> Result<f32> {
        let user = lock(&self.state).current_user;
        if let Some(value) = lock(&self.state).contrasts.get(&user) { return Ok(*value); }
        let contrast = self.settings.contrast_level_for_user(user)?;
        lock(&self.state).contrasts.insert(user, contrast);
        Ok(contrast)
    }
}

// The one reached UiModeManagerInternal read. A future full internal client can expand this table
// at its own original consumer boundary; it shares this exact Binder service owner.
#[repr(C)]
#[allow(dead_code)] // Published through the original opaque LocalServices registration.
struct UiModeInternalTable {
    is_night_mode: unsafe extern "C" fn(*mut c_void, *mut bool) -> *mut c_void,
}
unsafe extern "C" fn internal_is_night_mode(context: *mut c_void, output: *mut bool)
    -> *mut c_void {
    let owner = &*context.cast::<Arc<UiModeManagerService>>();
    let _monitor = owner.monitor.enter();
    let state = lock(&owner.state);
    *output = (state.configuration.ui_mode & 0x20) != 0;
    std::ptr::null_mut()
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<UiModeManagerService>>()));
}
static LOCAL_TABLE: UiModeInternalTable = UiModeInternalTable { is_night_mode: internal_is_night_mode };

/// SystemService lifecycle for the original UiModeManagerService image.
pub struct UiModeLifecycle { owner: Arc<UiModeManagerService> }
impl UiModeLifecycle {
    /// Builds the service with the same Context, Settings holder and system-main Looper.
    pub fn new(context: NativeApplicationContext, settings: NativeUiModeSettingsClient,
        system_main_handler: Handler,
        system_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>) -> Self {
        Self { owner: UiModeManagerService::new(context, settings, system_main_handler, system_thread) }
    }
}
impl SystemService for UiModeLifecycle {
    fn name(&self) -> &'static str { "com.android.server.UiModeManagerService" }
    fn on_start(&self) -> std::result::Result<(), String> {
        self.owner.on_start().map_err(|error| error.to_string())
    }
    fn on_start_typed(&self) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.owner.on_start().map_err(|error| {
            SystemServicePhaseFailure::Original(original_failure(error))
        })
    }
    fn on_boot_phase(&self, phase: i32) -> std::result::Result<(), String> {
        if phase == 500 {
            return self.owner.on_phase_500().map_err(|error| error.to_string());
        }
        Ok(())
    }
    fn on_boot_phase_typed(&self, phase: i32)
        -> std::result::Result<(), SystemServicePhaseFailure> {
        if phase == 500 {
            return self.owner.on_phase_500().map_err(|error|
                SystemServicePhaseFailure::Original(original_failure(error)));
        }
        Ok(())
    }
}
