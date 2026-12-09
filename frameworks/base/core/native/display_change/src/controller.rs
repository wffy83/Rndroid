// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original controller Stub object, weak native-peer holder and asInterface.
//! A strong outward peer owns the original class object and whole source;
//! inward class fields never retain their own peer/Application graph.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::unstable_api::AIBinder;
use std::sync::{Mutex, MutexGuard};

/// Original generated controller interface descriptor.
pub const DESCRIPTOR: &str = "android.view.IDisplayChangeWindowController";
/// The original class object's callback fields, not a second Binder identity.
pub struct ControllerObject {
    callbacks: ControllerCallbacks,
    class_name: String,
    peer: Mutex<Option<WpIBinder>>,
    // The callback object drops before its independent immutable code metadata.
    source: SourceBinding,
}
impl ControllerObject {
    /// Retains the actual subclass object and inward source; native peer is lazy.
    /// # Safety
    /// Callbacks/spans are issued by the actual same-version subclass constructor,
    /// its object is Send+Sync and source encloses every callback/release return.
    pub unsafe fn new(callbacks: &ControllerCallbacks, source: &SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        if callbacks.object.as_ptr().is_null() || callbacks.class_name.is_null() {
            return Err(boundary("DisplayChange controller constructor receipt is incomplete"));
        }
        let class = std::str::from_utf8(std::slice::from_raw_parts(
            callbacks.class_name, callbacks.class_name_length)).map_err(CallbackFailure::new)?;
        Ok(Arc::new(Self { callbacks: callbacks.clone(), class_name: class.to_owned(),
            peer: Mutex::new(None), source: source.clone() }))
    }
    /// Recovers one weak-cached peer. The source root is acquired before publication.
    pub fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary(
            "DisplayChange controller's original Application source was retired"))?;
        let mut holder = lock(&self.peer);
        if let Some(binder) = holder.as_ref().and_then(WpIBinder::promote) { return Ok(binder); }
        let methods = [Method { code: binder::binder_impl::FIRST_CALL_TRANSACTION,
            name: bytes("onDisplayChange"),
            trace: bytes("AIDL::java::IDisplayChangeWindowController::onDisplayChange::server") }];
        // The existing resident Binder owner consumes implementation on every path
        // and keeps source until this Frame adapter's final release has returned.
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &source,
            bytes(DESCRIPTOR), bytes(&self.class_name), methods.as_ptr(), methods.len(), false,std::ptr::null(),std::ptr::null_mut()) };
        if !result.failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) });
        }
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast::<AIBinder>()) }
            .ok_or_else(|| boundary("DisplayChange Binder constructor omitted its owned peer"))?;
        // Same original attachInterface object. Local direct calls carry the same
        // full source outside the native peer cache; the table is Frame-only Rust.
        let local = Box::new(LocalContext { object: self.clone(), _source: source });
        let accepted = unsafe { native_framework_binder_client::attach_interface(
            &binder, DESCRIPTOR, Box::into_raw(local).cast(), (&LOCAL as *const LocalTable).cast(),
            release_local) };
        if !accepted { return Err(boundary("DisplayChange original local attachInterface was rejected")); }
        *holder = Some(binder.downgrade());
        Ok(binder)
    }
    fn invoke(&self, id: i32, from: i32, to: i32, info: Option<Arc<DisplayAreaInfo>>,
        callback: Option<Arc<Callback>>) -> Result<(), CallbackFailure> {
        let _source = self.source.rooted().ok_or_else(|| boundary(
            "DisplayChange controller callback source was retired"))?;
        let info = info.as_ref().map(DisplayAreaInfo::as_reference);
        let callback = callback.as_ref().map(Callback::as_reference);
        let failure = unsafe { (self.callbacks.on_display_change)(self.callbacks.object.as_ptr(),
            id, from, to, info.as_ref().map_or(std::ptr::null(), |value| value),
            callback.as_ref().map_or(std::ptr::null(), |value| value)) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// One original allocating-owner class lease, without a strong peer.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_object, release_object, OBJECT_REFERENCE_CLASS.identity()) }
    }
    /// # Safety
    /// Reference remains live through retain; only this exact issuer is adopted.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(OBJECT_REFERENCE_CLASS.identity()) {
            return Err(boundary("DisplayChange controller Reference has another allocating owner"));
        }
        retain_object(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
struct LocalContext { object: Arc<ControllerObject>, _source: Reference }
struct LocalTable {
    on_display_change: unsafe fn(*mut c_void, i32, i32, i32,
        Option<Arc<DisplayAreaInfo>>, Option<Arc<Callback>>) -> Result<(), CallbackFailure>,
}
static LOCAL: LocalTable = LocalTable { on_display_change: local_call };
unsafe fn local_call(context: *mut c_void, id: i32, from: i32, to: i32,
    info: Option<Arc<DisplayAreaInfo>>, callback: Option<Arc<Callback>>) -> Result<(), CallbackFailure> {
    (*context.cast::<LocalContext>()).object.invoke(id, from, to, info, callback)
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(context: *mut c_void) { drop(Box::from_raw(context.cast::<LocalContext>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<ControllerObject>>()));
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context: *mut c_void, code: u32, data: *const c_void,
    _: *mut c_void, status: *mut i32) -> *mut c_void {
    // Unknown methods never parse args or acquire subclass callbacks. The existing
    // Binder carrier supplies catch/finally/identity/oneway reply semantics.
    if code != binder::binder_impl::FIRST_CALL_TRANSACTION {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32;
        return std::ptr::null_mut();
    }
    let object = &*context.cast::<Arc<ControllerObject>>();
    let Some(data) = BorrowedParcel::from_raw(data.cast_mut().cast()) else {
        return boundary("DisplayChange controller request Parcel is absent").into_owned_handle();
    };
    let result: Result<(), CallbackFailure> = (|| {
        let id = native_binder_death::proxy::read_int(&data);
        let from = native_binder_death::proxy::read_int(&data);
        let to = native_binder_death::proxy::read_int(&data);
        let info = read_info(&data)?;
        let callback = native_binder_death::proxy::read_strong_binder(&data)
            .map(Callback::from_binder);
        native_binder_failure_sdk::enforce_no_data_avail(&data)?;
        object.invoke(id, from, to, info, callback)
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_object(data: *const c_void) { Arc::increment_strong_count(data.cast::<ControllerObject>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_object(data: *const c_void) { drop(Arc::from_raw(data.cast::<ControllerObject>())); }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Original Stub.asInterface result: local direct object, otherwise AIDL proxy.
pub struct Controller { object: Option<Arc<ControllerObject>>, binder: Option<SpIBinder>,
    local: Option<LocalInterface> }
impl Controller {
    /// Original Stub.asInterface selection on the same incoming Binder.
    pub fn from_binder(binder: SpIBinder) -> Arc<Self> {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Arc::new(Self { object: None, binder: Some(binder), local })
    }
    /// Original direct same-process IInterface does not request its native peer
    /// until the actual asBinder reader (inside WMS after old unlink/clear).
    pub fn from_object(object: Arc<ControllerObject>) -> Arc<Self> {
        Arc::new(Self { object: Some(object), binder: None, local: None })
    }
    /// Same original IInterface's native peer, requested only at asBinder.
    pub fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        match &self.object {
            Some(object) => object.as_binder(),
            None => Ok(self.binder.as_ref().expect("asInterface received the original binder").clone()),
        }
    }
    /// Same local args remain objects; only a remote request serializes CREATOR bodies.
    pub fn on_display_change(&self, id: i32, from: i32, to: i32,
        info: Option<Arc<DisplayAreaInfo>>, callback: Option<Arc<Callback>>) -> Result<(), CallFailure> {
        if let Some(object) = &self.object {
            return object.invoke(id, from, to, info, callback).map_err(CallFailure::local);
        }
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().on_display_change)(
                local.context(), id, from, to, info, callback) }.map_err(CallFailure::local);
        }
        let callback = callback.as_ref().map(|value| value.as_binder());
        native_binder_failure_sdk::transact_with_descriptor(self.binder.as_ref().expect("original remote view"),
            &DESCRIPTOR.to_utf16_vec(), binder::binder_impl::FIRST_CALL_TRANSACTION,
            binder::binder_impl::FLAG_ONEWAY, false, |mut data| {
                write_int(&mut data, id)?;
                write_int(&mut data, from)?;
                write_int(&mut data, to)?;
                write_info(&mut data, info.as_ref())?;
                native_binder_failure_sdk::write_strong_binder(&mut data, callback.as_ref())
            }).map(|_| ()).map_err(CallFailure::from)
    }
}

static OBJECT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
