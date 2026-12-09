// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original ICancellationSignal.aidl, including its local direct/oneway proxy
//! distinction. Wire metadata and request/dispatch bodies come from its single
//! original AIDL declaration. Only CancellationSignal's private Transport has the additional
//! fromTransport projection; a same-descriptor implementation cannot claim it.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use crate::native_cancellation_signal::CancellationSignal;
use binder::{binder_impl::BorrowedParcel, SpIBinder};
use native_application_abi::{Reference, SharedReference};
use native_binder_constructor_abi::Implementation;
use native_binder_failure_sdk::BinderTransactionFailure;
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::binder_wire::cancellation_signal as wire;
#[cfg(not(native_framework_libcore))]
use native_icancellation_signal_aidl::aidl::android::os::ICancellationSignal as wire;
use std::{
    ffi::c_void,
    sync::{Arc, Weak},
};
use wire::DESCRIPTOR;
type Result<T> = std::result::Result<T, BinderTransactionFailure>;

/// The original implementing object's oneway method. A local asInterface call
/// still invokes it synchronously on its caller and can throw that same CF.
pub trait Handler: Send + Sync {
    /// Acquires the actual enclosing implementing object, not a second Stub root.
    fn root(&self) -> std::result::Result<Reference, CallbackFailure>;
    /// Original cancel override.
    fn cancel(&self) -> std::result::Result<(), CallbackFailure>;
}
/// binder / actual IBinder / owned member / original Proxy target / final Proxy.
struct Proxy {
    binder: SpIBinder,
}
/// view / actual Stub+owner / API lease / local calls / final Local.
/// binder / same IBinder / owned member / asBinder / final Local.
struct Local {
    view: LocalInterface,
    binder: SpIBinder,
    identity: usize,
}
#[derive(Clone)]
enum Kind {
    Transport(Arc<Transport>),
    Local(Arc<Local>),
    Proxy(Arc<Proxy>),
}
/// Original ICancellationSignal object reference, preserving object identity.
///
/// | Field | Target / relationship / purpose / retirement |
/// |---|---|
/// | Transport | original private Transport / owned object / direct cancel and fromTransport / last reference |
/// | Local.view | original local Stub and enclosing owner / independent API lease / direct method/table / last reference |
/// | Local.binder | same real IBinder / owned native reference / original asBinder / last reference |
/// | Proxy | original generated Proxy and its Binder / owned object / one-way IPC / last proxy reference |
#[derive(Clone)]
pub struct Interface(Kind);
impl Interface {
    /// Original Stub.asInterface: nullable local lookup, otherwise a new Proxy.
    /// No descriptor transaction or NDK associateClass is performed.
    pub fn as_interface(binder: Option<SpIBinder>) -> Option<Self> {
        binder.map(|binder| match LocalInterface::query(&binder, DESCRIPTOR) {
            Some(view) => {
                let identity = unsafe { (view.table::<LocalTable>().identity)(view.context()) };
                Self(Kind::Local(Arc::new(Local {
                    view,
                    binder,
                    identity,
                })))
            }
            None => Self(Kind::Proxy(Arc::new(Proxy { binder }))),
        })
    }
    /// Original same Binder. This never substitutes transport-object identity
    /// for the identity of its CancellationSignal member.
    pub fn as_binder(&self) -> std::result::Result<SpIBinder, CallbackFailure> {
        match &self.0 {
            Kind::Transport(value) => value.stub.as_binder(),
            Kind::Local(value) => Ok(value.binder.clone()),
            Kind::Proxy(value) => Ok(value.binder.clone()),
        }
    }
    /// Direct local call or the generated FLAG_ONEWAY/null-reply proxy body.
    pub fn cancel(&self) -> Result<()> {
        match &self.0 {
            Kind::Transport(value) => value.signal.cancel().map_err(local_failure),
            Kind::Local(value) => unsafe {
                (value.view.table::<LocalTable>().cancel)(value.view.context())
                    .map_err(local_failure)
            },
            Kind::Proxy(value) => wire::proxy::cancel(&value.binder).map_err(proxy_failure),
        }
    }
    pub(in crate::native_cancellation_signal) fn same_object(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
    fn identity(&self) -> usize {
        match &self.0 {
            Kind::Transport(value) => Arc::as_ptr(value) as usize,
            Kind::Local(value) => value.identity,
            Kind::Proxy(value) => Arc::as_ptr(value) as usize,
        }
    }
    pub(in crate::native_cancellation_signal) fn transport_signal(&self) -> Option<Arc<CancellationSignal>> {
        match &self.0 {
            Kind::Transport(value) => Some(value.signal.clone()),
            Kind::Local(value) => unsafe {
                (value.view.table::<LocalTable>().transport)(value.view.context())
            },
            Kind::Proxy(_) => None,
        }
    }
}
// Only IPC failures take the existing Binder Status adapter. Local calls keep
// the same CallbackFailure directly, including its source and original thread.
fn proxy_failure(status: binder::Status) -> BinderTransactionFailure {
    let remote_exception = native_binder_death::is_remote_aidl_exception_status(&status);
    BinderTransactionFailure {
        remote_exception,
        failure: native_binder_failure_sdk::status_to_callback_failure(status),
    }
}
fn local_failure(failure: CallbackFailure) -> BinderTransactionFailure {
    BinderTransactionFailure {
        remote_exception: native_binder_death::is_remote_callback_failure(&failure),
        failure,
    }
}
/// handler / actual weak inward implementation bridge / owned metadata / dispatch / final Stub or peer.
/// transport / private Transport / weak inward / exact class projection / final metadata.
struct Original {
    handler: Arc<dyn Handler>,
    transport: Option<Weak<Transport>>,
}
impl wire::ICancellationSignal for Original {
    fn cancel(&self) -> std::result::Result<(), CallbackFailure> {
        self.handler.cancel()
    }
}
/// Original generated Stub base. Metadata owns only the implementing owner's
/// declared handler bridge; an enclosing owner must use a weak inward bridge.
///
/// | Field | Target / relationship / purpose / retirement |
/// |---|---|
/// | original | original handler/declaration metadata / owned / direct and onTransact calls / last Stub/native peer |
/// | logical | Framework Binder holder / owned, weak native-peer cache / same Binder identity / last Stub/native peer |
/// | Original.transport | private Transport only / weak inward edge / exact fromTransport type projection / metadata retirement |
///
/// Native peer and local leases acquire the complete actual owner through root.
/// The holder never owns a native peer, so owner→Stub→peer→owner is not a cycle.
pub struct Stub {
    original: Arc<Original>,
    logical: SharedReference,
}
impl Stub {
    /// Original Stub base for an actual implementing class. Its own state,
    /// permissions and lifetime remain in that class, not in this interface.
    pub fn new(handler: Arc<dyn Handler>, binder_class: &'static str) -> Self {
        Self::construct(handler, binder_class, None)
    }
    fn construct(
        handler: Arc<dyn Handler>,
        binder_class: &'static str,
        transport: Option<Weak<Transport>>,
    ) -> Self {
        let original = Arc::new(Original { handler, transport });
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
        let methods = wire::methods();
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
        Self { original, logical: unsafe { SharedReference::from_owned(logical) } }
    }
    /// Publishes this same original Binder and its local-interface projection.
    pub fn as_binder(&self) -> std::result::Result<SpIBinder, CallbackFailure> {
        let root = self.original.handler.root()?;
        let binder = crate::native_framework_binder::binder_from_logical(self.logical.as_reference())?;
        if LocalInterface::query(&binder, DESCRIPTOR).is_none() {
            let context = Box::new(LocalContext {
                original: self.original.clone(),
                _root: root,
            });
            assert!(
                unsafe {
                    native_framework_binder_client::attach_interface(
                        &binder,
                        DESCRIPTOR,
                        Box::into_raw(context).cast(),
                        (&LOCAL as *const LocalTable).cast(),
                        release_local,
                    )
                },
                "original local Stub must accept attachInterface"
            );
        }
        Ok(binder)
    }
}
/// original / Stub declaration metadata / owned / local dispatch / final local lease.
/// _root / complete implementing object / API lease / enclose calls and final release / final local lease.
struct LocalContext {
    original: Arc<Original>,
    _root: Reference,
}
struct LocalTable {
    cancel: unsafe fn(*mut c_void) -> std::result::Result<(), CallbackFailure>,
    identity: unsafe fn(*mut c_void) -> usize,
    transport: unsafe fn(*mut c_void) -> Option<Arc<CancellationSignal>>,
}
static LOCAL: LocalTable = LocalTable {
    cancel: local_cancel,
    identity: local_identity,
    transport: local_transport,
};
unsafe fn local_cancel(context: *mut c_void) -> std::result::Result<(), CallbackFailure> {
    (&*context.cast::<LocalContext>()).original.handler.cancel()
}
unsafe fn local_identity(context: *mut c_void) -> usize {
    let original = &(&*context.cast::<LocalContext>()).original;
    original.transport.as_ref().map_or_else(
        || Arc::as_ptr(original) as usize,
        |value| value.as_ptr() as usize,
    )
}
unsafe fn local_transport(context: *mut c_void) -> Option<Arc<CancellationSignal>> {
    (&*context.cast::<LocalContext>())
        .original
        .transport
        .as_ref()
        .and_then(Weak::upgrade)
        .map(|value| value.signal.clone())
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalContext>()));
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<Original>());
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Original>()));
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn root(context: *const c_void, output: *mut Reference) -> *mut c_void {
    finish(
        (&*context.cast::<Original>())
            .handler
            .root()
            .map(|value| output.write(value)),
    )
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_implementation(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Original>>()));
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(
    context: *mut c_void,
    code: u32,
    input: *const c_void,
    _: *mut c_void,
    status: *mut i32,
) -> *mut c_void {
    let original = &**context.cast::<Arc<Original>>();
    if !wire::is_transaction(code) {
        status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);
        return std::ptr::null_mut();
    }
    finish((|| {
        let parcel = BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        wire::on_transact(original, code, &parcel).map(|_| ())
    })())
}
fn finish<T>(value: std::result::Result<T, CallbackFailure>) -> *mut c_void {
    value
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// Original private Transport. A native/local outward reference roots this same
// object; signal is its original final member, also allowed to escape independently.
/// stub / original Binder superclass / owned member / same logical Binder / final Transport.
/// signal / original final CancellationSignal / owned member / cancellation target / final Transport or independent signal escape.
struct Transport {
    stub: Stub,
    signal: Arc<CancellationSignal>,
}
/// Weak Transport / inward callback metadata / avoid a strong Stub cycle / final metadata.
struct TransportBridge(Weak<Transport>);
impl TransportBridge {
    fn owner(&self) -> Arc<Transport> {
        self.0
            .upgrade()
            .expect("outward Transport reference roots its owner")
    }
}
impl Handler for TransportBridge {
    fn root(&self) -> std::result::Result<Reference, CallbackFailure> {
        Ok(unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.owner()).cast(),
            retain_transport,
            release_transport,
        ) })
    }
    fn cancel(&self) -> std::result::Result<(), CallbackFailure> {
        self.owner().signal.cancel()
    }
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_transport(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<Transport>());
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_transport(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Transport>()));
}
pub(in crate::native_cancellation_signal) fn create_transport() -> Interface {
    let transport = Arc::new_cyclic(|weak| {
        // Super Stub construction precedes mCancellationSignal's initializer.
        let stub = Stub::construct(
            Arc::new(TransportBridge(weak.clone())),
            "android.os.CancellationSignal$Transport",
            Some(weak.clone()),
        );
        Transport {
            stub,
            signal: Arc::new(CancellationSignal::new()),
        }
    });
    Interface(Kind::Transport(transport))
}
