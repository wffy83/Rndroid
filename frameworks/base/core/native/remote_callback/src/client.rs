// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/RemoteCallback.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original `RemoteCallback` value over the one process-shared IRemoteCallback owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_remote_callback_client;

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::unstable_api::{new_spibinder, AIBinder};
use binder::{SpIBinder, StatusCode};
use native_bundle_object_client::Bundle;
use native_handler_runtime::CallbackFailure;
use native_framework_binder_client::LocalInterface;
use std::ffi::c_void;
use std::sync::Arc;

#[repr(C)]
struct ListenerReference {
    data: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    on_result: unsafe extern "C" fn(*const c_void, *mut c_void, *mut *mut c_void) -> i32,
}

const DESCRIPTOR: &str = "android.os.IRemoteCallback";

#[repr(C)]
struct LocalTable {
    send_result: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32,
}

extern "C" {
    fn native_remote_callback_new(
        listener: *const ListenerReference,
        output: *mut *mut AIBinder,
    ) -> i32;
}

/// Original `RemoteCallback.OnResultListener`; with no Handler it runs on the inbound Binder
/// thread. Implementations own their domain-specific Bundle validation and completion policy.
pub trait OnResultListener: Send + Sync + 'static {
    /// Receives the original nullable Bundle. A non-null empty Bundle is not converted to null.
    fn on_result(&self, result: Option<Bundle>) -> Result<(), CallbackFailure>;
}

struct Delivery(Arc<dyn OnResultListener>);

unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Delivery>());
}

unsafe extern "C" fn release(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<Delivery>());
}

// API: M:android.os.RemoteCallback.OnResultListener#onResult(android.os.Bundle)
unsafe extern "C" fn on_result(data: *const c_void, bundle: *mut c_void,
    failure: *mut *mut c_void) -> i32 {
    if failure.is_null() { return StatusCode::UNEXPECTED_NULL as i32; }
    *failure = std::ptr::null_mut();
    // Opaque API reference only: APP code never reads a Frame Rust Bundle/object layout.
    let result = (!bundle.is_null()).then(|| Bundle::from_borrowed(bundle));
    if let Err(error) = (*data.cast::<Delivery>()).0.on_result(result) {
        *failure = error.into_owned_handle();
    }
    0
}

/// One Parcelable RemoteCallback identity. This is a Binder-backed value, not a new service.
#[derive(Clone)]
pub struct RemoteCallback {
    binder: SpIBinder,
    local_listener: Option<Arc<dyn OnResultListener>>,
    local_interface: Option<Arc<LocalInterface>>,
}

impl RemoteCallback {
    /// Constructs `RemoteCallback(listener, null)` with one local IRemoteCallback Binder.
    pub fn new(listener: Arc<dyn OnResultListener>) -> Result<Self, StatusCode> {
        let delivery = Arc::new(Delivery(Arc::clone(&listener)));
        let data = Arc::into_raw(delivery).cast();
        let reference = ListenerReference {
            data,
            retain,
            release,
            on_result,
        };
        let mut binder = std::ptr::null_mut();
        let status = unsafe { native_remote_callback_new(&reference, &mut binder) };
        unsafe { release(data) };
        if status != 0 {
            return Err(binder::Status::from(status).transaction_error());
        }
        let binder = unsafe { new_spibinder(binder) }.ok_or(StatusCode::UNEXPECTED_NULL)?;
        Ok(Self {
            binder,
            local_listener: Some(listener),
            local_interface: None,
        })
    }

    /// The same Binder written by `RemoteCallback.writeToParcel`.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }

    /// Writes the Parcelable body (one strong Binder), without the outer typed marker.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.binder)
    }

    /// Reads the Parcelable body, preserving the remote Binder identity.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let binder: SpIBinder = parcel.read()?;
        Ok(Self::from_binder(binder))
    }

    /// Original Parcelable body already decoded by the Content Bundle transport. Preserve
    /// Stub.asInterface's local identity and synchronous same-thread callback behavior.
    pub fn from_binder(binder: SpIBinder) -> Self {
        let local_interface = LocalInterface::query(&binder, DESCRIPTOR).map(Arc::new);
        Self {
            binder,
            local_listener: None,
            local_interface,
        }
    }

    /// Java `sendResult`: direct same-thread listener dispatch for a local callback, otherwise
    /// an oneway IRemoteCallback transaction. RemoteException is ignored by this Java API.
    pub fn send_result(&self, result: Option<&Bundle>) -> Result<(), CallbackFailure> {
        if let Some(listener) = &self.local_listener {
            return listener.on_result(result.cloned());
        }
        if let Some(local) = &self.local_interface {
            // Stub.asInterface's cached local owner; no Binder entry, identity clear or queue.
            let mut failure = std::ptr::null_mut();
            let code = unsafe { (local.table::<LocalTable>().send_result)(local.context(),
                result.map_or(std::ptr::null_mut(), |bundle| bundle.as_owner_reference().cast_mut()), &mut failure) };
            if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
            return if code == 0 { Ok(()) } else {
                Err(native_binder_death::failure::status_to_callback_failure(binder::Status::from(code)))
            };
        }
        let descriptor = DESCRIPTOR.to_utf16_vec();
        match native_binder_failure_sdk::transact_with_descriptor(&self.binder, &descriptor,
            FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false, |mut data| {
                // Only true IPC parcels the Bundle, after its original typed-object marker.
                native_binder_failure_sdk::write_int(&mut data, i32::from(result.is_some()))?;
                match result {
                    None => Ok(()),
                    Some(bundle) => Bundle::write_nullable(&mut data, Some(bundle)).map_err(|error| match error {
                        native_bundle_object_client::WriteError::Callback(original) => original,
                        native_bundle_object_client::WriteError::Parcel(status) =>
                            native_binder_death::failure::status_to_callback_failure(status.into()),
                    }),
                }
            }) {
            // Unversioned Java IRemoteCallback's transact(false) has no default implementation
            // and no return Parcel. RemoteCallback also catches checked RemoteException only.
            Ok(_) => Ok(()),
            Err(error) if error.remote_exception => Ok(()),
            Err(error) => Err(error.failure),
        }
    }
}
