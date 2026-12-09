// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original API-34 IDeviceIdleController Binder descriptor and reached phase-500 transactions.
//!
//! Keep the Java Stub wire contract here: a generated Rust AIDL Stub would reject nullable
//! String inputs while the original Java Stub decodes them and reaches DeviceIdleController.
//! Unreached known methods fail explicitly until their owner paths are closed; they must not
//! masquerade as UNKNOWN_TRANSACTION (whose Java proxy fallback can read default values).
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_device_idle::{BinderCaller, NativeDeviceIdleBinderService};
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{declare_binder_interface, BinderFeatures, ExceptionCode, Interface, SpIBinder,
    Status, StatusCode};
use native_binder_death::proxy;
use native_binder_process::BinderTransactionContext;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_device_idle_manager::{DeviceIdleArrayLocal, CONTROLLER_DESCRIPTOR};
use native_framework_binder_client::attach_interface;
use std::ffi::c_void;
use std::sync::{Arc, Weak};
use crate::native_device_idle::runtime::DeviceIdleRuntime;
use crate::native_device_idle::verification_allowlist::VerificationDeviceIdleBinderService;

const DESCRIPTOR: &str = "android.os.IDeviceIdleController";
const GET_FULL_EXCEPT_IDLE: TransactionCode = FIRST_CALL_TRANSACTION + 9;
const GET_FULL: TransactionCode = FIRST_CALL_TRANSACTION + 10;
const GET_APP_IDS_EXCEPT_IDLE: TransactionCode = FIRST_CALL_TRANSACTION + 11;
const GET_APP_IDS: TransactionCode = FIRST_CALL_TRANSACTION + 12;

// AIDL declaration order is the Java Stub transaction order in this API-34 tree.
const METHODS: [&str; 24] = [
    "addPowerSaveWhitelistApp", "addPowerSaveWhitelistApps",
    "removePowerSaveWhitelistApp", "removeSystemPowerWhitelistApp",
    "restoreSystemPowerWhitelistApp", "getRemovedSystemPowerWhitelistApps",
    "getSystemPowerWhitelistExceptIdle", "getSystemPowerWhitelist",
    "getUserPowerWhitelist", "getFullPowerWhitelistExceptIdle",
    "getFullPowerWhitelist", "getAppIdWhitelistExceptIdle", "getAppIdWhitelist",
    "getAppIdUserWhitelist", "getAppIdTempWhitelist",
    "isPowerSaveWhitelistExceptIdleApp", "isPowerSaveWhitelistApp",
    "addPowerSaveTempWhitelistApp", "addPowerSaveTempWhitelistAppForMms",
    "addPowerSaveTempWhitelistAppForSms", "whitelistAppTemporarily", "exitIdle",
    "setPreIdleTimeoutMode", "resetPreIdleTimeoutMode",
];

pub trait DeviceIdleBinder: Interface {
    /// Full system-plus-user array used by TARE's phase-500 initialization.
    fn get_full_power_whitelist(&self) -> binder::Result<Vec<String>>;
    /// Full except-idle array used by AppStandby's phase-500 initialization.
    fn get_full_power_whitelist_except_idle(&self) -> binder::Result<Vec<String>>;
    /// Original unfiltered app-ID array, returned under the DeviceIdle monitor.
    fn get_app_id_whitelist(&self) -> binder::Result<Vec<i32>>;
    /// Original except-idle app-ID array, returned under the DeviceIdle monitor.
    fn get_app_id_whitelist_except_idle(&self) -> binder::Result<Vec<i32>>;
}

declare_binder_interface! {
    DeviceIdleBinder["android.os.IDeviceIdleController"] {
        native: BnDeviceIdleBinder(on_transact),
        proxy: BpDeviceIdleBinder {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

pub fn new_binder(service: NativeDeviceIdleBinderService) -> SpIBinder {
    let local = Box::new(LocalContext { runtime: Arc::downgrade(&service.runtime) });
    let binder = BnDeviceIdleBinder::new_binder(service, BinderFeatures::default()).as_binder();
    assert!(unsafe { attach_interface(&binder, CONTROLLER_DESCRIPTOR,
        Box::into_raw(local).cast(), (&LOCAL as *const DeviceIdleArrayLocal).cast(),
        release_local) }, "DeviceIdle local Stub attachment");
    binder
}

/// The staged SystemServer owner publishes this same descriptor and its live app-ID arrays.
pub(in crate::native_device_idle) fn new_verification_binder(service: VerificationDeviceIdleBinderService) -> SpIBinder {
    let local = Box::new(service.clone());
    let binder = BnDeviceIdleBinder::new_binder(service, BinderFeatures::default()).as_binder();
    assert!(unsafe { attach_interface(&binder, CONTROLLER_DESCRIPTOR,
        Box::into_raw(local).cast(), (&VERIFICATION_LOCAL as *const DeviceIdleArrayLocal).cast(),
        release_verification_local) }, "DeviceIdle verification local Stub attachment");
    binder
}

unsafe extern "C" fn release_verification_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<VerificationDeviceIdleBinderService>()));
}
unsafe fn verification_local_app_ids(
    context: *mut c_void,
    including_idle: bool,
) -> binder::Result<Vec<i32>> {
    let service = unsafe { &*context.cast::<VerificationDeviceIdleBinderService>() };
    service.app_ids(including_idle)
}
static VERIFICATION_LOCAL: DeviceIdleArrayLocal = DeviceIdleArrayLocal {
    app_ids: verification_local_app_ids,
};

struct LocalContext { runtime: Weak<DeviceIdleRuntime> }
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalContext>()));
}
unsafe fn local_app_ids(context: *mut c_void, including_idle: bool) -> binder::Result<Vec<i32>> {
    let context = unsafe { &*context.cast::<LocalContext>() };
    let runtime = context.runtime.upgrade().ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
    let snapshot = runtime.allowlist_snapshot();
    let values = if including_idle { snapshot.all_app_ids } else { snapshot.except_idle_app_ids };
    Ok(values)
}
static LOCAL: DeviceIdleArrayLocal = DeviceIdleArrayLocal { app_ids: local_app_ids };

fn caller() -> BinderCaller {
    let transaction = BinderTransactionContext::capture();
    let uid = transaction.calling_uid() as i32;
    BinderCaller { uid, pid: transaction.calling_pid(),
        user_id: native_user_handle::get_user_id(uid) }
}

fn owner_status(error: String) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(&error))
}

impl Interface for NativeDeviceIdleBinderService {}
impl Interface for VerificationDeviceIdleBinderService {}
impl DeviceIdleBinder for VerificationDeviceIdleBinderService {
    fn get_full_power_whitelist(&self) -> binder::Result<Vec<String>> {
        self.full_allowlist(caller(), true)
    }

    fn get_full_power_whitelist_except_idle(&self) -> binder::Result<Vec<String>> {
        self.full_allowlist(caller(), false)
    }

    fn get_app_id_whitelist(&self) -> binder::Result<Vec<i32>> {
        self.app_ids(true)
    }

    fn get_app_id_whitelist_except_idle(&self) -> binder::Result<Vec<i32>> {
        self.app_ids(false)
    }
}
impl DeviceIdleBinder for NativeDeviceIdleBinderService {
    fn get_full_power_whitelist(&self) -> binder::Result<Vec<String>> {
        self.visible_full_allowlist(caller(), true).map_err(owner_status)
    }

    fn get_full_power_whitelist_except_idle(&self) -> binder::Result<Vec<String>> {
        self.visible_full_allowlist(caller(), false).map_err(owner_status)
    }

    fn get_app_id_whitelist(&self) -> binder::Result<Vec<i32>> {
        Ok(self.runtime.allowlist_snapshot().all_app_ids)
    }

    fn get_app_id_whitelist_except_idle(&self) -> binder::Result<Vec<i32>> {
        Ok(self.runtime.allowlist_snapshot().except_idle_app_ids)
    }
}

impl DeviceIdleBinder for Binder<BnDeviceIdleBinder> {
    fn get_full_power_whitelist(&self) -> binder::Result<Vec<String>> {
        self.0.get_full_power_whitelist()
    }

    fn get_full_power_whitelist_except_idle(&self) -> binder::Result<Vec<String>> {
        self.0.get_full_power_whitelist_except_idle()
    }

    fn get_app_id_whitelist(&self) -> binder::Result<Vec<i32>> {
        self.0.get_app_id_whitelist()
    }

    fn get_app_id_whitelist_except_idle(&self) -> binder::Result<Vec<i32>> {
        self.0.get_app_id_whitelist_except_idle()
    }
}

fn transact_array(target: &SpIBinder, code: u32) -> binder::Result<Vec<String>> {
    let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor(target, &descriptor, code, 0, true,
        |_data| Ok(()))?.parcel.expect("synchronous DeviceIdle reply");
    proxy::read_exception(reply.borrowed_ref())?;
    reply.read::<Vec<String>>().map_err(Status::from)
}

impl DeviceIdleBinder for BpDeviceIdleBinder {
    fn get_full_power_whitelist(&self) -> binder::Result<Vec<String>> {
        transact_array(&self.binder, GET_FULL)
    }

    fn get_full_power_whitelist_except_idle(&self) -> binder::Result<Vec<String>> {
        transact_array(&self.binder, GET_FULL_EXCEPT_IDLE)
    }

    fn get_app_id_whitelist(&self) -> binder::Result<Vec<i32>> {
        transact_int_array(&self.binder, GET_APP_IDS)
    }

    fn get_app_id_whitelist_except_idle(&self) -> binder::Result<Vec<i32>> {
        transact_int_array(&self.binder, GET_APP_IDS_EXCEPT_IDLE)
    }
}

fn transact_int_array(target: &SpIBinder, code: u32) -> binder::Result<Vec<i32>> {
    let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor(target, &descriptor, code, 0, true,
        |_data| Ok(()))?.parcel.expect("synchronous DeviceIdle reply");
    proxy::read_exception(reply.borrowed_ref())?;
    reply.read::<Vec<i32>>().map_err(Status::from)
}

fn endpoint(code: u32) -> Option<Endpoint> {
    let index = code.checked_sub(FIRST_CALL_TRANSACTION)? as usize;
    let method_name = *METHODS.get(index)?;
    Some(Endpoint { binder_class: "com.android.server.DeviceIdleController$BinderService",
        method_name, transaction_code: code as i32, trace_name: None })
}

extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32,
    _context: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}

fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

fn dispatch_array(code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>,
    invoke: impl FnOnce() -> binder::Result<Vec<String>>,
) -> Result<(), StatusCode> {
    // Java's generated no-argument cases do not add enforceNoDataAvail in this tree.
    let mut transaction = Transaction::enter(endpoint(code).expect("known DeviceIdle transaction"))?;
    let result = match invoke() {
        Ok(names) => reply.write(&Status::ok()).and_then(|_| reply.write(&names)),
        Err(error) => transaction.recover_service_failure(&error, reply),
    };
    transaction.finish(data, reply);
    result
}

fn dispatch_int_array(code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>,
    invoke: impl FnOnce() -> binder::Result<Vec<i32>>,
) -> Result<(), StatusCode> {
    let mut transaction = Transaction::enter(endpoint(code).expect("known DeviceIdle transaction"))?;
    let result = match invoke() {
        Ok(values) => reply.write(&Status::ok()).and_then(|_| reply.write(&values)),
        Err(error) => transaction.recover_service_failure(&error, reply),
    };
    transaction.finish(data, reply);
    result
}

fn unsupported_known(code: u32, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let endpoint = endpoint(code).expect("known DeviceIdle transaction");
    let mut transaction = Transaction::enter(endpoint)?;
    let result = transaction.recover_service_failure(&Status::new_exception_str(
        ExceptionCode::ILLEGAL_STATE,
        Some(&format!("DeviceIdle {} is not yet Native-implemented", endpoint.method_name))), reply);
    transaction.finish(data, reply);
    result
}

fn on_transact(service: &dyn DeviceIdleBinder, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    match code {
        GET_FULL_EXCEPT_IDLE => dispatch_array(code, data, reply,
            || service.get_full_power_whitelist_except_idle()),
        GET_FULL => dispatch_array(code, data, reply,
            || service.get_full_power_whitelist()),
        GET_APP_IDS_EXCEPT_IDLE => dispatch_int_array(code, data, reply,
            || service.get_app_id_whitelist_except_idle()),
        GET_APP_IDS => dispatch_int_array(code, data, reply,
            || service.get_app_id_whitelist()),
        _ if endpoint(code).is_some() => unsupported_known(code, data, reply),
        _ => Err(StatusCode::UNKNOWN_TRANSACTION),
    }
}

#[cfg(native_services_image)]
use native_framework::{native_binder_death, native_framework_binder_client, native_framework_binder_dispatch_client, native_user_handle};
