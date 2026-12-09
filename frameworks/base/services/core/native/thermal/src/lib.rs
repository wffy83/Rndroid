// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ThermalManagerService's original construction, phase-550 AIDL HAL and listener path.
//! Vendor measurements remain in the original HAL; this owner retains the original map,
//! listener lists, Handler identities and wrapper lifecycle.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, TransactionCode};
use binder::{BinderFeatures, FromIBinder, Interface, SpIBinder, Status, StatusCode, Strong};
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_handler_runtime::Handler;
use crate::native_fg_thread::FgThread;
use native_monitor_client::Monitor;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use crate::native_system_service::SystemService;
use native_framework::native_thermal_service_interface::{BnThermalServiceBinder, ThermalServiceBinder,
    ThermalStatusListener, ThermalEventListener, Temperature, CoolingDevice};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
mod aidl_hal;
mod watcher;
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

const DEVICE_POWER: &str = "android.permission.DEVICE_POWER";

struct ThermalState {
    status: i32,
    temperatures: native_framework::native_array_map::ArrayMap<Vec<u16>, Arc<Temperature>>,
}
struct ThermalManagerService {
    context: NativeApplicationContext,
    monitor: Monitor,
    // Original separate lists are constructed before the TemperatureWatcher. No shared
    // global listener registry and no FgThread creation until an actual callback is posted.
    event_listeners: Arc<RemoteCallbackList>,
    status_listeners: Arc<RemoteCallbackList>,
    state: Mutex<ThermalState>,
    hal_ready: AtomicBool,
    hal: Arc<aidl_hal::AidlHal>,
    severe_thresholds: Mutex<native_framework::native_array_map::ArrayMap<Vec<u16>, f32>>,
    watcher_monitor: Monitor,
    watcher: Mutex<watcher::WatcherState>,
    _temperature_watcher_handler: Handler,
}

/// SystemService lifecycle and Binder retain one original Thermal owner.
pub struct ThermalLifecycle {
    binder: Strong<dyn ThermalServiceBinder>,
    owner: Arc<ThermalManagerService>,
}
impl ThermalLifecycle {
    pub fn new(context: NativeApplicationContext) -> std::io::Result<Self> {
        let monitor = Monitor::new();
        let event_listeners = RemoteCallbackList::new();
        let status_listeners = RemoteCallbackList::new();
        let handler = BackgroundThread::process_shared()?.handler();
        let owner = Arc::new_cyclic(|weak| ThermalManagerService {
            context, monitor, event_listeners,
            status_listeners, state: Mutex::new(ThermalState { status: 0,
                temperatures: native_framework::native_array_map::ArrayMap::new() }),
            hal: aidl_hal::AidlHal::new(weak.clone()),
            severe_thresholds: Mutex::new(native_framework::native_array_map::ArrayMap::new()),
            watcher_monitor: Monitor::new(), watcher: Mutex::new(watcher::WatcherState::default()),
            hal_ready: AtomicBool::new(false), _temperature_watcher_handler: handler,
        });
        let binder = BnThermalServiceBinder::new_binder(
            ThermalBinder(Arc::clone(&owner)), BinderFeatures::default());
        Ok(Self { binder, owner })
    }
}
impl SystemService for ThermalLifecycle {
    fn name(&self) -> &'static str { "com.android.server.power.ThermalManagerService" }
    fn on_start(&self) -> Result<(), String> {
        native_framework::native_framework_service_manager::add_service("thermalservice", self.binder.as_binder())
            .map_err(|error| error.to_string())
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == 550 {
            self.owner.activity_manager_ready().map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

impl ThermalManagerService {
    fn activity_manager_ready(self: &Arc<Self>) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        if !self.hal.connect()? {
            // The reference Native product declares the original AIDL HAL. Its successful
            // empty response is not absence. Other products' HIDL fallback remains explicitly
            // unpaired rather than being silently reported as a successfully tested NoHAL.
            return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Thermal HIDL fallback is not paired")));
        }
        let values = self.hal.temperatures(None)?;
        if values.is_empty() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "ThermalManagerService", "Thermal HAL reported invalid data, abort connection");
        }
        for temperature in values { self.temperature_changed(temperature, false)?; }
        self.temperature_map_changed()?;
        // Original TemperatureWatcher.updateSevereThresholds: query the same HAL before
        // publishing ready; only valid SEVERE entries are retained in its original map.
        let _watcher_monitor = self.watcher_monitor.enter();
        let values = self.hal.thresholds(Some(3))?;
        let mut thresholds = lock(&self.severe_thresholds);
        for value in values {
            if value.hotThrottlingThresholds.len() <= 3 { continue; }
            let severe = value.hotThrottlingThresholds[3];
            if !severe.is_nan() { thresholds.insert(value.name.to_utf16_vec(), severe); }
        }
        drop(thresholds);
        self.hal_ready.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn temperature_changed(self: &Arc<Self>, temperature: Arc<Temperature>, send_status: bool) -> binder::Result<()> {
        // shutdownIfNeeded precedes mLock/map publication, with the original reason/flags.
        if temperature.status() == 6 {
            let power = self.context.power_manager()?;
            let reason = match temperature.kind() {
                0 | 1 | 3 | 9 => Some("thermal"),
                2 => Some("thermal,battery"),
                _ => None,
            };
            if let Some(reason) = reason {
                let power = power.ok_or_else(||
                    native_framework::native_binder_failure_sdk::callback_failure_to_status(
                        native_framework::native_throwable_sdk::null_pointer_message(Some(
                            &"Attempt to invoke virtual method 'void android.os.PowerManager.shutdown(boolean, java.lang.String, boolean)' on a null object reference"
                                .to_utf16_vec()))))?;
                power.shutdown(false, Some(reason), false)?;
            }
        }
        let _monitor = self.monitor.enter();
        let old = lock(&self.state).temperatures.insert(temperature.name().to_vec(), temperature.clone());
        if old.as_ref().map_or(true, |old| old.status() != temperature.status()) {
            let snapshot = self.event_listeners.begin_broadcast_explicit_typed().map_err(callback_list_failure)?;
            let result: binder::Result<()> = (|| {
                for (index, listener) in snapshot.callbacks().iter().enumerate() {
                    let kind = snapshot.cookie(index).map(|value|
                        *value.downcast_ref::<i32>().expect("original Integer registration cookie"));
                    let listener = <dyn ThermalEventListener>::try_from(listener.clone()).map_err(Status::from)?;
                    self.post_event_listener(listener, temperature.clone(), kind)?;
                }
                Ok(())
            })();
            // Original finally, with typed original state-check facts instead of stringifying
            // its failure; a failing finally takes precedence over a failing loop.
            snapshot.finish_typed().map_err(callback_list_failure)?;
            result?;
            use native_framework::native_event_log_client::EventItem;
            let status = lock(&self.state).status;
            let _ = native_framework::native_event_log_client::write_event_array(2737, Some(&[
                EventItem::StringUtf16(temperature.name()), EventItem::Int32(temperature.kind()),
                EventItem::Float32(temperature.value()), EventItem::Int32(temperature.status()),
                EventItem::Int32(status),
            ]));
        }
        if send_status { self.temperature_map_changed()?; }
        Ok(())
    }
    fn temperature_map_changed(self: &Arc<Self>) -> binder::Result<()> {
        let new_status = lock(&self.state).temperatures.values().filter(|value| value.kind() == 3)
            .map(|value| value.status()).max().unwrap_or(0);
        let old = { let mut state = lock(&self.state);
            let old = state.status; state.status = new_status; old };
        // No shell override can currently be installed by this owner. When that independent
        // shell path is paired, its original override field must gate this same assignment.
        if old != new_status {
            let snapshot = self.status_listeners.begin_broadcast_explicit_typed().map_err(callback_list_failure)?;
            let result: binder::Result<()> = (|| {
                for listener in snapshot.callbacks() {
                    self.post_status_listener(<dyn ThermalStatusListener>::try_from(listener.clone()).map_err(Status::from)?)?;
                }
                Ok(())
            })();
            snapshot.finish_typed().map_err(callback_list_failure)?;
            result?;
        }
        Ok(())
    }
    fn post_event_listener(&self, listener: Strong<dyn ThermalEventListener>,
        temperature: Arc<Temperature>, kind: Option<i32>) -> binder::Result<()> {
        if kind.map_or(false, |kind| kind != temperature.kind()) { return Ok(()); }
        let handler = FgThread::process_shared().map_err(|error| native_framework::native_binder_failure_sdk::callback_failure_to_status(
            native_framework::native_handler_runtime::CallbackFailure::new(error)))?.handler();
        queued(native_framework::native_handler_runtime::HandlerExecutor::new(&handler)
            .execute_fallible(move || callback_result(listener.notify_throttling(Some(&temperature)))))
    }
    fn post_status_listener(self: &Arc<Self>, listener: Strong<dyn ThermalStatusListener>) -> binder::Result<()> {
        let handler = FgThread::process_shared().map_err(|error| native_framework::native_binder_failure_sdk::callback_failure_to_status(
            native_framework::native_handler_runtime::CallbackFailure::new(error)))?.handler();
        let owner = self.clone();
        queued(native_framework::native_handler_runtime::HandlerExecutor::new(&handler)
            .execute_fallible(move || {
                let status = lock(&owner.state).status;
                callback_result(listener.on_status_change(status))
            }))
    }
}
fn callback_list_failure(original: native_framework::native_remote_callback_list::BroadcastFailure) -> Status {
    use native_framework::native_remote_callback_list::BroadcastFailure;
    let failure = match original {
        BroadcastFailure::AlreadyBroadcasting | BroadcastFailure::NotBroadcasting =>
            native_framework::native_throwable_sdk::illegal_state_message(Some(
                &original.to_string().to_utf16_vec())),
        BroadcastFailure::LockPoisoned => native_framework::native_handler_runtime::CallbackFailure::new(original),
    };
    native_framework::native_binder_failure_sdk::callback_failure_to_status(failure)
}
fn log_callback_failure(tag: &str, message: &str,
    original: native_framework::native_handler_runtime::CallbackFailure) -> binder::Result<()> {
    let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&original) else {
        return Err(native_framework::native_binder_failure_sdk::callback_failure_to_status(original));
    };
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 6,
        &tag.to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(|error| native_framework::native_binder_failure_sdk::callback_failure_to_status(
            native_framework::native_log_output::LogPrintFailure::into_callback_failure(error)))
}
fn callback_result(result: binder::Result<()>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    if let Err(original) = result {
        let original = native_framework::native_binder_failure_sdk::status_to_callback_failure(original);
        let runtime = native_framework::native_throwable_sdk::borrowed_readout(&original)
            .as_ref().map_or(false, |value| value.operations.runtime_exception);
        if !runtime && !native_framework::native_binder_failure_sdk::is_remote_callback_failure(&original) {
            return Err(original);
        }
        log_callback_failure("ThermalManagerService", "Thermal callback failed to call", original)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
    }
    Ok(())
}
fn queued(result: Result<(), native_framework::native_handler_runtime::HandlerError>) -> binder::Result<()> {
    use native_framework::native_handler_runtime::{HandlerError, CallbackFailure};
    match result {
        Ok(()) => Ok(()),
        Err(HandlerError::QueueClosed) => {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "ThermalManagerService", "Thermal callback failed to queue");
            Ok(())
        },
        Err(HandlerError::CallbackFailed(original)) => Err(native_framework::native_binder_failure_sdk::callback_failure_to_status(original)),
        Err(original) => Err(native_framework::native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(original))),
    }
}

struct ThermalBinder(Arc<ThermalManagerService>);
impl Interface for ThermalBinder {
    fn dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        4 => ("getCurrentTemperatures", "AIDL::java::IThermalService::getCurrentTemperatures::server"),
        5 => ("getCurrentTemperaturesWithType", "AIDL::java::IThermalService::getCurrentTemperaturesWithType::server"),
        9 => ("getCurrentCoolingDevices", "AIDL::java::IThermalService::getCurrentCoolingDevices::server"),
        10 => ("getCurrentCoolingDevicesWithType", "AIDL::java::IThermalService::getCurrentCoolingDevicesWithType::server"),
        11 => ("getThermalHeadroom", "AIDL::java::IThermalService::getThermalHeadroom::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.power.ThermalManagerService$1",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
impl ThermalServiceBinder for ThermalBinder {
    fn register_event_listener(&self, listener: Option<SpIBinder>, kind: Option<i32>) -> binder::Result<bool> {
        let typed = listener.clone().map(<dyn ThermalEventListener>::try_from).transpose().map_err(Status::from)?;
        self.0.context.enforce_calling_or_self_permission(DEVICE_POWER, None)?;
        let _monitor = self.0.monitor.enter();
        let _identity = BinderCallingIdentity::clear();
        let listener = listener.ok_or_else(null_event_listener)?;
        let typed = typed.expect("nonnull typed original listener");
        let cookie = kind.map(|value| Arc::new(value) as Arc<dyn std::any::Any + Send + Sync>);
        if !self.0.event_listeners.register_with_cookie(listener, cookie)? { return Ok(false); }
        let temperatures: Vec<_> = lock(&self.0.state).temperatures.values().cloned().collect();
        for temperature in temperatures {
            self.0.post_event_listener(typed.clone(), temperature, kind)?;
        }
        Ok(true)
    }
    fn unregister_event_listener(&self, listener: Option<SpIBinder>) -> binder::Result<bool> {
        // Stub resolves the actual declared interface before entering the service method.
        let _typed = listener.clone().map(<dyn ThermalEventListener>::try_from).transpose().map_err(Status::from)?;
        self.0.context.enforce_calling_or_self_permission(DEVICE_POWER, None)?;
        let _monitor = self.0.monitor.enter();
        let _identity = BinderCallingIdentity::clear();
        let listener = listener.ok_or_else(null_event_listener)?;
        self.0.event_listeners.unregister(&listener)
    }
    fn register_status_listener(&self, listener: SpIBinder) -> binder::Result<bool> {
        // Stub.asInterface has already resolved this typed callback before entering the Java
        // Binder method. Retain its actual local/proxy class, not an opaque fake callback.
        let typed = <dyn ThermalStatusListener>::try_from(listener.clone())
            .map_err(binder::Status::from)?;
        let _monitor = self.0.monitor.enter();
        let _identity = BinderCallingIdentity::clear();
        if !self.0.status_listeners.register(listener)? { return Ok(false); }
        self.0.post_status_listener(typed)?;
        Ok(true)
    }

    fn unregister_status_listener(&self, listener: SpIBinder) -> binder::Result<bool> {
        let _monitor = self.0.monitor.enter();
        let _identity = BinderCallingIdentity::clear();
        self.0.status_listeners.unregister(&listener)
    }

    fn current_status(&self) -> binder::Result<i32> {
        let _monitor = self.0.monitor.enter();
        let _identity = BinderCallingIdentity::clear();
        Ok(self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status)
    }

    fn on_existing_transaction(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            let decode = (|| {
                if matches!(code, 5 | 10 | 11) {
                    let value: i32 = data.read()?;
                    // API-34 Java AIDL emits enforceNoDataAvail only for methods with args.
                    if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
                    return Ok(Some(value));
                }
                Ok(None)
            })();
            let argument = match decode {
                Ok(value) => value,
                Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
            };
            let owner = &self.0;
            if matches!(code, 4 | 5 | 9 | 10) {
                if let Err(error) = owner.context.enforce_calling_or_self_permission(DEVICE_POWER, None) {
                    return dispatch.recover_service_failure(&error, reply);
                }
                let _identity = BinderCallingIdentity::clear();
                if !owner.hal_ready.load(Ordering::SeqCst) {
                    reply.write(&Status::ok())?;
                    return reply.write(&0i32);
                }
                let kind = if matches!(code, 5 | 10) { argument } else { None };
                if matches!(code, 4 | 5) {
                    let values = match owner.hal.temperatures(kind) {
                        Ok(values) => values,
                        Err(original) => return dispatch.recover_service_failure(&original, reply),
                    };
                    reply.write(&Status::ok())?;
                    reply.write(&(values.len() as i32))?;
                    for value in values {
                        reply.write(&1i32)?;
                        if let Err(original) = value.write(reply) {
                            return dispatch.recover_service_failure(&original, reply);
                        }
                    }
                    return Ok(());
                }
                let values = match owner.hal.cooling_devices(kind) {
                    Ok(values) => values,
                    Err(original) => return dispatch.recover_service_failure(&original, reply),
                };
                reply.write(&Status::ok())?;
                reply.write(&(values.len() as i32))?;
                for value in values {
                    reply.write(&1i32)?;
                    if let Err(original) = value.write(reply) {
                        return dispatch.recover_service_failure(&original, reply);
                    }
                }
                Ok(())
            } else {
                // No identity clearing or DEVICE_POWER gate on the original headroom entry.
                let value = match owner.forecast(argument.expect("decoded original forecastSeconds")) {
                    Ok(value) => value,
                    Err(original) => return dispatch.recover_service_failure(&original, reply),
                };
                reply.write(&Status::ok())?;
                reply.write(&value)
            }
        })();
        dispatch.finish(data, reply);
        result
    }
}
fn null_event_listener() -> Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(
        native_framework::native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke interface method 'android.os.IBinder android.os.IInterface.asBinder()' on a null object reference"
                .to_utf16_vec())))
}
