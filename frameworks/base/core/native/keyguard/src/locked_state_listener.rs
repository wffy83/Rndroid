// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original oneway IKeyguardLockedStateListener, retained by WMS RemoteCallbackList.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_keyguard_client::KeyguardCallFailure;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;

const DESCRIPTOR: &str = "com.android.internal.policy.IKeyguardLockedStateListener";

/// The constructor-issued listener, not a WMS-local callback replacement.
pub trait IKeyguardLockedStateListener: Interface {
    /// Original onKeyguardLockedStateChanged(bool), transaction one.
    fn on_keyguard_locked_state_changed(&self, locked: bool) -> Result<(), KeyguardCallFailure>;
    /// Virtual Object.toString supplied by the true local callback producer.
    fn original_object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
}
declare_binder_interface! {
    IKeyguardLockedStateListener[DESCRIPTOR] {
        native: BnKeyguardLockedStateListener(on_transact), proxy: BpKeyguardLockedStateListener {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IKeyguardLockedStateListener for Binder<BnKeyguardLockedStateListener> {
    fn on_keyguard_locked_state_changed(&self, locked: bool) -> Result<(), KeyguardCallFailure> {
        self.0.on_keyguard_locked_state_changed(locked)
    }
    fn original_object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.0.original_object_to_string_utf16()
    }
}
impl IKeyguardLockedStateListener for BpKeyguardLockedStateListener {
    fn on_keyguard_locked_state_changed(&self, locked: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |mut data| {
                native_binder_death::proxy::write_int(&mut data, i32::from(locked))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }).map_err(KeyguardCallFailure::from)?;
        drop(reply);
        Ok(())
    }
    fn original_object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        native_binder_death::binder_proxy_object_to_string_utf16(&self.binder)
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Native local Keyguard listener has no constructor-issued diagnostic")))
    }
}

/// Original Stub.asInterface preserves the actual local callback allocation.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IKeyguardLockedStateListener>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IKeyguardLockedStateListener>() {
            return Ok(local);
        }
    }
    Ok(Strong::new(Box::new(BpKeyguardLockedStateListener::from_binder(binder)?)))
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == FIRST_CALL_TRANSACTION).then_some(Endpoint {
        binder_class: "android.app.KeyguardManager$1",
        method_name: "onKeyguardLockedStateChanged", transaction_code: code as i32,
        trace_name: Some("AIDL::java::IKeyguardLockedStateListener::onKeyguardLockedStateChanged::server"),
    })
}
fn on_transact(callback: &dyn IKeyguardLockedStateListener, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        let locked = native_binder_death::proxy::read_int(data) != 0;
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        callback.on_keyguard_locked_state_changed(locked).map_err(|error| error.failure)
    })();
    if let Err(failure) = result {
        return crate::native_keyguard_client::recover_failure(&mut dispatch, failure, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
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
