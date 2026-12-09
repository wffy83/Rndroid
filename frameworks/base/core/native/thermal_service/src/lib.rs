// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached API-34 IThermalService and IThermalStatusListener Binder contract.
//! Other ThermalManagerService queries retain their existing owner dispatch unchanged.

#[cfg(not(native_framework_libcore))]
extern crate self as native_thermal_service_interface;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_value_io;

#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{declare_binder_interface, Interface, SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};

/// Complete original android.os.Temperature value.
pub mod temperature;
/// Complete original android.os.CoolingDevice value.
pub mod cooling_device;
mod value_support;
pub use temperature::Temperature;
pub use cooling_device::CoolingDevice;

const REGISTER_STATUS: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const UNREGISTER_STATUS: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const CURRENT_STATUS: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const REGISTER_EVENT: TransactionCode = FIRST_CALL_TRANSACTION;
const REGISTER_EVENT_WITH_TYPE: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const UNREGISTER_EVENT: TransactionCode = FIRST_CALL_TRANSACTION + 2;

/// Original one-way thermal event listener. Registration and its type cookie remain in the
/// ThermalManagerService RemoteCallbackList; the listener's consumer chooses its Handler.
pub trait ThermalEventListener: Interface {
    /// Delivers the same local value or the genuinely decoded remote value.
    fn notify_throttling(&self, temperature: Option<&Temperature>) -> binder::Result<()>;
}
declare_binder_interface! {
    ThermalEventListener["android.os.IThermalEventListener"] {
        native: BnThermalEventListener(on_event_transact),
        proxy: BpThermalEventListener {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_event,
    }
}
impl ThermalEventListener for Binder<BnThermalEventListener> {
    fn notify_throttling(&self, temperature: Option<&Temperature>) -> binder::Result<()> {
        self.0.notify_throttling(temperature)
    }
}
impl ThermalEventListener for BpThermalEventListener {
    fn notify_throttling(&self, temperature: Option<&Temperature>) -> binder::Result<()> {
        native_binder_failure_sdk::transact_status(&self.binder,
            Some(&"android.os.IThermalEventListener".to_utf16_vec()),
            None, FIRST_CALL_TRANSACTION, binder::binder_impl::FLAG_ONEWAY, false, |mut data| {
                data.write(&i32::from(temperature.is_some()))?;
                if let Some(temperature) = temperature { temperature.write(&mut data)?; }
                Ok(())
            })?;
        Ok(())
    }
}
fn event_endpoint() -> Endpoint {
    Endpoint { binder_class: "com.android.server.display.mode.SkinThermalStatusObserver",
        method_name: "notifyThrottling", transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IThermalEventListener::notifyThrottling::server") }
}
// ABI-INTEROP: ABBinder::onTransact
extern "C" fn before_event_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    if code == FIRST_CALL_TRANSACTION {
        native_framework_binder_dispatch_client::preopen(event_endpoint(), flags)
    } else { std::ptr::null_mut() }
}
fn configure_event(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_event_header);
}
fn on_event_transact(service: &dyn ThermalEventListener, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let mut dispatch = Transaction::enter(event_endpoint())?;
    let result = (|| {
        let present: i32 = match data.read() {
            Ok(value) => value,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        let temperature = if present == 0 { None } else {
            match Temperature::read(data) {
                Ok(value) => Some(value),
                Err(error) => return dispatch.recover_service_failure(&error, reply),
            }
        };
        if let Err(error) = no_trailing_data(data) {
            return dispatch.recover_parcel_decode_failure(error, reply);
        }
        match service.notify_throttling(temperature.as_ref()) {
            Ok(()) => Ok(()),
            Err(error) => dispatch.recover_service_failure(&error, reply),
        }
    })();
    dispatch.finish(data, reply);
    result
}

/// One original oneway IThermalStatusListener Binder identity.
pub trait ThermalStatusListener: Interface {
    /// Called on the Binder thread; Framework PowerManager clears identity before posting to
    /// its Context main executor, not within ThermalManagerService.
    fn on_status_change(&self, status: i32) -> binder::Result<()>;
}

declare_binder_interface! {
    ThermalStatusListener["android.os.IThermalStatusListener"] {
        native: BnThermalStatusListener(on_listener_transact),
        proxy: BpThermalStatusListener {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_listener,
    }
}

impl ThermalStatusListener for Binder<BnThermalStatusListener> {
    fn on_status_change(&self, status: i32) -> binder::Result<()> {
        self.0.on_status_change(status)
    }
}

impl ThermalStatusListener for BpThermalStatusListener {
    fn on_status_change(&self, status: i32) -> binder::Result<()> {
        proxy::transact(&self.binder, FIRST_CALL_TRANSACTION,
            binder::binder_impl::FLAG_ONEWAY, false, |mut data| data.write(&status))?;
        Ok(())
    }
}

fn listener_endpoint() -> Endpoint {
    Endpoint { binder_class: "android.os.PowerManager$1",
        method_name: "onStatusChange", transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IThermalStatusListener::onStatusChange::server") }
}

extern "C" fn before_listener_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    if code == FIRST_CALL_TRANSACTION {
        native_framework_binder_dispatch_client::preopen(listener_endpoint(), flags)
    } else { std::ptr::null_mut() }
}

fn configure_listener(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_listener_header);
}

fn no_trailing_data(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if data.get_data_position() == data.get_data_size() { Ok(()) }
    else { Err(StatusCode::BAD_VALUE) }
}

fn on_listener_transact(service: &dyn ThermalStatusListener, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let mut dispatch = Transaction::enter(listener_endpoint())?;
    let result = (|| {
        let status: i32 = match data.read().and_then(|status| no_trailing_data(data).map(|_| status)) {
            Ok(value) => value,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        match service.on_status_change(status) {
            Ok(()) => Ok(()),
            Err(error) => dispatch.recover_service_failure(&error, reply),
        }
    })();
    dispatch.finish(data, reply);
    result
}

/// The shared IThermalService local/proxy interface. A service keeps its already-reached query
/// transactions through `on_existing_transaction` without duplicating their implementation.
pub trait ThermalServiceBinder: Interface {
    /// Registers the original event listener with an optional type cookie.
    fn register_event_listener(&self, listener: Option<SpIBinder>, kind: Option<i32>) -> binder::Result<bool>;
    /// Removes that same original Binder identity.
    fn unregister_event_listener(&self, listener: Option<SpIBinder>) -> binder::Result<bool>;
    /// Registers a live listener and posts its first status on the original FgThread.
    fn register_status_listener(&self, listener: SpIBinder) -> binder::Result<bool>;
    /// Unregisters the same Binder identity through the service's RemoteCallbackList.
    fn unregister_status_listener(&self, listener: SpIBinder) -> binder::Result<bool>;
    /// Reads the current status under ThermalManagerService.mLock.
    fn current_status(&self) -> binder::Result<i32>;
    /// Retains the earlier Thermal owner query transactions 4/5/9/10/11.
    fn on_existing_transaction(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode>;
}

declare_binder_interface! {
    ThermalServiceBinder["android.os.IThermalService"] {
        native: BnThermalServiceBinder(on_service_transact),
        proxy: BpThermalServiceBinder {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_service,
    }
}

impl ThermalServiceBinder for Binder<BnThermalServiceBinder> {
    fn register_event_listener(&self, listener: Option<SpIBinder>, kind: Option<i32>) -> binder::Result<bool> {
        self.0.register_event_listener(listener, kind)
    }
    fn unregister_event_listener(&self, listener: Option<SpIBinder>) -> binder::Result<bool> {
        self.0.unregister_event_listener(listener)
    }
    fn register_status_listener(&self, listener: SpIBinder) -> binder::Result<bool> {
        self.0.register_status_listener(listener)
    }
    fn unregister_status_listener(&self, listener: SpIBinder) -> binder::Result<bool> {
        self.0.unregister_status_listener(listener)
    }
    fn current_status(&self) -> binder::Result<i32> { self.0.current_status() }
    fn on_existing_transaction(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        self.0.on_existing_transaction(code, data, reply)
    }
}

impl ThermalServiceBinder for BpThermalServiceBinder {
    fn register_event_listener(&self, listener: Option<SpIBinder>, kind: Option<i32>) -> binder::Result<bool> {
        let code = if kind.is_some() { REGISTER_EVENT_WITH_TYPE } else { REGISTER_EVENT };
        let reply = proxy::transact(&self.binder, code, 0, true, |mut data| {
            data.write(&listener)?;
            if let Some(kind) = kind { data.write(&kind)?; }
            Ok(())
        })?.parcel.expect("synchronous Thermal reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.read().map_err(Status::from)
    }
    fn unregister_event_listener(&self, listener: Option<SpIBinder>) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, UNREGISTER_EVENT, 0, true,
            |mut data| data.write(&listener))?.parcel.expect("synchronous Thermal reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.read().map_err(Status::from)
    }
    fn register_status_listener(&self, listener: SpIBinder) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, REGISTER_STATUS, 0, true,
            |mut data| data.write(&listener))?.parcel.expect("synchronous Thermal reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
    fn unregister_status_listener(&self, listener: SpIBinder) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, UNREGISTER_STATUS, 0, true,
            |mut data| data.write(&listener))?.parcel.expect("synchronous Thermal reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
    fn current_status(&self) -> binder::Result<i32> {
        let reply = proxy::transact(&self.binder, CURRENT_STATUS, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous Thermal reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<i32>().unwrap_or(0))
    }
    fn on_existing_transaction(&self, _code: TransactionCode, _data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

fn service_endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        REGISTER_EVENT => ("registerThermalEventListener", "AIDL::java::IThermalService::registerThermalEventListener::server"),
        REGISTER_EVENT_WITH_TYPE => ("registerThermalEventListenerWithType", "AIDL::java::IThermalService::registerThermalEventListenerWithType::server"),
        UNREGISTER_EVENT => ("unregisterThermalEventListener", "AIDL::java::IThermalService::unregisterThermalEventListener::server"),
        4 => ("getCurrentTemperatures", "AIDL::java::IThermalService::getCurrentTemperatures::server"),
        5 => ("getCurrentTemperaturesWithType", "AIDL::java::IThermalService::getCurrentTemperaturesWithType::server"),
        REGISTER_STATUS => ("registerThermalStatusListener", "AIDL::java::IThermalService::registerThermalStatusListener::server"),
        UNREGISTER_STATUS => ("unregisterThermalStatusListener", "AIDL::java::IThermalService::unregisterThermalStatusListener::server"),
        CURRENT_STATUS => ("getCurrentThermalStatus", "AIDL::java::IThermalService::getCurrentThermalStatus::server"),
        9 => ("getCurrentCoolingDevices", "AIDL::java::IThermalService::getCurrentCoolingDevices::server"),
        10 => ("getCurrentCoolingDevicesWithType", "AIDL::java::IThermalService::getCurrentCoolingDevicesWithType::server"),
        11 => ("getThermalHeadroom", "AIDL::java::IThermalService::getThermalHeadroom::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.power.ThermalManagerService$1",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}

extern "C" fn before_service_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    service_endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}

fn configure_service(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_service_header);
}

fn on_service_transact(service: &dyn ThermalServiceBinder, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if !matches!(code, REGISTER_EVENT | REGISTER_EVENT_WITH_TYPE | UNREGISTER_EVENT |
        REGISTER_STATUS | UNREGISTER_STATUS | CURRENT_STATUS) {
        return service.on_existing_transaction(code, data, reply);
    }
    let Some(endpoint) = service_endpoint(code) else {
        return service.on_existing_transaction(code, data, reply);
    };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        if code == CURRENT_STATUS {
            if let Err(error) = no_trailing_data(data) {
                return dispatch.recover_parcel_decode_failure(error, reply);
            }
            return match service.current_status() {
                Ok(status) => { reply.write(&Status::ok())?; reply.write(&status) },
                Err(error) => dispatch.recover_service_failure(&error, reply),
            };
        }
        let decoded = (|| {
            let listener: Option<SpIBinder> = data.read()?;
            let kind: Option<i32> = if code == REGISTER_EVENT_WITH_TYPE { Some(data.read()?) } else { None };
            no_trailing_data(data)?;
            Ok((listener, kind))
        })();
        let (listener, kind) = match decoded {
            Ok(value) => value,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        if matches!(code, REGISTER_EVENT | REGISTER_EVENT_WITH_TYPE | UNREGISTER_EVENT) {
            // AIDL's asInterface(null) is null. Permission/identity and the actual
            // RemoteCallbackList null failure belong to the service, not this stub.
            let call = if code == UNREGISTER_EVENT { service.unregister_event_listener(listener) }
                else { service.register_event_listener(listener, kind) };
            return match call {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) },
                Err(error) => dispatch.recover_service_failure(&error, reply),
            };
        }
        let Some(listener) = listener else {
            return dispatch.recover_service_failure(&Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("listener must not be null")), reply);
        };
        let call = match code {
            REGISTER_STATUS => service.register_status_listener(listener),
            UNREGISTER_STATUS => service.unregister_status_listener(listener),
            _ => unreachable!("selected Thermal listener transaction"),
        };
        match call {
            Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) },
            Err(error) => dispatch.recover_service_failure(&error, reply),
        }
    })();
    dispatch.finish(data, reply);
    result
}
