// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `IDeviceStateManager` and `IDeviceStateManagerCallback` Binder wire.
//! Known but not yet wired owner operations must return an explicit service error, never
//! UNKNOWN_TRANSACTION, so original clients cannot mistake an empty reply for success.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_device_state_framework::DeviceStateInfo;
use binder::binder_impl::{Binder, BorrowedParcel, IBinderInternal, TransactionCode,
    FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{declare_binder_interface, Interface, SpIBinder, Status, StatusCode};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::ffi::c_void;

/// The constructor's original checked catch fact, distinct from a raw Status.
pub(in crate::native_device_state_framework) struct RegisterFailure {
    pub original: native_handler_runtime::CallbackFailure,
    pub remote_exception: bool,
}

/// Generated Java IDeviceStateManager.registerCallback, at the actual Global
/// constructor. Local interface calls use the same object; remote request and
/// readException preserve the mature Parcel/Throwable producer without erasure.
pub(in crate::native_device_state_framework) fn register_callback_original(service: &binder::Strong<dyn DeviceStateManager>,
    callback: &SpIBinder) -> Result<(), RegisterFailure> {
    let binder = service.as_binder();
    if !binder.is_remote() {
        return service.register_callback(Some(callback)).map_err(|status| {
            let original = native_binder_failure_sdk::status_to_callback_failure(status);
            RegisterFailure {
                remote_exception: native_binder_death::is_remote_callback_failure(&original),
                original,
            }
        });
    }
    #[cfg(target_os = "android")]
    {
        use native_binder_failure_sdk::{BinderTransactionFailure, read_exception,
            transact_with_descriptor, write_strong_binder};
        let result: Result<(), BinderTransactionFailure> = (|| {
            let reply = transact_with_descriptor(&binder,
                &"android.hardware.devicestate.IDeviceStateManager".to_utf16_vec(),
                REGISTER_CALLBACK, 0, true,
                |mut data| write_strong_binder(&mut data, Some(callback)))?;
            let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
                failure: native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData, "DeviceState register reply is absent")),
                remote_exception: false,
            })?;
            read_exception(parcel.borrowed_ref())
        })();
        result.map_err(|failure| RegisterFailure {
            original: failure.failure, remote_exception: failure.remote_exception,
        })
    }
    #[cfg(not(target_os = "android"))]
    service.register_callback(Some(callback)).map_err(|status| {
        let original = native_binder_failure_sdk::status_to_callback_failure(status);
        RegisterFailure {
            remote_exception: native_binder_death::is_remote_callback_failure(&original),
            original,
        }
    })
}

const GET_INFO: TransactionCode = FIRST_CALL_TRANSACTION;
const REGISTER_CALLBACK: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const REQUEST_STATE: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const CANCEL_STATE: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const REQUEST_BASE: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const CANCEL_BASE: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const OVERLAY_DISMISSED: TransactionCode = FIRST_CALL_TRANSACTION + 6;

fn service_endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method_name = match code {
        GET_INFO => "getDeviceStateInfo",
        REGISTER_CALLBACK => "registerCallback",
        REQUEST_STATE => "requestState",
        CANCEL_STATE => "cancelStateRequest",
        REQUEST_BASE => "requestBaseStateOverride",
        CANCEL_BASE => "cancelBaseStateOverride",
        OVERLAY_DISMISSED => "onStateRequestOverlayDismissed",
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.devicestate.DeviceStateManagerService$BinderService",
        method_name, transaction_code: code as i32, trace_name: None })
}
fn callback_endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method_name = match code.checked_sub(FIRST_CALL_TRANSACTION) {
        Some(0) => "onDeviceStateInfoChanged",
        Some(1) => "onRequestActive",
        Some(2) => "onRequestCanceled",
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.hardware.devicestate.DeviceStateManagerGlobal$DeviceStateManagerCallback",
        method_name, transaction_code: code as i32, trace_name: None })
}
extern "C" fn before_service_header(code: u32, _input: *const c_void,
    _output: *mut c_void, flags: u32, _context: *mut c_void) -> *mut c_void {
    service_endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
extern "C" fn before_callback_header(code: u32, _input: *const c_void,
    _output: *mut c_void, flags: u32, _context: *mut c_void) -> *mut c_void {
    callback_endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure_service(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_service_header);
}
fn configure_callback(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_callback_header);
}

pub trait DeviceStateManager: Interface {
    fn get_device_state_info(&self) -> binder::Result<DeviceStateInfo>;
    fn register_callback(&self, callback: Option<&SpIBinder>) -> binder::Result<()>;
    fn request_state(&self, token: Option<&SpIBinder>, state: i32, flags: i32) -> binder::Result<()>;
    fn cancel_state_request(&self) -> binder::Result<()>;
    fn request_base_state_override(&self, token: Option<&SpIBinder>, state: i32,
        flags: i32) -> binder::Result<()>;
    fn cancel_base_state_override(&self) -> binder::Result<()>;
    fn on_state_request_overlay_dismissed(&self, should_cancel: bool) -> binder::Result<()>;
}
declare_binder_interface! {
    DeviceStateManager["android.hardware.devicestate.IDeviceStateManager"] {
        native: BnDeviceStateManager(service_transact),
        proxy: BpDeviceStateManager {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_service,
    }
}
impl DeviceStateManager for Binder<BnDeviceStateManager> {
    fn get_device_state_info(&self) -> binder::Result<DeviceStateInfo> { self.0.get_device_state_info() }
    fn register_callback(&self, callback: Option<&SpIBinder>) -> binder::Result<()> {
        self.0.register_callback(callback)
    }
    fn request_state(&self, token: Option<&SpIBinder>, state: i32, flags: i32) -> binder::Result<()> {
        self.0.request_state(token, state, flags)
    }
    fn cancel_state_request(&self) -> binder::Result<()> { self.0.cancel_state_request() }
    fn request_base_state_override(&self, token: Option<&SpIBinder>, state: i32,
        flags: i32) -> binder::Result<()> {
        self.0.request_base_state_override(token, state, flags)
    }
    fn cancel_base_state_override(&self) -> binder::Result<()> { self.0.cancel_base_state_override() }
    fn on_state_request_overlay_dismissed(&self, should_cancel: bool) -> binder::Result<()> {
        self.0.on_state_request_overlay_dismissed(should_cancel)
    }
}

fn read_reply(reply: &BorrowedParcel<'_>) -> binder::Result<()> {
    let status: Status = reply.read()?;
    if status.is_ok() { Ok(()) } else { Err(status) }
}
impl DeviceStateManager for BpDeviceStateManager {
    fn get_device_state_info(&self) -> binder::Result<DeviceStateInfo> {
        let reply = self.binder.transact(GET_INFO, 0, |_| Ok(()))?;
        read_reply(reply.borrowed_ref())?;
        if reply.read::<i32>()? == 0 {
            return Err(Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("getDeviceStateInfo returned null")));
        }
        DeviceStateInfo::read_from_parcel(reply.borrowed_ref()).map_err(Status::from)
    }
    fn register_callback(&self, callback: Option<&SpIBinder>) -> binder::Result<()> {
        let reply = self.binder.transact(REGISTER_CALLBACK, 0,
            |mut data| data.write(&callback.cloned()))?;
        read_reply(reply.borrowed_ref())
    }
    fn request_state(&self, token: Option<&SpIBinder>, state: i32, flags: i32) -> binder::Result<()> {
        let reply = self.binder.transact(REQUEST_STATE, 0, |mut data| {
            data.write(&token.cloned())?; data.write(&state)?; data.write(&flags)
        })?;
        read_reply(reply.borrowed_ref())
    }
    fn cancel_state_request(&self) -> binder::Result<()> {
        let reply = self.binder.transact(CANCEL_STATE, 0, |_| Ok(()))?;
        read_reply(reply.borrowed_ref())
    }
    fn request_base_state_override(&self, token: Option<&SpIBinder>, state: i32,
        flags: i32) -> binder::Result<()> {
        let reply = self.binder.transact(REQUEST_BASE, 0, |mut data| {
            data.write(&token.cloned())?; data.write(&state)?; data.write(&flags)
        })?;
        read_reply(reply.borrowed_ref())
    }
    fn cancel_base_state_override(&self) -> binder::Result<()> {
        let reply = self.binder.transact(CANCEL_BASE, 0, |_| Ok(()))?;
        read_reply(reply.borrowed_ref())
    }
    fn on_state_request_overlay_dismissed(&self, should_cancel: bool) -> binder::Result<()> {
        let reply = self.binder.transact(OVERLAY_DISMISSED, 0,
            |mut data| data.write(&should_cancel))?;
        read_reply(reply.borrowed_ref())
    }
}

enum ServiceRequest {
    Info,
    Register(Option<SpIBinder>),
    Request(Option<SpIBinder>, i32, i32),
    Cancel,
    RequestBase(Option<SpIBinder>, i32, i32),
    CancelBase,
    OverlayDismissed(bool),
}
fn no_trailing_data(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if data.get_data_position() == data.get_data_size() { Ok(()) }
    else { Err(StatusCode::BAD_VALUE) }
}
fn service_transact(service: &dyn DeviceStateManager, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = service_endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        let decoded = (|| {
            let request = match code {
                GET_INFO => ServiceRequest::Info,
                REGISTER_CALLBACK => ServiceRequest::Register(data.read()?),
                REQUEST_STATE => ServiceRequest::Request(data.read()?, data.read()?, data.read()?),
                CANCEL_STATE => ServiceRequest::Cancel,
                REQUEST_BASE => ServiceRequest::RequestBase(data.read()?, data.read()?, data.read()?),
                CANCEL_BASE => ServiceRequest::CancelBase,
                OVERLAY_DISMISSED => ServiceRequest::OverlayDismissed(data.read()?),
                _ => unreachable!("selected DeviceState endpoint"),
            };
            // API-34 generated stubs do not enforce trailing data on no-argument methods.
            if !matches!(request, ServiceRequest::Info | ServiceRequest::Cancel |
                ServiceRequest::CancelBase) { no_trailing_data(data)?; }
            Ok(request)
        })();
        let request = match decoded {
            Ok(request) => request,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        let response = match request {
            ServiceRequest::Info => service.get_device_state_info().map(Some),
            ServiceRequest::Register(callback) => service.register_callback(callback.as_ref()).map(|_| None),
            ServiceRequest::Request(token, state, flags) =>
                service.request_state(token.as_ref(), state, flags).map(|_| None),
            ServiceRequest::Cancel => service.cancel_state_request().map(|_| None),
            ServiceRequest::RequestBase(token, state, flags) =>
                service.request_base_state_override(token.as_ref(), state, flags).map(|_| None),
            ServiceRequest::CancelBase => service.cancel_base_state_override().map(|_| None),
            ServiceRequest::OverlayDismissed(cancel) =>
                service.on_state_request_overlay_dismissed(cancel).map(|_| None),
        };
        match response {
            Err(error) => dispatch.recover_service_failure(&error, reply),
            Ok(info) => {
                reply.write(&Status::ok())?;
                if let Some(info) = info {
                    reply.write(&1i32)?;
                    info.write_to_parcel(reply)?;
                }
                Ok(())
            }
        }
    })();
    dispatch.finish(data, reply);
    result
}

pub trait DeviceStateManagerCallback: Interface {
    fn on_device_state_info_changed(&self, info: Option<DeviceStateInfo>) -> binder::Result<()>;
    fn on_request_active(&self, token: Option<SpIBinder>) -> binder::Result<()>;
    fn on_request_canceled(&self, token: Option<SpIBinder>) -> binder::Result<()>;
}
const CALLBACK_DESCRIPTOR: &str = "android.hardware.devicestate.IDeviceStateManagerCallback";

declare_binder_interface! {
    DeviceStateManagerCallback[CALLBACK_DESCRIPTOR] {
        native: BnDeviceStateManagerCallback(callback_transact),
        proxy: BpDeviceStateManagerCallback {},
        stability: binder::binder_impl::Stability::default(),
        as_interface: java, framework_binder_dispatch: configure_callback,
    }
}
impl DeviceStateManagerCallback for Binder<BnDeviceStateManagerCallback> {
    fn on_device_state_info_changed(&self, info: Option<DeviceStateInfo>) -> binder::Result<()> {
        self.0.on_device_state_info_changed(info)
    }
    fn on_request_active(&self, token: Option<SpIBinder>) -> binder::Result<()> {
        self.0.on_request_active(token)
    }
    fn on_request_canceled(&self, token: Option<SpIBinder>) -> binder::Result<()> {
        self.0.on_request_canceled(token)
    }
}
impl DeviceStateManagerCallback for BpDeviceStateManagerCallback {
    fn on_device_state_info_changed(&self, info: Option<DeviceStateInfo>) -> binder::Result<()> {
        native_binder_death::proxy::transact_with_descriptor(&self.binder,
            &CALLBACK_DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false, |mut data| {
            data.write(&i32::from(info.is_some()))?;
            if let Some(info) = info { info.write_to_parcel(&mut data)?; }
            Ok(())
        })?;
        Ok(())
    }
    fn on_request_active(&self, token: Option<SpIBinder>) -> binder::Result<()> {
        native_binder_death::proxy::transact_with_descriptor(&self.binder,
            &CALLBACK_DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 1, FLAG_ONEWAY, false,
            |mut data| data.write(&token))?;
        Ok(())
    }
    fn on_request_canceled(&self, token: Option<SpIBinder>) -> binder::Result<()> {
        native_binder_death::proxy::transact_with_descriptor(&self.binder,
            &CALLBACK_DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 2, FLAG_ONEWAY, false,
            |mut data| data.write(&token))?;
        Ok(())
    }
}
fn callback_transact(service: &dyn DeviceStateManagerCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = callback_endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        let decoded = (|| {
            let request = match code.checked_sub(FIRST_CALL_TRANSACTION) {
                Some(0) => {
                    let present: i32 = data.read()?;
                    let info = if present == 0 { None }
                        else { Some(DeviceStateInfo::read_from_parcel(data)?) };
                    (0, info, None)
                }
                Some(1) => (1, None, data.read()?),
                Some(2) => (2, None, data.read()?),
                _ => unreachable!("selected DeviceState callback"),
            };
            no_trailing_data(data)?;
            Ok(request)
        })();
        let (kind, info, token) = match decoded {
            Ok(request) => request,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        let response = match kind {
            0 => service.on_device_state_info_changed(info),
            1 => service.on_request_active(token),
            _ => service.on_request_canceled(token),
        };
        match response {
            Ok(()) => Ok(()),
            Err(error) => dispatch.recover_service_failure(&error, reply),
        }
    })();
    dispatch.finish(data, reply);
    result
}
