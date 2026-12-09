// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ICountryListener oneway Stub and HandlerExecutor transport.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[cfg(native_framework_libcore)]
use crate::native_country_detector_abi;
use super::{Callback, Country};
use binder::{
    binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION},
    declare_binder_interface, Interface, SpIBinder, StatusCode, Strong,
};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::sync::Arc;
const DESCRIPTOR: &str = "android.location.ICountryListener";
pub trait ICountryListener: Interface {
    fn detected(&self, country: Option<Arc<Country>>) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    ICountryListener[DESCRIPTOR] {
        native: BnCountryListener(on_transact), proxy: BpCountryListener {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl ICountryListener for Binder<BnCountryListener> {
    fn detected(&self, country: Option<Arc<Country>>) -> Result<(), CallbackFailure> {
        self.0.detected(country)
    }
}
impl ICountryListener for BpCountryListener {
    fn detected(&self, _: Option<Arc<Country>>) -> Result<(), CallbackFailure> {
        unreachable!("CountryDetector only constructs its local ListenerTransport Stub")
    }
}
struct Transport {
    callback: Arc<Callback>,
    executor: HandlerExecutor,
}
impl Interface for Transport {}
impl ICountryListener for Transport {
    fn detected(&self, country: Option<Arc<Country>>) -> Result<(), CallbackFailure> {
        let callback = self.callback.clone();
        self.executor
            .execute_fallible_original(move || callback.deliver(country))
    }
}
pub(super) struct ListenerTransport(Strong<dyn ICountryListener>);
impl ListenerTransport {
    pub fn new(
        listener: native_country_detector_abi::Listener,
        source: native_application_abi::SharedReference,
        executor: HandlerExecutor,
    ) -> Self {
        Self(BnCountryListener::new_binder(
            Transport {
                callback: Arc::new(Callback { listener, source }),
                executor,
            },
            binder::BinderFeatures::default(),
        ))
    }
    pub fn binder(&self) -> SpIBinder {
        self.0.as_binder()
    }
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == FIRST_CALL_TRANSACTION).then_some(Endpoint {
        binder_class: "android.location.CountryDetector$ListenerTransport",
        method_name: "onCountryDetected",
        transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::ICountryListener::onCountryDetected::server"),
    })
}
fn on_transact(
    callback: &dyn ICountryListener,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        let country = Country::read(data)?;
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        callback.detected(country)
    })();
    if let Err(failure) = result {
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, false) {
            Some(true) => {
                dispatch.finish(data, reply);
                return Ok(());
            }
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {}
        }
        use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
        let result = unsafe {
            crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
                dispatch.platform_session(),
                failure,
                reply,
            )
        };
        let result = match result {
            Ok(result) => Ok(result),
            Err(failure) => unsafe {
                crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(
                    dispatch.platform_session(),
                    failure,
                )
            },
        };
        return match result {
            Ok(OriginalSyncReply::Written) => {
                dispatch.finish(data, reply);
                Ok(())
            }
            Ok(OriginalSyncReply::Escaped(status)) => Err(status),
            Err(_) => Err(StatusCode::INVALID_OPERATION),
        };
    }
    dispatch.finish(data, reply);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(
    code: u32,
    _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void,
    flags: u32,
    _: *mut std::ffi::c_void,
) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint| {
        native_framework_binder_dispatch_client::preopen(endpoint, flags)
    })
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
