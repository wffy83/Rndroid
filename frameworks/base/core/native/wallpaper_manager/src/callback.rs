// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original `IWallpaperManagerCallback` Binder identity and two oneway transactions.

#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{
    Binder, BorrowedParcel, Proxy, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode};
use native_binder_death::proxy;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;

use crate::native_wallpaper_manager::wire::{read_nullable_colors, WallpaperColors};

const DESCRIPTOR: &str = "android.app.IWallpaperManagerCallback";

/// The process Globals object implements one callback Stub for every registered listener.
pub trait WallpaperCallback: Interface {
    /// The original cache-invalidation callback; no bitmap cache is reached in FallbackHome.
    fn on_wallpaper_changed(&self) -> binder::Result<()>;
    /// The original oneway color callback, before posting to each listener Handler.
    fn on_colors_changed(
        &self,
        colors: Option<WallpaperColors>,
        which: i32,
        user: i32,
    ) -> binder::Result<()>;
}

declare_binder_interface! {
    WallpaperCallback[DESCRIPTOR] {
        native: BnWallpaperCallback(on_transact),
        proxy: BpWallpaperCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

impl WallpaperCallback for Binder<BnWallpaperCallback> {
    fn on_wallpaper_changed(&self) -> binder::Result<()> {
        self.0.on_wallpaper_changed()
    }

    fn on_colors_changed(
        &self,
        colors: Option<WallpaperColors>,
        which: i32,
        user: i32,
    ) -> binder::Result<()> {
        self.0.on_colors_changed(colors, which, user)
    }
}

fn write_nullable_colors(
    parcel: &mut BorrowedParcel<'_>,
    colors: Option<&WallpaperColors>,
) -> binder::Result<()> {
    proxy::write_int(parcel, i32::from(colors.is_some()))?;
    let Some(colors) = colors else { return Ok(()); };
    colors.write_to_parcel(parcel).map_err(native_binder_failure_sdk::callback_failure_to_status)
}

impl WallpaperCallback for BpWallpaperCallback {
    fn on_wallpaper_changed(&self) -> binder::Result<()> {
        let descriptor = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.binder,
            &descriptor,
            FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY,
            false,
            |_| Ok(()),
        )?;
        Ok(())
    }

    fn on_colors_changed(
        &self,
        colors: Option<WallpaperColors>,
        which: i32,
        user: i32,
    ) -> binder::Result<()> {
        let descriptor = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.binder,
            &descriptor,
            FIRST_CALL_TRANSACTION + 1,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                write_nullable_colors(&mut parcel, colors.as_ref())?;
                proxy::write_int(&mut parcel, which)?;
                proxy::write_int(&mut parcel, user)
            },
        )?;
        Ok(())
    }
}

fn on_transact(
    service: &dyn WallpaperCallback,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        match code {
            FIRST_CALL_TRANSACTION => {
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.on_wallpaper_changed().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            }
            value if value == FIRST_CALL_TRANSACTION + 1 => {
                let colors = read_nullable_colors(data)?;
                let which = proxy::read_int(data);
                let user = proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.on_colors_changed(colors, which, user)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            }
            _ => unreachable!("original callback transaction selected"),
        }
        Ok(())
    })();
    if let Err(original) = result {
        // Same resident thread's live Transaction and reply cover recovery;
        // the borrowed session does not escape and finish remains success-only.
        match unsafe { native_binder_failure_sdk::recover_callback_failure(
            dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); return Ok(()); }
            Ok(Err(status)) => return Err(status),
            Err(original) => std::panic::panic_any(original),
        }
    }
    // The original generated Stub has no reply for these oneway transactions.
    dispatch.finish(data, reply);
    Ok(())
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("onWallpaperChanged", "AIDL::java::IWallpaperManagerCallback::onWallpaperChanged::server"),
        1 => ("onWallpaperColorsChanged", "AIDL::java::IWallpaperManagerCallback::onWallpaperColorsChanged::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.app.WallpaperManager$Globals", method_name: method,
        transaction_code: code as i32, trace_name: Some(trace) })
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

/// Builds one local Stub while retaining the same Binder for every register/unregister call.
pub fn new_callback_binder(callback: impl WallpaperCallback + 'static) -> SpIBinder {
    BnWallpaperCallback::new_binder(callback, binder::BinderFeatures::default()).as_binder()
}

/// Original onWallpaperChanged on the same local Stub or actual remote proxy.
pub fn send_changed_callback(callback:&SpIBinder)
    ->Result<(),native_binder_failure_sdk::BinderTransactionFailure> {
    let local=if !callback.is_remote() {
        callback.clone().into_interface::<dyn WallpaperCallback>().ok()
    } else { None };
    let result=match local {
        Some(local)=>local.on_wallpaper_changed(),
        None=>BpWallpaperCallback::from_binder(callback.clone()).map_err(binder::Status::from)
            .and_then(|proxy|proxy.on_wallpaper_changed()),
    };
    result.map_err(|status| {
        let remote_exception=native_binder_death::is_remote_aidl_exception_status(&status);
        native_binder_failure_sdk::BinderTransactionFailure {
            failure:native_binder_failure_sdk::status_to_callback_failure(status),remote_exception,
        }
    })
}

/// Original callback proxy used by WallpaperManagerService's selected remote
/// listener broadcasts. The same WallpaperColors fields are marshalled directly;
/// no population rescoring or extra color-object/array snapshot is performed.
pub fn send_colors_callback(callback:&SpIBinder,
    colors:Option<&std::sync::Arc<crate::native_wallpaper_colors::WallpaperColors>>,which:i32,user:i32)
    ->Result<(),native_binder_failure_sdk::BinderTransactionFailure> {
    // Original Stub.asInterface keeps the true local object and Binder caller
    // identity; it is not forced through Parcel merely because we hold a Binder.
    let interface=if !callback.is_remote() {
        callback.clone().into_interface::<dyn WallpaperCallback>().ok()
    } else { None };
    let result=match interface {
        Some(local)=>local.on_colors_changed(colors.cloned(),which,user),
        None=>BpWallpaperCallback::from_binder(callback.clone()).map_err(binder::Status::from).and_then(|proxy|
            proxy.on_colors_changed(colors.cloned(),which,user)),
    };
    result.map_err(|status| {
        let remote_exception=native_binder_death::is_remote_aidl_exception_status(&status);
        native_binder_failure_sdk::BinderTransactionFailure {
            failure:native_binder_failure_sdk::status_to_callback_failure(status),remote_exception,
        }
    })
}
