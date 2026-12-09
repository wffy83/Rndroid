// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppOps public Binder local interface; same service/delegate/identity, no transact.
use super::{AidlTarget, INativeAppOps, NativeAppOpsService};
use native_framework::native_appops_raw_abi::{RawAppOpsTable, ResultCallback, StatusRef, PUBLIC_DESCRIPTOR};
use std::ffi::c_void;
unsafe extern "C" fn check_package(owner: *mut c_void, uid: i32, package: *const u8,
    length: usize, complete: ResultCallback, output: *mut c_void) {
    let service = &*owner.cast::<NativeAppOpsService>();
    let package = (!package.is_null()).then(|| std::str::from_utf8(
        std::slice::from_raw_parts(package, length)).expect("AppOps UTF-8"));
    // The same Binder entry captures the actual caller and applies AppOpsService policy.
    match service.checkPackage(uid, package) {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
unsafe extern "C" fn check(
    owner: *mut c_void,
    code: i32,
    uid: i32,
    package: *const u8,
    length: usize,
    complete: ResultCallback,
    output: *mut c_void,
) {
    let service = &*owner.cast::<NativeAppOpsService>();
    let package =
        std::str::from_utf8(std::slice::from_raw_parts(package, length)).expect("AppOps UTF-8");
    match service.checkOperation(
        code,
        &AidlTarget {
            uid,
            packageName: Some(package.to_owned()),
            attributionTag: None,
        },
        true,
    ) {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
unsafe extern "C" fn check_ordinary(
    owner: *mut c_void, code: i32, uid: i32, package: *const u8, length: usize,
    complete: ResultCallback, output: *mut c_void,
) {
    let service = &*owner.cast::<NativeAppOpsService>();
    let package = std::str::from_utf8(std::slice::from_raw_parts(package, length))
        .expect("AppOps UTF-8");
    match service.checkOperation(code, &AidlTarget {
        uid, packageName: Some(package.to_owned()), attributionTag: None,
    }, false) {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
unsafe extern "C" fn release(owner: *mut c_void) {
    drop(Box::from_raw(owner.cast::<NativeAppOpsService>()));
}
unsafe extern "C" fn watch(owner: *mut c_void, action: u8, operations: *const i32,
    length: usize, callback: *mut c_void, complete: ResultCallback, output: *mut c_void) {
    use binder::unstable_api::{new_spibinder, AIBinder};
    use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
        INativeAppOpsNotedCallback::INativeAppOpsNotedCallback,
        INativeAppOpsStartedCallback::INativeAppOpsStartedCallback,
    };
    extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
    let service = &*owner.cast::<NativeAppOpsService>();
    let operations = std::slice::from_raw_parts(operations, length);
    AIBinder_incStrong(callback.cast());
    let binder = new_spibinder(callback.cast()).expect("retained AppOps callback");
    let result = if action < 2 {
        binder.into_interface::<dyn INativeAppOpsStartedCallback>().map_err(binder::Status::from)
            .and_then(|callback| if action == 0 { service.startWatchingStarted(operations, &callback) }
                else { service.stopWatchingStarted(&callback) })
    } else {
        binder.into_interface::<dyn INativeAppOpsNotedCallback>().map_err(binder::Status::from)
            .and_then(|callback| if action == 2 { service.startWatchingNoted(operations, &callback) }
                else { service.stopWatchingNoted(&callback) })
    };
    match result {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
unsafe extern "C" fn mode_watch(owner: *mut c_void, action: u8, code: i32,
    package: *const u8, package_len: usize, has_package: bool, flags: i32,
    callback: *mut c_void, complete: ResultCallback, output: *mut c_void) {
    use binder::unstable_api::{new_spibinder, AIBinder};
    use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::
        INativeAppOpsModeCallback::INativeAppOpsModeCallback;
    extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
    let service = &*owner.cast::<NativeAppOpsService>();
    AIBinder_incStrong(callback.cast());
    let binder = new_spibinder(callback.cast()).expect("retained AppOps mode callback");
    let result = binder.into_interface::<dyn INativeAppOpsModeCallback>()
        .map_err(binder::Status::from)
        .and_then(|callback| match action {
            0 => {
                let package = if has_package { Some(std::str::from_utf8(
                    std::slice::from_raw_parts(package, package_len)).expect("AppOps UTF-8"))
                } else { None };
                service.startWatchingMode(code, package, flags, &callback)
            }
            1 => service.stopWatchingMode(&callback),
            _ => unreachable!("AppOps mode watch action"),
        });
    match result {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}

pub(super) fn notify_mode_local(callback: &binder::SpIBinder, code: i32, uid: i32,
    package: Option<&str>) -> Option<binder::Result<()>> {
    let local = native_framework::native_framework_binder_client::LocalInterface::query(callback,
        native_framework::native_appops_raw_abi::MODE_DESCRIPTOR)?;
    unsafe extern "C" fn receive(output: *mut c_void, _: i32, status: StatusRef, _: u8) {
        *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
    }
    let event = native_framework::native_appops_raw_abi::ModeWatchEvent {
        code, uid, user_id: 0,
        package: package.map_or(std::ptr::null(), str::as_ptr),
        package_len: package.map_or(0, str::len), has_package: package.is_some(),
        op_name: std::ptr::null(), op_name_len: 0,
    };
    let mut result = None;
    unsafe { (local.table::<native_framework::native_appops_raw_abi::ModeCallbackTable>().deliver)(
        local.context(), &event, receive,
        (&mut result as *mut Option<binder::Result<()>>).cast()); }
    Some(result.expect("synchronous local AppOps mode callback"))
}
pub(super) fn notify_local(callback: &binder::SpIBinder, event: &native_framework::native_appops_raw_abi::WatchEvent,
    started: bool) -> Option<binder::Result<()>> {
    use native_framework::native_appops_raw_abi::{WatchCallbackTable, STARTED_DESCRIPTOR, NOTED_DESCRIPTOR};
    let local = native_framework::native_framework_binder_client::LocalInterface::query(callback,
        if started { STARTED_DESCRIPTOR } else { NOTED_DESCRIPTOR })?;
    unsafe extern "C" fn receive(output: *mut c_void, _: i32, status: StatusRef, _: u8) {
        *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
    }
    let mut result: Option<binder::Result<()>> = None;
    unsafe { (local.table::<WatchCallbackTable>().deliver)(local.context(), event, receive,
        (&mut result as *mut Option<binder::Result<()>>).cast()); }
    Some(result.expect("synchronous local AppOps callback"))
}
unsafe extern "C" fn finish(owner: *mut c_void, token: *mut c_void, code: i32, uid: i32,
    package: *const u8, package_len: usize, has_package: bool,
    tag: *const u8, tag_len: usize, has_tag: bool, complete: ResultCallback, output: *mut c_void) {
    use binder::unstable_api::{new_spibinder, AIBinder};
    extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
    // Retain the exact borrowed Context/token Binder for the original synchronous call.
    AIBinder_incStrong(token.cast());
    let token = new_spibinder(token.cast()).expect("retained AppOps token");
    let text = |bytes, len, present| if present {
        Some(std::str::from_utf8(std::slice::from_raw_parts(bytes, len)).expect("AppOps UTF-8").to_owned())
    } else { None };
    let target = AidlTarget { uid, packageName: text(package, package_len, has_package),
        attributionTag: text(tag, tag_len, has_tag) };
    // The original service entry preserves caller identity, delegates, lock and finish policy.
    let service = &*owner.cast::<NativeAppOpsService>();
    match service.finishOperation(&token, code, &target) {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
unsafe extern "C" fn historical(owner: *const c_void, request: *mut c_void,
    listener: *const native_framework::native_appops_raw_abi::HistoricalListener, complete: ResultCallback, output: *mut c_void) {
    use binder::binder_impl::{BorrowedParcel, Parcel};
    use binder::unstable_api::AsNative;
    use crate::native_appops_runtime::{AppOpsHistoricalQueryCallback, AppOpsHistoricalQueryResult};
    struct DirectCallback(native_framework::native_appops_raw_abi::HistoricalListener);
    impl AppOpsHistoricalQueryCallback for DirectCallback {
        fn on_historical_ops(&self, result: Option<AppOpsHistoricalQueryResult>)
            -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
            let result = result.map(super::aidl_historical_result).transpose().map_err(super::watcher_validation)?;
            let delivered = (|| -> binder::Result<()> {
                let mut parcel = Parcel::new();
                parcel.write(&result)?;
                unsafe extern "C" fn receive(output: *mut c_void, _: i32, status: StatusRef, _: u8) {
                    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
                }
                let mut delivered = None;
                unsafe {
                    parcel.set_data_position(0)?;
                    (self.0.deliver)(self.0.reference.as_reference().as_ptr(), parcel.as_native_mut().cast(), receive,
                        (&mut delivered as *mut Option<binder::Result<()>>).cast());
                }
                delivered.expect("synchronous direct historical callback")
            })();
            // Direct RemoteCallback listener has no RemoteException catch. Retain its producer
            // through HistoricalRegistry and the original Handler exception boundary.
            delivered.map_err(super::callback_failure)
        }
    }
    let result = (|| -> binder::Result<()> {
        let parcel = BorrowedParcel::from_raw(request.cast()).ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        let request = parcel.read()?;
        super::query_historical(&*owner.cast::<NativeAppOpsService>(), &request,
            std::sync::Arc::new(DirectCallback((*listener).clone())))
    })();
    match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(error) => complete(output, 0, StatusRef::borrow(&error), 0) }
}
unsafe extern "C" fn should_collect_notes(owner: *mut c_void, code: i32,
    complete: ResultCallback, output: *mut c_void) {
    match (*owner.cast::<NativeAppOpsService>()).shouldCollectNotes(code) {
        Ok(value) => complete(output, i32::from(value), StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
unsafe extern "C" fn start(owner: *mut c_void, token: *mut c_void, code: i32, uid: i32,
    package: *const u8, package_len: usize, collect_message: bool,
    complete: ResultCallback, output: *mut c_void) {
    use binder::unstable_api::{new_spibinder, AIBinder};
    extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
    AIBinder_incStrong(token.cast());
    let token = new_spibinder(token.cast()).expect("retained AppOps token");
    let target = AidlTarget { uid,
        packageName: Some(std::str::from_utf8(std::slice::from_raw_parts(package, package_len))
            .expect("AppOps UTF-8").to_owned()), attributionTag: None };
    match (*owner.cast::<NativeAppOpsService>()).startOperation(
        &token, code, &target, false, false, None, collect_message, 0, -1) {
        Ok(result) => complete(output, result.mode, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
unsafe extern "C" fn set_audio_restriction(owner: *mut c_void, code: i32, usage: i32,
    uid: i32, mode: i32, packages: *const native_framework::native_appops_raw_abi::NullablePackage,
    length: usize, present: bool, complete: ResultCallback, output: *mut c_void) {
    let packages = native_framework::native_appops_raw_abi::copy_packages(packages, length, present);
    // Same service method captures the current Binder caller; no identity clear or policy copy.
    match (*owner.cast::<NativeAppOpsService>()).setAudioRestriction(
        code, usage, uid, mode, packages.as_deref()) {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0),
    }
}
static TABLE: RawAppOpsTable = RawAppOpsTable {
    check_package, check, watch, mode_watch, finish, historical, should_collect_notes, start,
    check_ordinary, set_audio_restriction,
};
pub(crate) fn attach(binder: &binder::SpIBinder, service: &NativeAppOpsService) {
    assert!(
        unsafe {
            native_framework::native_framework_binder_client::attach_interface(
                binder,
                PUBLIC_DESCRIPTOR,
                Box::into_raw(Box::new(service.clone())).cast(),
                (&TABLE as *const RawAppOpsTable).cast(),
                release,
            )
        },
        "new AppOps publication Binder must be local"
    );
}
