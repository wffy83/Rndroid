// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/BrightnessThrottler.java
// Copyright (C) 2022 The Android Open Source Project

//! BrightnessThrottler configuration, thermal events and the resulting brightness cap.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::display_service::{display_device_config::{Result, failure, ThermalThrottlingMap, ThermalLevel},
    display_brightness_controller::Changed, display_power_controller2::post_change};
use binder::{BinderFeatures, FromIBinder, Interface, SpIBinder, Strong};
use native_device_config_read::{DeviceConfigInterface,
    NativeDeviceConfigListenerRegistration, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_thermal_service_interface::{
    BnThermalEventListener, Temperature, ThermalEventListener, ThermalServiceBinder,
};
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, Weak}};
use once_cell::sync::OnceCell;
type Listener = dyn Fn(NativeDeviceConfigProperties) -> std::result::Result<(), CallbackFailure> + Send + Sync;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
struct State {
    unique_id: String, id: Option<Vec<u16>>, ddc: Arc<ThermalThrottlingMap>,
    config_string: Option<String>, overrides: BTreeMap<String, ThermalThrottlingMap>,
    selected: Option<Arc<Vec<ThermalLevel>>>, cap: f32, reason: i32, status: i32,
}
struct Core {
    config: Arc<SystemServerDeviceConfig>, handler: Handler,
    state: Mutex<State>, listener: OnceCell<Weak<Listener>>, registration: Mutex<Option<NativeDeviceConfigListenerRegistration>>,
    changed: Changed,
    thermal: Mutex<Option<(Strong<dyn ThermalServiceBinder>, SpIBinder)>>,
}
struct SkinThermalListener(Weak<Core>);
impl Interface for SkinThermalListener {}
impl ThermalEventListener for SkinThermalListener {
    fn notify_throttling(&self, temperature: Option<&Temperature>) -> binder::Result<()> {
        let convert = native_framework::native_binder_death::failure::callback_failure_to_status;
        let temperature = temperature.ok_or_else(|| convert(native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        let status = temperature.status();
        let target = owner.clone();
        post_change(&owner.handler, Arc::new(move || target.thermal_status_changed(status)))
            .map_err(|error| convert(CallbackFailure::from_boxed(error)))
    }
}
impl Core {
    fn construct(config: Arc<SystemServerDeviceConfig>, handler: Handler, changed: Changed,
        unique_id: String, id: Option<Vec<u16>>, ddc: Arc<ThermalThrottlingMap>) -> Result<Arc<BrightnessThrottler>> {
        let owner = Arc::new(Self { config, handler, state: Mutex::new(State { unique_id, id, ddc,
                config_string: None, overrides: BTreeMap::new(), selected: None, cap: 1.0, reason: 0, status: 0 }),
                registration: Mutex::new(None), changed, listener: OnceCell::new(),
                thermal: Mutex::new(None) });
        // The shared registration and already queued callbacks retain this original owner.
        // The weak identity backreference avoids an additional private self-cycle; DPC.stop
        // explicitly unregisters. A callback queued before stop is not silently discarded.
        let callback_owner = owner.clone();
        let listener: Arc<Listener> = Arc::new(move |_| {
            callback_owner.load_overrides().and_then(|_| callback_owner.reset()).map_err(CallbackFailure::from_boxed)
        });
        let _ = owner.listener.set(Arc::downgrade(&listener));
        owner.load_overrides()?;
        if let Err(error) = owner.reset() { let _ = owner.stop(); return Err(error); }
        Ok(Arc::new(BrightnessThrottler { core: owner, _listener: listener }))
    }
    fn load_overrides(&self) -> Result<()> {
        let input = self.config.get_string("display_manager", "brightness_throttling_data")?;
        { let mut state = lock(&self.state); state.config_string = input.clone(); state.overrides.clear(); }
        let Some(input) = input else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BrightnessThrottler", "DeviceConfig ThermalBrightnessThrottlingData is null");
            return Ok(());
        };
        let mut overrides = BTreeMap::new();
        for entry in split_java(&input, ';') {
            if !parse_entry(entry, &mut overrides)? { return Ok(()); }
        }
        lock(&self.state).overrides = overrides; Ok(())
    }
    fn reset(self: &Arc<Self>) -> Result<()> {
        let listener = self.listener.get().and_then(Weak::upgrade).expect("live original DeviceConfig listener");
        self.stop()?;
        let registration = self.config.register_handler_namespace_listener("display_manager",
            HandlerExecutor::new(&self.handler), listener)?;
        *lock(&self.registration) = Some(registration);
        let fallback = {
            let mut state = lock(&self.state);
            let default: Vec<u16> = "default".to_utf16_vec();
            let mut selected = config_for_id(&state, state.id.as_deref());
            let fallback = state.id.as_deref() != Some(default.as_slice()) && selected.is_none();
            if fallback { selected = config_for_id(&state, Some(&default)); }
            state.selected = selected; fallback
        };
        if fallback { native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, "BrightnessThrottler", "Falling back to default throttling Id"); }
        if lock(&self.state).selected.is_some() {
            self.start_thermal_observer()?;
        }
        Ok(())
    }
    fn start_thermal_observer(self: &Arc<Self>) -> Result<()> {
        let Some(service) = native_framework::native_framework_service_manager::get_service("thermalservice")? else {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "BrightnessThrottler", "Could not observe thermal status. Service not available");
            return Ok(());
        };
        let service = <dyn ThermalServiceBinder>::try_from(service)?;
        let listener = BnThermalEventListener::new_binder(SkinThermalListener(Arc::downgrade(self)),
            BinderFeatures::default()).as_binder();
        match service.register_event_listener(Some(listener.clone()), Some(3)) {
            Ok(_) => *lock(&self.thermal) = Some((service, listener)),
            Err(error) => thermal_transport_error("Failed to register thermal status listener", error)?,
        }
        Ok(())
    }
    fn thermal_status_changed(&self, status: i32) -> Result<()> {
        {
            let mut state = lock(&self.state);
            if state.status == status { return Ok(()); }
            state.status = status;
            let Some(levels) = &state.selected else { return Ok(()); };
            let (cap, reason) = levels.iter().take_while(|level| level.status <= status).last()
                .map_or((1.0, 0), |level| (level.brightness, 1));
            if state.cap == cap && state.reason == reason { return Ok(()); }
            state.cap = cap.clamp(0.0, 1.0);
            state.reason = reason;
        }
        (self.changed)()
    }
    pub fn load_display_config(self: &Arc<Self>, ddc: Arc<ThermalThrottlingMap>, id: Option<Vec<u16>>, unique_id: String) -> Result<()> {
        { let mut state = lock(&self.state); state.ddc = ddc; state.id = id; state.unique_id = unique_id; }
        self.reset()
    }
    pub fn cap(&self) -> f32 { lock(&self.state).cap }
    pub fn reason(&self) -> i32 { lock(&self.state).reason }
    pub fn is_throttled(&self) -> bool { self.reason() != 0 }
    pub fn supports_throttling(&self) -> bool { lock(&self.state).selected.is_some() }
    pub fn stop(&self) -> Result<()> {
        let thermal = lock(&self.thermal).take();
        if let Some((service, listener)) = thermal {
            if let Err(error) = service.unregister_event_listener(Some(listener)) {
                thermal_transport_error("Failed to unregister thermal status listener", error)?;
            }
        }
        { let registration = lock(&self.registration).take();
            if let Some(registration) = registration {
                if let Err(error) = registration.unregister() { *lock(&self.registration) = Some(registration); return Err(error.into()); }
            }
        }
        let mut state = lock(&self.state); state.cap = 1.0; state.reason = 0; state.status = -1; Ok(())
    }
}
fn thermal_transport_error(message: &str, error: binder::Status) -> Result<()> {
    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
        return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error).into());
    }
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
        "BrightnessThrottler", &format!("{message}: {error}"));
    Ok(())
}
/// DPC's lifetime reference. Core and callback share the SAME state, not copied owners.
/// Explicit removal releases the shared listener; queued work retains Core through delivery.
pub struct BrightnessThrottler { core: Arc<Core>, _listener: Arc<Listener> }
impl BrightnessThrottler {
    pub fn new(config: Arc<SystemServerDeviceConfig>, handler: Handler, changed: Changed,
        unique_id: String, id: Option<Vec<u16>>, ddc: Arc<ThermalThrottlingMap>) -> Result<Arc<Self>> {
        Core::construct(config, handler, changed, unique_id, id, ddc)
    }
    pub fn load_display_config(&self, ddc: Arc<ThermalThrottlingMap>, id: Option<Vec<u16>>, unique_id: String) -> Result<()> {
        self.core.load_display_config(ddc, id, unique_id)
    }
    pub fn cap(&self) -> f32 { self.core.cap() }
    pub fn reason(&self) -> i32 { self.core.reason() }
    pub fn is_throttled(&self) -> bool { self.core.is_throttled() }
    pub fn supports_throttling(&self) -> bool { self.core.supports_throttling() }
    pub fn stop(&self) -> Result<()> { self.core.stop() }
}
impl Drop for BrightnessThrottler {
    fn drop(&mut self) { if let Err(error) = self.stop() {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "BrightnessThrottler", &format!("Listener release failed: {error}"));
    } }
}
fn config_for_id(state: &State, id: Option<&[u16]>) -> Option<Arc<Vec<ThermalLevel>>> {
    let id = id?;
    state.overrides.get(&state.unique_id).and_then(|values| values.get(id)).cloned().flatten()
        .or_else(|| state.ddc.get(id).cloned().flatten())
}
// String.split with a nonempty literal delimiter drops trailing empty fields, except that
// splitting the empty input returns one empty field. No regex engine is needed for ','/';'.
fn split_java(value: &str, separator: char) -> Vec<&str> {
    let mut fields: Vec<_> = value.split(separator).collect();
    if !value.is_empty() { while fields.last() == Some(&"") { fields.pop(); } }
    fields
}
// NaN is accepted by the original pair of comparisons. Negating range.contains would
// reject it and is not an equivalent mechanical rewrite.
#[allow(clippy::manual_range_contains)]
fn parse_entry(input: &str, output: &mut BTreeMap<String, ThermalThrottlingMap>) -> Result<bool> {
    let items = split_java(input, ',');
    let invalid = || { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "BrightnessThrottler",
        &format!("Throttling data is invalid array: '{input}'")); false };
    if items.len() < 2 { return Ok(invalid()); }
    let Some(count) = native_decimal_parse::i32_from_utf16(&items[1].to_utf16_vec()) else { return Ok(invalid()); };
    // ArrayList(-n) throws IllegalArgumentException, which the original catch does not catch.
    if count < 0 { return Err(failure("IllegalArgumentException", format!("Illegal Capacity: {count}"))); }
    let mut levels = Vec::new(); let mut i = 2;
    for _ in 0..count {
        let (Some(severity), Some(value)) = (items.get(i), items.get(i + 1)) else { return Ok(invalid()); }; i += 2;
        let status = match *severity { "none" => 0, "light" => 1, "moderate" => 2, "severe" => 3,
            "critical" => 4, "emergency" => 5, "shutdown" => 6, _ => return Ok(invalid()) };
        let Ok(brightness) = native_float_client::parse(value) else { return Ok(invalid()); };
        if brightness < 0.0 || brightness > 1.0 { return Ok(invalid()); }
        levels.push(ThermalLevel { status, brightness });
    }
    let id: Vec<u16> = if let Some(id) = items.get(i) { i += 1; *id } else { "default" }.to_utf16_vec();
    let data = crate::display_service::display_device_config::thermal_throttling_data(levels);
    let map = output.entry(items[0].to_owned()).or_default();
    if map.contains_key(&id) {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "BrightnessThrottler",
            &format!("Throttling data for display {}contains duplicate throttling ids: '{}'", items[0], String::from_utf16_lossy(&id)));
        return Ok(false);
    }
    map.insert(id, data); Ok(i == items.len())
}
