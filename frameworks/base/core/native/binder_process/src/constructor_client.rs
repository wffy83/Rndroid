// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless public Binder construction/attachment SDK. Callback data belongs to its original
//! supplying APP, while the resident Framework Binder owns all NDK state and the outer image root.
use binder::{BinderFeatures, SpIBinder};
use binder::binder_impl::BorrowedParcel;
use native_application_abi::{Reference, SharedReference};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// BinderInternal's original proxy tracking controls and listener registration.
#[path = "binder_internal_client.rs"]
pub mod binder_internal;
/// Original untagged Binder() constructor, with no APP subclass/callback source.
/// Its owned carrier is the existing Framework plain-token owner, not a generated Stub.
pub fn new_plain_token() -> Result<SpIBinder, CallbackFailure> {
    let result=unsafe{native_framework_binder_new_token(std::ptr::null(),std::ptr::null_mut())};
    received_native(result)
}

/// Original Binder() superclass for the selected resident APP subclass. This
/// has no attachInterface descriptor, private transaction or separate object
/// registry. Its local declaration survives Parcel's same-Binder round trip.
/// # Safety
/// object is the same original Send+Sync subclass allocation and code remains
/// independent through its final foreign release RETURN. It must not strongly
/// store the returned Binder into that allocation.
pub unsafe fn new_plain_declared(object:&Reference)->Result<LogicalBinder,CallbackFailure>{
    LogicalBinder::new_plain(&native_binder_constructor_abi::Declaration {
        object:object.clone(),source_root:None })
}

/// Original Binder() logical object, with the native peer kept weakly by Frame.
/// Merely storing/cloning this SDK value never publishes or allocates a peer.
#[derive(Clone)]
pub struct LogicalBinder(SharedReference);
impl LogicalBinder {
    /// The declaration's optional source callback roots its real enclosing
    /// Android owner. Metadata retained here must not itself own that owner.
    /// # Safety
    /// This is the original constructor-issued object/code and typed root callback.
    pub unsafe fn new_plain(declaration:&native_binder_constructor_abi::Declaration)
        ->Result<Self,CallbackFailure>{
        let mut output=std::mem::MaybeUninit::uninit();
        let result=native_framework_binder_new_token(declaration,output.as_mut_ptr());
        if !result.failure.is_null(){return Err(CallbackFailure::from_owned_handle(result.failure));}
        Ok(Self::from_owned_reference(output.assume_init()))
    }
    /// Same opaque Framework holder; not an APP peer cache or Rust owner layout.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }

    /// The same resident logical Binder lease for a paired Parcelable constructor.
    pub fn as_shared_reference(&self) -> &SharedReference { &self.0 }
    /// Publish the same Binder when its IInterface is written to native transport.
    pub fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        received_native(unsafe { native_binder_sdk_as_binder(self.as_reference()) })
    }
    /// Adopts the exact logical reference issued by this constructor family.
    /// # Safety
    /// value came from the same Framework logical Binder owner, not a native peer.
    pub unsafe fn from_owned_reference(value: Reference) -> Self {
        // The owner is the synchronized process-resident LogicalBinder Arc.
        Self(SharedReference::from_owned(value))
    }
}

extern "C" {
    fn native_binder_sdk_as_binder(logical: *const Reference) -> ConstructorResult;
    fn native_framework_binder_new_token(declaration:*const native_binder_constructor_abi::Declaration,
        logical_out:*mut Reference)->ConstructorResult;
    fn native_binder_sdk_new_attached_rooted(implementation: Implementation,
        source: *const Reference, descriptor: Bytes, binder_class: Bytes,
        methods: *const Method, method_count: usize, requesting_sid: bool,
        declaration:*const native_binder_constructor_abi::Declaration,
        logical_out:*mut Reference) -> ConstructorResult;
}
fn received_native(result:ConstructorResult)->Result<SpIBinder,CallbackFailure>{
    if !result.failure.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(result.failure)});}
    Ok(unsafe{binder::unstable_api::new_spibinder(result.binder.cast())}
        .expect("successful Binder constructor"))
}
/// One generated AIDL method's original immutable BinderCallsStats/trace metadata.
pub struct TransactionMetadata {
    /// Original transaction number.
    pub code: u32,
    /// Original getTransactionName result.
    pub method_name: &'static str,
    /// Original Binder AIDL trace, when present.
    pub trace_name: &'static str,
}
/// A Binder subclass's actual protected onTransact implementation. The Parcel pointers are
/// synchronous borrows and the original owned failure remains resident through final release.
pub trait BinderImplementation: Send + Sync + 'static {
    /// Does not apply Binder's outer catch/finally: the one Framework Binder owner does that.
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<Result<(), binder::StatusCode>, CallbackFailure>;
}
fn span(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }

/// Borrows the same queryLocalInterface result while this native peer is held live.
/// Only its declaring image may interpret a returned interface's actual object.
pub fn with_local_interface<R>(binder: &SpIBinder, descriptor: &str,
    read: impl FnOnce(Option<&Reference>) -> R) -> R {
    extern "C" {
        fn native_binder_sdk_query_local_interface(peer: *mut c_void, descriptor: *const u8,
            length: usize, output: *mut Reference) -> bool;
    }
    let mut output = std::mem::MaybeUninit::uninit();
    let present = unsafe { native_binder_sdk_query_local_interface(binder.as_raw().cast(),
        descriptor.as_ptr(), descriptor.len(), output.as_mut_ptr()) };
    let object = present.then(|| unsafe { output.assume_init() });
    read(object.as_ref())
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release<T: BinderImplementation>(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<T>()));
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact<T: BinderImplementation>(context: *mut c_void, code: u32,
    data: *const c_void, reply: *mut c_void, status: *mut i32) -> *mut c_void {
    let service = &*context.cast::<T>();
    let data = BorrowedParcel::from_raw(data.cast_mut().cast()).expect("borrowed Binder request");
    let mut reply = BorrowedParcel::from_raw(reply.cast()).expect("borrowed Binder reply");
    match service.on_transact(code, &data, &mut reply) {
        Ok(result) => {
            *status = result.err().map_or(0, |error| error as i32);
            std::ptr::null_mut()
        },
        Err(failure) => failure.into_owned_handle(),
    }
}
/// Constructs one real Binder and attaches its generated IInterface descriptor/body.
/// The Framework consumes implementation on every path. Returned SpIBinder is NOT a
/// Binder<T>/local Rust cast; its userdata and destruction live in Framework. source is the
/// actual Frame-issued Application reference, and the supplied object must not strongly retain
/// this returned Binder (use a weak inward edge if the service needs its own Binder identity).
pub fn new_attached_rooted<T: BinderImplementation>(implementation: T,
    features: BinderFeatures, source: &Reference, descriptor: &'static str,
    binder_class: &'static str, methods: &[TransactionMetadata]) -> Result<SpIBinder, CallbackFailure> {
    let methods: Vec<Method> = methods.iter().map(|method| Method {
        code: method.code, name: span(method.method_name), trace: span(method.trace_name),
    }).collect();
    new_attached_rooted_generated(implementation, features, source, descriptor, binder_class, &methods)
}

/// Same constructor with the original AIDL generator's borrowed metadata table.
/// The Frame owner copies metadata during this call. Every span must remain
/// readable until return, and implementation must not retain its returned Binder.
pub fn new_attached_rooted_generated<T: BinderImplementation>(implementation: T,
    features: BinderFeatures, source: &Reference, descriptor: &'static str,
    binder_class: &'static str, methods: &[Method]) -> Result<SpIBinder, CallbackFailure> {
    let implementation = Implementation { context: Box::into_raw(Box::new(implementation)).cast(),
        release: release::<T>, on_transact: transact::<T> };
    let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, source,
        span(descriptor), span(binder_class), methods.as_ptr(), methods.len(),
        features.set_requesting_sid,std::ptr::null(),std::ptr::null_mut()) };
    received_native(result)
}

/// Original generated Stub construction/attachInterface without eagerly
/// materializing its native Binder peer. The Framework holder owns the supplied
/// implementation on success and failure. Native transport promotes this same
/// holder, whose weak cache is never cleared by unregister.
/// # Safety
/// declaration contains only inward/weak enclosing metadata and independent code;
/// its root callback must acquire the complete same owner before native publication.
pub unsafe fn new_attached_logical<T:BinderImplementation>(implementation:T,
    features:BinderFeatures,declaration:&native_binder_constructor_abi::Declaration,
    descriptor:&'static str,binder_class:&'static str,methods:&[TransactionMetadata])
    ->Result<LogicalBinder,CallbackFailure>{
    let methods:Vec<Method>=methods.iter().map(|method|Method{code:method.code,
        name:span(method.method_name),trace:span(method.trace_name)}).collect();
    let implementation=Implementation{context:Box::into_raw(Box::new(implementation)).cast(),
        release:release::<T>,on_transact:transact::<T>};
    let mut output=std::mem::MaybeUninit::uninit();
    let result=native_binder_sdk_new_attached_rooted(implementation,std::ptr::null(),
        span(descriptor),span(binder_class),methods.as_ptr(),methods.len(),
        features.set_requesting_sid,declaration,output.as_mut_ptr());
    if !result.failure.is_null(){return Err(CallbackFailure::from_owned_handle(result.failure));}
    Ok(LogicalBinder::from_owned_reference(output.assume_init()))
}
