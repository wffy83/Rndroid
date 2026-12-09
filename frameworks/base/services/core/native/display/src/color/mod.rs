// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ColorDisplayService's pre-user/boot construction and display-power consumers.
//! The first user's setup-complete observation uses the same Settings/Content owners.
//! Tint application and the remaining Binder API are unfinished.
#![allow(missing_docs, dead_code)]
mod internal;
mod binder_service;
mod transform;
mod user_setup;
pub use internal::{ColorResult, ColorTransformController, ColorTransformControllerRef,
    WhiteBalanceListener, WhiteBalanceCallback, ReduceBrightColorsListener, ReduceBrightColorsCallback};
use crate::display_service::display_device_config::{Result, failure};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_handler_runtime::{Handler, HandlerError, MessageOptions, TypedEventDispatcher, CallbackFailure};
use native_framework::native_local_services::{self, DuplicateService, LocalService};
use native_monitor_client::Monitor;
use crate::native_system_service::{SystemService, TargetUser};
use std::sync::{Arc, Mutex, MutexGuard};
use std::collections::BTreeMap;
use binder::{binder_impl::Binder, Interface};
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
const USER_NULL: i32 = -10000;
const LOCAL_SERVICE: &str = "com.android.server.display.color.ColorDisplayService$ColorDisplayServiceInternal";
#[derive(Default)]
struct Tint { activated: Option<bool> }
impl Tint { fn active(&self) -> bool { self.activated.unwrap_or(false) } }
struct WhiteBalanceTint { tint: Tint, _monitor: Monitor, _display_manager: Option<LocalService> }
#[derive(Default)]
struct ReduceBrightColorsTint { tint: Tint, strength: i32, coefficients: [f32; 3] }
impl ReduceBrightColorsTint {
    fn adjusted_nits(&self, nits: f32) -> f32 {
        let p = self.strength as f32 / 100.0;
        ((p * p) * self.coefficients[0] + p * self.coefficients[1] + self.coefficients[2]).clamp(0.0, 1.0) * nits
    }
}
struct State {
    current_user: i32, boot_completed: bool,
    user_setup_observer: Option<Arc<user_setup::UserSetupObserver>>,
    white: WhiteBalanceTint, night: Tint, saturation: Tint, reduce: ReduceBrightColorsTint,
    white_listener: Option<WhiteBalanceListener>, reduce_listener: Option<ReduceBrightColorsListener>,
}
pub(crate) struct ColorDisplayService {
    context: NativeApplicationContext, handler: Handler, state: Mutex<State>,
    settings: NativeSettingsIntClient,
    // One immutable construction choice, before SSM can issue any user/phase callback.
    // This is an explicit diagnostic scope boundary, not tint/setup/activation state.
    core_recovery_defer_user_tint: bool,
    _cct_tint_applier_lock: Monitor,
    // Original AppSaturationController has a distinct lock and initially empty app map.
    app_saturation_lock: Monitor,
    app_saturation: Mutex<BTreeMap<String, BTreeMap<i32, AppSaturation>>>,
}
#[derive(Default)]
struct AppSaturation {
    // The original map is empty until a real setSaturationLevel consumer writes it. Retain the
    // separate calling-package levels rather than replacing the map with a full-saturation bit.
    levels: BTreeMap<String, i32>,
    controllers: Vec<ColorTransformControllerRef>,
}
enum Event { UserChanged(Arc<ColorDisplayService>, i32), SetUp }
struct Dispatch;
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) { self.try_dispatch(event).expect("ColorDisplay callback failed"); }
    fn try_dispatch(&self, event: Event) -> std::result::Result<(), CallbackFailure> {
        let result = match event {
            Event::SetUp => Err(failure("Unfinished Android path", "ColorDisplay Settings/tint setup is not paired")),
            Event::UserChanged(owner, user) => owner.user_changed(user),
        };
        result.map_err(user_setup::callback_failure)
    }
}
impl ColorDisplayService {
    pub(crate) fn get_local_service() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(LOCAL_SERVICE)
            .map(|owner| owner.downcast::<Self>().expect("ColorDisplayServiceInternal provider type"))
    }

    fn new(context: NativeApplicationContext, settings: NativeSettingsIntClient,
        core_recovery_defer_user_tint: bool) -> Result<Arc<Self>> {
        let white = WhiteBalanceTint { tint: Tint::default(), _monitor: Monitor::new(),
            _display_manager: LocalService::get("android.hardware.display.DisplayManagerInternal") };
        let handler = crate::native_display_thread::DisplayThread::process_shared()?.handler().create_handler(true, false);
        Ok(Arc::new(Self { context, handler, settings, core_recovery_defer_user_tint,
            state: Mutex::new(State { current_user: USER_NULL,
            boot_completed: false, user_setup_observer: None,
            white, night: Tint::default(), saturation: Tint::default(),
            reduce: ReduceBrightColorsTint::default(), white_listener: None, reduce_listener: None }),
            _cct_tint_applier_lock: Monitor::new(), app_saturation_lock: Monitor::new(),
            app_saturation: Mutex::new(BTreeMap::new()) }))
    }
    fn defer_user_tint_for_core_recovery(&self, entry: &str, user: i32) -> bool {
        if !self.core_recovery_defer_user_tint { return false; }
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
            "ColorDisplayService", &format!(
                "core recovery diagnosis explicitly defers ColorDisplay Settings observer/tint user lifecycle: {entry}, user={user}; normal tint/setup remains unfinished"));
        true
    }
    pub(crate) fn white_enabled(&self) -> Result<bool> {
        if lock(&self.state).current_user == USER_NULL { return Ok(false); }
        Err(failure("Unfinished Android path", "ColorDisplay current-user white-balance Settings read is not paired"))
    }
    pub(crate) fn attach_color_transform_controller(&self, package: &str, user_id: i32,
        controller: &ColorTransformControllerRef) -> Result<bool> {
        let _monitor = self.app_saturation_lock.enter();
        let mut apps = self.app_saturation.lock().map_err(|_| failure("IllegalStateException",
            "ColorDisplay AppSaturationController map poisoned"))?;
        let entry = apps.entry(package.to_owned()).or_default().entry(user_id).or_default();
        entry.controllers.retain(ColorTransformControllerRef::is_live);
        entry.controllers.push(controller.clone());
        if entry.levels.is_empty() { return Ok(false); }
        // A nonempty calling-package saturation table must apply the original grayscale matrix
        // to every live controller while holding AppSaturationController.mLock. Its writer has
        // not yet been reached; do not silently treat such a future state as full saturation.
        Err(failure("Unfinished Android path",
            "ColorDisplay nonempty AppSaturationController update is not paired"))
    }
    pub(crate) fn set_white_listener(&self, listener: Option<WhiteBalanceListener>) -> bool {
        let old = std::mem::replace(&mut lock(&self.state).white_listener, listener); drop(old);
        lock(&self.state).white.tint.active()
    }
    pub(crate) fn set_reduce_listener(&self, listener: Option<ReduceBrightColorsListener>) -> bool {
        let old = std::mem::replace(&mut lock(&self.state).reduce_listener, listener); drop(old);
        lock(&self.state).reduce.tint.active()
    }
    pub(super) fn reduce_bright_colors_curve(&self, nits: &[f32]) -> native_framework::ControlPoints {
        let state = lock(&self.state);
        if state.reduce.tint.active() {
            let adjusted: Vec<_> = nits.iter().map(|&value| state.reduce.adjusted_nits(value)).collect();
            native_framework::ControlPoints::new(&adjusted)
        } else {
            native_framework::ControlPoints::new(nits)
        }
    }
    fn send(&self, event: Event, what: i32) -> Result<()> {
        match self.handler.typed(Arc::new(Dispatch)).send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()),
        }
    }
}
pub struct ColorDisplayLifecycle { owner: Arc<ColorDisplayService>, binder: Binder<binder_service::ColorBinder> }
impl ColorDisplayLifecycle {
    pub fn new(context: NativeApplicationContext, settings: NativeSettingsIntClient,
        core_recovery_defer_user_tint: bool) -> Result<Self> {
        let owner = ColorDisplayService::new(context, settings, core_recovery_defer_user_tint)?;
        Ok(Self { binder: Binder::new(binder_service::ColorBinder(owner.clone())), owner })
    }
}
impl SystemService for ColorDisplayLifecycle {
    fn name(&self) -> &'static str { "com.android.server.display.color.ColorDisplayService" }
    fn on_start(&self) -> std::result::Result<(), String> {
        native_framework::native_framework_service_manager::add_service("color_display", self.binder.as_binder()).map_err(|e| e.to_string())?;
        if native_local_services::add_typed_service(LOCAL_SERVICE, self.owner.clone()) != 0 {
            return Err(DuplicateService.to_string());
        }
        transform::publish().map_err(|e| e.to_string())
    }
    fn on_boot_phase(&self, phase: i32) -> std::result::Result<(), String> {
        if phase >= 1000 {
            if self.owner.defer_user_tint_for_core_recovery("onBootPhase", USER_NULL) {
                return Ok(());
            }
            lock(&self.owner.state).boot_completed = true;
            let set_up = { let state = lock(&self.owner.state);
                state.current_user != USER_NULL && state.user_setup_observer.is_none() };
            if set_up {
                self.owner.send(Event::SetUp, 1).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    fn on_user_starting(&self, user: &TargetUser) -> std::result::Result<(), String> {
        if self.owner.defer_user_tint_for_core_recovery("onUserStarting", user.user_id() as i32) {
            return Ok(());
        }
        if lock(&self.owner.state).current_user == USER_NULL {
            self.owner.send(Event::UserChanged(self.owner.clone(), user.user_id() as i32), 0).map_err(|e| e.to_string())?;
        } Ok(())
    }
    fn on_user_switching(&self, _from: Option<&TargetUser>, to: &TargetUser) -> std::result::Result<(), String> {
        if self.owner.defer_user_tint_for_core_recovery("onUserSwitching", to.user_id() as i32) {
            return Ok(());
        }
        self.owner.send(Event::UserChanged(self.owner.clone(), to.user_id() as i32), 0).map_err(|e| e.to_string())
    }
    fn on_user_stopping(&self, user: &TargetUser) -> std::result::Result<(), String> {
        if self.owner.defer_user_tint_for_core_recovery("onUserStopping", user.user_id() as i32) {
            return Ok(());
        }
        if lock(&self.owner.state).current_user == user.user_id() as i32 {
            self.owner.send(Event::UserChanged(self.owner.clone(), USER_NULL), 0).map_err(|e| e.to_string())?;
        } Ok(())
    }
}
