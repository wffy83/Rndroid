// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Sensor.HalSessionCallback Java Stub wire, using the one shared
//! Framework Binder/Parcel dispatch owner. Frozen HAL value classes are reused;
//! no replacement HAL identity, cache, C adapter or dispatch authority is created.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::sensor::{HalSessionCallback, HalEvent, SensorProvider};
use android_hardware_biometrics_fingerprint::aidl::android::hardware::biometrics::fingerprint::
    ISessionCallback::{VERSION, HASH};
use android_hardware_keymaster::aidl::android::hardware::keymaster::HardwareAuthToken::HardwareAuthToken;
use binder::{binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, Stability,
    TransactionCode, FIRST_CALL_TRANSACTION}, Interface, SpIBinder, StatusCode};
use native_framework::{native_handler_runtime::CallbackFailure, native_binder_death::proxy,
    native_binder_failure_sdk::{status_to_callback_failure, recover_callback_failure},
    native_framework_binder_dispatch_client::{self as dispatch, Endpoint, Transaction}};
use std::{ffi::{c_void, CStr}, fs::File, sync::{Arc, Once}};

// Only the actual Binder endpoint holds outward roots. Logical callback/session
// fields have weak Sensor/Provider issuers and never retain this Binder back.
struct CallbackBinder {
    callback: Arc<HalSessionCallback>, _sensor: Arc<super::sensor::Sensor>,
    _provider: Arc<dyn SensorProvider>,
    _enclosing: Arc<dyn Send + Sync>,
}
impl Interface for CallbackBinder {}
pub(super) fn new_binder(callback: Arc<HalSessionCallback>, sensor: Arc<super::sensor::Sensor>,
    provider: Arc<dyn SensorProvider>, enclosing: Arc<dyn Send + Sync>) -> SpIBinder {
    Binder::new_with_stability(CallbackBinder { callback, _sensor: sensor, _provider: provider, _enclosing: enclosing },
        Stability::Vintf).as_binder()
}

fn entry(code: TransactionCode) -> Option<Endpoint> {
    let (name, trace) = match code.wrapping_sub(FIRST_CALL_TRANSACTION) {
        0 => ("onChallengeGenerated", "AIDL::java::ISessionCallback::onChallengeGenerated::server"),
        1 => ("onChallengeRevoked", "AIDL::java::ISessionCallback::onChallengeRevoked::server"),
        2 => ("onAcquired", "AIDL::java::ISessionCallback::onAcquired::server"),
        3 => ("onError", "AIDL::java::ISessionCallback::onError::server"),
        4 => ("onEnrollmentProgress", "AIDL::java::ISessionCallback::onEnrollmentProgress::server"),
        5 => ("onAuthenticationSucceeded", "AIDL::java::ISessionCallback::onAuthenticationSucceeded::server"),
        6 => ("onAuthenticationFailed", "AIDL::java::ISessionCallback::onAuthenticationFailed::server"),
        7 => ("onLockoutTimed", "AIDL::java::ISessionCallback::onLockoutTimed::server"),
        8 => ("onLockoutPermanent", "AIDL::java::ISessionCallback::onLockoutPermanent::server"),
        9 => ("onLockoutCleared", "AIDL::java::ISessionCallback::onLockoutCleared::server"),
        10 => ("onInteractionDetected", "AIDL::java::ISessionCallback::onInteractionDetected::server"),
        11 => ("onEnrollmentsEnumerated", "AIDL::java::ISessionCallback::onEnrollmentsEnumerated::server"),
        12 => ("onEnrollmentsRemoved", "AIDL::java::ISessionCallback::onEnrollmentsRemoved::server"),
        13 => ("onAuthenticatorIdRetrieved", "AIDL::java::ISessionCallback::onAuthenticatorIdRetrieved::server"),
        14 => ("onAuthenticatorIdInvalidated", "AIDL::java::ISessionCallback::onAuthenticatorIdInvalidated::server"),
        15 => ("onSessionClosed", "AIDL::java::ISessionCallback::onSessionClosed::server"),
        16777214 => ("getInterfaceVersion", "AIDL::java::ISessionCallback::getInterfaceVersion::server"),
        16777213 => ("getInterfaceHash", "AIDL::java::ISessionCallback::getInterfaceHash::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.biometrics.sensors.fingerprint.aidl.Sensor$HalSessionCallback",
        method_name: name, transaction_code: code as i32, trace_name: Some(trace) })
}
impl Remotable for CallbackBinder {
    fn get_descriptor() -> &'static str { "android.hardware.biometrics.fingerprint.ISessionCallback" }
    fn on_dump(&self, file: &File, args: &[&CStr]) -> Result<(), StatusCode> { Interface::dump(self, file, args) }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            dispatch::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original HAL Session callback class initialization") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        let Some(endpoint) = entry(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut transaction = Transaction::enter(endpoint)?;
        let result = self.transact_body(code, data, reply);
        if let Err(original) = result {
            // completed=false must not take ordinary finish: Session finally/NDK
            // completion retains the uncaught Error/unknown failure and code root.
            return match unsafe { recover_callback_failure(transaction.platform_session(), original, reply) } {
                Ok(Ok(())) => { transaction.finish(data, reply); Ok(()) },
                Ok(Err(status)) => Err(status),
                Err(original) => std::panic::panic_any(original), // original direct, non-ingress escape
            };
        }
        transaction.finish(data, reply);
        Ok(())
    }
}
impl CallbackBinder {
    fn transact_body(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let ordinal = code.wrapping_sub(FIRST_CALL_TRANSACTION);
        // Original metadata cases precede the ordinary method switch, and do not
        // enforceNoDataAvail. No argument/array is rejected by an added validator.
        if ordinal == 16777214 {
            proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
            return proxy::write_int(reply, VERSION).map_err(status_to_callback_failure);
        }
        if ordinal == 16777213 {
            proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
            return proxy::write_string16(reply, Some(&units(HASH))).map_err(status_to_callback_failure);
        }
        let event = match ordinal {
            0 => HalEvent::ChallengeGenerated(proxy::read_long(data)),
            1 => HalEvent::ChallengeRevoked(proxy::read_long(data)),
            2 => HalEvent::Acquired(proxy::read_int(data) as i8, proxy::read_int(data)),
            3 => HalEvent::Error(proxy::read_int(data) as i8, proxy::read_int(data)),
            4 => HalEvent::EnrollmentProgress(proxy::read_int(data), proxy::read_int(data)),
            5 => {
                let id = proxy::read_int(data);
                let token = if proxy::read_int(data) == 0 { None } else {
                    Some(data.read::<HardwareAuthToken>().map_err(|status|
                        status_to_callback_failure(proxy::project_native_aidl_status(status.into())))?)
                };
                HalEvent::AuthenticationSucceeded(id, token)
            }
            6 => HalEvent::AuthenticationFailed,
            7 => HalEvent::LockoutTimed(proxy::read_long(data)),
            8 => HalEvent::LockoutPermanent,
            9 => HalEvent::LockoutCleared,
            10 => HalEvent::InteractionDetected,
            11 => HalEvent::Enumerated(native_framework::native_parcel_owner::value::create_int_array(data)),
            12 => HalEvent::Removed(native_framework::native_parcel_owner::value::create_int_array(data)),
            13 => HalEvent::AuthenticatorId(proxy::read_long(data)),
            14 => HalEvent::AuthenticatorIdInvalidated(proxy::read_long(data)),
            15 => HalEvent::SessionClosed,
            _ => unreachable!("entry checked original transaction ordinal"),
        };
        // The original no-argument ordinary cases do NOT call enforceNoDataAvail.
        if !matches!(ordinal, 6 | 8 | 9 | 10 | 15) {
            native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
        }
        self.callback.post(event)?;
        // All frozen ISessionCallback methods here are synchronous, not oneway.
        proxy::write_no_exception(reply).map_err(status_to_callback_failure)
    }
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32, _: *mut c_void) -> *mut c_void {
    entry(code).map_or(std::ptr::null_mut(), |endpoint| dispatch::preopen(endpoint, flags))
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
