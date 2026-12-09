// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/RemoteCallback.java
//   Copyright (C) 2010 The Android Open Source Project

//! Process-shared original `RemoteCallback` Binder endpoint and parcel transport.

#[cfg(not(native_framework_libcore))]
extern crate self as native_remote_callback;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, Proxy, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::unstable_api::{AIBinder, AsNative};
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, Status, StatusCode, Strong};
use crate::native_bundle_object::BundleReference as Bundle;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::Arc;

const DESCRIPTOR: &str = "android.os.IRemoteCallback";

#[repr(C)]
/// Borrowed listener vtable transferred to one local Binder for its full lifetime.
pub struct ListenerReference {
    /// Non-null listener allocation, retained before constructing the Binder.
    data: *const c_void,
    /// Retains `data` once for the local Binder.
    retain: unsafe extern "C" fn(*const c_void),
    /// Releases that same reference when the local Binder is destroyed.
    release: unsafe extern "C" fn(*const c_void),
    /// Android API callback: borrowed nullable original Bundle-object reference, not Parcel.
    on_result: unsafe extern "C" fn(*const c_void, *mut c_void, *mut *mut c_void) -> i32,
}

unsafe impl Send for ListenerReference {}
unsafe impl Sync for ListenerReference {}

impl Drop for ListenerReference {
    fn drop(&mut self) {
        unsafe { (self.release)(self.data) }
    }
}

/// API-34 `android.os.IRemoteCallback` one-way result endpoint.
pub trait IRemoteCallback: Interface {
    /// Delivers the nullable result Bundle on the original Binder callback thread.
    fn send_result(&self, result: Option<Bundle>) -> binder::Result<()>;
}

declare_binder_interface! {
    IRemoteCallback[DESCRIPTOR] {
        native: BnRemoteCallback(on_transact),
        proxy: BpRemoteCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

impl IRemoteCallback for BpRemoteCallback {
    fn send_result(&self, result: Option<Bundle>) -> binder::Result<()> {
        let sent = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, i32::from(result.is_some()))?;
                if result.is_some() { Bundle::write_nullable(&mut data, result.as_ref()) }
                else { Ok(()) }
            }).map_err(|error| native_binder_death::failure::callback_failure_to_status(error.failure))?;
        drop(sent);
        Ok(())
    }
}

/// Original Stub.asInterface preserves the same local object and remote Binder identity.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IRemoteCallback>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IRemoteCallback>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpRemoteCallback::from_binder(binder)?)))
}

impl IRemoteCallback for Binder<BnRemoteCallback> {
    fn send_result(&self, result: Option<Bundle>) -> binder::Result<()> {
        self.0.send_result(result)
    }
}

enum Listener {
    Api(ListenerReference),
    Platform(Arc<dyn crate::native_remote_callback_client::OnResultListener>),
}
impl Listener {
    fn invoke(&self, result: Option<&Bundle>) -> Result<(), CallbackFailure> {
        match self {
            // Platform owners call their same Rust listener directly. No APP reads this trait
            // or Bundle layout: its original Android API boundary is the opaque reference below.
            Self::Platform(listener) => listener.on_result(result.map(|bundle| unsafe {
                native_bundle_object_client::Bundle::from_borrowed(bundle.as_owner_reference())
            })),
            Self::Api(listener) => {
                let mut failure = std::ptr::null_mut();
                let code = unsafe { (listener.on_result)(listener.data,
                    result.map_or(std::ptr::null_mut(), |bundle| bundle.as_owner_reference().cast_mut()), &mut failure) };
                if !failure.is_null() { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
                else if code == 0 { Ok(()) }
                else { Err(native_binder_failure_sdk::status_to_callback_failure(Status::from(code))) }
            }
        }
    }
}
struct LocalCallback(Arc<Listener>);
impl Interface for LocalCallback {}

impl IRemoteCallback for LocalCallback {
    fn send_result(&self, result: Option<Bundle>) -> binder::Result<()> {
        // Java's no-Handler RemoteCallback invokes OnResultListener with this SAME Bundle.
        // The API SDK reference retains original object identity, never a Rust APP layout.
        self.0.invoke(result.as_ref()).map_err(native_binder_death::failure::callback_failure_to_status)
    }
}

fn endpoint() -> Endpoint {
    Endpoint { binder_class: "android.os.RemoteCallback$1", method_name: "sendResult",
        transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IRemoteCallback::sendResult::server") }
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, _: *mut c_void) -> *mut c_void {
    if code == FIRST_CALL_TRANSACTION {
        native_framework_binder_dispatch_client::preopen(endpoint(), flags)
    } else { std::ptr::null_mut() }
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

#[repr(C)]
struct LocalTable {
    send_result: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32,
}
// API: M:android.os.RemoteCallback#sendResult(android.os.Bundle)
unsafe extern "C" fn send_local(context: *mut c_void, bundle: *mut c_void,
    failure: *mut *mut c_void) -> i32 {
    let listener = &*context.cast::<Arc<Listener>>();
    let bundle = (!bundle.is_null()).then(|| Bundle::from_owner_reference(bundle));
    *failure = listener.invoke(bundle.as_ref()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle);
    0
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Listener>>()));
}
static LOCAL_TABLE: LocalTable = LocalTable { send_result: send_local };

fn bind_listener(local: Arc<Listener>) -> Result<SpIBinder, StatusCode> {
    let binder = BnRemoteCallback::new_binder(LocalCallback(Arc::clone(&local)),
        BinderFeatures::default()).as_binder();
    // The newly allocated local Stub owns this Send+Sync listener; the exact
    // resident descriptor/table match, and attach consumes the Box on both paths.
    // Listener contains no strong reference back to this Binder.
    if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
        Box::into_raw(Box::new(local)).cast(), (&LOCAL_TABLE as *const LocalTable).cast(), release_local) } {
        return Err(StatusCode::INVALID_OPERATION);
    }
    Ok(binder)
}

/// The same RemoteCallback(listener, null) for same-platform owners. This is not an APP
/// Rust ABI: SettingsProvider/ExtServices use only the existing Android API C SDK reference.
pub fn new_original(listener: Arc<dyn crate::native_remote_callback_client::OnResultListener>)
    -> Result<crate::native_remote_callback_client::RemoteCallback, StatusCode> {
    let binder = bind_listener(Arc::new(Listener::Platform(listener)))?;
    Ok(crate::native_remote_callback_client::RemoteCallback::from_binder(binder))
}

fn on_transact(
    service: &dyn IRemoteCallback,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION {
        return Err(StatusCode::UNKNOWN_TRANSACTION);
    }
    let mut dispatch = Transaction::enter(endpoint())?;
    let result: Result<(), CallbackFailure> = (|| {
        let present = native_binder_death::proxy::read_int(data);
        let result = if present == 0 { None } else { Bundle::read_nullable(data)? };
        // IRemoteCallback Stub consumes Bundle before enforceNoDataAvail, preserving ordering.
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        service.send_result(result).map_err(native_binder_failure_sdk::status_to_callback_failure)
    })();
    if let Err(original) = result {
        return match unsafe { native_binder_failure_sdk::recover_callback_failure(
            dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
            Ok(Err(status)) => Err(status),
            Err(original) => std::panic::panic_any(original),
        };
    }
    dispatch.finish(data, reply);
    Ok(())
}

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
}

/// Creates one original local IRemoteCallback Binder. The returned strong ref transfers to the
/// client; this owner retains the listener reference until Binder destruction.
/// # Safety
/// `listener` and `output` address valid initialized/writable objects for this call.
#[no_mangle]
pub unsafe extern "C" fn native_remote_callback_new(
    listener: *const ListenerReference,
    output: *mut *mut AIBinder,
) -> i32 {
    if listener.is_null() || output.is_null() {
        return StatusCode::UNEXPECTED_NULL as i32;
    }
    let listener = &*listener;
    if listener.data.is_null() {
        return StatusCode::UNEXPECTED_NULL as i32;
    }
    (listener.retain)(listener.data);
    let local = Arc::new(Listener::Api(ListenerReference {
        data: listener.data,
        retain: listener.retain,
        release: listener.release,
        on_result: listener.on_result,
    }));
    let binder = match bind_listener(local) { Ok(binder) => binder, Err(error) => return error as i32 };
    let raw = binder.as_native().cast_mut();
    AIBinder_incStrong(raw);
    *output = raw;
    0
}
