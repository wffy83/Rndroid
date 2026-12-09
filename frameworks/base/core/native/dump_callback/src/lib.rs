// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original framework android.window.IDumpCallback.Stub owner. The APP
//! supplies only its anonymous onDump override; native peer identity and Binder
//! dispatch are owned by the SAME shared framework Binder implementation.
mod abi;
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes, Declaration, Implementation, Method};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

struct Stub { _original: Original }
struct Original { _object: Reference,  _on_dump: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void }
// Constructor metadata contains only the SDK's actual typed resident issuer,
// Reference values and function pointers; no APP MAIN payload/Parcel is stored.

// API: C:android.window.IDumpCallback.Stub#<init>()
unsafe extern "C" fn release(data: *mut c_void) { drop(Box::from_raw(data.cast::<Stub>())); }
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(_: *mut c_void, code: u32, _: *const c_void, _: *mut c_void,
    status: *mut i32) -> *mut c_void {
    if code != 1 { *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32; return std::ptr::null_mut(); }
    // The selected cold constructor/register/unregister group never enters
    // transaction 1. Do not route its generated std::File/PFD argument to APP:
    // canonical Frame PFD CREATOR -> enforceNoDataAvail -> original output/
    // close/proto remains a separately required positive-dump group.
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "NativeBoundary: original IDumpCallback.onDump canonical PFD/output is not paired")).into_owned_handle()
}
fn bytes(value: &'static str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
/// Original hidden Stub() constructor and attachInterface(this, DESCRIPTOR).
/// This creates only the same opaque logical Java Binder object. No external
/// native peer/root is materialized until a LauncherApps API transports it.
/// # Safety
/// input contains its actual resident override and weak-outer root callback;
/// output is writable uninitialized storage, initialized only on success.
// API: C:android.window.IDumpCallback.Stub#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_idump_callback_sdk_new(input: *const abi::Override,
    output: *mut Reference) -> *mut c_void {
    let Some(input) = input.as_ref() else { return native_throwable_sdk::null_pointer_failure().into_owned_handle(); };
    let original = Original { _object: input.object.clone(),  _on_dump: input.on_dump };
    let declaration = Declaration { object: input.object.clone(),  source_root: Some(input.root) };
    let implementation = Implementation { context: Box::into_raw(Box::new(Stub { _original: original })).cast(), release, on_transact: transact };
    let method = Method { code: 1, name: bytes("onDump"), trace: bytes("AIDL::java::IDumpCallback::onDump::server") };
    let declaring_name = if input.class_name_length == 0 { &[] } else { std::slice::from_raw_parts(input.class_name, input.class_name_length) };
    let value = crate::native_framework_binder::new_attached_logical(implementation,None,
        b"android.window.IDumpCallback", declaring_name,
        &[method], false, Some(&declaration));
    output.write(value);
    std::ptr::null_mut()
}
