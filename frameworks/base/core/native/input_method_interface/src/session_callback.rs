// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original one-method IInputMethodSessionCallback oneway interface.
//! This transport owns no sessions or IMMS state; its producer supplies the same receiver.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_session::IInputMethodSession;

/// Original generated Binder descriptor.
pub const DESCRIPTOR: &str = "com.android.internal.inputmethod.IInputMethodSessionCallback";
const SESSION_CREATED: TransactionCode = FIRST_CALL_TRANSACTION;
/// Required callback on the actual session requester, not a default successful receiver.
pub trait IInputMethodSessionCallback: Interface {
    /// Original sessionCreated passes the same nullable typed session Binder.
    fn session_created(&self, session: Option<Strong<dyn IInputMethodSession>>) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IInputMethodSessionCallback[DESCRIPTOR] {
        native: BnInputMethodSessionCallback(on_transact), proxy: BpInputMethodSessionCallback {},
        stability: binder::binder_impl::Stability::default(),
        as_interface: java, framework_binder_dispatch: configure,
    }
}
impl IInputMethodSessionCallback for Binder<BnInputMethodSessionCallback> {
    fn session_created(&self, session: Option<Strong<dyn IInputMethodSession>>) -> Result<(), CallbackFailure> {
        self.0.session_created(session)
    }
}
impl IInputMethodSessionCallback for BpInputMethodSessionCallback {
    fn session_created(&self, session: Option<Strong<dyn IInputMethodSession>>) -> Result<(), CallbackFailure> {
        let binder = session.as_ref().map(|session| session.as_binder());
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), SESSION_CREATED, FLAG_ONEWAY,
            false, |mut parcel| native_binder_death::proxy::write_strong_binder(
                &mut parcel, binder.as_ref()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
}
/// Original Java asInterface: the exact local receiver or a proxy of the same
/// Binder, including a dead remote Binder. Queued clones use this same projection.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IInputMethodSessionCallback>> {
    binder.into_interface().map_err(binder::Status::from)
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == SESSION_CREATED).then_some(Endpoint {
        // Real Native generated Stub allocation; no invented Java anonymous suffix.
        binder_class: std::any::type_name::<BnInputMethodSessionCallback>(),
        method_name: "sessionCreated", transaction_code: code as i32,
        trace_name: Some("AIDL::java::IInputMethodSessionCallback::sessionCreated::server"),
    })
}
fn on_transact(callback: &dyn IInputMethodSessionCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        let session = native_binder_death::proxy::read_strong_binder(data)
            .map(crate::native_input_method_session::from_binder).transpose()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        callback.session_created(session)
    })();
    super::finish_dispatch(&mut dispatch, result, data, reply)
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
            native_framework_binder_dispatch_client::preopen(endpoint, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
