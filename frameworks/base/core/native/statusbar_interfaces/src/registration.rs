// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated original IStatusBarService registration/UDFPS transactions. This
//! facet joins the existing service Binder; it neither publishes nor owns state.
#![allow(non_snake_case)] // Original Java AIDL facet.
use crate::native_statusbar_interfaces::{service::IStatusBarService, status_bar::{self, IStatusBar}, CallFailure};
use binder::{binder_impl::{BorrowedParcel, TransactionCode}, SpIBinder, Strong};
use crate::native_biometric_interfaces::udfps_refresh_rate_callback::{self, IUdfpsRefreshRateRequestCallback};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::Endpoint;
use native_handler_runtime::CallbackFailure;
use crate::binder_wire::registration as wire;
use crate::native_status_bar_icon::register_result::RegisterStatusBarResult;

struct Receiver<'a>(&'a dyn IStatusBarService);
impl wire::IStatusBarService for Receiver<'_> {
    fn registerStatusBar(&self, callbacks: Option<SpIBinder>)
        -> Result<Option<RegisterStatusBarResult>, CallbackFailure> {
        let callbacks = callbacks.map(status_bar::from_binder).transpose()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        self.0.register_status_bar(callbacks).map_err(|failure| failure.original)
    }
    fn setUdfpsRefreshRateCallback(&self, callback: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        let callback = callback.map(udfps_refresh_rate_callback::from_binder).transpose()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        self.0.set_udfps_refresh_rate_callback(callback).map_err(|failure| failure.original)
    }
}

pub(in crate::native_statusbar_interfaces) fn is_selected(code: TransactionCode) -> bool {
    matches!(code, wire::transactions::registerStatusBar | wire::transactions::setUdfpsRefreshRateCallback)
}
pub(in crate::native_statusbar_interfaces) fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    if !is_selected(code) { return None; }
    let method = wire::methods().into_iter().find(|method| method.code == code)?;
    // SAFETY: the generated original AST metadata contains static UTF-8 literals.
    let (name, trace) = unsafe {
        (std::str::from_utf8_unchecked(std::slice::from_raw_parts(method.name.data, method.name.length)),
         std::str::from_utf8_unchecked(std::slice::from_raw_parts(method.trace.data, method.trace.length)))
    };
    Some(Endpoint { binder_class: "com.android.internal.statusbar.IStatusBarService$Stub",
        method_name: name, transaction_code: code as i32, trace_name: Some(trace) })
}
pub(in crate::native_statusbar_interfaces) fn on_transact(service: &dyn IStatusBarService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    let selected = wire::on_transact(&Receiver(service), code, data, reply)?;
    debug_assert!(selected, "caller selected an original registration transaction");
    Ok(())
}

pub(in crate::native_statusbar_interfaces) fn register_status_bar(target: &SpIBinder, callbacks: Option<Strong<dyn IStatusBar>>)
    -> Result<Option<RegisterStatusBarResult>, CallFailure> {
    let callbacks = callbacks.as_ref().map(|value| value.as_binder());
    wire::proxy::registerStatusBar(target, callbacks.as_ref()).map_err(CallFailure::from)
}
pub(in crate::native_statusbar_interfaces) fn set_udfps_refresh_rate_callback(target: &SpIBinder,
    callback: Option<Strong<dyn IUdfpsRefreshRateRequestCallback>>) -> Result<(), CallFailure> {
    let callback = callback.as_ref().map(|value| value.as_binder());
    wire::proxy::setUdfpsRefreshRateCallback(target, callback.as_ref()).map_err(CallFailure::from)
}
