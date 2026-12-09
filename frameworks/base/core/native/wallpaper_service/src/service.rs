// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original oneway IWallpaperService attach/detach, not the service authority.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_wallpaper_service::{connection::{self, IWallpaperConnection}, CallFailure, Rectangle};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
const DESCRIPTOR: &str = "android.service.wallpaper.IWallpaperService";
/// Original Service.onBind interface, retaining the actual service implementation.
pub trait IWallpaperService: Interface {
    /// Original transaction 1; only the Framework wrapper creates/queues an engine.
    #[allow(clippy::too_many_arguments)]
    fn attach(&self, connection: Option<Strong<dyn IWallpaperConnection>>,
        token: Option<SpIBinder>, window_type: i32, preview: bool,
        width: i32, height: i32, padding: Option<Rectangle>, display: i32, which: i32)
        -> Result<(), CallFailure>;
    /// Original transaction 2, removal then wrapper.destroy at the actual service.
    fn detach(&self, token: Option<SpIBinder>) -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IWallpaperService[DESCRIPTOR] {
        native: BnWallpaperService(on_transact), proxy: BpWallpaperService {},
        stability: binder::binder_impl::Stability::default(),
        as_interface: java, framework_binder_dispatch: configure,
    }
}
impl IWallpaperService for Binder<BnWallpaperService> {
    fn attach(&self, connection: Option<Strong<dyn IWallpaperConnection>>,
        token: Option<SpIBinder>, window_type: i32, preview: bool,
        width: i32, height: i32, padding: Option<Rectangle>, display: i32, which: i32)
        -> Result<(), CallFailure> {
        self.0.attach(connection, token, window_type, preview, width, height, padding, display, which)
    }
    fn detach(&self, token: Option<SpIBinder>) -> Result<(), CallFailure> { self.0.detach(token) }
}
impl IWallpaperService for BpWallpaperService {
    fn attach(&self, connection: Option<Strong<dyn IWallpaperConnection>>,
        token: Option<SpIBinder>, window_type: i32, preview: bool,
        width: i32, height: i32, padding: Option<Rectangle>, display: i32, which: i32)
        -> Result<(), CallFailure> {
        let connection = connection.as_ref().map(|value| value.as_binder());
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |mut data| {
                native_binder_failure_sdk::write_strong_binder(&mut data, connection.as_ref())?;
                native_binder_failure_sdk::write_strong_binder(&mut data, token.as_ref())?;
                for value in [window_type, i32::from(preview), width, height] {
                    crate::native_wallpaper_service::write_int(&mut data, value)?;
                }
                crate::native_wallpaper_service::write_rect(&mut data, padding.as_ref())?;
                crate::native_wallpaper_service::write_int(&mut data, display)?;
                crate::native_wallpaper_service::write_int(&mut data, which)
            }).map_err(CallFailure::from)?;
        drop(reply);
        Ok(())
    }
    fn detach(&self, token: Option<SpIBinder>) -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 1,
            FLAG_ONEWAY, false, |mut data|
                native_binder_failure_sdk::write_strong_binder(&mut data, token.as_ref()))
            .map_err(CallFailure::from)?;
        drop(reply);
        Ok(())
    }
}
/// Original Stub.asInterface, sharing the explicit Java reference projection
/// with Strong copies and Weak upgrades; no remote descriptor/liveness preflight.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IWallpaperService>> {
    binder.into_interface().map_err(binder::Status::from)
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("attach", "AIDL::java::IWallpaperService::attach::server"),
        1 => ("detach", "AIDL::java::IWallpaperService::detach::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.service.wallpaper.WallpaperService$IWallpaperServiceWrapper",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(service: &dyn IWallpaperService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        match code - FIRST_CALL_TRANSACTION {
            0 => {
                let connection = native_binder_death::proxy::read_strong_binder(data)
                    .map(connection::from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                let token = native_binder_death::proxy::read_strong_binder(data);
                let window_type = native_binder_death::proxy::read_int(data);
                let preview = native_binder_death::proxy::read_int(data) != 0;
                let width = native_binder_death::proxy::read_int(data);
                let height = native_binder_death::proxy::read_int(data);
                let padding = crate::native_wallpaper_service::read_rect(data);
                let display = native_binder_death::proxy::read_int(data);
                let which = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.attach(connection, token, window_type, preview, width, height, padding, display, which)
                    .map_err(|error| error.original)
            }
            1 => {
                let token = native_binder_death::proxy::read_strong_binder(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.detach(token).map_err(|error| error.original)
            }
            _ => unreachable!("original endpoint already selected"),
        }
    })();
    if let Err(original) = result { return crate::native_wallpaper_service::recover(&mut dispatch, original, data, reply); }
    dispatch.finish(data, reply);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
