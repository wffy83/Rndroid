// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Declared IWindowSessionCallback holder, paired with the existing same interface.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use binder::{SpIBinder, WpIBinder, binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION}};
use native_application_abi::{Reference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_window_session_sdk::Callbacks;
use std::{ffi::c_void, sync::{Arc, Mutex}};
const DESCRIPTOR: &str = "android.view.IWindowSessionCallback";
struct Root { _object: Reference, _source: Reference }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<Root>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data: *const c_void) { drop(Arc::from_raw(data.cast::<Root>())); }
/// Original resident Stub fields, without a strong enclosing Application edge.
pub struct DeclaredCallback {
    callbacks: Callbacks,
    class_name: String,
    peer: Mutex<Option<WpIBinder>>,
    source: SourceBinding,
}
impl DeclaredCallback {
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("IWindowSessionCallback source retired"))?;
        let mut object = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.callbacks.root)(self.callbacks.object.as_ptr(), object.as_mut_ptr()) })?;
        let object = unsafe { object.assume_init() };
        let root = Arc::new(Root { _object: object, _source: source });
        Ok(unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_root, release_root) })
    }
    fn invoke(&self, scale: f32) -> Result<(), CallbackFailure> {
        let _root = self.rooted()?;
        complete(unsafe { (self.callbacks.scale_changed)(self.callbacks.object.as_ptr(), scale) })
    }
    /// Same weak-cached native carrier; constructor/root failures occur before publication.
    pub fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let root = self.rooted()?;
        let mut peer = self.peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(peer) = peer.as_ref().and_then(WpIBinder::promote) { return Ok(peer); }
        let method = Method { code: FIRST_CALL_TRANSACTION, name: bytes("onAnimatorScaleChanged"),
            trace: bytes("AIDL::java::IWindowSessionCallback::onAnimatorScaleChanged::server") };
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &root,
            bytes(DESCRIPTOR), bytes(&self.class_name), &method, 1, false,std::ptr::null(),std::ptr::null_mut()) };
        complete(result.failure)?;
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }
            .ok_or_else(|| boundary("IWindowSessionCallback carrier output absent"))?;
        let local = Box::new(LocalCallback { owner: self.clone(), _root: root });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(local).cast(), (&LOCAL as *const LocalTable).cast(), release_local) } {
            return Err(boundary("IWindowSessionCallback attachInterface rejected"));
        }
        *peer = Some(binder.downgrade());
        Ok(binder)
    }
    /// Same constructor issuer; never cast a foreign reference.
    /// # Safety
    /// value is a live synchronous constructor-issued loan.
    pub unsafe fn from_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(boundary("IWindowSessionCallback reference has another issuer"));
        }
        retain(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
struct LocalCallback { owner: Arc<DeclaredCallback>, _root: Reference }
struct LocalTable { scale_changed: unsafe fn(*mut c_void, f32) -> Result<(), CallbackFailure> }
static LOCAL: LocalTable = LocalTable { scale_changed: local_scale_changed };
unsafe fn local_scale_changed(context: *mut c_void, scale: f32) -> Result<(), CallbackFailure> {
    (*context.cast::<LocalCallback>()).owner.invoke(scale)
}
pub(in crate::native_window_session_client) fn local_interface(binder: &SpIBinder) -> Option<Arc<LocalInterface>> {
    LocalInterface::query(binder, DESCRIPTOR).map(Arc::new)
}
pub(in crate::native_window_session_client) fn invoke_local(local: &LocalInterface, scale: f32) -> Result<(), CallbackFailure> {
    unsafe { (local.table::<LocalTable>().scale_changed)(local.context(), scale) }
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(context: *mut c_void) { drop(Box::from_raw(context.cast::<LocalCallback>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(context: *mut c_void) { drop(Box::from_raw(context.cast::<Arc<DeclaredCallback>>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<DeclaredCallback>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<DeclaredCallback>())); }
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context: *mut c_void, code: u32, input: *const c_void,
    _: *mut c_void, status: *mut i32) -> *mut c_void {
    if code != FIRST_CALL_TRANSACTION {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32; return std::ptr::null_mut();
    }
    finished((|| {
        let parcel = BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(|| boundary("IWindowSessionCallback request Parcel absent"))?;
        let scale = native_binder_death::proxy::read_float(&parcel);
        crate::native_parcel_owner::enforce_no_data_avail(&parcel)?;
        (*context.cast::<Arc<DeclaredCallback>>()).invoke(scale)
    })())
}
/// Original Binder superclass construction; no service query or callback registration.
/// # Safety
/// Declaration/source/output are same-version constructor loans.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_window_session_sdk_callback_new(callbacks: *const Callbacks,
    source: *const SourceBinding, output: *mut Reference) -> *mut c_void {
    finished((|| {
        let callbacks = callbacks.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        if callbacks.object.as_ptr().is_null() || callbacks.class_name.is_null() {
            return Err(boundary("IWindowSessionCallback declaration absent"));
        }
        let class_name = std::str::from_utf8(std::slice::from_raw_parts(callbacks.class_name,
            callbacks.class_name_length)).map_err(CallbackFailure::new)?.to_owned();
        let owner = Arc::new(DeclaredCallback { callbacks, class_name, peer: Mutex::new(None), source });
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(owner).cast(), retain, release, REFERENCE_CLASS.identity()) }); Ok(())
    })())
}
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
fn complete(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
fn finished(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_owned()))
}
extern "C" { fn native_binder_sdk_new_attached_rooted(implementation: Implementation, source: *const Reference,
    descriptor: Bytes, binder_class: Bytes, methods: *const Method, method_count: usize,
    requesting_sid: bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference) -> ConstructorResult; }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
