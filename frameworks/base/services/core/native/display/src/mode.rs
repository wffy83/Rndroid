// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DMS-owned mode director: one state/lock, its original observers and votes.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::display_service::{config_resources as r, display_device_config::{DisplayDeviceConfig, Result, resource}};
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::DeviceConfigInterface;
use native_framework::native_handler_runtime::{Handler, CallbackFailure, ObjectToken};
use crate::native_statusbar::internal::UdfpsRefreshRateCallback;
use native_framework::native_biometric_interfaces::udfps_refresh_rate_callback::BnUdfpsRefreshRateRequestCallback;
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::{Arc, Weak, Mutex, MutexGuard}};
const TAG: &str = "DisplayModeDirector";
const NAMESPACE: &str = "display_manager";
type Thresholds = Option<Arc<Vec<i32>>>;
mod votes;
pub use votes::DesiredDisplayModeSpecs;
mod observers;
mod ambient_filter;
mod brightness;
mod device_config;
use votes::{Vote, VotesStorage};
use native_framework::native_display_mode::Mode;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
#[derive(Default)]
struct SettingsObserver { default_peak: f32, default_rate: f32 }
#[derive(Default)]
struct BrightnessObserver {
    low_display: Thresholds, low_ambient: Thresholds, high_display: Thresholds, high_ambient: Thresholds,
    low_rate: i32, high_rate: i32,
    sensor_type: Option<String>, sensor_name: Option<String>,
    observe_low_display: bool, observe_low_ambient: bool, observe_high_display: bool, observe_high_ambient: bool,
    sensor_manager: Option<native_framework::native_display_manager_internal::SensorManagerReference>,
    light_sensor: Option<native_framework::native_sensor_manager_reference::SensorReference>,
    registered_sensor: Option<native_framework::native_sensor_manager_reference::SensorReference>,
    listener: Option<native_framework::native_sensor_manager_reference::ListenerReference>,
    filter: Option<ambient_filter::AmbientFilter>,
    ambient_lux: f32,
    brightness: i32,
    display_state: i32,
    refresh_rate_changeable: bool,
    low_power: bool,
    last_sensor_data: f32,
    timestamp: i64,
    inject_token: native_framework::native_handler_runtime::CallbackToken,
}
#[derive(Default)]
struct HbmObserver { hdr_rate: i32, sunlight_rate: i32 }
#[derive(Default)]
struct State {
    mode_switching_type: i32,
    config: Option<Arc<DisplayDeviceConfig>>,
    settings: SettingsObserver, brightness: BrightnessObserver, hbm: HbmObserver,
    udfps_refresh_rate_enabled: std::collections::BTreeMap<i32, bool>,
    authentication_possible: std::collections::BTreeMap<i32, bool>,
    supported_modes: BTreeMap<i32, Vec<Arc<Mode>>>,
    default_modes: BTreeMap<i32, Arc<Mode>>,
    app_modes: BTreeMap<i32, Arc<Mode>>,
    app_ranges: BTreeMap<i32, native_framework::native_display_info::RefreshRateRange>,
    listener: Option<Arc<dyn DesiredDisplayModeSpecsListener>>,
    always_respect_app: bool,
}
pub(in crate::display_service) trait DesiredDisplayModeSpecsListener: Send + Sync {
    fn on_desired_display_mode_specs_changed(&self) -> std::result::Result<(), CallbackFailure>;
    fn message_identity(&self) -> ObjectToken;
}
#[derive(Clone)]
enum DirectorObjectValue {
    Desired(Arc<dyn DesiredDisplayModeSpecsListener>),
    Config(ConfigMessage),
}
#[derive(Clone)]
enum ConfigMessage {
    Peak(Option<f32>), LowThresholds(Thresholds, Thresholds), HighThresholds(Thresholds, Thresholds),
    LowRate(i32), HighRate(i32), HbmSunlight(i32), HbmHdr(i32),
}
struct DirectorObject { value: DirectorObjectValue, token: ObjectToken }
impl native_framework::native_message::RustMessageObject for DirectorObject {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> ObjectToken { self.token }
    unsafe fn to_string_utf16(&self) -> std::result::Result<Option<Vec<u16>>, CallbackFailure> {
        if let DirectorObjectValue::Config(ConfigMessage::Peak(Some(value))) = &self.value {
            return Ok(Some(native_float_client::to_string(*value).to_utf16_vec()));
        }
        // Pair arrays and the listener still lack the original Object.toString identity
        // producer. Do not fabricate a null object, Rust type name or address hash.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired original Director Message.obj toString metadata")))
    }
}
struct DirectorDispatch(Weak<DirectorInner>);
impl native_framework::native_handler_runtime_owner::RustMessageDispatcher for DirectorDispatch {
    fn class_name(&self) -> &'static str {
        "com.android.server.display.mode.DisplayModeDirector$DisplayModeDirectorHandler"
    }
    unsafe fn handle_message(&self, raw: *const std::ffi::c_void)
        -> std::result::Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        let scalars = native_framework::native_message::native_message_scalars(raw);
        let owner = DisplayModeDirector::from_inner(self.0.upgrade().expect("same queued Director source"));
        let result = match scalars.what {
            4 => owner.config_changed(ConfigMessage::LowRate(scalars.arg1)).map_err(callback_error),
            5 => owner.config_changed(ConfigMessage::HighRate(scalars.arg1)).map_err(callback_error),
            7 => owner.config_changed(ConfigMessage::HbmSunlight(scalars.arg1)).map_err(callback_error),
            8 => owner.config_changed(ConfigMessage::HbmHdr(scalars.arg1)).map_err(callback_error),
            3 if native_framework::native_message::rust_object(raw).is_none() =>
                owner.config_changed(ConfigMessage::Peak(None)).map_err(callback_error),
            1 | 2 | 3 | 6 => {
                let object = native_framework::native_message::rust_object(raw).expect("original non-null Director object");
                let object = object.as_any().downcast_ref::<DirectorObject>().expect("same Director message field issuer");
                match &object.value {
                    DirectorObjectValue::Desired(listener) => listener.on_desired_display_mode_specs_changed(),
                    DirectorObjectValue::Config(change) => owner.config_changed(change.clone()).map_err(callback_error),
                }
            },
            _ => Ok(()),
        };
        result.map_err(|original| native_framework::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
            original.into_owned_handle()))
    }
}
struct LightInject { owner: DisplayModeDirector, token: native_framework::native_handler_runtime::CallbackToken }
impl native_framework::native_message::RustMessageCallback for LightInject {
    fn identity(&self) -> native_framework::native_handler_runtime::CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> std::result::Result<(), CallbackFailure> {
        self.owner.inject_sensor_data().map_err(callback_error)
    }
}
struct SkinWork {
    task: Mutex<Option<Box<dyn FnOnce() -> Result<()> + Send>>>,
    token: native_framework::native_handler_runtime::CallbackToken,
}
impl native_framework::native_message::RustMessageCallback for SkinWork {
    fn identity(&self) -> native_framework::native_handler_runtime::CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> std::result::Result<(), CallbackFailure> {
        let task = lock(&self.task).take().expect("same posted Runnable executes once");
        task().map_err(callback_error)
    }
}
impl DisplayModeDirector {
    fn message_handler(&self) -> Handler {
        unsafe {
            Handler::from_owned_native_handle(native_framework::native_handler_runtime_owner::handler_with_source_lease(
                self._handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(self.inner.clone())))
        }
    }
    fn send_message(&self, what: i32, arg1: i32, object: Option<DirectorObject>) -> Result<()> {
        let message = native_framework::native_message::ObtainedMessage::obtain();
        message.set_what(what).set_arg1(arg1);
        message.set_rust_object(object.map(|object|
            Arc::new(object) as Arc<dyn native_framework::native_message::RustMessageObject>));
        message.send_delayed(self.message_handler(), 0)?;
        Ok(()) // Original sendToTarget ignores a false queue-admission result.
    }
}
// Same original Director mLock/state allocation, retained by its concrete inner observer.
// The Director does not retain StatusBar, so publication creates no backreference cycle.
struct UdfpsObserver {
    owner: Weak<DirectorInner>,
}
impl binder::Interface for UdfpsObserver {}
impl UdfpsRefreshRateCallback for UdfpsObserver {
    fn on_request_enabled(&self, display: i32) -> std::result::Result<(), CallbackFailure> {
        self.request(display, true, false)
    }
    fn on_request_disabled(&self, display: i32) -> std::result::Result<(), CallbackFailure> {
        self.request(display, false, false)
    }
    fn on_authentication_possible(&self, display: i32, possible: bool) -> std::result::Result<(), CallbackFailure> {
        self.request(display, possible, true)
    }
}
impl UdfpsObserver {
    fn request(&self, display: i32, enabled: bool, authentication: bool)
        -> std::result::Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().expect("published DMS LocalService retains its Director");
        let director = DisplayModeDirector::from_inner(owner);
        let _monitor = director.monitor.enter();
        {
            let mut state = lock(&director.state);
            if authentication { state.authentication_possible.insert(display, enabled); }
            else { state.udfps_refresh_rate_enabled.insert(display, enabled); }
        }
        let vote = if enabled {
            let modes = lock(&director.state).supported_modes.get(&display).cloned().ok_or_else(||
                native_framework::native_throwable_sdk::null_pointer_message(Some(
                    &"Attempt to get length of null array".to_utf16_vec())))?;
            let mut maximum = 0.0;
            for mode in modes { if mode.refresh_rate() > maximum { maximum = mode.refresh_rate(); } }
            Some(Vote::physical(maximum, maximum))
        } else { None };
        director.update_vote(display, if authentication { 8 } else { 14 }, vote).map_err(callback_error)
    }
}
#[derive(Clone)]
pub struct DisplayModeDirector { inner: Arc<DirectorInner> }
// Same logical Director allocation. The outward wrapper is a reference, not another director,
// mode map or observer authority. Resident observer backreferences target this allocation.
#[doc(hidden)]
pub struct DirectorInner {
    self_reference: Weak<Self>,
    context: NativeApplicationContext,
    device_config: Arc<native_device_config_system_server::SystemServerDeviceConfig>,
    settings: native_framework::native_content_settings_client::NativeDisplaySettingsClient,
    monitor: Arc<Monitor>,
    // Independent async Director Handler, same passed display Looper. The three original
    // display/settings/brightness observers retain the incoming Handler, not this Handler.
    _handler: Handler,
    _observer_handler: Handler,
    // SkinThermal and Hbm retain the SAME shared android.bg Handler identity.
    _skin_handler: Handler, _hbm_handler: Handler,
    supports_frame_rate_override: bool,
    state: Arc<Mutex<State>>,
    udfps_observer: binder::Strong<dyn UdfpsRefreshRateCallback>,
    votes: VotesStorage,
    observers: observers::Observers,
}
impl std::ops::Deref for DisplayModeDirector {
    type Target = DirectorInner;
    fn deref(&self) -> &Self::Target { &self.inner }
}
impl DisplayModeDirector {
    /// Original onBootCompleted only starts this observer. Do not call start() or
    /// synthesize supported modes, votes, sensors or a connected SystemUI recipient.
    pub fn on_boot_completed(&self) -> Result<()> {
        let Some(status_bar) = crate::native_statusbar::internal::get() else { return Ok(()); };
        let ignore = self.context.context_boolean_classified(r::CONFIG_IGNOREUDFPSVOTE)
            .map_err(|error| Box::new(error.into_callback_failure()) as Box<dyn std::error::Error + Send + Sync>)?;
        if !ignore { status_bar.set_udfps_refresh_rate_callback(self.udfps_observer.clone())?; }
        Ok(())
    }
    /// Original AppRequestObserver, including the same empty maps before start().
    pub fn set_app_request(&self, display: i32, mode_id: i32, minimum: f32, maximum: f32) -> Result<()> {
        let _guard = self.monitor.enter();
        let requested = lock(&self.state).supported_modes.get(&display)
            .and_then(|modes| modes.iter().find(|mode| mode.id() == mode_id)).cloned();
        let old = lock(&self.state).app_modes.get(&display).cloned();
        if old != requested {
            {
                let mut state = lock(&self.state);
                match &requested { Some(mode) => { state.app_modes.insert(display, mode.clone()); },
                    None => { state.app_modes.remove(&display); } }
            }
            self.update_vote(display, 5, requested.as_ref().map(|mode| Vote::base_rate(mode.refresh_rate())))?;
            self.update_vote(display, 6, requested.as_ref().map(|mode| Vote::size(mode.width(), mode.height())))?;
        }
        let mut range = None;
        if minimum > 0.0 || maximum > 0.0 {
            let value = native_framework::native_display_info::RefreshRateRange::new(minimum,
                if maximum > 0.0 { maximum } else { f32::INFINITY });
            if value.min != 0.0 || value.max != 0.0 { range = Some(value); }
        }
        if lock(&self.state).app_ranges.get(&display).copied() != range {
            {
                let mut state = lock(&self.state);
                match range { Some(value) => { state.app_ranges.insert(display, value); },
                    None => { state.app_ranges.remove(&display); } }
            }
            self.update_vote(display, 4, range.map(|value| Vote::render(value.min, value.max)))?;
        }
        Ok(())
    }
    pub fn new(context: NativeApplicationContext, handler: &Handler,
        device_config: Arc<native_device_config_system_server::SystemServerDeviceConfig>,
        settings_client: native_framework::native_content_settings_client::NativeDisplaySettingsClient) -> Result<Self> {
        // Constructor does not read DeviceConfig or register any observers.
        let settings = SettingsObserver {
            default_peak: context.context_integer(r::CONFIG_DEFAULTPEAKREFRESHRATE)? as f32,
            default_rate: context.context_integer(r::CONFIG_DEFAULTREFRESHRATE)? as f32,
        };
        let mut brightness = BrightnessObserver {
            high_rate: context.context_integer(r::CONFIG_FIXEDREFRESHRATEINHIGHZONE)?,
            brightness: -1, ambient_lux: -1.0,
            ..BrightnessObserver::default()
        };
        brightness.low_rate = context.context_integer(r::CONFIG_DEFAULTREFRESHRATEINZONE)?;
        brightness.low_display = resource_thresholds(&context, r::CONFIG_BRIGHTNESSTHRESHOLDSOFPEAKREFRESHRATE)?;
        brightness.low_ambient = resource_thresholds(&context, r::CONFIG_AMBIENTTHRESHOLDSOFPEAKREFRESHRATE)?;
        validate_thresholds(&brightness.low_display, &brightness.low_ambient, false)?;
        brightness.high_display = resource_thresholds(&context, r::CONFIG_HIGHDISPLAYBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE)?;
        brightness.high_ambient = resource_thresholds(&context, r::CONFIG_HIGHAMBIENTBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE)?;
        validate_thresholds(&brightness.high_display, &brightness.high_ambient, true)?;
        // Preserve the additional constructor read AFTER updateBlockingZoneThresholds.
        brightness.high_rate = context.context_integer(r::CONFIG_FIXEDREFRESHRATEINHIGHZONE)?;
        let skin_handler = BackgroundThread::process_shared()?.handler();
        let hbm_handler = BackgroundThread::process_shared()?.handler();
        // SurfaceFlingerProperties' generated Java sysprop parser accepts only 1/0/true/false,
        // case-insensitively, unlike SystemProperties.getBoolean's broader native spellings.
        let property = native_framework::native_system_properties::get("ro.surface_flinger.enable_frame_rate_override")?;
        let supports_frame_rate_override = !(property == "0" || property.eq_ignore_ascii_case("false"));
        let monitor = Arc::new(Monitor::new());
        let state = Arc::new(Mutex::new(State { mode_switching_type: 1, config: None, settings,
            brightness, hbm: HbmObserver::default(), ..State::default() }));
        Ok(Self { inner: Arc::new_cyclic(|self_reference| DirectorInner {
            self_reference: self_reference.clone(), context, device_config, settings: settings_client,
            monitor, _handler: unsafe { Handler::from_owned_native_handle(
                native_framework::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                    handler.queue().into_owned_native_handle(), true, Arc::new(DirectorDispatch(self_reference.clone())))) },
            _observer_handler: handler.clone(), _skin_handler: skin_handler, _hbm_handler: hbm_handler,
            supports_frame_rate_override, state,
            udfps_observer: BnUdfpsRefreshRateRequestCallback::new_binder(
                UdfpsObserver { owner: self_reference.clone() }, binder::BinderFeatures::default()),
            votes: VotesStorage::new(),
            observers: observers::Observers::new() }) })
    }
    fn from_inner(inner: Arc<DirectorInner>) -> Self { Self { inner } }
    fn notify_specs(&self) -> Result<()> {
        let _monitor = self.monitor.enter();
        let listener = lock(&self.state).listener.clone();
        if let Some(listener) = listener {
            if !self._handler.has_messages(1, None) {
                let token = listener.message_identity();
                self.send_message(1, 0, Some(DirectorObject { value: DirectorObjectValue::Desired(listener), token }))?;
            }
        }
        Ok(())
    }
    fn update_vote(&self, display: i32, priority: i32, vote: Option<Vote>) -> Result<()> {
        if self.votes.update(display, priority, vote) { self.notify_specs()?; }
        Ok(())
    }
    pub(in crate::display_service) fn set_desired_display_mode_specs_listener(&self,
        listener: Option<Arc<dyn DesiredDisplayModeSpecsListener>>) {
        let _monitor = self.monitor.enter();
        lock(&self.state).listener = listener;
    }
    pub(in crate::display_service) fn desired_display_mode_specs(&self, display: i32) -> DesiredDisplayModeSpecs {
        let _monitor = self.monitor.enter();
        let votes = self.votes.get(display);
        let state = lock(&self.state);
        votes::select(display, state.supported_modes.get(&display).map(Vec::as_slice),
            state.default_modes.get(&display), &votes, state.mode_switching_type,
            state.always_respect_app, self.supports_frame_rate_override)
    }
    pub fn supports_frame_rate_override(&self) -> bool { self.supports_frame_rate_override }
    /// Original live mModeSwitchingType read under DisplayModeDirector.mLock.
    /// Its settings/start writers remain with this director, never with WMS.
    pub fn mode_switching_type(&self) -> i32 {
        let _guard = self.monitor.enter();
        lock(&self.state).mode_switching_type
    }

    /// Original added/swapped default logical-display configuration update.
    pub fn default_display_device_updated_before_start(&self, config: Option<Arc<DisplayDeviceConfig>>) -> Result<()> {
        let _guard = self.monitor.enter();
        lock(&self.state).config = config.clone();
        // Each assignment occurs at the original point. A later exception leaves earlier
        // accepted fields in place, not an atomically swapped synthetic configuration.
        let peak = device_config_exception(self.device_config.get_float(
            NAMESPACE, "peak_refresh_rate_default", -1.0))?.filter(|value| *value != -1.0);
        let peak = match peak { Some(value) => value, None => self.integer(&config,
            r::CONFIG_DEFAULTPEAKREFRESHRATE, |v| v.global.default_peak_refresh_rate)? as f32 };
        lock(&self.state).settings.default_peak = peak;
        let rate = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATE, |v| v.global.default_refresh_rate)?;
        lock(&self.state).settings.default_rate = rate as f32;

        let high = self.integer(&config, r::CONFIG_FIXEDREFRESHRATEINHIGHZONE, |v| v.global.higher_zone.refresh_rate)?;
        let high = device_config_exception(self.device_config.get_int(
            NAMESPACE, "refresh_rate_in_high_zone", high))?.unwrap_or(high);
        lock(&self.state).brightness.high_rate = high;
        let low = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINZONE, |v| v.global.lower_zone.refresh_rate)?;
        let low = device_config_exception(self.device_config.get_int(
            NAMESPACE, "refresh_rate_in_zone", low))?.unwrap_or(low);
        lock(&self.state).brightness.low_rate = low;
        let thresholds = self.thresholds(&config, "peak_refresh_rate_brightness_thresholds",
            r::CONFIG_BRIGHTNESSTHRESHOLDSOFPEAKREFRESHRATE, |v| v.global.lower_zone.display.clone())?;
        lock(&self.state).brightness.low_display = thresholds;
        let thresholds = self.thresholds(&config, "peak_refresh_rate_ambient_thresholds",
            r::CONFIG_AMBIENTTHRESHOLDSOFPEAKREFRESHRATE, |v| v.global.lower_zone.ambient.clone())?;
        lock(&self.state).brightness.low_ambient = thresholds;
        { let state = lock(&self.state); validate_thresholds(&state.brightness.low_display, &state.brightness.low_ambient, false)?; }
        let thresholds = self.thresholds(&config, "fixed_refresh_rate_high_display_brightness_thresholds",
            r::CONFIG_HIGHDISPLAYBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE, |v| v.global.higher_zone.display.clone())?;
        lock(&self.state).brightness.high_display = thresholds;
        let thresholds = self.thresholds(&config, "fixed_refresh_rate_high_ambient_brightness_thresholds",
            r::CONFIG_HIGHAMBIENTBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE, |v| v.global.higher_zone.ambient.clone())?;
        lock(&self.state).brightness.high_ambient = thresholds;
        { let state = lock(&self.state); validate_thresholds(&state.brightness.high_display, &state.brightness.high_ambient, true)?; }

        if let Some(config) = &config {
            let mut state = lock(&self.state);
            state.brightness.sensor_type = Some(config.global.ambient_sensor_type.clone());
            state.brightness.sensor_name = Some(config.global.ambient_sensor_name.clone());
        } else {
            let needs_resource = { let state = lock(&self.state);
                state.brightness.sensor_name.is_none() && state.brightness.sensor_type.is_none() };
            if needs_resource {
                let sensor_type = self.context.context_string_classified(r::CONFIG_DISPLAYLIGHTSENSORTYPE).map_err(resource)?;
                let mut state = lock(&self.state);
                state.brightness.sensor_type = Some(sensor_type);
                state.brightness.sensor_name = Some(String::new());
            }
        }
        self.brightness_restart()?;
        let hdr = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINHBMHDR, |v| v.global.default_refresh_rate_hbm_hdr)?;
        let hdr = self.hbm_rate("refresh_rate_in_hbm_hdr", hdr)?;
        lock(&self.state).hbm.hdr_rate = hdr;
        let sunlight = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINHBMSUNLIGHT, |v| v.global.default_refresh_rate_hbm_sunlight)?;
        let sunlight = self.hbm_rate("refresh_rate_in_hbm_sunlight", sunlight)?;
        lock(&self.state).hbm.sunlight_rate = sunlight;
        Ok(())
    }
    fn integer(&self, config: &Option<Arc<DisplayDeviceConfig>>, id: u32,
        read: impl FnOnce(&DisplayDeviceConfig) -> i32) -> Result<i32> {
        match config { Some(config) => Ok(read(config)), None => self.context.context_integer(id).map_err(Into::into) }
    }
    fn hbm_rate(&self, name: &str, default: i32) -> Result<i32> {
        match self.device_config.get_int(NAMESPACE, name, default) {
            Ok(value) => Ok(value),
            Err(error) if native_framework::native_binder_death::failure::parcel_catch_membership(
                &error) == Some(native_throwable_text_abi::CatchMembership::NullPointer) => Ok(default),
            Err(error) => Err(device_config_failure(error)),
        }
    }
    fn thresholds(&self, config: &Option<Arc<DisplayDeviceConfig>>, name: &str, id: u32,
        read: impl FnOnce(&DisplayDeviceConfig) -> Arc<Vec<i32>>) -> Result<Thresholds> {
        if let Some(Some(value)) = device_config_exception(self.device_config.get_string(NAMESPACE, name))? {
            if let Some(array) = parse_int_array(&value)? { return Ok(Some(Arc::new(array))); }
        }
        match config { Some(config) => Ok(Some(read(config))), None => resource_thresholds(&self.context, id) }
    }
}
// Original Callable catch(Exception), not Error or an unclassified Native diagnostic.
// Membership is read from the same producer; no class is inferred from a Status code/text.
fn device_config_exception<T>(result: binder::Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            let original = native_framework::native_binder_death::failure::status_to_callback_failure(error);
            if native_framework::native_throwable_sdk::is_exception(&original) { Ok(None) }
            else { Err(Box::new(original)) }
        },
    }
}
fn device_config_failure(error: binder::Status) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(native_framework::native_binder_death::failure::status_to_callback_failure(error))
}
pub(in crate::display_service) fn callback_error(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    match error.downcast::<CallbackFailure>() { Ok(original) => *original,
        Err(original) => CallbackFailure::from_boxed(original) }
}
fn resource_thresholds(context: &NativeApplicationContext, id: u32) -> Result<Thresholds> {
    match context.context_int_array(id) {
        Ok(values) => Ok(Some(Arc::new(values))),
        Err(error) => {
            let original = error.into_callback_failure();
            // Original loadBrightnessThresholds catches Exception, not Error or an
            // opaque Native protocol failure. The same Resources Throwable is printed.
            if !native_framework::native_throwable_sdk::is_exception(&original) {
                return Err(Box::new(original));
            }
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                "Unexpectedly failed to load display brightness threshold");
            native_framework::native_throwable_sdk::print_callback_failure(&original)?;
            Ok(None)
        }
    }
}
fn validate_thresholds(display: &Thresholds, ambient: &Thresholds, high: bool) -> Result<()> {
    let display = display.as_ref().ok_or_else(null_array)?;
    let ambient = ambient.as_ref().ok_or_else(null_array)?;
    if display.len() != ambient.len() {
        let zone = if high { "high" } else { "low" };
        return Err(Box::new(native_framework::native_throwable_sdk::runtime_exception_message(Some(
            &format!("display {zone} brightness threshold array and ambient brightness threshold array have different length: displayBrightnessThresholds={display:?}, ambientBrightnessThresholds={ambient:?}")
                .to_utf16_vec()))));
    }
    Ok(())
}
fn null_array() -> CallbackFailure {
    native_framework::native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to get length of null array".to_utf16_vec()))
}
fn has_valid(values: &Thresholds) -> Result<bool> {
    Ok(values.as_ref().ok_or_else(null_array)?.iter().any(|value| *value >= 0))
}
fn parse_int_array(value: &str) -> Result<Option<Vec<i32>>> {
    // String.split(",") drops trailing empty strings, except the empty input itself.
    let items: Vec<_> = if value.is_empty() { vec![""] } else { value.split(',').collect() };
    let mut length = items.len();
    if !value.is_empty() { while length > 0 && items[length - 1].is_empty() { length -= 1; } }
    let mut output = Vec::with_capacity(length);
    for item in &items[..length] {
        let number = match native_integer::parse_int(Some(&item.to_utf16_vec())) {
            Ok(number) => number,
            Err(original) => {
                if native_framework::native_throwable_sdk::catch_membership(&original)
                    != Some(native_throwable_text_abi::CatchMembership::NumberFormat) { return Err(Box::new(original)); }
                let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                    .expect("original NumberFormatException has its readout");
                unsafe { native_framework::native_log_output::write_exception_utf16(3, 6,
                    &TAG.to_utf16_vec(),
                    &format!("Incorrect format for array: '{value}'").to_utf16_vec(), readout) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                return Ok(None);
            }
        };
        output.push(number);
    }
    Ok(Some(output))
}
