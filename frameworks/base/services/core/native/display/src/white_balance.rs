// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayWhiteBalanceSettings and the factory's sensor/configuration prefix.
//! A missing sensor is the original caught exception. A present color sensor requires the
//! remaining real controller implementation; it is never reported as an absent sensor.
#![allow(missing_docs)]
use crate::display_service::{color::{ColorDisplayService, WhiteBalanceCallback, WhiteBalanceListener},
    display_brightness_controller::Changed, display_device_config::{Result, failure}, config_resources as r};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_display_manager_internal::SensorManagerReference;
use native_framework::native_handler_runtime::{Handler, HandlerError, MessageOptions, TypedEventDispatcher, CallbackFailure};
use native_framework::native_system_resources_client::ResourceReadError;
use std::sync::{Arc, Mutex, MutexGuard};
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
#[derive(Debug)]
pub struct FactoryException(Box<dyn std::error::Error + Send + Sync>);
impl std::fmt::Display for FactoryException { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.fmt(f) } }
impl std::error::Error for FactoryException { fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&*self.0) } }
fn exception(kind: &'static str, message: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> { Box::new(FactoryException(failure(kind, message))) }
fn resource(error: ResourceReadError) -> Box<dyn std::error::Error + Send + Sync> {
    if error.not_found { Box::new(FactoryException(Box::new(error))) } else { Box::new(error) }
}
struct State { enabled: bool, active: bool, callback: Option<Changed> }
pub struct DisplayWhiteBalanceSettings {
    _context: NativeApplicationContext, handler: Handler, color: Arc<ColorDisplayService>, state: Mutex<State>,
}
struct SetActive { owner: Arc<DisplayWhiteBalanceSettings>, active: bool }
struct Dispatch;
impl TypedEventDispatcher<SetActive> for Dispatch {
    fn dispatch(&self, event: SetActive) { self.try_dispatch(event).expect("DisplayWhiteBalance callback failed"); }
    fn try_dispatch(&self, event: SetActive) -> std::result::Result<(), CallbackFailure> {
        (|| { event.owner.set_active(event.active)?;
            event.owner.set_enabled(event.owner.color.white_enabled()?) })().map_err(CallbackFailure::from_boxed)
    }
}
struct Listener(Arc<DisplayWhiteBalanceSettings>);
impl WhiteBalanceCallback for Listener {
    fn changed(&self, active: bool) -> Result<()> {
        match self.0.handler.typed(Arc::new(Dispatch)).send(SetActive { owner: self.0.clone(), active },
            MessageOptions { what: 1, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()),
        }
    }
}
impl DisplayWhiteBalanceSettings {
    pub fn new(context: NativeApplicationContext, handler: &Handler) -> Result<Arc<Self>> {
        let handler = handler.create_handler(true, false);
        let color = ColorDisplayService::get_local_service().ok_or_else(|| exception("NullPointerException", "ColorDisplayServiceInternal is null"))?;
        let owner = Arc::new(Self { _context: context, handler, color,
            state: Mutex::new(State { enabled: false, active: false, callback: None }) });
        owner.set_enabled(owner.color.white_enabled().map_err(CallbackFailure::from_boxed)?)?;
        let listener = WhiteBalanceListener::new(Arc::new(Listener(owner.clone())));
        let active = owner.color.set_white_listener(Some(listener));
        owner.set_active(active)?;
        Ok(owner)
    }
    pub fn is_enabled(&self) -> bool { let state = lock(&self.state); state.enabled && state.active }
    pub fn set_callback(&self, callback: Option<Changed>) -> bool {
        let same = { let state = lock(&self.state); match (&state.callback, &callback) {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::eq(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>()),
            _ => false } };
        if same { return false; }
        let old = std::mem::replace(&mut lock(&self.state).callback, callback); drop(old); true
    }
    fn set_enabled(&self, value: bool) -> Result<()> {
        let callback = { let mut state = lock(&self.state);
            if state.enabled == value { return Ok(()); } state.enabled = value; state.callback.clone() };
        if let Some(callback) = callback { callback()?; } Ok(())
    }
    fn set_active(&self, value: bool) -> Result<()> {
        let callback = { let mut state = lock(&self.state);
            if state.active == value { return Ok(()); } state.active = value; state.callback.clone() };
        if let Some(callback) = callback { callback()?; } Ok(())
    }
}
pub fn create_controller(context: &NativeApplicationContext, _handler: &Handler, sensors: &SensorManagerReference) -> Result<()> {
    // The temporary sensor/filter objects have no listener registration or other owner
    // effect before factory completion. Keep actual sensor references through the prefix.
    let rate = context.context_integer_classified(r::CONFIG_DISPLAYWHITEBALANCEBRIGHTNESSSENSORRATE).map_err(resource)?;
    if rate <= 0 { return Err(exception("IllegalArgumentException", "rate must be positive")); }
    let _brightness = sensors.default_sensor(5).ok_or_else(|| exception("IllegalStateException", "cannot find light sensor"))?;
    let horizon = context.context_integer_classified(r::CONFIG_DISPLAYWHITEBALANCEBRIGHTNESSFILTERHORIZON).map_err(resource)?;
    let intercept = context.context_typed_float_or_nan(r::CONFIG_DISPLAYWHITEBALANCEBRIGHTNESSFILTERINTERCEPT).map_err(resource)?;
    if intercept.is_nan() { return Err(exception("IllegalArgumentException", "missing configurations: expected config_displayWhiteBalanceBrightnessFilterIntercept")); }
    if horizon <= 0 { return Err(exception("IllegalArgumentException", "horizon must be positive")); }
    if intercept < 0.0 { return Err(exception("IllegalArgumentException", "intercept must be a non-negative number")); }
    let name = context.context_string_classified(r::CONFIG_DISPLAYWHITEBALANCECOLORTEMPERATURESENSORNAME).map_err(resource)?;
    let rate = context.context_integer_classified(r::CONFIG_DISPLAYWHITEBALANCECOLORTEMPERATURESENSORRATE).map_err(resource)?;
    if rate <= 0 { return Err(exception("IllegalArgumentException", "rate must be positive")); }
    let _color = sensors.all_sensors().into_iter().find(|sensor| sensor.matches_type(&name))
        .ok_or_else(|| exception("IllegalStateException", format!("cannot find sensor {name}")))?;
    Err(failure("Unfinished Android path", "DisplayWhiteBalanceFactory found a color sensor; filter/controller construction is not paired"))
}
