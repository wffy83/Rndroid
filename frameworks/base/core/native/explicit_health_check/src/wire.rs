// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original API-34 IExplicitHealthCheckService oneway Binder contract.
#![allow(dead_code)]
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode};
use crate::native_remote_callback_client::RemoteCallback;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
const DESCRIPTOR: &str = "android.service.watchdog.IExplicitHealthCheckService";

pub const EXTRA_PASSED_PACKAGE: &str = "android.service.watchdog.extra.health_check_passed_package";
pub const EXTRA_SUPPORTED_PACKAGES: &str = "android.service.watchdog.extra.supported_packages";
pub const EXTRA_REQUESTED_PACKAGES: &str = "android.service.watchdog.extra.requested_packages";
pub const PACKAGE_CONFIG_CLASS: &str = "android.service.watchdog.ExplicitHealthCheckService$PackageConfig";

#[derive(Clone, Debug)]
pub struct PackageConfig {
    // Parcel construction intentionally does not rerun the public constructor's checks.
    pub package_name: Option<String>,
    pub health_check_timeout_millis: i64,
}
impl PackageConfig {
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.package_name)?;
        parcel.write(&self.health_check_timeout_millis)
    }
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        Ok(Self { package_name: parcel.read()?, health_check_timeout_millis: parcel.read()? })
    }
}

pub trait IExplicitHealthCheckService: Interface {
    fn set_callback(&self, callback: Option<RemoteCallback>) -> binder::Result<()>;
    fn request(&self, package_name: Option<String>) -> binder::Result<()>;
    fn cancel(&self, package_name: Option<String>) -> binder::Result<()>;
    fn get_supported_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()>;
    fn get_requested_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()>;
}
declare_binder_interface! {
    IExplicitHealthCheckService[DESCRIPTOR] {
        native: BnExplicitHealthCheckService(on_transact), proxy: BpExplicitHealthCheckService {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IExplicitHealthCheckService for Binder<BnExplicitHealthCheckService> {
    fn set_callback(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.0.set_callback(callback) }
    fn request(&self, package: Option<String>) -> binder::Result<()> { self.0.request(package) }
    fn cancel(&self, package: Option<String>) -> binder::Result<()> { self.0.cancel(package) }
    fn get_supported_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.0.get_supported_packages(callback) }
    fn get_requested_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.0.get_requested_packages(callback) }
}
fn write_callback(parcel: &mut BorrowedParcel<'_>, callback: Option<&RemoteCallback>) -> Result<(), StatusCode> {
    parcel.write(&i32::from(callback.is_some()))?;
    if let Some(callback) = callback { callback.write_to_parcel(parcel)?; }
    Ok(())
}
fn read_callback(parcel: &BorrowedParcel<'_>) -> Result<Option<RemoteCallback>, StatusCode> {
    if parcel.read::<i32>()? == 0 { Ok(None) }
    else { RemoteCallback::read_from_parcel(parcel).map(Some) }
}
impl BpExplicitHealthCheckService {
    fn send_callback(&self, offset: u32, callback: Option<RemoteCallback>) -> binder::Result<()> {
        native_binder_death::proxy::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + offset, FLAG_ONEWAY, false,
            |mut data| write_callback(&mut data, callback.as_ref()))?;
        Ok(())
    }
    fn send_package(&self, offset: u32, package: Option<String>) -> binder::Result<()> {
        native_binder_death::proxy::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + offset, FLAG_ONEWAY, false,
            |mut data| data.write(&package))?;
        Ok(())
    }
}
impl IExplicitHealthCheckService for BpExplicitHealthCheckService {
    fn set_callback(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.send_callback(0, callback) }
    fn request(&self, package: Option<String>) -> binder::Result<()> { self.send_package(1, package) }
    fn cancel(&self, package: Option<String>) -> binder::Result<()> { self.send_package(2, package) }
    fn get_supported_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.send_callback(3, callback) }
    fn get_requested_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.send_callback(4, callback) }
}
fn on_transact(service: &dyn IExplicitHealthCheckService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        // Every original method has one nullable argument, read before enforceNoDataAvail.
        let call = match code - FIRST_CALL_TRANSACTION {
            0 | 3 | 4 => read_callback(data).map(|callback| (callback, None)),
            1 | 2 => data.read::<Option<String>>().map(|package| (None, package)),
            _ => unreachable!(),
        };
        let (callback, package) = match call {
            Ok(call) => call,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        if data.get_data_position() != data.get_data_size() {
            return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
        }
        let result = match code - FIRST_CALL_TRANSACTION {
            0 => service.set_callback(callback), 1 => service.request(package),
            2 => service.cancel(package), 3 => service.get_supported_packages(callback),
            4 => service.get_requested_packages(callback), _ => unreachable!(),
        };
        match result { Ok(()) => Ok(()), Err(error) => dispatch.recover_service_failure(&error, reply) }
    })();
    dispatch.finish(data, reply);
    result
}
pub fn from_binder(binder: SpIBinder) -> binder::Result<binder::Strong<dyn IExplicitHealthCheckService>> {
    // Stub.asInterface checks a local owner only; remote proxy construction has no IPC.
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IExplicitHealthCheckService>() { return Ok(local); }
    }
    let proxy = <BpExplicitHealthCheckService as binder::binder_impl::Proxy>::from_binder(binder)?;
    Ok(binder::Strong::new(Box::new(proxy)))
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("setCallback", "AIDL::java::IExplicitHealthCheckService::setCallback::server"),
        1 => ("request", "AIDL::java::IExplicitHealthCheckService::request::server"),
        2 => ("cancel", "AIDL::java::IExplicitHealthCheckService::cancel::server"),
        3 => ("getSupportedPackages", "AIDL::java::IExplicitHealthCheckService::getSupportedPackages::server"),
        4 => ("getRequestedPackages", "AIDL::java::IExplicitHealthCheckService::getRequestedPackages::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.service.watchdog.ExplicitHealthCheckService$1",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void, _: *mut std::ffi::c_void,
    flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
