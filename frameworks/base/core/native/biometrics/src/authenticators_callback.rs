// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IFingerprintAuthenticatorsRegisteredCallback AIDL object and transaction 1.
//! The Framework-resident Stub retains its actual implementation; registration membership
//! and broadcasts remain in FingerprintServiceRegistry's original RemoteCallbackList.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_interfaces::{CallFailure, properties::FingerprintSensorProperties};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

const DESCRIPTOR: &str = "android.hardware.fingerprint.IFingerprintAuthenticatorsRegisteredCallback";

/// Original nullable List<FingerprintSensorPropertiesInternal>, with nullable typed elements.
pub type Sensors = Option<Arc<[Option<Arc<FingerprintSensorProperties>>]>>;

/// Original callback, not a manager or another registration authority.
pub trait IFingerprintAuthenticatorsRegisteredCallback: Interface {
    /// Original onAllAuthenticatorsRegistered, including nullable parcel values.
    fn on_all_authenticators_registered(&self, sensors: Sensors) -> Result<(), CallFailure>;
}

declare_binder_interface! {
    IFingerprintAuthenticatorsRegisteredCallback[DESCRIPTOR] {
        native: BnFingerprintAuthenticatorsRegisteredCallback(on_transact),
        proxy: BpFingerprintAuthenticatorsRegisteredCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

impl IFingerprintAuthenticatorsRegisteredCallback for Binder<BnFingerprintAuthenticatorsRegisteredCallback> {
    fn on_all_authenticators_registered(&self, sensors: Sensors) -> Result<(), CallFailure> {
        self.0.on_all_authenticators_registered(sensors)
    }
}

impl IFingerprintAuthenticatorsRegisteredCallback for BpFingerprintAuthenticatorsRegisteredCallback {
    fn on_all_authenticators_registered(&self, sensors: Sensors) -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |mut parcel| write_sensors(&mut parcel, sensors.as_deref()))
            .map_err(CallFailure::from)?;
        // The declared oneway has no exception reply. Dropping the same reply lease does not
        // manufacture a synchronous acknowledgement or shorten the request's transact lifetime.
        drop(reply);
        Ok(())
    }
}

/// Stub.asInterface returns a true local implementation before constructing its remote proxy.
pub fn from_binder(binder: SpIBinder)
    -> binder::Result<Strong<dyn IFingerprintAuthenticatorsRegisteredCallback>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IFingerprintAuthenticatorsRegisteredCallback>() {
            return Ok(local);
        }
    }
    Ok(Strong::new(Box::new(BpFingerprintAuthenticatorsRegisteredCallback::from_binder(binder)?)))
}

pub(in crate::native_biometric_interfaces) fn read_sensors(parcel: &BorrowedParcel<'_>) -> Result<Sensors, CallbackFailure> {
    let count = native_binder_death::proxy::read_int(parcel);
    if count < 0 { return Ok(None); }
    // Original createTypedArrayList reads each nonzero presence value with this same CREATOR.
    let mut sensors = Vec::new();
    for _ in 0..count {
        sensors.push(if native_binder_death::proxy::read_int(parcel) == 0 { None }
            else { Some(Arc::new(FingerprintSensorProperties::read(parcel)?)) });
    }
    Ok(Some(sensors.into()))
}

pub(in crate::native_biometric_interfaces) fn write_sensors(parcel: &mut BorrowedParcel<'_>,
    sensors: Option<&[Option<Arc<FingerprintSensorProperties>>]>) -> Result<(), CallbackFailure> {
    use native_binder_failure_sdk::status_to_callback_failure;
    native_binder_death::proxy::write_int(parcel, sensors.map_or(-1, |sensors| sensors.len() as i32))
        .map_err(status_to_callback_failure)?;
    if let Some(sensors) = sensors {
        for sensor in sensors {
            native_binder_death::proxy::write_int(parcel, i32::from(sensor.is_some()))
                .map_err(status_to_callback_failure)?;
            if let Some(sensor) = sensor { sensor.write(parcel)?; }
        }
    }
    Ok(())
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == FIRST_CALL_TRANSACTION).then_some(Endpoint {
        binder_class: "android.hardware.fingerprint.IFingerprintAuthenticatorsRegisteredCallback$Stub",
        method_name: "onAllAuthenticatorsRegistered", transaction_code: code as i32,
        trace_name: Some("AIDL::java::IFingerprintAuthenticatorsRegisteredCallback::onAllAuthenticatorsRegistered::server"),
    })
}

fn on_transact(callback: &dyn IFingerprintAuthenticatorsRegisteredCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        let sensors = read_sensors(data)?;
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        callback.on_all_authenticators_registered(sensors).map_err(|failure| failure.original)
    })();
    if let Err(original) = result { return crate::native_biometric_interfaces::recover(&mut dispatch, original, data, reply); }
    dispatch.finish(data, reply);
    Ok(())
}

// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}

fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
