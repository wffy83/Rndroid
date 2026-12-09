// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/DisplayPowerController2.java
// Copyright (C) 2022 The Android Open Source Project

//! DisplayPowerController2 construction, display state and brightness callbacks.
#![allow(missing_docs)]
use crate::display_service::{brightness_setting::{BrightnessSetting, BrightnessSettingListener}, display_device_config::{DisplayDeviceConfig, Result, failure},
    display_state_controller::DisplayStateController, high_brightness_mode_metadata::HighBrightnessModeMetadata,
    logical_display::LogicalDisplay, proximity_state_controller::ProximityStateController,
    wakelock_controller::WakelockController};
use native_framework::native_display_manager_internal::{DisplayPowerCallbacksHandle, DisplayPowerRequest, SensorManagerReference};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor, HandlerError, CallbackFailure,
    TypedEventDispatcher, MessageOptions, uptime_millis};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, NativeContentObserverTransport};
use native_monitor_client::Monitor;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI32, Ordering}};
use std::collections::BTreeMap;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_content_settings_client::NativeDisplaySettingsClient;
use crate::display_service::{automatic_brightness_strategy::AutomaticBrightnessStrategy, brightness_event::BrightnessEvent,
    brightness_tracker::BrightnessTracker, display_device::DisplayDevice, config_resources as r};
use crate::display_service::{high_brightness_mode_controller::HighBrightnessModeController,
    brightness_throttler::BrightnessThrottler, display_brightness_controller::{DisplayBrightnessController, Changed}};
use crate::display_service::automatic_brightness_controller::AutomaticBrightnessController;

#[cfg(target_os = "android")]
mod screen_policy;

enum Event { Update(Arc<DisplayPowerController2>), BrightnessChanged(Changed),
    BrightnessSetting(Arc<DisplayPowerController2>, f32), SetAutoBrightness(Arc<DisplayPowerController2>, bool),
    ReduceBrightColors(Arc<DisplayPowerController2>),
    Stop(Arc<DisplayPowerController2>), RampDone(Arc<DisplayPowerController2>),
    StatsHbmBrightness(Arc<HighBrightnessModeController>, f32),
    BootCompleted(Arc<DisplayPowerController2>),
    #[cfg(target_os = "android")]
    ScreenUnblocked(Arc<DisplayPowerController2>, screen_policy::ScreenDirection,
        native_framework::native_handler_runtime::ObjectToken),
}
struct Dispatch;
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) { self.try_dispatch(event).expect("DPC callback failed"); }
    fn try_dispatch(&self, event: Event) -> std::result::Result<(), CallbackFailure> {
        match event { Event::Update(owner) => owner.update_power_state(), Event::BrightnessChanged(changed) => changed(),
            Event::BrightnessSetting(owner, value) => owner.handle_brightness_setting(value),
            Event::SetAutoBrightness(owner, enabled) => owner.handle_auto_brightness_mode(enabled),
            Event::ReduceBrightColors(owner) => owner.handle_reduce_bright_colors(), Event::Stop(owner) => owner.cleanup_after_stop(),
            Event::RampDone(owner) => owner.ramp_done(),
            Event::StatsHbmBrightness(controller, value) => { controller.report_brightness(value); Ok(()) }
            #[cfg(target_os = "android")]
            Event::ScreenUnblocked(owner, direction, token) => owner.on_screen_unblocked(direction, token),
            Event::BootCompleted(owner) => {
                owner.tail.get().expect("DPC constructor").boot_completed.store(true, Ordering::SeqCst);
                owner.update_power_state()
            } }
            .map_err(|error| match error.downcast::<CallbackFailure>() {
                Ok(original) => *original, Err(error) => CallbackFailure::from_boxed(error),
            })
    }
}

// Original DPC fields. Construction does not imply a completed display-power request.
#[allow(dead_code)]
pub struct DisplayPowerController2 {
    display: Arc<LogicalDisplay>,
    display_id: i32,
    sensors: SensorManagerReference,
    handler: Handler,
    config: Arc<DisplayDeviceConfig>,
    enabled: AtomicBool,
    in_transition: AtomicBool,
    internal: AtomicBool,
    lead: AtomicI32,
    followers: Mutex<BTreeMap<i32, Arc<Self>>>,
    wakelocks: Arc<WakelockController>,
    proximity: OnceCell<Arc<ProximityStateController>>,
    hbm: OnceCell<Arc<Mutex<HighBrightnessModeMetadata>>>,
    display_state: OnceCell<DisplayStateController>,
    automatic: OnceCell<Arc<AutomaticBrightnessStrategy>>,
    automatic_controller: OnceCell<Arc<AutomaticBrightnessController>>,
    construction: OnceCell<Construction>,
    hbm_controller: OnceCell<Arc<HighBrightnessModeController>>,
    throttler: OnceCell<Arc<BrightnessThrottler>>,
    brightness_controller: OnceCell<DisplayBrightnessController>,
    changed: Changed,
    monitor: Monitor,
    pending_update: Mutex<bool>,
    requests: Mutex<Requests>,
    #[cfg(target_os = "android")]
    screen_policy: Mutex<screen_policy::ScreenPolicyState>,
    cached_brightness_monitor: Monitor,
    cached_brightness: Mutex<CachedBrightness>,
    white_balance_settings: OnceCell<Arc<crate::display_service::white_balance::DisplayWhiteBalanceSettings>>,
    color: OnceCell<Arc<crate::display_service::color::ColorDisplayService>>,
    tail: OnceCell<ConstructionTail>,
    power_state: Mutex<Option<Arc<crate::display_service::display_power_state::DisplayPowerState>>>,
    color_fade_on_animator: OnceCell<native_framework::native_value_animator_client::ObjectAnimator>,
    color_fade_off_animator: OnceCell<native_framework::native_value_animator_client::ObjectAnimator>,
    ramp: OnceCell<Mutex<crate::display_service::ramp_animator::DualRampAnimator>>,
    last_stats_brightness: Mutex<f32>,
}
#[derive(Default)]
struct Requests {
    stopped: bool, pending: Option<DisplayPowerRequest>, changed: bool, ready: bool,
    current: Option<DisplayPowerRequest>,
}
#[allow(dead_code)]
struct ConstructionTail {
    nits: native_framework::ControlPoints, doze_scale: f32,
    color_fade_enabled: bool, color_fade_fades: bool, blanks_after_doze: bool, buckets_in_doze: bool,
    boot_completed: AtomicBool,
}
struct ReduceBrightColorsCallback(Arc<DisplayPowerController2>);
impl crate::display_service::color::ReduceBrightColorsCallback for ReduceBrightColorsCallback {
    fn activation_changed(&self, _active: bool, _user: bool) -> Result<()> { self.0.apply_reduce_bright_colors() }
    fn strength_changed(&self, _strength: i32) -> Result<()> { self.0.apply_reduce_bright_colors() }
}
struct BrightnessSettingCallback(std::sync::Weak<DisplayPowerController2>);
impl BrightnessSettingListener for BrightnessSettingCallback {
    fn on_brightness_changed(&self, value: f32) -> std::result::Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::from_boxed(
            failure("Unfinished Android path", "DPC brightness setting callback owner lifetime")))?;
        let when = uptime_millis();
        match owner.handler.typed(Arc::new(Dispatch)).send_at_time(
            Event::BrightnessSetting(owner, value), when, MessageOptions { what: 8, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
struct CachedBrightness { values: [f32; 5], mode: i32, reason: i32 }
impl Default for CachedBrightness {
    fn default() -> Self { Self { values: [f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::INFINITY], mode: 0, reason: 0 } }
}
#[allow(dead_code)]
struct Construction {
    tag: String,
    thermal_id: Option<Vec<u16>>,
    device: Arc<dyn DisplayDevice>,
    unique_id: String,
    stats_id: i32,
    last_event: BrightnessEvent,
    temporary_event: Mutex<BrightnessEvent>,
    battery_stats: Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>,
    settings: NativeDisplaySettingsClient,
    settings_observer_handler: Handler,
    settings_observer: Mutex<Option<ContentObserverRegistration>>,
    policy: Option<Arc<crate::native_phone_window_manager::PhoneWindowManager>>,
    blanker: crate::display_service::display_blanker::DisplayBlanker,
    context: NativeApplicationContext,
    tracker: Option<Arc<BrightnessTracker>>,
    doze: f32, dim: f32, minimum_dim_amount: f32,
    ramp_fast_decrease: f32, ramp_fast_increase: f32, ramp_slow_decrease: f32, ramp_slow_increase: f32,
    ramp_decrease_max_millis: i64, ramp_increase_max_millis: i64,
    skip_screen_on_ramp: bool,
}
impl DisplayPowerController2 {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::display_service) fn new(context: NativeApplicationContext, settings: NativeDisplaySettingsClient,
        device_config: Arc<native_device_config_system_server::SystemServerDeviceConfig>,
        callbacks: DisplayPowerCallbacksHandle, handler: &Handler,
        sensors: SensorManagerReference, display: Arc<LogicalDisplay>,
        tracker: Option<Arc<BrightnessTracker>>,
        brightness_setting: Arc<BrightnessSetting>, changed: Changed, hbm: Arc<Mutex<HighBrightnessModeMetadata>>,
        boot_completed: bool, blanker: crate::display_service::display_blanker::DisplayBlanker)
        -> Result<Arc<Self>> {
        let display_id = display.id();
        let handler = handler.create_handler(true, false);
        let device = display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
        let config = device.display_device_config()?;
        let enabled = display.is_enabled();
        let in_transition = display.in_transition();
        let info = device.display_device_info()?;
        let internal = info.lock().unwrap_or_else(|e| e.into_inner()).kind == 1;
        let wakelocks = Arc::new(WakelockController::new(display_id, callbacks));
        let owner = Arc::new(Self { display, display_id, sensors, handler, config, enabled: AtomicBool::new(enabled),
            in_transition: AtomicBool::new(in_transition), internal: AtomicBool::new(internal),
            lead: AtomicI32::new(-1), followers: Mutex::new(BTreeMap::new()), wakelocks, proximity: OnceCell::new(),
            hbm: OnceCell::new(), display_state: OnceCell::new(), automatic: OnceCell::new(),
            automatic_controller: OnceCell::new(),
            construction: OnceCell::new(), hbm_controller: OnceCell::new(), throttler: OnceCell::new(),
            brightness_controller: OnceCell::new(), changed, monitor: Monitor::new(), pending_update: Mutex::new(false),
            requests: Mutex::new(Requests::default()),
            #[cfg(target_os = "android")]
            screen_policy: Mutex::new(screen_policy::ScreenPolicyState::default()),
            cached_brightness_monitor: Monitor::new(), cached_brightness: Mutex::new(CachedBrightness::default()),
            white_balance_settings: OnceCell::new(), color: OnceCell::new(), tail: OnceCell::new(),
            power_state: Mutex::new(None), color_fade_on_animator: OnceCell::new(),
            color_fade_off_animator: OnceCell::new(), ramp: OnceCell::new(),
            last_stats_brightness: Mutex::new(0.0) });
        let weak = Arc::downgrade(&owner);
        let nudge = Arc::new(move || {
            let owner = weak.upgrade().ok_or_else(|| failure("Unfinished Android path", "DPC2 callback owner lifetime"))?;
            owner.update_power_state()
        });
        let proximity = ProximityStateController::new(owner.wakelocks.clone(), owner.config.clone(),
            &owner.handler, nudge, display_id, owner.sensors.clone())?;
        let _ = owner.proximity.set(proximity.clone());
        let _ = owner.hbm.set(hbm);
        let _ = owner.display_state.set(DisplayStateController::new(proximity));
        let automatic = AutomaticBrightnessStrategy::new(context.clone(), display_id, settings.clone())?;
        let _ = owner.automatic.set(automatic);
        let tag = format!("DisplayPowerController2[{display_id}]");
        let thermal_id = owner.display.display_info()?.thermal_brightness_id.clone();
        let device = owner.display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
        let unique_id = device.unique_id().to_owned();
        // Original String.hashCode is a runtime display identifier, not a source hash.
        let stats_id = unique_id.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
        let last_event = BrightnessEvent::new(display_id);
        let temporary_event = Mutex::new(BrightnessEvent::new(display_id));
        let battery_stats = if display_id == 0 { crate::native_battery_stats_device_idle::BatteryStatsServiceClient::get_service()? }
            else { None };
        // ContentObserver constructor retains THIS Handler; Binder transport/registration is later.
        let settings_observer_handler = owner.handler.clone();
        let policy = crate::native_phone_window_manager::PhoneWindowManager::get_local_service();
        let power = context.power_manager()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PowerManager is null")))?;
        let doze = clamp_absolute(power.brightness_constraint(4)?);
        let dim = clamp_absolute(power.brightness_constraint(3)?);
        let minimum_dim_amount = context.context_float(r::CONFIG_SCREENBRIGHTNESSMINIMUMDIMAMOUNTFLOAT)
            .map_err(crate::display_service::display_device_config::resource)?;
        let config = &owner.config.global;
        let ramp_fast_decrease = config.ramp_fast_decrease;
        let ramp_fast_increase = config.ramp_fast_increase;
        let ramp_slow_decrease = config.ramp_slow_decrease;
        let ramp_slow_increase = config.ramp_slow_increase;
        let ramp_decrease_max_millis = config.ramp_decrease_max_millis;
        let ramp_increase_max_millis = config.ramp_increase_max_millis;
        let skip_screen_on_ramp = context.context_boolean_classified(r::CONFIG_SKIPSCREENONBRIGHTNESSRAMP)
            .map_err(crate::display_service::display_device_config::resource)?;
        let _ = owner.construction.set(Construction { tag, thermal_id, device, unique_id, stats_id,
            last_event, temporary_event, battery_stats, settings, settings_observer_handler,
            settings_observer: Mutex::new(None), policy, blanker, context,
            tracker, doze, dim, minimum_dim_amount, ramp_fast_decrease, ramp_fast_increase,
            ramp_slow_decrease, ramp_slow_increase, ramp_decrease_max_millis, ramp_increase_max_millis,
            skip_screen_on_ramp });
        // Original createHbmControllerLocked: read the actual primary device and info again.
        let device = owner.display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
        let config = device.display_device_config()?;
        let token = device.display_token();
        let unique_id = device.unique_id();
        let info = device.display_device_info()?;
        let (width, height) = { let info = info.lock().unwrap_or_else(|e| e.into_inner()); (info.width, info.height) };
        let weak = Arc::downgrade(&owner);
        let changed: Changed = Arc::new(move || {
            let owner = weak.upgrade().ok_or_else(|| failure("Unfinished Android path", "DPC HBM callback lifetime"))?;
            owner.send_update_power_state()?;
            owner.post_brightness_change()?;
            Ok(())
        });
        let fields = owner.construction.get().expect("DPC input construction");
        let hbm_controller = HighBrightnessModeController::new(owner.handler.clone(), fields.context.clone(),
            width, height, token, unique_id, config, changed, owner.hbm.get().expect("DPC metadata").clone())?;
        let _ = owner.hbm_controller.set(hbm_controller);
        let device = owner.display.primary_device().ok_or_else(|| failure("NullPointerException", "primary display device"))?;
        let config = device.display_device_config()?;
        let weak = Arc::downgrade(&owner);
        let changed: Changed = Arc::new(move || {
            let owner = weak.upgrade().ok_or_else(|| failure("Unfinished Android path", "DPC thermal callback lifetime"))?;
            owner.send_update_power_state()?; owner.post_brightness_change()
        });
        let throttler = BrightnessThrottler::new(device_config, owner.handler.clone(), changed,
            fields.unique_id.clone(), owner.display.display_info()?.thermal_brightness_id.clone(), config.thermal_brightness_map())?;
        let _ = owner.throttler.set(throttler);
        // Original HandlerExecutor -> postBrightnessChangeRunnable -> DMS Runnable uses TWO
        // posts on the same DPC Handler before DMS posts the display event on its own Handler.
        let handler = owner.handler.clone(); let changed = owner.changed.clone();
        let on_change: Changed = Arc::new(move || post_change(&handler, changed.clone()));
        let brightness = DisplayBrightnessController::new(&fields.context, display_id,
            owner.display.display_info()?.brightness_default, brightness_setting, on_change,
            HandlerExecutor::new(&owner.handler))?;
        let _ = owner.brightness_controller.set(brightness);
        owner.save_brightness_info(owner.brightness_controller.get().expect("brightness controller").screen_brightness_setting());
        if display_id == 0 && fields.context.context_boolean_classified(r::CONFIG_DISPLAYWHITEBALANCEAVAILABLE)
            .map_err(crate::display_service::display_device_config::resource)? {
            let result = (|| {
                let settings = crate::display_service::white_balance::DisplayWhiteBalanceSettings::new(fields.context.clone(), &owner.handler)?;
                // Preserve the settings/listener even when factory construction throws, as
                // the original local variable has already been assigned at this point.
                let _ = owner.white_balance_settings.set(settings);
                crate::display_service::white_balance::create_controller(&fields.context, &owner.handler, &owner.sensors)
            })();
            if let Err(error) = result {
                if error.is::<crate::display_service::white_balance::FactoryException>() {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, &fields.tag,
                        &format!("failed to set up display white-balance: {error}"));
                } else { return Err(error); }
            }
            // The factory currently only completes its original caught-exception path.
            // A present color sensor fails explicitly, rather than fabricating a controller.
        }
        let nits = if let Some(nits) = &owner.config.global.mapping.nits { nits.clone() } else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, &fields.tag,
                "Screen brightness nits configuration is unavailable; falling back");
            native_framework::ControlPoints::new(&fields.context.context_numeric_float_array(r::CONFIG_SCREENBRIGHTNESSNITS, -1.0)
                .map_err(crate::display_service::display_device_config::resource)?)
        };
        if display_id == 0 {
            let color = crate::display_service::color::ColorDisplayService::get_local_service().ok_or_else(|| failure("NullPointerException", "ColorDisplayServiceInternal is null"))?;
            let _ = owner.color.set(color);
            let color = owner.color.get().expect("original ColorDisplay reference assigned before registration");
            let listener = crate::display_service::color::ReduceBrightColorsListener::new(Arc::new(ReduceBrightColorsCallback(owner.clone())));
            if color.set_reduce_listener(Some(listener)) { owner.apply_reduce_bright_colors()?; }
        }
        let mut doze_scale = 1.0;
        if owner.config.global.auto_brightness_available {
            let idle = fields.context.context_boolean_classified(r::CONFIG_ENABLEIDLESCREENBRIGHTNESSMODE)
                .map_err(crate::display_service::display_device_config::resource)?;
            let normal = crate::display_service::brightness_mapping_strategy::create(&fields.context, &owner.config, false)?;
            let idle = if idle {
                crate::display_service::brightness_mapping_strategy::create(&fields.context, &owner.config, true)?
            } else { None };
            if let Some(normal) = normal {
                doze_scale = fields.context.context_fraction(r::CONFIG_SCREENAUTOBRIGHTNESSDOZESCALEFACTOR, 1, 1)?;
                let weak = Arc::downgrade(&owner);
                let changed: Changed = Arc::new(move || {
                    if let Some(owner) = weak.upgrade() { owner.send_update_power_state()?; }
                    Ok(())
                });
                let controller = AutomaticBrightnessController::new(&fields.context, owner.config.clone(),
                    owner.sensors.clone(), owner.handler.clone(), owner.hbm_controller.get()
                        .expect("HBM constructor").clone(), changed, normal, idle)?;
                owner.brightness_controller.get().expect("brightness controller")
                    .set_automatic_controller(Some(controller.clone()))?;
                let _ = owner.automatic_controller.set(controller);
            }
        }
        let color_fade_enabled = !native_framework::native_activity_manager_framework_client::is_low_ram_device_static()?;
        let color_fade_fades = fields.context.context_boolean_classified(r::CONFIG_ANIMATESCREENLIGHTS).map_err(crate::display_service::display_device_config::resource)?;
        let blanks_after_doze = fields.context.context_boolean_classified(r::CONFIG_DISPLAYBLANKSAFTERDOZE).map_err(crate::display_service::display_device_config::resource)?;
        let buckets_in_doze = fields.context.context_boolean_classified(r::CONFIG_DISPLAYBRIGHTNESSBUCKETSINDOZE).map_err(crate::display_service::display_device_config::resource)?;
        let _ = owner.tail.set(ConstructionTail { nits, doze_scale, color_fade_enabled, color_fade_fades,
            blanks_after_doze, buckets_in_doze, boot_completed: AtomicBool::new(boot_completed) });
        // Original construction does not initialize DisplayPowerState or imply display readiness.
        // The first actual request owns that operation, not a Native constructor-only guard.
        Ok(owner)
    }
    pub(in crate::display_service) fn request_power_state(self: &Arc<Self>, request: &DisplayPowerRequest, wait: bool) -> Result<bool> {
        let _guard = self.monitor.enter();
        if self.requests.lock().unwrap_or_else(|e| e.into_inner()).stopped { return Ok(true); }
        let mut changed = self.proximity.get().expect("proximity constructor").set_pending_wait_for_negative(wait);
        let send = {
            let mut fields = self.requests.lock().unwrap_or_else(|e| e.into_inner());
            if fields.pending.as_ref().map_or(true, |pending| pending != request) {
                fields.pending = Some(*request); changed = true;
            }
            if changed {
                fields.ready = false;
                if fields.changed { false } else { fields.changed = true; true }
            } else { false }
        };
        if send { self.send_update_power_state()?; }
        Ok(self.requests.lock().unwrap_or_else(|e| e.into_inner()).ready)
    }
    pub(in crate::display_service) fn proximity_available(&self) -> bool { self.proximity.get().expect("proximity constructor").available() }
    pub(in crate::display_service) fn on_boot_completed(self: &Arc<Self>) -> Result<()> {
        let event = Event::BootCompleted(self.clone());
        let when = uptime_millis();
        match self.handler.typed(Arc::new(Dispatch)).send_at_time(
            event, when, MessageOptions { what: 13, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(Box::new(original)),
            Err(error) => Err(error.into()),
        }
    }
    pub(in crate::display_service) fn ignore_proximity(&self) -> Result<()> { self.proximity.get().expect("proximity constructor").ignore_until_changed() }
    pub(in crate::display_service) fn stop(self: &Arc<Self>) -> Result<()> {
        let _guard = self.monitor.enter();
        let followers: Vec<_> = self.followers.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        for follower in followers { self.reset_follower(follower)?; }
        let old = std::mem::take(&mut *self.followers.lock().unwrap_or_else(|e| e.into_inner()));
        drop(old);
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).stopped = true;
        match self.handler.typed(Arc::new(Dispatch)).send(Event::Stop(self.clone()),
            MessageOptions { what: 7, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}, Err(error) => return Err(error.into()),
        }
        if let Some(registration) = self.construction.get().and_then(|fields|
            fields.settings_observer.lock().unwrap_or_else(|e| e.into_inner()).take()) {
            registration.unregister().map_err(|error| failure("SettingsObserver", error.to_string()))?;
        }
        self.brightness_controller.get().expect("brightness constructor").stop();
        Ok(())
    }
    pub(in crate::display_service) fn lead(&self) -> i32 { self.lead.load(Ordering::SeqCst) }
    pub(in crate::display_service) fn add_follower(self: &Arc<Self>, follower: Arc<Self>) -> Result<()> {
        let _guard = self.monitor.enter();
        let old = self.followers.lock().unwrap_or_else(|e| e.into_inner()).insert(follower.display_id, follower);
        drop(old);
        self.send_update_power_state()
    }
    pub(in crate::display_service) fn remove_follower(&self, follower: Arc<Self>) -> Result<()> {
        let _guard = self.monitor.enter();
        let old = self.followers.lock().unwrap_or_else(|e| e.into_inner()).remove(&follower.display_id);
        drop(old);
        self.reset_follower(follower)
    }
    fn reset_follower(&self, follower: Arc<Self>) -> Result<()> {
        post_change(&self.handler, Arc::new(move || follower.set_brightness_to_follow(f32::NAN, -1.0, 0.0)))
    }
    fn set_brightness_to_follow(self: &Arc<Self>, brightness: f32, nits: f32, lux: f32) -> Result<()> {
        self.hbm_controller.get().expect("HBM constructor").ambient_lux_changed(lux)?;
        let controller = self.brightness_controller.get().expect("brightness constructor");
        let value = if nits < 0.0 { brightness } else {
            let value = controller.convert_to_float_scale(nits);
            if (0.0..=1.0).contains(&value) { value } else { brightness }
        };
        controller.set_brightness_to_follow(value);
        self.send_update_power_state()
    }
    pub(in crate::display_service) fn display_changed(self: &Arc<Self>, _hbm: Arc<Mutex<HighBrightnessModeMetadata>>, lead: i32) -> Result<()> {
        self.lead.store(lead, Ordering::SeqCst);
        let Some(device) = self.display.primary_device() else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "DisplayPowerController2",
                &format!("Display Device is null in DisplayPowerController2 for display: {}", self.display_id), None);
            return Ok(());
        };
        let _unique_id = device.unique_id();
        let _config = device.display_device_config()?;
        let _token = device.display_token();
        let _info = device.display_device_info()?;
        let enabled = self.display.is_enabled();
        let transition = self.display.in_transition();
        let internal = if let Some(primary) = self.display.primary_device() {
            let info = primary.display_device_info()?;
            let internal = info.lock().unwrap_or_else(|e| e.into_inner()).kind == 1;
            internal
        } else { false };
        let thermal = self.display.display_info()?.thermal_brightness_id.clone();
        let owner = self.clone();
        post_change(&self.handler, Arc::new(move || {
            let fields = owner.construction.get().expect("DPC constructor");
            if Arc::as_ptr(&fields.device).cast::<()>() != Arc::as_ptr(&device).cast::<()>() {
                return Err(failure("Unfinished Android path", "DPC onDisplayChanged device/config replacement"));
            }
            if fields.thermal_id != thermal {
                return Err(failure("Unfinished Android path", "DPC onDisplayChanged thermal configuration reload"));
            }
            let changed = owner.enabled.load(Ordering::SeqCst) != enabled || owner.in_transition.load(Ordering::SeqCst) != transition;
            if changed { owner.enabled.store(enabled, Ordering::SeqCst); owner.in_transition.store(transition, Ordering::SeqCst); }
            owner.internal.store(internal, Ordering::SeqCst);
            if changed { owner.update_power_state()?; }
            Ok(())
        }))
    }
    fn cleanup_after_stop(&self) -> Result<()> {
        #[cfg(target_os = "android")]
        self.finish_screen_unblocks();
        self.proximity.get().expect("proximity constructor").cleanup()?;
        if let Some(controller) = self.automatic_controller.get() { controller.stop()?; }
        self.hbm_controller.get().expect("HBM constructor").stop()?;
        self.throttler.get().expect("throttler constructor").stop()?;
        self.handler.remove_callbacks_and_messages(None)?;
        self.wakelocks.release_all()?;
        let power = self.power_state.lock().unwrap().clone();
        self.report_stats(power.as_ref().map_or(0.0, |state| state.brightness()))?;
        if let Some(state) = power {
            state.stop()?;
            *self.power_state.lock().unwrap() = None;
        }
        Ok(())
    }
    fn report_stats(&self, brightness: f32) -> Result<()> {
        let old = *self.last_stats_brightness.lock().unwrap();
        if old == brightness { return Ok(()); }
        let transition = { let _guard = self.cached_brightness_monitor.enter();
            self.cached_brightness.lock().unwrap().values[4] };
        let above = brightness > transition;
        let old_above = old > transition;
        if above || old_above {
            *self.last_stats_brightness.lock().unwrap() = brightness;
            self.handler.remove_messages(11);
            let hbm = self.hbm_controller.get().expect("HBM constructor");
            if above != old_above {
                hbm.report_brightness(brightness);
            } else {
                match self.handler.typed(Arc::new(Dispatch)).send_delayed(
                    Event::StatsHbmBrightness(hbm.clone(), brightness), 500,
                    MessageOptions { what: 11, ..MessageOptions::default() }) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Ok(()) // Original non-HBM branch does NOT update mLastStatsBrightness.
    }
    fn ramp_done(&self) -> Result<()> {
        let power = self.power_state.lock().unwrap().clone();
        if let Some(power) = power { self.report_stats(power.brightness())?; }
        Ok(())
    }
    fn animator_listener(self: &Arc<Self>) -> native_framework::native_value_animator_client::Listener {
        let owner = Arc::downgrade(self);
        native_framework::native_value_animator_client::Listener::on_end(move || {
            owner.upgrade()
                .ok_or_else(|| failure("Unfinished Android path", "DPC animator listener owner lifetime"))
                .and_then(|owner| owner.send_update_power_state())
                .map_err(CallbackFailure::from_boxed)
        })
    }
    fn initialize_animators(self: &Arc<Self>, power: Arc<crate::display_service::display_power_state::DisplayPowerState>) -> Result<()> {
        if self.tail.get().expect("DPC tail").color_fade_enabled {
            let listener = self.animator_listener();
            let on = power.color_fade_animator(&[0.0, 1.0])?;
            let _ = self.color_fade_on_animator.set(on.clone());
            on.set_duration(250)?;
            on.add_first_listener(listener.clone());
            let off = power.color_fade_animator(&[1.0, 0.0])?;
            let _ = self.color_fade_off_animator.set(off.clone());
            off.set_duration(400)?;
            off.add_first_listener(listener);
        }
        let fields = self.construction.get().expect("DPC construction");
        let mut ramp = crate::display_service::ramp_animator::DualRampAnimator::new(power)?;
        ramp.set_limits(fields.ramp_increase_max_millis, fields.ramp_decrease_max_millis);
        let weak = Arc::downgrade(self);
        ramp.set_listener(Arc::new(move || {
            let owner = weak.upgrade().ok_or_else(|| failure("Unfinished Android path", "DPC ramp listener owner lifetime"))?;
            owner.send_update_power_state()?;
            match owner.handler.typed(Arc::new(Dispatch)).send(Event::RampDone(owner.clone()),
                MessageOptions { what: 10, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()),
            }
        }));
        let _ = self.ramp.set(Mutex::new(ramp));
        Ok(())
    }
    fn note_screen_state(&self, state: i32) -> Result<()> {
        if let Some(stats) = self.construction.get().expect("DPC construction").battery_stats.as_ref() {
            stats.note_screen_state(state)?;
        }
        Ok(())
    }
    fn note_screen_brightness(&self, brightness: f32) -> Result<()> {
        if let Some(stats) = self.construction.get().expect("DPC construction").battery_stats.as_ref() {
            stats.note_screen_brightness(native_framework::native_brightness_conversion_client::float_to_int(brightness))?;
        }
        Ok(())
    }
    fn register_settings_observer(self: &Arc<Self>) -> Result<()> {
        let fields = self.construction.get().expect("DPC construction");
        let target_sdk = fields.context.application_target_sdk()
            .map_err(|error| failure("Context", error))?;
        let owner = self.clone();
        let executor = Arc::new(HandlerExecutor::new(&self.handler));
        let observer = NativeContentObserverTransport::new(allocate_content_observer_id(),
            Some(executor), Arc::new(move |change: ContentObserverChange| {
                let owner = owner.clone();
                for uri in change.uris {
                    if uri.path_segments().last().map(String::as_str) == Some("screen_brightness_mode") {
                        let _ = owner.handle_brightness_mode_change();
                    } else {
                        let _ = owner.handle_settings_change(false);
                    }
                }
            })).map_err(|error| failure("ContentObserver", error.to_string()))?;
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(|error| failure("ContentService", error.to_string()))?;
        let registration = fields.settings.register_brightness_observers(service, observer, target_sdk)
            .map_err(|error| failure("SettingsObserver", error))?;
        *fields.settings_observer.lock().unwrap_or_else(|e| e.into_inner()) = Some(registration);
        Ok(())
    }
    fn handle_settings_change(self: &Arc<Self>, _user_switch: bool) -> Result<()> {
        let controller = self.brightness_controller.get().expect("brightness controller");
        controller.set_pending(controller.screen_brightness_setting());
        self.automatic.get().expect("automatic strategy").update_pending(false)
            .map_err(|error| failure("Settings", error.to_string()))?;
        self.send_update_power_state()
    }
    fn handle_brightness_mode_change(self: &Arc<Self>) -> Result<()> {
        let fields = self.construction.get().expect("DPC construction");
        let mode = fields.settings.screen_brightness_mode()
            .map_err(|error| failure("Settings", error))?;
        let enabled = mode == 1;
        match self.handler.typed(Arc::new(Dispatch)).send_at_time(
            Event::SetAutoBrightness(self.clone(), enabled), uptime_millis(), MessageOptions { what: 1, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    fn handle_auto_brightness_mode(self: &Arc<Self>, enabled: bool) -> Result<()> {
        self.automatic.get().expect("automatic strategy").set_use_auto(enabled);
        self.update_power_state()
    }
    pub(in crate::display_service) fn screen_brightness_setting(&self) -> f32 {
        self.brightness_controller.get().expect("brightness controller").screen_brightness_setting()
    }
    pub(in crate::display_service) fn set_brightness(&self, value: f32) -> crate::display_service::display_device_config::Result<()> {
        self.brightness_controller.get().expect("brightness controller").set_brightness(value)
    }
    pub(in crate::display_service) fn set_automatic_screen_brightness_mode(&self, is_idle: bool)
        -> std::result::Result<(), CallbackFailure> {
        self.tail.get().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotConnected, "NativeBoundary: DPC2 constructor has not returned")))?;
        if let Some(controller) = self.automatic_controller.get() {
            controller.set_idle(is_idle).map_err(CallbackFailure::from_boxed)?;
        }
        Ok(())
    }
    fn handle_brightness_setting(self: &Arc<Self>, value: f32) -> Result<()> {
        if self.requests.lock().unwrap_or_else(|e| e.into_inner()).stopped { return Ok(()); }
        self.brightness_controller.get().expect("brightness controller").set_pending(value);
        self.handle_settings_change(false)
    }
    fn on_power_state_clean(self: &Arc<Self>) -> Result<()> {
        if self.requests.lock().unwrap_or_else(|e| e.into_inner()).stopped { return Ok(()); }
        #[cfg(target_os = "android")]
        if !self.report_screen_on_when_ready()? { return Ok(()); }
        {
            let mut requests = self.requests.lock().unwrap_or_else(|e| e.into_inner());
            if requests.stopped { return Ok(()); }
            requests.ready = true;
        }
        self.wakelocks.on_state_changed().map_err(|error| failure("DPC callbacks", error.to_string()))?;
        self.post_brightness_change()
    }
    fn apply_reduce_bright_colors(self: &Arc<Self>) -> Result<()> {
        match self.handler.typed(Arc::new(Dispatch)).send(Event::ReduceBrightColors(self.clone()),
            MessageOptions { what: 9, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}, Err(error) => return Err(error.into()),
        }
        self.send_update_power_state()
    }
    fn handle_reduce_bright_colors(&self) -> Result<()> {
        let Some(controller) = self.automatic_controller.get() else { return Ok(()); };
        let Some(color) = self.color.get() else { return Ok(()); };
        controller.update_reduce_bright_colors(color, &self.tail.get().expect("DPC constructor").nits)
    }
    fn send_update_power_state(self: &Arc<Self>) -> Result<()> {
        let _guard = self.monitor.enter();
        if self.requests.lock().unwrap_or_else(|e| e.into_inner()).stopped { return Ok(()); }
        let pending = *self.pending_update.lock().unwrap_or_else(|e| e.into_inner());
        if !pending {
            *self.pending_update.lock().unwrap_or_else(|e| e.into_inner()) = true;
            match self.handler.typed(Arc::new(Dispatch)).send(Event::Update(self.clone()),
                MessageOptions { what: 1, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {}, Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
    fn post_brightness_change(&self) -> Result<()> { post_change(&self.handler, self.changed.clone()) }
    pub(in crate::display_service) fn brightness_info(&self)
        -> native_framework::native_display_manager_interface::BrightnessInfo {
        let _guard = self.cached_brightness_monitor.enter();
        let cached = self.cached_brightness.lock().unwrap_or_else(|e| e.into_inner());
        native_framework::native_display_manager_interface::BrightnessInfo {
            brightness: cached.values[0],
            adjusted_brightness: cached.values[1],
            brightness_minimum: cached.values[2],
            brightness_maximum: cached.values[3],
            high_brightness_mode: cached.mode,
            high_brightness_transition_point: cached.values[4],
            brightness_max_reason: cached.reason,
        }
    }
    fn save_brightness_info(&self, brightness: f32) {
        let _guard = self.cached_brightness_monitor.enter();
        let hbm = self.hbm_controller.get().expect("HBM constructor");
        let throttler = self.throttler.get().expect("thermal constructor");
        let values = [brightness, brightness, java_min(hbm.current_minimum(), throttler.cap()),
            java_min(hbm.current_maximum(), throttler.cap()), hbm.transition_point()];
        let mut cached = self.cached_brightness.lock().unwrap_or_else(|e| e.into_inner());
        // Original checkAndSet uses !=: equal signed zeros retain the old stored bits.
        for (old, new) in cached.values.iter_mut().zip(values) { if *old != new { *old = new; } }
        cached.mode = hbm.mode(); cached.reason = throttler.reason();
    }
    fn update_power_state(self: &Arc<Self>) -> Result<()> {
        // Original trace end is NOT finally: an exception skips it.
        crate::display_service::power_trace::begin("DisplayPowerController#updatePowerState");
        self.update_power_state_internal()?;
        crate::display_service::power_trace::end();
        Ok(())
    }
    fn update_power_state_internal(self: &Arc<Self>) -> Result<()> {
        if let Some(fields) = self.construction.get() {
            *fields.temporary_event.lock().unwrap_or_else(|e| e.into_inner()) = BrightnessEvent::new(self.display_id);
        }
        let (request, first) = {
            let _guard = self.monitor.enter();
            if self.requests.lock().unwrap_or_else(|e| e.into_inner()).stopped { return Ok(()); }
            *self.pending_update.lock().unwrap_or_else(|e| e.into_inner()) = false;
            let (pending, first, changed) = {
                let fields = self.requests.lock().unwrap_or_else(|e| e.into_inner());
                let Some(pending) = fields.pending else { return Ok(()); };
                (pending, fields.current.is_none(), fields.changed)
            };
            if first || changed {
                self.requests.lock().unwrap_or_else(|e| e.into_inner()).current = Some(pending);
                self.proximity.get().expect("proximity constructor").update_pending_requests();
                let mut fields = self.requests.lock().unwrap_or_else(|e| e.into_inner());
                fields.changed = false;
                if !first { fields.ready = false; }
            }
            (self.requests.lock().unwrap_or_else(|e| e.into_inner()).current.expect("request copied"), first)
        };
        let state = self.display_state.get().expect("state constructor").update(request.policy,
            request.doze_screen_state, request.use_proximity_sensor,
            self.enabled.load(Ordering::SeqCst), self.in_transition.load(Ordering::SeqCst))?;
        if first {
            let tail = self.tail.get().expect("DPC constructor");
            let fields = self.construction.get().expect("DPC constructor");
            let color = if tail.color_fade_enabled { Some(crate::display_service::color_fade::ColorFade::new(self.display_id)) } else { None };
            let state = if self.display_id == 0 || tail.boot_completed.load(Ordering::SeqCst) { state } else { 0 };
            let power = crate::display_service::display_power_state::DisplayPowerState::new(fields.blanker.clone(), color, self.display_id, state)?;
            *self.power_state.lock().unwrap() = Some(power.clone());
            self.initialize_animators(power)?;
            // Original initialize order: state note precedes brightness note, before settings
            // listener registration and brightness-mode handling are admitted.
            self.note_screen_state(state)?;
            self.note_screen_brightness(self.power_state.lock().unwrap().as_ref()
                .expect("power state published").brightness())?;
            let listener: Arc<dyn BrightnessSettingListener> = Arc::new(BrightnessSettingCallback(Arc::downgrade(self)));
            self.brightness_controller.get().expect("brightness controller").register_listener(listener);
            self.register_settings_observer()?;
            self.handle_brightness_mode_change()?;
        }
        let fields = self.construction.get().expect("DPC construction");
        let controller = self.brightness_controller.get().expect("brightness controller");
        let brightness = controller.update_brightness(request.policy, state, fields.doze,
            request.boost_screen_brightness, request.screen_brightness_override);
        let hbm = self.hbm_controller.get().expect("HBM constructor");
        let strategy = self.automatic.get().expect("automatic strategy");
        let auto_enabled = strategy.should_use_auto();
        let auto_value = if let Some(auto) = self.automatic_controller.get() {
            let dozing = matches!(state, 3 | 4);
            let enable_sensor = auto_enabled && (state == 2 || (dozing && controller.allow_auto_while_dozing()));
            let off_sensor = auto_enabled && self.enabled.load(Ordering::SeqCst) &&
                (state == 1 || (state == 3 && !controller.allow_auto_while_dozing())) &&
                self.lead.load(Ordering::SeqCst) == -1;
            hbm.set_auto_brightness_enabled(if auto_enabled { 1 } else { 2 })?;
            auto.configure(enable_sensor, off_sensor, strategy.apply_temporary())?;
            if enable_sensor {
                auto.brightness().or_else(|| auto.screen_off_brightness()).map(|value|
                    if dozing { value * self.tail.get().expect("DPC constructor").doze_scale } else { value })
            } else { None }
        } else { None };
        let unthrottled = if brightness.brightness == -1.0 {
            0.0
        } else if (0.0..=1.0).contains(&brightness.brightness) {
            brightness.brightness
        } else {
            auto_value.unwrap_or_else(|| controller.screen_brightness_setting())
        };
        let thermal = self.throttler.get().expect("thermal constructor");
        let value = java_min(unthrottled, java_min(hbm.current_maximum(), thermal.cap()));
        hbm.brightness_changed(value, unthrottled, thermal.reason())?;
        let output = if state != 1 && hbm.mode() == 2 && request.policy != 2 &&
            !request.low_power_mode && !thermal.is_throttled() {
            hbm.hdr_brightness()
        } else { value };
        let power = self.power_state.lock().unwrap().clone().expect("power state published");
        #[cfg(target_os = "android")]
        self.update_screen_state(&power, state)?;
        #[cfg(not(target_os = "android"))]
        power.set_state(state)?;
        power.set_brightness(output, false)?;
        power.set_brightness(value, true)?;
        self.save_brightness_info(value);
        self.report_stats(output)?;
        let owner = Arc::downgrade(self);
        let clean: Arc<dyn Fn() -> Result<()> + Send + Sync> = Arc::new(move || {
            if let Some(owner) = owner.upgrade() { owner.on_power_state_clean()?; }
            Ok(())
        });
        if power.wait_until_clean(clean) { self.on_power_state_clean()?; }
        Ok(())
    }
}
impl Drop for DisplayPowerController2 {
    fn drop(&mut self) {
        // Native failed-constructor release; do not leave a DeviceConfig listener rooting a
        // controller that was never inserted into DMS. Normal DPC.stop is still pending.
        if let Some(throttler) = self.throttler.get() { if let Err(error) = throttler.stop() {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "DisplayPowerController2", &format!("Throttler release failed: {error}"));
        } }
        if let Some(hbm) = self.hbm_controller.get() {
            if let Err(error) = hbm.stop() {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "DisplayPowerController2", &format!("HBM release failed: {error}"));
            }
        }
    }
}
pub(super) fn post_change(handler: &Handler, changed: Changed) -> Result<()> {
    match handler.typed(Arc::new(Dispatch)).send(Event::BrightnessChanged(changed), MessageOptions::default()) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()),
    }
}
fn java_min(a: f32, b: f32) -> f32 {
    if a.is_nan() { a } else if a == 0.0 && b == 0.0 && b.is_sign_negative() { b }
    else if a <= b { a } else { b }
}
fn clamp_absolute(value: f32) -> f32 {
    // MathUtils.constrain retains NaN/signed zero instead of Rust min/max NaN suppression.
    value.clamp(0.0, 1.0)
}
