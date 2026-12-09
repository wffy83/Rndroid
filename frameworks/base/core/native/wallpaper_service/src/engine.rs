// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original IWallpaperEngine methods actually used by the default
//! non-preview Image engine/connection. Unselected transactions remain UNKNOWN,
//! never successful empty dispatches or substituted dynamic-wallpaper state.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_wallpaper_service::{CallFailure, Rectangle};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
const DESCRIPTOR: &str = "android.service.wallpaper.IWallpaperEngine";
/// Original wrapper identity, held by WallpaperManagerService's DisplayConnector.
pub trait IWallpaperEngine: Interface {
    /// Original setDesiredSize, transaction 1, oneway.
    fn set_desired_size(&self, width: i32, height: i32) -> Result<(), CallFailure>;
    /// Original setDisplayPadding, transaction 2, oneway.
    fn set_display_padding(&self, padding: Option<Rectangle>) -> Result<(), CallFailure>;
    /// Original setVisibility, transaction 3, oneway.
    fn set_visibility(&self, visible: bool) -> Result<(), CallFailure>;
    /// Original onScreenTurningOn, transaction 4, oneway.
    fn on_screen_turning_on(&self) -> Result<(), CallFailure>;
    /// Original onScreenTurnedOn, transaction 5, oneway.
    fn on_screen_turned_on(&self) -> Result<(), CallFailure>;
    /// Original setInAmbientMode, transaction 6, oneway.
    fn set_in_ambient_mode(&self, ambient: bool, duration: i64) -> Result<(), CallFailure>;
    /// Original dispatchWallpaperCommand, transaction 8, oneway. The selected
    /// keyguard-going-away caller passes the same nullable Bundle through H.
    fn dispatch_wallpaper_command(&self, action: Option<Vec<u16>>, x: i32, y: i32,
        z: i32, extras: Option<native_bundle_object_client::Bundle>) -> Result<(), CallFailure>;
    /// Original requestWallpaperColors, transaction 9, oneway.
    fn request_wallpaper_colors(&self) -> Result<(), CallFailure>;
    /// Original destroy, transaction 10, oneway.
    fn destroy(&self) -> Result<(), CallFailure>;
    /// Original setZoomOut, transaction 11, oneway.
    fn set_zoom_out(&self, scale: f32) -> Result<(), CallFailure>;
    /// Original applyDimming, transaction 16, oneway.
    fn apply_dimming(&self, amount: f32) -> Result<(), CallFailure>;
    /// Original setWallpaperFlags, transaction 17, oneway.
    fn set_wallpaper_flags(&self, which: i32) -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IWallpaperEngine[DESCRIPTOR] {
        native: BnWallpaperEngine(on_transact), proxy: BpWallpaperEngine {},
        stability: binder::binder_impl::Stability::default(),
        as_interface: java, framework_binder_dispatch: configure,
    }
}
impl IWallpaperEngine for Binder<BnWallpaperEngine> {
    fn set_desired_size(&self, width: i32, height: i32) -> Result<(), CallFailure> { self.0.set_desired_size(width, height) }
    fn set_display_padding(&self, padding: Option<Rectangle>) -> Result<(), CallFailure> { self.0.set_display_padding(padding) }
    fn set_visibility(&self, visible: bool) -> Result<(), CallFailure> { self.0.set_visibility(visible) }
    fn on_screen_turning_on(&self) -> Result<(), CallFailure> { self.0.on_screen_turning_on() }
    fn on_screen_turned_on(&self) -> Result<(), CallFailure> { self.0.on_screen_turned_on() }
    fn set_in_ambient_mode(&self, ambient: bool, duration: i64) -> Result<(), CallFailure> { self.0.set_in_ambient_mode(ambient, duration) }
    fn dispatch_wallpaper_command(&self, action: Option<Vec<u16>>, x: i32, y: i32,
        z: i32, extras: Option<native_bundle_object_client::Bundle>) -> Result<(), CallFailure> {
        self.0.dispatch_wallpaper_command(action, x, y, z, extras)
    }
    fn request_wallpaper_colors(&self) -> Result<(), CallFailure> { self.0.request_wallpaper_colors() }
    fn destroy(&self) -> Result<(), CallFailure> { self.0.destroy() }
    fn set_zoom_out(&self, scale: f32) -> Result<(), CallFailure> { self.0.set_zoom_out(scale) }
    fn apply_dimming(&self, amount: f32) -> Result<(), CallFailure> { self.0.apply_dimming(amount) }
    fn set_wallpaper_flags(&self, which: i32) -> Result<(), CallFailure> { self.0.set_wallpaper_flags(which) }
}
impl BpWallpaperEngine {
    fn send(&self, code: u32,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure>) -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false, write)
            .map_err(CallFailure::from)?;
        drop(reply);
        Ok(())
    }
}
impl IWallpaperEngine for BpWallpaperEngine {
    fn set_desired_size(&self, width: i32, height: i32) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION, |mut data| {
            crate::native_wallpaper_service::write_int(&mut data, width)?;
            crate::native_wallpaper_service::write_int(&mut data, height)?;
            Ok(())
        })
    }
    fn set_display_padding(&self, padding: Option<Rectangle>) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 1, |mut data| {
            crate::native_wallpaper_service::write_rect(&mut data, padding.as_ref())?;
            Ok(())
        })
    }
    fn set_visibility(&self, visible: bool) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 2, |mut data| {
            crate::native_wallpaper_service::write_int(&mut data, i32::from(visible))?;
            Ok(())
        })
    }
    fn on_screen_turning_on(&self) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 3, |_data| {

            Ok(())
        })
    }
    fn on_screen_turned_on(&self) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 4, |_data| {

            Ok(())
        })
    }
    fn set_in_ambient_mode(&self, ambient: bool, duration: i64) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 5, |mut data| {
            crate::native_wallpaper_service::write_int(&mut data, i32::from(ambient))?;
            native_binder_death::proxy::write_long(&mut data, duration)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        })
    }
    fn request_wallpaper_colors(&self) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 8, |_data| {

            Ok(())
        })
    }
    fn dispatch_wallpaper_command(&self, action: Option<Vec<u16>>, x: i32, y: i32,
        z: i32, extras: Option<native_bundle_object_client::Bundle>) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 7, |mut data| {
            native_binder_death::proxy::write_string16(&mut data, action.as_deref())
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            crate::native_wallpaper_service::write_int(&mut data, x)?;
            crate::native_wallpaper_service::write_int(&mut data, y)?;
            crate::native_wallpaper_service::write_int(&mut data, z)?;
            crate::native_wallpaper_service::write_bundle(&mut data, extras.as_ref())
        })
    }
    fn destroy(&self) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 9, |_data| {

            Ok(())
        })
    }
    fn set_zoom_out(&self, scale: f32) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 10, |mut data| {
            native_binder_death::proxy::write_float(&mut data, scale)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        })
    }
    fn apply_dimming(&self, amount: f32) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 15, |mut data| {
            native_binder_death::proxy::write_float(&mut data, amount)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        })
    }
    fn set_wallpaper_flags(&self, which: i32) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 16, |mut data| {
            crate::native_wallpaper_service::write_int(&mut data, which)?;
            Ok(())
        })
    }
}
/// Original Stub.asInterface, sharing the explicit Java reference projection
/// with Strong copies and Weak upgrades; no remote descriptor/liveness preflight.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IWallpaperEngine>> {
    binder.into_interface().map_err(binder::Status::from)
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("setDesiredSize", "AIDL::java::IWallpaperEngine::setDesiredSize::server"),
        1 => ("setDisplayPadding", "AIDL::java::IWallpaperEngine::setDisplayPadding::server"),
        2 => ("setVisibility", "AIDL::java::IWallpaperEngine::setVisibility::server"),
        3 => ("onScreenTurningOn", "AIDL::java::IWallpaperEngine::onScreenTurningOn::server"),
        4 => ("onScreenTurnedOn", "AIDL::java::IWallpaperEngine::onScreenTurnedOn::server"),
        5 => ("setInAmbientMode", "AIDL::java::IWallpaperEngine::setInAmbientMode::server"),
        7 => ("dispatchWallpaperCommand", "AIDL::java::IWallpaperEngine::dispatchWallpaperCommand::server"),
        8 => ("requestWallpaperColors", "AIDL::java::IWallpaperEngine::requestWallpaperColors::server"),
        9 => ("destroy", "AIDL::java::IWallpaperEngine::destroy::server"),
        10 => ("setZoomOut", "AIDL::java::IWallpaperEngine::setZoomOut::server"),
        15 => ("applyDimming", "AIDL::java::IWallpaperEngine::applyDimming::server"),
        16 => ("setWallpaperFlags", "AIDL::java::IWallpaperEngine::setWallpaperFlags::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.service.wallpaper.WallpaperService$IWallpaperEngineWrapper",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(engine: &dyn IWallpaperEngine, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        match code - FIRST_CALL_TRANSACTION {
            0 => {
                let width = native_binder_death::proxy::read_int(data);
                let height = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.set_desired_size(width, height).map_err(|error| error.original)
            }
            1 => {
                let padding = crate::native_wallpaper_service::read_rect(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.set_display_padding(padding).map_err(|error| error.original)
            }
            2 => {
                let visible = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.set_visibility(visible).map_err(|error| error.original)
            }
            3 => {

                // Original generated zero-argument branch has no EOF check.
                engine.on_screen_turning_on().map_err(|error| error.original)
            }
            4 => {

                // Original generated zero-argument branch has no EOF check.
                engine.on_screen_turned_on().map_err(|error| error.original)
            }
            5 => {
                let ambient = native_binder_death::proxy::read_int(data) != 0;
                let duration = native_binder_death::proxy::read_long(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.set_in_ambient_mode(ambient, duration).map_err(|error| error.original)
            }
            8 => {

                // Original generated zero-argument branch has no EOF check.
                engine.request_wallpaper_colors().map_err(|error| error.original)
            }
            7 => {
                let action = native_binder_death::proxy::read_string16(data);
                let x = native_binder_death::proxy::read_int(data);
                let y = native_binder_death::proxy::read_int(data);
                let z = native_binder_death::proxy::read_int(data);
                let extras = crate::native_wallpaper_service::read_bundle(data)?;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.dispatch_wallpaper_command(action, x, y, z, extras)
                    .map_err(|error| error.original)
            }
            9 => {

                // Original generated zero-argument branch has no EOF check.
                engine.destroy().map_err(|error| error.original)
            }
            10 => {
                let scale = native_binder_death::proxy::read_float(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.set_zoom_out(scale).map_err(|error| error.original)
            }
            15 => {
                let amount = native_binder_death::proxy::read_float(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.apply_dimming(amount).map_err(|error| error.original)
            }
            16 => {
                let which = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                engine.set_wallpaper_flags(which).map_err(|error| error.original)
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
