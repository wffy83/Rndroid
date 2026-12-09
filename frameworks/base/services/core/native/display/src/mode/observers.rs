// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Director observer initialization and callback ingress. Queries are made outside
//! Director.mLock; each observer keeps its original separate monitor and Handler identity.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentUri, NativeContentObserverTransport};
use native_framework::native_display_manager_client::DisplayListener;
use native_framework::native_display_manager_global::get_display_info;
use native_framework::native_context_impl::NativeContextDisplayManager;
use native_framework::native_display_info::{DisplayInfo, ThermalRefreshRates};
use crate::display_service::local_service::DisplayManagerInternal;
use native_framework::native_display_manager_internal::SensorManagerReference;
use native_framework::native_handler_runtime::HandlerExecutor;
use native_framework::native_thermal_service_interface::{ThermalEventListener, Temperature,
    BnThermalEventListener, ThermalServiceBinder};
use binder::{BinderFeatures, FromIBinder, Interface};

struct ProximityState {
    manager: Option<NativeContextDisplayManager>,
    internal: Option<Arc<DisplayManagerInternal>>,
    active: bool,
    dozing: BTreeMap<i32, bool>,
}
pub(super) struct HbmState {
    internal: Option<Arc<DisplayManagerInternal>>,
    pub(super) modes: BTreeMap<i32, i32>, active: BTreeMap<i32, bool>,
}
struct SkinState { status: i32, maps: BTreeMap<i32, ThermalRefreshRates> }
pub(super) struct Observers {
    settings: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    pub(super) device_config: Mutex<Option<native_device_config_read::NativeDeviceConfigListenerRegistration>>,
    proximity_monitor: Monitor,
    proximity: Mutex<ProximityState>,
    pub(super) hbm: Mutex<HbmState>,
    skin_monitor: Monitor,
    skin: Mutex<SkinState>,
}
impl Observers {
    pub(super) fn new() -> Self {
        Self { settings: Mutex::new(None), device_config: Mutex::new(None),
            proximity_monitor: Monitor::new(), proximity: Mutex::new(ProximityState {
                manager: None, internal: None, active: false, dozing: BTreeMap::new() }),
            hbm: Mutex::new(HbmState { internal: None, modes: BTreeMap::new(), active: BTreeMap::new() }),
            skin_monitor: Monitor::new(), skin: Mutex::new(SkinState { status: -1, maps: BTreeMap::new() }) }
    }
}
#[derive(Clone, Copy)]
pub(super) enum DisplayObserverKind { Modes, Brightness, Proximity, Hbm, Skin }
struct DisplayObserver {
    owner: Weak<DirectorInner>,
    kind: DisplayObserverKind,
}
impl DisplayListener for DisplayObserver {
    fn on_display_added(&self, id: i32) -> std::result::Result<(), CallbackFailure> { self.event(id, 1) }
    fn on_display_changed(&self, id: i32) -> std::result::Result<(), CallbackFailure> { self.event(id, 2) }
    fn on_display_removed(&self, id: i32) -> std::result::Result<(), CallbackFailure> { self.event(id, 3) }
}
impl DisplayObserver {
    fn event(&self, id: i32, event: i32) -> std::result::Result<(), CallbackFailure> {
        let inner = self.owner.upgrade().expect("published DMS retains its Director observers");
        let owner = DisplayModeDirector::from_inner(inner);
        match self.kind {
            DisplayObserverKind::Modes => owner.mode_display_event(id, event),
            DisplayObserverKind::Brightness => owner.brightness_display_event(id, event),
            DisplayObserverKind::Proximity => owner.proximity_display_event(id, event),
            DisplayObserverKind::Hbm => owner.hbm_display_event(id, event),
            DisplayObserverKind::Skin => owner.skin_display_event(id, event),
        }.map_err(callback_error)
    }
}
struct ProximityListener(Weak<DirectorInner>);
impl crate::sensor_service::ProximityActiveListener for ProximityListener {
    fn on_proximity_active(&self, active: bool) -> std::result::Result<(), CallbackFailure> {
        let owner = DisplayModeDirector::from_inner(self.0.upgrade().expect("published Director"));
        let _monitor = owner.observers.proximity_monitor.enter();
        if lock(&owner.observers.proximity).active != active {
            lock(&owner.observers.proximity).active = active;
            owner.recalculate_proximity().map_err(callback_error)?;
        }
        Ok(())
    }
}
struct SkinListener(Weak<DirectorInner>);
impl Interface for SkinListener {}
impl ThermalEventListener for SkinListener {
    fn notify_throttling(&self, temperature: Option<&Temperature>) -> binder::Result<()> {
        let temperature = temperature.ok_or_else(|| native_framework::native_binder_death::failure::callback_failure_to_status(
            native_framework::native_throwable_sdk::null_pointer_message(Some(
                &"Attempt to invoke virtual method 'int android.os.Temperature.getStatus()' on a null object reference"
                    .to_utf16_vec()))))?;
        let owner = DisplayModeDirector::from_inner(self.0.upgrade().expect("published Director"));
        let status = temperature.status();
        let _monitor = owner.observers.skin_monitor.enter();
        if lock(&owner.observers.skin).status == status { return Ok(()); }
        lock(&owner.observers.skin).status = status;
        let target = owner.clone();
        owner.post_skin(move || target.update_skin_votes()).map_err(|error|
            native_framework::native_binder_death::failure::callback_failure_to_status(callback_error(error)))
    }
}
impl DisplayModeDirector {
    /// Original six observe calls, in order, followed by the one asynchronous notification.
    /// Earlier registrations/field mutations are not rolled back if a later observer throws.
    pub(in crate::display_service) fn start(&self, sensors: Option<SensorManagerReference>) -> Result<()> {
        self.observe_settings()?;
        self.observe_displays()?;
        self.observe_brightness(sensors)?;
        self.observe_proximity()?;
        self.observe_hbm()?;
        self.observe_skin()?;
        self.notify_specs()
    }
    pub(super) fn register_display_observer(&self, kind: DisplayObserverKind, handler: &Handler, mask: i64) -> Result<()> {
        let global = self.context.display_manager()?.retained_global()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        global.register_display_listener(Arc::new(DisplayObserver {
            owner: self.self_reference.clone(), kind }), Some(handler), mask)?;
        Ok(())
    }
    fn displays(&self) -> Result<Vec<native_framework::native_display_client::Display>> {
        Ok(self.context.display_manager()?.get_displays_including_disabled()?)
    }
    fn display_info(&self, id: i32) -> Result<Option<DisplayInfo>> {
        let Some(display) = self.context.display_manager()?.get_display(id)? else { return Ok(None); };
        let mut info = DisplayInfo::default();
        Ok(get_display_info(&display, &mut info)?.then_some(info))
    }
    pub(super) fn brightness_info(&self, id: i32)
        -> Result<Option<native_framework::native_display_manager_interface::BrightnessInfo>> {
        // Injector first obtains the original Display. A genuinely absent display never
        // issues the subsequent Binder brightness query.
        if self.context.display_manager()?.get_display(id)?.is_none() { return Ok(None); }
        let global = self.context.display_manager()?.retained_global()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        Ok(global.brightness_info(id)?)
    }
    fn observe_settings(&self) -> Result<()> {
        let resolver = self.context.content_resolver()?;
        let service = native_framework::native_content_adapter::framework_content_service()?;
        let weak = self.self_reference.clone();
        let factory = Arc::new(move || {
            let owner = DisplayModeDirector::from_inner(weak.upgrade().expect("DMS Director process root"));
            Ok(Arc::new(move |change: ContentObserverChange| owner.settings_changed(change).map_err(callback_error))
                as Arc<native_framework::native_content_runtime::FallibleContentObserverCallback>)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            allocate_content_observer_id(), HandlerExecutor::new(&self._observer_handler), factory)?;
        *lock(&self.observers.settings) = Some(observer.clone());
        let target_sdk = self.context.application_target_sdk()?;
        for (table, name, user) in [("system", "peak_refresh_rate", 0), ("system", "min_refresh_rate", 0),
            ("global", "low_power", 0), ("secure", "match_content_frame_rate", resolver.context_user_id())] {
            let uri = ContentUri::parse(&format!("content://settings/{table}/{name}"))?;
            resolver.register_retained_content_observer(&service, &uri, false,
                observer.clone(), user, target_sdk)?;
        }
        let peak = self.device_config.get_float(NAMESPACE, "peak_refresh_rate_default", -1.0)
            .map_err(device_config_failure)?;
        if peak != -1.0 { lock(&self.state).settings.default_peak = peak; }
        let _monitor = self.monitor.enter();
        self.refresh_rate_settings()?;
        self.low_power_setting()?;
        self.switching_setting()
    }
    fn settings_changed(&self, change: ContentObserverChange) -> Result<()> {
        let _monitor = self.monitor.enter();
        for uri in change.uris {
            // Original Uri.equals compares the complete URI, never just its last path.
            if uri == ContentUri::parse("content://settings/system/peak_refresh_rate")?
                || uri == ContentUri::parse("content://settings/system/min_refresh_rate")? {
                self.refresh_rate_settings()?;
            } else if uri == ContentUri::parse("content://settings/global/low_power")? {
                self.low_power_setting()?;
            } else if uri == ContentUri::parse("content://settings/secure/match_content_frame_rate")? {
                self.switching_setting()?;
            }
        }
        Ok(())
    }
    fn scalar_settings(&self) -> Result<native_framework::native_content_settings_client::NativeSettingsIntClient> {
        Ok(native_framework::native_content_settings_client::NativeSettingsIntClient::from_resolver(
            self.context.content_resolver()?))
    }
    pub(super) fn refresh_rate_settings(&self) -> Result<()> {
        let user = self.context.content_resolver()?.context_user_id();
        let minimum = self.settings.system_float_for_user("min_refresh_rate", 0.0, user)?;
        let default_peak = lock(&self.state).settings.default_peak;
        let peak = self.settings.system_float_for_user("peak_refresh_rate", default_peak, user)?;
        let default = lock(&self.state).settings.default_rate;
        self.update_vote(-1, 7, if peak == 0.0 { None } else { Some(Vote::render(0.0, super::votes::maximum(minimum, peak))) })?;
        self.update_vote(-1, 3, Some(Vote::render(minimum, f32::INFINITY)))?;
        self.update_vote(-1, 0, if default == 0.0 { None } else { Some(Vote::render(0.0, default)) })?;
        let maximum = if peak == 0.0 && default == 0.0 {
            native_framework::native_log_output::error_record(3, TAG,
                "Default and peak refresh rates are both 0. One of them should be set to a valid value.");
            minimum
        } else if peak == 0.0 { default } else if default == 0.0 { peak }
            else { super::votes::minimum(default, peak) };
        self.brightness_refresh_rate_setting(minimum, maximum)
    }
    fn low_power_setting(&self) -> Result<()> {
        let low = self.scalar_settings()?.global("low_power", 0)? != 0;
        self.update_vote(-1, 10, low.then(|| Vote::render(0.0, 60.0)))?;
        self.brightness_low_power(low)
    }
    fn switching_setting(&self) -> Result<()> {
        let user = self.context.content_resolver()?.context_user_id();
        let old = lock(&self.state).mode_switching_type;
        let new = self.scalar_settings()?.secure_for_user("match_content_frame_rate", old, user)?;
        if old != new { lock(&self.state).mode_switching_type = new; self.notify_specs()?; }
        Ok(())
    }
    fn observe_displays(&self) -> Result<()> {
        self.register_display_observer(DisplayObserverKind::Modes, &self._observer_handler, 7)?;
        let mut modes = BTreeMap::new();
        let mut defaults = BTreeMap::new();
        let mut info = DisplayInfo::default();
        // Context/Display may enter DMS. Never query under Director.mLock.
        for display in self.displays()? {
            get_display_info(&display, &mut info)?; // original initial population ignores valid
            modes.insert(display.id(), info.supported_modes.clone());
            defaults.insert(display.id(), info.default_mode()?);
        }
        let _monitor = self.monitor.enter();
        for (display, modes) in modes { lock(&self.state).supported_modes.insert(display, modes); }
        for (display, mode) in defaults { lock(&self.state).default_modes.insert(display, mode); }
        Ok(())
    }
    fn mode_display_event(&self, id: i32, event: i32) -> Result<()> {
        let info = if event == 3 {
            let _monitor = self.monitor.enter();
            lock(&self.state).supported_modes.remove(&id);
            lock(&self.state).default_modes.remove(&id);
            None
        } else { self.display_info(id)? };
        if let Some(info) = &info {
            let _monitor = self.monitor.enter();
            let mut changed = false;
            if lock(&self.state).supported_modes.get(&id) != Some(&info.supported_modes) {
                lock(&self.state).supported_modes.insert(id, info.supported_modes.clone());
                changed = true;
            }
            let default = info.default_mode()?;
            if lock(&self.state).default_modes.get(&id) != Some(&default) {
                lock(&self.state).default_modes.insert(id, default);
                changed = true;
            }
            if changed { self.notify_specs()?; }
        }
        let vote = info.as_ref().and_then(|info| info.layout_limited_refresh_rate.as_ref())
            .map(|range| Vote::physical(range.min, range.max));
        self.update_vote(id, 9, vote)
    }
    fn observe_proximity(&self) -> Result<()> {
        lock(&self.observers.proximity).manager = Some(self.context.display_manager()?);
        lock(&self.observers.proximity).internal = DisplayManagerInternal::get().map(Arc::new);
        let service = crate::sensor_service::SensorManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        service.add_proximity_active_listener(HandlerExecutor::new(&BackgroundThread::process_shared()?.handler()),
            Arc::new(ProximityListener(self.self_reference.clone())))?;
        {
            let _monitor = self.observers.proximity_monitor.enter();
            for display in self.displays()? {
                let dozing = is_doze(display.state()?);
                lock(&self.observers.proximity).dozing.insert(display.id(), dozing);
            }
        }
        self.register_display_observer(DisplayObserverKind::Proximity, &BackgroundThread::process_shared()?.handler(), 7)
    }
    fn recalculate_proximity(&self) -> Result<()> {
        for display in self.displays()? {
            let id = display.id();
            let (active, internal) = {
                let state = lock(&self.observers.proximity);
                (state.active && !state.dozing.get(&id).copied().unwrap_or(false), state.internal.clone())
            };
            let range = if active {
                internal.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                    .refresh_rate_for_display_and_sensor(id, None, Some("android.sensor.proximity"))?
            } else { None };
            self.update_vote(id, 13, range.map(|range| Vote::physical(range.min, range.max)))?;
        }
        Ok(())
    }
    fn proximity_display_event(&self, id: i32, event: i32) -> Result<()> {
        // onAdded queries before taking the observer lock. onChanged queries under it, as
        // in the original, and only recalculates when its stored doze bit changes.
        if event == 1 {
            let dozing = self.display_dozing(id)?;
            let _monitor = self.observers.proximity_monitor.enter();
            lock(&self.observers.proximity).dozing.insert(id, dozing);
            return self.recalculate_proximity();
        }
        let old = lock(&self.observers.proximity).dozing.get(&id).copied().unwrap_or(false);
        let _monitor = self.observers.proximity_monitor.enter();
        if event == 3 {
            lock(&self.observers.proximity).dozing.remove(&id);
            self.recalculate_proximity()
        } else {
            let dozing = self.display_dozing(id)?;
            lock(&self.observers.proximity).dozing.insert(id, dozing);
            if old != dozing { self.recalculate_proximity()?; }
            Ok(())
        }
    }
    fn display_dozing(&self, id: i32) -> Result<bool> {
        Ok(match self.context.display_manager()?.get_display(id)? {
            Some(display) => is_doze(display.state()?), None => false,
        })
    }
    fn observe_hbm(&self) -> Result<()> {
        {
            let _monitor = self.monitor.enter();
            let config = lock(&self.state).config.clone();
            let hdr = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINHBMHDR, |v| v.global.default_refresh_rate_hbm_hdr)?;
            lock(&self.state).hbm.hdr_rate = self.hbm_rate("refresh_rate_in_hbm_hdr", hdr)?;
            let sun = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINHBMSUNLIGHT, |v| v.global.default_refresh_rate_hbm_sunlight)?;
            lock(&self.state).hbm.sunlight_rate = self.hbm_rate("refresh_rate_in_hbm_sunlight", sun)?;
        }
        lock(&self.observers.hbm).internal = DisplayManagerInternal::get().map(Arc::new);
        self.register_display_observer(DisplayObserverKind::Hbm, &self._hbm_handler, 8 | 2)
    }
    fn hbm_display_event(&self, id: i32, event: i32) -> Result<()> {
        if event == 1 { return Ok(()); }
        if event == 3 {
            self.update_vote(id, 2, None)?;
            lock(&self.observers.hbm).modes.remove(&id);
            lock(&self.observers.hbm).active.remove(&id);
            return Ok(());
        }
        let Some(info) = self.brightness_info(id)? else { return Ok(()); };
        let mode = info.high_brightness_mode;
        let active = mode != 0 && info.adjusted_brightness > info.high_brightness_transition_point;
        {
            let mut state = lock(&self.observers.hbm);
            if state.modes.get(&id).copied().unwrap_or(0) == mode
                && state.active.get(&id).copied().unwrap_or(false) == active { return Ok(()); }
            state.modes.insert(id, mode);
            state.active.insert(id, active);
        }
        self.recalculate_hbm(id)
    }
    pub(super) fn recalculate_hbm(&self, id: i32) -> Result<()> {
        let (active, mode, internal) = {
            let state = lock(&self.observers.hbm);
            (state.active.get(&id).copied().unwrap_or(false), state.modes.get(&id).copied().unwrap_or(0), state.internal.clone())
        };
        let mut vote = None;
        if active {
            let (sun, hdr) = { let state = lock(&self.state); (state.hbm.sunlight_rate, state.hbm.hdr_rate) };
            if mode == 1 {
                if sun > 0 { vote = Some(Vote::physical(sun as f32, sun as f32)); }
                else if let Some(limits) = internal.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                    .refresh_rate_limitations(id)? {
                    if let Some(limit) = limits.iter().find(|limit| limit.kind == 1) {
                        vote = Some(Vote::physical(limit.range.min, limit.range.max));
                    }
                }
            } else if mode == 2 && hdr > 0 { vote = Some(Vote::physical(hdr as f32, hdr as f32)); }
            else { native_framework::native_log_output::warning_record(3, TAG,
                &format!("Unexpected HBM mode {mode} for display ID {id}")); }
        }
        self.update_vote(id, 2, vote)
    }
    fn observe_skin(&self) -> Result<()> {
        let Some(binder) = native_framework::native_framework_service_manager::get_service("thermalservice")? else {
            native_framework::native_log_output::warning_record(3, TAG,
                "Could not observe thermal status. Service not available");
            return Ok(());
        };
        let thermal = <dyn ThermalServiceBinder>::try_from(binder)?;
        let listener = BnThermalEventListener::new_binder(SkinListener(self.self_reference.clone()), BinderFeatures::default());
        if let Err(original) = thermal.register_event_listener(Some(listener.as_binder()), Some(3)) {
            if !native_framework::native_binder_death::is_remote_aidl_exception_status(&original) {
                return Err(device_config_failure(original));
            }
            log_original(6, TAG, "Failed to register thermal status listener", original)?;
            return Ok(());
        }
        self.register_display_observer(DisplayObserverKind::Skin, &self._skin_handler, 7)?;
        let mut maps = BTreeMap::new();
        let mut info = DisplayInfo::default();
        for display in self.displays()? {
            get_display_info(&display, &mut info)?;
            maps.insert(display.id(), info.thermal_refresh_rates.clone());
        }
        let _monitor = self.observers.skin_monitor.enter();
        for (id, map) in maps { lock(&self.observers.skin).maps.insert(id, map); }
        Ok(())
    }
    fn skin_display_event(&self, id: i32, event: i32) -> Result<()> {
        if event == 3 {
            let _monitor = self.observers.skin_monitor.enter();
            lock(&self.observers.skin).maps.remove(&id);
            let owner = self.clone();
            return self.post_skin(move || owner.update_vote(id, 12, None));
        }
        // Original Injector leaves the caller's fresh DisplayInfo unchanged when invalid.
        let info = self.display_info(id)?.unwrap_or_default();
        let _monitor = self.observers.skin_monitor.enter();
        lock(&self.observers.skin).maps.insert(id, info.thermal_refresh_rates);
        let owner = self.clone();
        self.post_skin(move || owner.update_skin_vote(id))
    }
    fn post_skin(&self, task: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
        let task = Arc::new(SkinWork { task: Mutex::new(Some(Box::new(task))),
            token: native_framework::native_handler_runtime::CallbackToken::new() });
        let _ = unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
            self._skin_handler.clone().into_owned_native_handle(), Some(task), 0) }?;
        Ok(())
    }
    fn update_skin_votes(&self) -> Result<()> {
        let (status, maps) = {
            let _monitor = self.observers.skin_monitor.enter();
            let state = lock(&self.observers.skin);
            (state.status, state.maps.clone())
        };
        for (id, map) in maps { self.report_skin(id, status, &map)?; }
        Ok(())
    }
    fn update_skin_vote(&self, id: i32) -> Result<()> {
        let (status, map) = {
            let _monitor = self.observers.skin_monitor.enter();
            let state = lock(&self.observers.skin);
            (state.status, state.maps.get(&id).cloned())
        };
        let Some(map) = map else {
            native_framework::native_log_output::debug_record(3, "SkinThermalStatusObserver",
                &format!("Updating votes, display already removed, display={id}"));
            return Ok(());
        };
        self.report_skin(id, status, &map)
    }
    fn report_skin(&self, id: i32, status: i32, map: &ThermalRefreshRates) -> Result<()> {
        if status == -1 { return Ok(()); }
        let vote = if map.is_empty() { (status >= 4).then(|| Vote::render(0.0, 60.0)) }
            else { map.range(0..=status).next_back().map(|(_, range)| Vote::render(range.min, range.max)) };
        self.update_vote(id, 12, vote)
    }
}
fn is_doze(state: i32) -> bool { state == 3 || state == 4 }
fn log_original(priority: i32, tag: &str, text: &str, error: binder::Status) -> Result<()> {
    let failure = native_framework::native_binder_death::failure::status_to_callback_failure(error);
    let readout = native_framework::native_throwable_sdk::borrowed_readout(&failure)
        .ok_or_else(|| Box::new(failure.clone()) as Box<dyn std::error::Error + Send + Sync>)?;
    unsafe { native_framework::native_log_output::write_exception_utf16(3, priority,
        &tag.to_utf16_vec(), &text.to_utf16_vec(), readout) }
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}
