// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected IAppOpsService transactions on the original BnNativeAppOps class.
//! Direct local trait calls never enter this hook; every other slot keeps its
//! original generated decoder/body and the same service allocation.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(target_os = "android")]
use native_framework::framework_permission_aidl;
use super::{AidlTarget, INativeAppOps, NativeAppOpsService};
use binder::binder_impl::{BorrowedParcel, TransactionCode};
use binder::{Status, StatusCode};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOps::transactions;
use native_framework::{native_binder_death::proxy, native_binder_failure_sdk as failure,
    native_framework_binder_dispatch_client::{Endpoint, Transaction},
    native_framework_binder_dispatch_owner as owner};

enum Failure { Decode(StatusCode), Service(Status) }
impl From<StatusCode> for Failure { fn from(value: StatusCode) -> Self { Self::Decode(value) } }
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        transactions::noteOperation => ("noteOperation", "AIDL::java::IAppOpsService::noteOperation::server"),
        transactions::noteProxyOperation => ("noteProxyOperation", "AIDL::java::IAppOpsService::noteProxyOperation::server"),
        transactions::startOperation => ("startOperation", "AIDL::java::IAppOpsService::startOperation::server"),
        transactions::startProxyOperation => ("startProxyOperation", "AIDL::java::IAppOpsService::startProxyOperation::server"),
        transactions::shouldCollectNotes => ("shouldCollectNotes", "AIDL::java::IAppOpsService::shouldCollectNotes::server"),
        transactions::reportRuntimeAppOpAccessMessageAndGetConfig => (
            "reportRuntimeAppOpAccessMessageAndGetConfig",
            "AIDL::java::IAppOpsService::reportRuntimeAppOpAccessMessageAndGetConfig::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.appop.AppOpsService", method_name,
        transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn enforce_no_data(data: &BorrowedParcel<'_>) -> Result<(), Failure> {
    native_framework::native_parcel_owner::enforce_no_data_avail(data)
        .map_err(|error| Failure::Service(failure::callback_failure_to_status(error)))
}
fn write_value<T: binder::binder_impl::Serialize>(reply: &mut BorrowedParcel<'_>, value: &T)
    -> Result<(), Failure> {
    proxy::write_no_exception(reply).map_err(Failure::Service)?;
    reply.write(value).map_err(|error| Failure::Service(error.into()))
}
fn body(service: &NativeAppOpsService, code: TransactionCode, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), Failure> {
    match code {
        transactions::noteOperation => {
            let code: i32 = data.read()?; let target: AidlTarget = data.read()?;
            let collect_async: bool = data.read()?; let message: Option<String> = data.read()?;
            let collect_message: bool = data.read()?;
            enforce_no_data(data)?;
            let value = service.noteOperation(code, &target, collect_async, message.as_deref(), collect_message)
                .map_err(Failure::Service)?;
            write_value(reply, &value)
        }
        transactions::noteProxyOperation => {
            let code: i32 = data.read()?; let source: AttributionSourceState = data.read()?;
            let collect_async: bool = data.read()?; let message: Option<String> = data.read()?;
            let collect_message: bool = data.read()?; let skip_proxy: bool = data.read()?;
            enforce_no_data(data)?;
            let value = service.noteProxyOperation(code, &source, collect_async, message.as_deref(),
                collect_message, skip_proxy).map_err(Failure::Service)?;
            write_value(reply, &value)
        }
        transactions::startOperation => {
            let token: binder::SpIBinder = data.read()?; let code: i32 = data.read()?;
            let target: AidlTarget = data.read()?; let start_if_default: bool = data.read()?;
            let collect_async: bool = data.read()?; let message: Option<String> = data.read()?;
            let collect_message: bool = data.read()?; let flags: i32 = data.read()?;
            let chain_id: i32 = data.read()?;
            enforce_no_data(data)?;
            let value = service.startOperation(&token, code, &target, start_if_default,
                collect_async, message.as_deref(), collect_message, flags, chain_id)
                .map_err(Failure::Service)?;
            write_value(reply, &value)
        }
        transactions::startProxyOperation => {
            let token: binder::SpIBinder = data.read()?; let code: i32 = data.read()?;
            let source: AttributionSourceState = data.read()?; let start_if_default: bool = data.read()?;
            let collect_async: bool = data.read()?; let message: Option<String> = data.read()?;
            let collect_message: bool = data.read()?; let skip_proxy: bool = data.read()?;
            let proxy_flags: i32 = data.read()?; let proxied_flags: i32 = data.read()?;
            let chain_id: i32 = data.read()?;
            enforce_no_data(data)?;
            let value = service.startProxyOperation(&token, code, &source, start_if_default,
                collect_async, message.as_deref(), collect_message, skip_proxy,
                proxy_flags, proxied_flags, chain_id).map_err(Failure::Service)?;
            write_value(reply, &value)
        }
        transactions::shouldCollectNotes => {
            let code: i32 = data.read()?; enforce_no_data(data)?;
            let value = service.shouldCollectNotes(code).map_err(Failure::Service)?;
            write_value(reply, &value)
        }
        transactions::reportRuntimeAppOpAccessMessageAndGetConfig => {
            let package: String = data.read()?; let code: i32 = data.read()?;
            let tag: Option<String> = data.read()?; let message: String = data.read()?;
            enforce_no_data(data)?;
            let value = service.reportRuntimeAppOpAccessMessageAndGetConfig(&package, code,
                tag.as_deref(), &message).map_err(Failure::Service)?;
            write_value(reply, &value)
        }
        _ => Err(Failure::Decode(StatusCode::UNKNOWN_TRANSACTION)),
    }
}
pub(super) fn on_transact(service: &NativeAppOpsService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Option<Result<(), StatusCode>> {
    let mut dispatch = match Transaction::enter(endpoint(code)?) {
        Ok(dispatch) => dispatch,
        Err(status) => return Some(Err(status)),
    };
    // The same pre-header session owns the actual flags/entry failure. No field
    // loan crosses service invocation, nested Binder, prefix writes or callbacks.
    let session = unsafe { dispatch.platform_session() };
    let result = match unsafe { owner::begin_original_body(session) } {
        Err(original) => unsafe { owner::complete_original_failure(session, original, reply) },
        Ok(()) => {
            let result = body(service, code, data, reply);
            // Original inner finally precedes catch/report/exception reply. Its
            // failure replaces any pending result, without losing the original lease.
            match unsafe { owner::finish_original_body(session) } {
                Err(original) => unsafe { owner::complete_original_failure(session, original, reply) },
                Ok(()) => match result {
                    Ok(()) => Ok(()),
                    Err(Failure::Decode(status)) => unsafe { owner::recover_native_decode_failure(session, status, reply) },
                    Err(Failure::Service(status)) => unsafe {
                        owner::complete_original_failure(session, failure::status_to_callback_failure(status), reply)
                    },
                },
            }
        }
    };
    if result.is_ok() { dispatch.finish(data, reply); }
    Some(result)
}
