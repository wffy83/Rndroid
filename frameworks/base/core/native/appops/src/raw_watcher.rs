// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppStandby's original raw IAppOpsService mode watcher, not AppOpsManager's wrapper.

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{
    declare_binder_interface, BinderFeatures, Interface, SpIBinder, Status, StatusCode, Strong,
};
use native_appops_raw_abi::{
    ModeCallbackTable, ModeWatchEvent, ResultCallback, StatusRef, LEGACY_MODE_DESCRIPTOR,
};
use native_binder_death::proxy;
use std::sync::Arc;

const SERVICE_DESCRIPTOR: &str = "com.android.internal.app.IAppOpsService";
const START_WATCHING_MODE: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const SYSTEM_EXEMPT_FROM_POWER_RESTRICTIONS: i32 = 128;

/// The original callback body remains owned by AppStandby and runs on the inbound Binder thread.
pub trait AppStandbyModeCallback: Send + Sync + 'static {
    /// Raw IAppOpsCallback.opChanged payload; nullable package is not synthesized.
    fn op_changed(&self, op: i32, uid: i32, package_name: Option<&str>);
}

/// Internal original `com.android.internal.app.IAppOpsCallback` Binder surface.
pub trait RawModeCallback: Interface {
    /// The one oneway callback transaction.
    fn op_changed(&self, op: i32, uid: i32, package_name: Option<&str>);
}

declare_binder_interface! {
    RawModeCallback[LEGACY_MODE_DESCRIPTOR] {
        native: BnRawModeCallback(on_callback_transact),
        proxy: BpRawModeCallback,
    }
}

impl RawModeCallback for Binder<BnRawModeCallback> {
    fn op_changed(&self, op: i32, uid: i32, package_name: Option<&str>) {
        self.0.op_changed(op, uid, package_name);
    }
}

impl RawModeCallback for BpRawModeCallback {
    fn op_changed(&self, _: i32, _: i32, _: Option<&str>) {
        unreachable!("AppStandby's IAppOpsCallback is only constructed locally");
    }
}

#[derive(Clone)]
struct Callback(Arc<dyn AppStandbyModeCallback>);
impl Interface for Callback {}
impl RawModeCallback for Callback {
    fn op_changed(&self, op: i32, uid: i32, package_name: Option<&str>) {
        self.0.op_changed(op, uid, package_name);
    }
}

fn on_callback_transact(
    callback: &dyn RawModeCallback,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    _: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION {
        return Err(StatusCode::UNKNOWN_TRANSACTION);
    }
    let op: i32 = data.read()?;
    let uid: i32 = data.read()?;
    let package_name: Option<String> = data.read()?;
    if data.get_data_position() != data.get_data_size() {
        return Err(StatusCode::BAD_VALUE);
    }
    callback.op_changed(op, uid, package_name.as_deref());
    Ok(())
}

fn attach_local_callback(callback: &Strong<dyn RawModeCallback>, implementation: Callback) {
    unsafe extern "C" fn release(data: *mut std::ffi::c_void) {
        drop(Box::from_raw(data.cast::<Callback>()));
    }
    unsafe extern "C" fn deliver(
        data: *const std::ffi::c_void,
        event: *const ModeWatchEvent,
        complete: ResultCallback,
        output: *mut std::ffi::c_void,
    ) {
        let event = &*event;
        let package = event.has_package.then(|| {
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                event.package,
                event.package_len,
            ))
        });
        (*data.cast::<Callback>()).op_changed(event.code, event.uid, package);
        complete(output, 0, StatusRef::OK, 0);
    }
    static TABLE: ModeCallbackTable = ModeCallbackTable { deliver };
    assert!(
        unsafe {
            native_framework_binder_client::attach_interface(
                &callback.as_binder(),
                LEGACY_MODE_DESCRIPTOR,
                Box::into_raw(Box::new(implementation)).cast(),
                (&TABLE as *const ModeCallbackTable).cast(),
                release,
            )
        },
        "new AppStandby IAppOpsCallback is local"
    );
}

/// The Binder Stub's original identity and callback allocation. AppStandby retains this for
/// its process lifetime; its Java source never calls stopWatchingMode on normal teardown.
pub struct AppStandbyModeRegistration {
    _callback: Strong<dyn RawModeCallback>,
}

/// Performs exactly `IAppOpsService.startWatchingMode(128, null, callback)` on the raw
/// `ServiceManager.getService("appops")` Binder retained by AppStandby's Injector. No
/// AppOpsManager compat flags, local manager state, or second ServiceManager lookup is used.
/// A failed transaction remains an error for AppStandby's original RemoteException catch;
/// SecurityException and other runtime errors must not be swallowed by the caller.
pub fn register_system_exemption_mode_watcher(
    service: &SpIBinder,
    callback: Arc<dyn AppStandbyModeCallback>,
) -> binder::Result<AppStandbyModeRegistration> {
    let implementation = Callback(callback);
    let callback = BnRawModeCallback::new_binder(implementation.clone(), BinderFeatures::default());
    attach_local_callback(&callback, implementation);
    let descriptor = SERVICE_DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor(
        service,
        &descriptor,
        START_WATCHING_MODE,
        0,
        true,
        |mut data| {
            data.write(&SYSTEM_EXEMPT_FROM_POWER_RESTRICTIONS)?;
            data.write(&None::<String>)?;
            data.write(&callback)
        },
    )?;
    if !reply.handled {
        return Err(Status::new_exception_str(
            binder::ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Published IAppOpsService has no startWatchingMode transaction"),
        ));
    }
    let parcel = reply.parcel.ok_or_else(|| {
        Status::new_exception_str(
            binder::ExceptionCode::BAD_PARCELABLE,
            Some("IAppOpsService.startWatchingMode returned no reply"),
        )
    })?;
    proxy::read_exception(parcel.borrowed_ref())?;
    Ok(AppStandbyModeRegistration {
        _callback: callback,
    })
}
