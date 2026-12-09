// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsManager's selected remote IAppOpsService calls. The existing Native
//! wire carries the same owner values; Framework BinderProxy/Parcel retain their
//! original pause/collect/resume/exception behavior. Local interfaces stay direct.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::{BorrowedParcel, Deserialize, Parcel}, Status, StatusCode, Strong};
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
    INativeAppOps::{transactions, INativeAppOps},
    NativeAppOpResult::NativeAppOpResult, NativeAppOpTarget::NativeAppOpTarget,
    NativeAppOpSamplingConfig::NativeAppOpSamplingConfig,
};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_binder_failure_sdk as failure;

fn transact<T: Deserialize>(service: &Strong<dyn INativeAppOps>, code: u32,
    method: &str, write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode>)
    -> binder::Result<T> {
    let target = service.as_binder();
    let descriptor: Vec<u16> = "com.android.server.appop.nativeappops.INativeAppOps"
        .to_utf16_vec();
    let result = failure::transact_status(&target, Some(&descriptor), None, code,
        binder::binder_impl::FLAG_PRIVATE_LOCAL, true,
        |parcel| write(parcel).map_err(Status::from))?;
    if !result.handled {
        return Err(failure::callback_failure_to_status(
            native_framework_exception_sdk::remote_exception_message(Some(
                &format!("Method {method} is unimplemented.").to_utf16_vec()))));
    }
    let reply: Parcel = result.parcel.ok_or_else(|| failure::callback_failure_to_status(
        native_throwable_sdk::null_pointer_failure()))?;
    failure::read_exception_status(reply.borrowed_ref())?;
    reply.read().map_err(Status::from)
}

/// Original selected note, without noteOp's additional MODE_ERRORED exception.
pub fn note_operation(service: &Strong<dyn INativeAppOps>, code: i32,
    target: &NativeAppOpTarget, collect_async: bool, message: Option<&str>, collect_message: bool)
    -> binder::Result<NativeAppOpResult> {
    if !service.as_binder().is_remote() {
        return service.noteOperation(code, target, collect_async, message, collect_message);
    }
    transact(service, transactions::noteOperation, "noteOperation", |mut parcel| {
        parcel.write(&code)?; parcel.write(target)?; parcel.write(&collect_async)?;
        parcel.write(&message)?; parcel.write(&collect_message)
    })
}

/// Original selected proxy note with the same complete AttributionSource parcel.
pub fn note_proxy_operation(service: &Strong<dyn INativeAppOps>, code: i32,
    source: &AttributionSourceState, collect_async: bool, message: Option<&str>,
    collect_message: bool, skip_proxy: bool) -> binder::Result<NativeAppOpResult> {
    if !service.as_binder().is_remote() {
        return service.noteProxyOperation(code, source, collect_async, message, collect_message, skip_proxy);
    }
    transact(service, transactions::noteProxyOperation, "noteProxyOperation", |mut parcel| {
        parcel.write(&code)?; parcel.write(source)?; parcel.write(&collect_async)?;
        parcel.write(&message)?; parcel.write(&collect_message)?; parcel.write(&skip_proxy)
    })
}

/// Original explicit-token start, preserving all attribution/collection arguments.
#[allow(clippy::too_many_arguments)]
pub fn start_operation(service: &Strong<dyn INativeAppOps>, token: &binder::SpIBinder,
    code: i32, target: &NativeAppOpTarget, start_if_default: bool, collect_async: bool,
    message: Option<&str>, collect_message: bool, flags: i32, chain_id: i32)
    -> binder::Result<NativeAppOpResult> {
    if !service.as_binder().is_remote() {
        return service.startOperation(token, code, target, start_if_default, collect_async,
            message, collect_message, flags, chain_id);
    }
    transact(service, transactions::startOperation, "startOperation", |mut parcel| {
        parcel.write(token)?; parcel.write(&code)?; parcel.write(target)?;
        parcel.write(&start_if_default)?; parcel.write(&collect_async)?;
        parcel.write(&message)?; parcel.write(&collect_message)?;
        parcel.write(&flags)?; parcel.write(&chain_id)
    })
}

/// Original proxy start uses the same full source Parcel and same Binder.
#[allow(clippy::too_many_arguments)]
pub fn start_proxy_operation(service: &Strong<dyn INativeAppOps>, token: &binder::SpIBinder,
    code: i32, source: &AttributionSourceState, collect_async: bool, message: Option<&str>,
    collect_message: bool, skip_proxy: bool, proxy_flags: i32, proxied_flags: i32, chain_id: i32)
    -> binder::Result<NativeAppOpResult> {
    if !service.as_binder().is_remote() {
        return service.startProxyOperation(token, code, source, false, collect_async, message,
            collect_message, skip_proxy, proxy_flags, proxied_flags, chain_id);
    }
    transact(service, transactions::startProxyOperation, "startProxyOperation", |mut parcel| {
        parcel.write(token)?; parcel.write(&code)?; parcel.write(source)?;
        parcel.write(&false)?; parcel.write(&collect_async)?; parcel.write(&message)?;
        parcel.write(&collect_message)?; parcel.write(&skip_proxy)?;
        parcel.write(&proxy_flags)?; parcel.write(&proxied_flags)?; parcel.write(&chain_id)
    })
}

/// The original per-op cache's remote query; Remote catch/cache policy remains in Manager.
pub fn should_collect_notes(service: &Strong<dyn INativeAppOps>, code: i32) -> binder::Result<bool> {
    if !service.as_binder().is_remote() { return service.shouldCollectNotes(code); }
    transact(service, transactions::shouldCollectNotes, "shouldCollectNotes",
        |mut parcel| parcel.write(&code))
}

/// Original static sService sampling report, not another collection/configuration authority.
pub fn report_runtime_access(service: &Strong<dyn INativeAppOps>, package: &str,
    code: i32, tag: Option<&str>, message: &str) -> binder::Result<NativeAppOpSamplingConfig> {
    if !service.as_binder().is_remote() {
        return service.reportRuntimeAppOpAccessMessageAndGetConfig(package, code, tag, message);
    }
    transact(service, transactions::reportRuntimeAppOpAccessMessageAndGetConfig,
        "reportRuntimeAppOpAccessMessageAndGetConfig", |mut parcel| {
            parcel.write(package)?; parcel.write(&code)?; parcel.write(&tag)?; parcel.write(message)
        })
}
