// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/UpdateLock.java
//   Copyright (C) 2012 The Android Open Source Project

//! Original core/java/android/os/IUpdateLock.aidl generated local/Stub/Proxy
//! boundary. All state remains in its implementing original service. Reuse
//! Framework Binder's logical holder, attachInterface and execTransact owner,
//! not NDK-only dispatch or a second protocol. Nullable UTF-16 String and Binder
//! values follow the original Java AIDL, including local calls without parcels.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::{binder_impl::BorrowedParcel, SpIBinder};
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes, Implementation, Method};
use native_binder_death::proxy;
use native_binder_failure_sdk::{status_to_callback_failure, BinderTransactionFailure};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;
const DESCRIPTOR: &str = "android.os.IUpdateLock";

/// Original generated interface implemented by the actual service. Its enclosing
/// object root follows the already-shared resident Binder declaration contract.
pub trait Handler: Send + Sync + 'static {
    /// Same real enclosing owner through publication/invoke and final foreign RETURN.
    /// A declaration captures that owner weakly; published Binder peers acquire it.
    fn root(&self) -> Result<Reference>;
    /// Original acquireUpdateLock; null token/tag remain representable here.
    fn acquire_update_lock(&self, token: Option<&SpIBinder>, tag: Option<&[u16]>) -> Result<()>;
    /// Original releaseUpdateLock; permissions/death and lock state stay in the service.
    fn release_update_lock(&self, token: Option<&SpIBinder>) -> Result<()>;
}

/// Original IInterface view. Holding table: binder / original strong IBinder /
/// same identity and proxy transport / final view; local / queryLocalInterface
/// snapshot plus real enclosing root / direct local dispatch / final view.
#[derive(Clone)]
pub struct Interface {
    binder: SpIBinder,
    local: Option<Arc<LocalInterface>>,
}
impl Interface {
    /// Original Stub.asInterface, without a descriptor IPC or new identity.
    pub fn as_interface(binder: Option<SpIBinder>) -> Option<Self> {
        let binder = binder?;
        let local = LocalInterface::query(&binder, DESCRIPTOR).map(Arc::new);
        Some(Self { binder, local })
    }
    /// Original IInterface.asBinder, retaining this same Binder.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }
    /// Same local direct call or synchronous Java AIDL Proxy. Original checked
    /// RemoteException membership is retained separately from unchecked CF.
    pub fn acquire(
        &self,
        token: Option<&SpIBinder>,
        tag: Option<&[u16]>,
    ) -> std::result::Result<(), BinderTransactionFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().acquire)(local.context(), token, tag) }
                .map_err(local_failure);
        }
        self.transact(1, |mut parcel| {
            proxy::write_strong_binder(&mut parcel, token).map_err(status_to_callback_failure)?;
            native_binder_failure_sdk::write_string(&mut parcel, tag)
        })
    }
    /// Original second AIDL method; the same token is never replaced by a cookie.
    pub fn release(
        &self,
        token: Option<&SpIBinder>,
    ) -> std::result::Result<(), BinderTransactionFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().release)(local.context(), token) }
                .map_err(local_failure);
        }
        self.transact(2, |mut parcel| {
            proxy::write_strong_binder(&mut parcel, token).map_err(status_to_callback_failure)
        })
    }
    fn transact(
        &self,
        code: u32,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<()>,
    ) -> std::result::Result<(), BinderTransactionFailure> {
        let response = native_binder_failure_sdk::transact_with_descriptor(
            &self.binder,
            &DESCRIPTOR.encode_utf16().collect::<Vec<_>>(),
            code,
            0,
            true,
            write,
        )?;
        // IUpdateLock is unversioned and has no @JavaDefault. Android 14's Java
        // generator does not throw on handled=false: it still reads the reply.
        // A synchronous reply is retained by the shared Binder owner even then.
        let mut parcel = response.parcel.expect("original synchronous Binder reply");
        native_binder_failure_sdk::read_exception(&parcel.borrowed())
    }
}
fn local_failure(failure: CallbackFailure) -> BinderTransactionFailure {
    let remote_exception = native_binder_death::is_remote_callback_failure(&failure);
    BinderTransactionFailure {
        failure,
        remote_exception,
    }
}

struct Original {
    handler: Arc<dyn Handler>,
}
/// Original generated Stub base. Holding table: original / declaration metadata
/// owning the service's weak enclosing bridge / whole Stub; logical / original
/// Framework Binder holder, weak peer cache / same Stub identity / whole Stub.
/// Only published peer/local-interface leases strongly acquire the actual owner.
/// It is therefore not a strong service→Stub→service cycle or a service registry.
pub struct Stub {
    original: Arc<Original>,
    logical: Reference,
}
impl Stub {
    /// Original Stub constructor. binder_class is the actual implementing class
    /// (e.g. com.android.server.UpdateLockService), not a second service authority.
    pub fn new(handler: Arc<dyn Handler>, binder_class: &'static str) -> Self {
        let original = Arc::new(Original { handler });
        let object = unsafe { Reference::from_raw_parts(
            Arc::into_raw(original.clone()).cast(),
            retain,
            release,
        ) };
        let implementation = Implementation {
            context: Box::into_raw(Box::new(original.clone())).cast(),
            release: release_implementation,
            on_transact: transact,
        };
        let methods = [
            Method {
                code: 1,
                name: span("acquireUpdateLock"),
                trace: span("AIDL::java::IUpdateLock::acquireUpdateLock::server"),
            },
            Method {
                code: 2,
                name: span("releaseUpdateLock"),
                trace: span("AIDL::java::IUpdateLock::releaseUpdateLock::server"),
            },
        ];
        let logical = unsafe {
            crate::native_framework_binder::new_attached_logical_resident(
                implementation,
                &object,
                root,
                DESCRIPTOR.as_bytes(),
                binder_class.as_bytes(),
                &methods,
                false,
            )
        };
        Self { original, logical }
    }
    /// Original same Binder publication, installing this interface's original
    /// direct local projection. Enclosing owner retention covers final callbacks.
    pub fn as_binder(&self) -> Result<SpIBinder> {
        let root = self.original.handler.root()?;
        let binder = crate::native_framework_binder::binder_from_logical(&self.logical)?;
        if LocalInterface::query(&binder, DESCRIPTOR).is_none() {
            let context = Box::new(LocalContext {
                original: self.original.clone(),
                _root: root,
            });
            if !unsafe {
                native_framework_binder_client::attach_interface(
                    &binder,
                    DESCRIPTOR,
                    Box::into_raw(context).cast(),
                    (&LOCAL as *const LocalTable).cast(),
                    release_local,
                )
            } {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "original local IUpdateLock attachment rejected",
                )));
            }
        }
        Ok(binder)
    }
}
struct LocalContext {
    original: Arc<Original>,
    _root: Reference,
}
#[repr(C)]
struct LocalTable {
    acquire: unsafe fn(*mut c_void, Option<&SpIBinder>, Option<&[u16]>) -> Result<()>,
    release: unsafe fn(*mut c_void, Option<&SpIBinder>) -> Result<()>,
}
static LOCAL: LocalTable = LocalTable {
    acquire: local_acquire,
    release: local_release,
};
unsafe fn local_acquire(
    context: *mut c_void,
    token: Option<&SpIBinder>,
    tag: Option<&[u16]>,
) -> Result<()> {
    (&*context.cast::<LocalContext>())
        .original
        .handler
        .acquire_update_lock(token, tag)
}
unsafe fn local_release(context: *mut c_void, token: Option<&SpIBinder>) -> Result<()> {
    (&*context.cast::<LocalContext>())
        .original
        .handler
        .release_update_lock(token)
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalContext>()));
}
fn span(value: &str) -> Bytes {
    Bytes {
        data: value.as_ptr(),
        length: value.len(),
    }
}
fn finish(value: Result<()>) -> *mut c_void {
    value
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<Original>());
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<Original>()));
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_implementation(value: *mut c_void) {
    drop(Box::from_raw(value.cast::<Arc<Original>>()));
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn root(value: *const c_void, output: *mut Reference) -> *mut c_void {
    finish(
        (*value.cast::<Original>())
            .handler
            .root()
            .map(|root| output.write(root)),
    )
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(
    value: *mut c_void,
    code: u32,
    input: *const c_void,
    reply: *mut c_void,
    status: *mut i32,
) -> *mut c_void {
    let original = &**value.cast::<Arc<Original>>();
    finish((|| {
        let input = BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut reply = BorrowedParcel::from_raw(reply.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match code {
            1 => {
                let token = proxy::read_strong_binder(&input);
                let tag = proxy::read_string16_original(&input)?;
                crate::native_parcel_owner::enforce_no_data_avail(&input)?;
                original
                    .handler
                    .acquire_update_lock(token.as_ref(), tag.as_deref())?;
            }
            2 => {
                let token = proxy::read_strong_binder(&input);
                crate::native_parcel_owner::enforce_no_data_avail(&input)?;
                original.handler.release_update_lock(token.as_ref())?;
            }
            _ => {
                status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);
                return Ok(());
            }
        }
        native_binder_failure_sdk::write_no_exception_status(&mut reply)
            .map_err(status_to_callback_failure)
    })())
}
