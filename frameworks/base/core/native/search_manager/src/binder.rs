// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached ISearchManager transaction in its original owner-specific interface.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use ::binder::{binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy,
    TransactionCode}, declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use native_binder_failure_sdk as failures;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_intent::component_reference::ComponentReference;

/// Original AIDL descriptor; other methods retain UNKNOWN_TRANSACTION until supplied.
pub const DESCRIPTOR: &str = "android.app.ISearchManager";
const GLOBAL_ACTIVITY: TransactionCode = FIRST_CALL_TRANSACTION + 3;
/// Original service authority's reached method, including a legitimate null.
pub trait ISearchManager: Interface {
    /// Same cached ComponentName, after service user and component-visibility checks.
    fn global_search_activity(&self) -> Result<Option<ComponentReference>, CallbackFailure>;
}
declare_binder_interface! {
    ISearchManager[DESCRIPTOR] {
        native: BnSearchManager(on_transact), proxy: BpSearchManager {},
        stability: ::binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl ISearchManager for Binder<BnSearchManager> {
    fn global_search_activity(&self) -> Result<Option<ComponentReference>, CallbackFailure> {
        self.0.global_search_activity()
    }
}
impl ISearchManager for BpSearchManager {
    fn global_search_activity(&self) -> Result<Option<ComponentReference>, CallbackFailure> {
        let response = failures::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), GLOBAL_ACTIVITY, 0, true,
            |_| Ok(())).map_err(|original| original.failure)?;
        let reply = response.parcel.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        failures::read_exception(reply.borrowed_ref()).map_err(|original| original.failure)?;
        if native_binder_death::proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        ComponentReference::read_from_parcel(reply.borrowed_ref()).map(Some)
    }
}
/// Original Stub.asInterface: local matching Stub preserves object identity;
/// otherwise use the original Binder, without descriptor probing or relookup.
pub fn from_binder(target: SpIBinder) -> Result<Strong<dyn ISearchManager>, CallbackFailure> {
    if let Ok(local) = Binder::<BnSearchManager>::try_from(target.clone()) {
        Ok(Strong::<dyn ISearchManager>::new(Box::new(local)))
    } else {
        Ok(Strong::<dyn ISearchManager>::new(Box::new(BpSearchManager::from_binder(target)
            .map_err(|status| failures::status_to_callback_failure(status.into()))?)))
    }
}
fn endpoint(code: u32) -> Option<Endpoint> {
    (code == GLOBAL_ACTIVITY).then_some(Endpoint {
        binder_class: "com.android.server.search.SearchManagerService",
        method_name: "getGlobalSearchActivity", transaction_code: code as i32,
        trace_name: Some("AIDL::java::ISearchManager::getGlobalSearchActivity::server"),
    })
}
fn on_transact(service: &dyn ISearchManager, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        let value = service.global_search_activity()?;
        native_binder_death::proxy::write_no_exception(reply)
            .map_err(failures::status_to_callback_failure)?;
        native_binder_death::proxy::write_int(reply, i32::from(value.is_some()))
            .map_err(failures::status_to_callback_failure)?;
        if let Some(value) = value { value.write_to_parcel(reply)?; }
        Ok(())
    })();
    if let Err(original) = result {
        let remote = native_binder_death::is_remote_callback_failure(&original);
        let local = failures::callback_failure_local_exception(original.clone());
        match dispatch.report_original_oneway_exception(&local, remote) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {},
        }
        match unsafe { failures::recover_callback_failure(dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
            Ok(Err(status)) => Err(status),
            Err(_) => Err(StatusCode::INVALID_OPERATION),
        }
    } else { dispatch.finish(data, reply); Ok(()) }
}
fn configure(class: ::binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |entry|
            native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
