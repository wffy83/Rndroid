// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original synchronous IWallpaperConnection attach/shown/colors callbacks.
//! setWallpaper and local-color transaction 5 are not selected by this Image
//! attach prefix; they remain UNKNOWN rather than successful dummy responses.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_wallpaper_service::{engine::{self, IWallpaperEngine}, CallFailure};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original WallpaperManagerService.WallpaperConnection callback Binder.
pub trait IWallpaperConnection: Interface {
    /// Original transaction 1, before Framework Engine.attach/updateSurface.
    fn attach_engine(&self, engine: Option<Strong<dyn IWallpaperEngine>>, display: i32)
        -> Result<(), CallFailure>;
    /// Original transaction 2, once the wrapper commits its shown flag.
    fn engine_shown(&self, engine: Option<Strong<dyn IWallpaperEngine>>) -> Result<(), CallFailure>;
    /// Original transaction 4. Image's default onComputeColors returns legal null.
    fn on_wallpaper_colors_changed(&self,
        colors: Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>, display: i32)
        -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IWallpaperConnection[DESCRIPTOR] {
        native: BnWallpaperConnection(on_transact), proxy: BpWallpaperConnection {},
        stability: binder::binder_impl::Stability::default(),
        as_interface: java, framework_binder_dispatch: configure,
    }
}
const DESCRIPTOR: &str = "android.service.wallpaper.IWallpaperConnection";
impl IWallpaperConnection for Binder<BnWallpaperConnection> {
    fn attach_engine(&self, engine: Option<Strong<dyn IWallpaperEngine>>, display: i32)
        -> Result<(), CallFailure> { self.0.attach_engine(engine, display) }
    fn engine_shown(&self, engine: Option<Strong<dyn IWallpaperEngine>>) -> Result<(), CallFailure> {
        self.0.engine_shown(engine)
    }
    fn on_wallpaper_colors_changed(&self, colors: Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>,
        display: i32) -> Result<(), CallFailure> { self.0.on_wallpaper_colors_changed(colors, display) }
}
impl BpWallpaperConnection {
    fn invoke(&self, code: u32,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure>) -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, 0, true, write).map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "WallpaperConnection synchronous reply is absent"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)
    }
}
impl IWallpaperConnection for BpWallpaperConnection {
    fn attach_engine(&self, engine: Option<Strong<dyn IWallpaperEngine>>, display: i32)
        -> Result<(), CallFailure> {
        let binder = engine.as_ref().map(|value| value.as_binder());
        self.invoke(FIRST_CALL_TRANSACTION, |mut data| {
            native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref())?;
            crate::native_wallpaper_service::write_int(&mut data, display)
        })
    }
    fn engine_shown(&self, engine: Option<Strong<dyn IWallpaperEngine>>) -> Result<(), CallFailure> {
        let binder = engine.as_ref().map(|value| value.as_binder());
        self.invoke(FIRST_CALL_TRANSACTION + 1, |mut data|
            native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref()))
    }
    fn on_wallpaper_colors_changed(&self, colors: Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>,
        display: i32) -> Result<(), CallFailure> {
        self.invoke(FIRST_CALL_TRANSACTION + 3, |mut data| {
            crate::native_wallpaper_service::write_colors(&mut data, colors.as_ref())?;
            crate::native_wallpaper_service::write_int(&mut data, display)
        })
    }
}
/// Original Stub.asInterface, sharing the explicit Java reference projection
/// with Strong copies and Weak upgrades; no remote descriptor/liveness preflight.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IWallpaperConnection>> {
    binder.into_interface().map_err(binder::Status::from)
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("attachEngine", "AIDL::java::IWallpaperConnection::attachEngine::server"),
        1 => ("engineShown", "AIDL::java::IWallpaperConnection::engineShown::server"),
        3 => ("onWallpaperColorsChanged", "AIDL::java::IWallpaperConnection::onWallpaperColorsChanged::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.wallpaper.WallpaperManagerService$WallpaperConnection",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(connection: &dyn IWallpaperConnection, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        match code - FIRST_CALL_TRANSACTION {
            0 => {
                let engine = native_binder_death::proxy::read_strong_binder(data)
                    .map(engine::from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                let display = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                connection.attach_engine(engine, display).map_err(|error| error.original)?;
            }
            1 => {
                let engine = native_binder_death::proxy::read_strong_binder(data)
                    .map(engine::from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                connection.engine_shown(engine).map_err(|error| error.original)?;
            }
            3 => {
                let colors = crate::native_wallpaper_service::read_colors(data)?;
                let display = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                connection.on_wallpaper_colors_changed(colors, display).map_err(|error| error.original)?;
            }
            _ => unreachable!("original endpoint already selected"),
        }
        native_binder_death::proxy::write_no_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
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
