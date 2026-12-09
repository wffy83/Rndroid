// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ISensorPrivacyManager transactions consumed by libsensorprivacy. No publication:
//! the service constructor/lifecycle and the remaining methods must still be connected.
use super::{Failure, SensorPrivacyService};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::{ffi::c_void, sync::{Arc, Once}};

struct SensorPrivacyBinder(Arc<SensorPrivacyService>);
pub(super) fn new(owner: Arc<SensorPrivacyService>) -> SpIBinder {
    Binder::new(SensorPrivacyBinder(owner)).as_binder()
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        1 => ("supportsSensorToggle", "AIDL::java::ISensorPrivacyManager::supportsSensorToggle::server"),
        2 => ("addSensorPrivacyListener", "AIDL::java::ISensorPrivacyManager::addSensorPrivacyListener::server"),
        3 => ("addToggleSensorPrivacyListener", "AIDL::java::ISensorPrivacyManager::addToggleSensorPrivacyListener::server"),
        4 => ("removeSensorPrivacyListener", "AIDL::java::ISensorPrivacyManager::removeSensorPrivacyListener::server"),
        5 => ("removeToggleSensorPrivacyListener", "AIDL::java::ISensorPrivacyManager::removeToggleSensorPrivacyListener::server"),
        6 => ("isSensorPrivacyEnabled", "AIDL::java::ISensorPrivacyManager::isSensorPrivacyEnabled::server"),
        7 => ("isCombinedToggleSensorPrivacyEnabled", "AIDL::java::ISensorPrivacyManager::isCombinedToggleSensorPrivacyEnabled::server"),
        8 => ("isToggleSensorPrivacyEnabled", "AIDL::java::ISensorPrivacyManager::isToggleSensorPrivacyEnabled::server"),
        9 => ("setSensorPrivacy", "AIDL::java::ISensorPrivacyManager::setSensorPrivacy::server"),
        14 => ("showSensorUseDialog", "AIDL::java::ISensorPrivacyManager::showSensorUseDialog::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.sensorprivacy.SensorPrivacyService$SensorPrivacyServiceImpl",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _input: *const c_void, _output: *mut c_void,
    flags: u32, _context: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}

enum Call { Supports(i32, i32), Add(Option<SpIBinder>, bool), Remove(Option<SpIBinder>, bool),
    All, Combined(i32), Toggle(i32, i32), SetAll(bool), ShowDialog(i32) }
fn decode(code: u32, data: &BorrowedParcel<'_>) -> Result<Call, StatusCode> {
    let call = match code {
        1 => Call::Supports(data.read()?, data.read()?),
        2 | 3 => Call::Add(data.read()?, code == 3),
        4 | 5 => Call::Remove(data.read()?, code == 5),
        6 => Call::All,
        7 => Call::Combined(data.read()?),
        8 => Call::Toggle(data.read()?, data.read()?),
        9 => Call::SetAll(data.read()?),
        14 => Call::ShowDialog(data.read()?),
        _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
    };
    // API-34 Java AIDL emits enforceNoDataAvail only for methods with arguments.
    if code != 6 && data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
    Ok(call)
}
impl SensorPrivacyBinder {
    fn invoke(&self, call: Call) -> Result<Option<bool>, Failure> {
        let owner = &self.0;
        Ok(match call {
            Call::Supports(toggle, sensor) => Some(owner.supports_sensor_toggle(toggle, sensor)?),
            Call::All => Some(owner.is_sensor_privacy_enabled()?),
            Call::Combined(sensor) => Some(owner.is_combined_toggle_sensor_privacy_enabled(sensor)?),
            Call::Toggle(toggle, sensor) => Some(owner.is_toggle_sensor_privacy_enabled(toggle, sensor)?),
            Call::Add(listener, toggle) => { owner.add_sensor_privacy_listener(listener, toggle)?; None },
            Call::Remove(listener, toggle) => { owner.remove_sensor_privacy_listener(listener.as_ref(), toggle)?; None },
            Call::SetAll(enabled) => { owner.set_sensor_privacy(enabled)?; None },
            Call::ShowDialog(sensor) => { owner.show_sensor_use_dialog(sensor)?; None },
        })
    }
}
impl Remotable for SensorPrivacyBinder {
    fn get_descriptor() -> &'static str { "android.hardware.ISensorPrivacyManager" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("SensorPrivacy Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            let call = match decode(code, data) {
                Ok(call) => call,
                Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
            };
            match self.invoke(call) {
                Ok(value) => {
                    reply.write(&Status::ok())?;
                    if let Some(value) = value { reply.write(&value)?; }
                    Ok(())
                },
                Err(error) => match error.downcast::<Status>() {
                    Ok(status) => dispatch.recover_service_failure(&status, reply),
                    Err(error) => {
                        if let Some(resource) = error.downcast_ref::<native_framework::native_system_resources_client::ResourceReadError>() {
                            if let Some(original) = &resource.original {
                                // NotFound is an unencodable RuntimeException. The shared
                                // dispatcher, not this owner, applies Parcel.writeException.
                                let status = Status::from(StatusCode::UNKNOWN_TRANSACTION)
                                    .with_local_exception(original.clone());
                                return dispatch.recover_service_failure(&status, reply);
                            }
                        }
                        // An unclassified Native bridge/facts failure is not evidence of an
                        // Android exception class, permission denial or default privacy value.
                        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "SensorPrivacyService",
                            &format!("Unclassified Native service failure: {error}"));
                        Err(StatusCode::UNKNOWN_ERROR)
                    },
                },
            }
        })();
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
