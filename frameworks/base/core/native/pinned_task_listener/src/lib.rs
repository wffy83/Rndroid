// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IPinnedTaskListener object, Stub.asInterface and oneway Binder wire.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, WpIBinder, binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY}};
use native_application_abi::{Reference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::component_reference::ComponentReference;
use crate::native_pinned_task_listener_sdk::ListenerCallbacks;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

/// Original generated descriptor; no new multipurpose callback interface is introduced.
pub const DESCRIPTOR: &str = "android.view.IPinnedTaskListener";
#[derive(Clone)]
enum Event { Movement(bool), Ime(bool, i32), Hidden(Option<ComponentReference>) }
impl Event {
    fn code(&self) -> u32 { FIRST_CALL_TRANSACTION + match self {
        Self::Movement(_) => 0, Self::Ime(..) => 1, Self::Hidden(_) => 2,
    } }
}
/// Same original subclass, with a weak-cached actual Binder peer.
pub struct ListenerObject {
    callbacks: ListenerCallbacks,
    class_name: String,
    peer: Mutex<Option<WpIBinder>>,
    // LAST: foreign fields/release return before their independent image code retires.
    source: SourceBinding,
}
impl ListenerObject {
    /// Original subclass construction, without demanding asBinder.
    /// # Safety
    /// Actual callbacks and immutable class bytes are protected by source.
    pub unsafe fn new(callbacks: &ListenerCallbacks, source: &SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        if callbacks.object.as_ptr().is_null() || callbacks.class_name.is_null() {
            return Err(boundary("PinnedTask listener construction receipt is incomplete"));
        }
        let name = std::str::from_utf8(std::slice::from_raw_parts(callbacks.class_name,
            callbacks.class_name_length)).map_err(CallbackFailure::new)?;
        Ok(Arc::new(Self { callbacks: callbacks.clone(), class_name: name.to_owned(),
            peer: Mutex::new(None), source: source.clone() }))
    }
    /// Original asBinder promotes the whole source before the same peer is issued.
    pub fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("PinnedTask listener source retired"))?;
        let mut holder = lock(&self.peer);
        if let Some(peer) = holder.as_ref().and_then(WpIBinder::promote) { return Ok(peer); }
        let names = ["onMovementBoundsChanged", "onImeVisibilityChanged", "onActivityHidden"];
        let traces = ["AIDL::java::IPinnedTaskListener::onMovementBoundsChanged::server",
            "AIDL::java::IPinnedTaskListener::onImeVisibilityChanged::server",
            "AIDL::java::IPinnedTaskListener::onActivityHidden::server"];
        let methods: Vec<_> = names.iter().zip(traces).enumerate().map(|(index, (name, trace))|
            Method { code: FIRST_CALL_TRANSACTION + index as u32, name: bytes(name), trace: bytes(trace) }).collect();
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &source,
            bytes(DESCRIPTOR), bytes(&self.class_name), methods.as_ptr(), methods.len(), false,std::ptr::null(),std::ptr::null_mut()) };
        if !result.failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) }); }
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }
            .ok_or_else(|| boundary("PinnedTask Binder omitted its owned peer"))?;
        let local = Box::new(LocalContext { object: self.clone(), _source: source });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(local).cast(), (&LOCAL as *const LocalTable).cast(), release_local) } {
            return Err(boundary("PinnedTask attachInterface was rejected"));
        }
        *holder = Some(binder.downgrade());
        Ok(binder)
    }
    fn invoke(&self, event: Event) -> Result<(), CallbackFailure> {
        let _source = self.source.rooted().ok_or_else(|| boundary("PinnedTask callback source retired"))?;
        let object = self.callbacks.object.as_ptr();
        let failure = unsafe { match event {
            Event::Movement(from_ime) => (self.callbacks.movement)(object, from_ime),
            Event::Ime(visible, height) => (self.callbacks.ime)(object, visible, height),
            Event::Hidden(component) => (self.callbacks.hidden)(object,
                component.as_ref().map_or(std::ptr::null(), |value| value.as_reference())),
        }};
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Same object reference, without new Binder demand.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_object, release_object, OBJECT_REFERENCE_CLASS.identity()) }
    }
    /// Same-version constructor-issued object, not an arbitrary foreign allocation.
    /// # Safety
    /// reference is a live synchronous original API loan.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(OBJECT_REFERENCE_CLASS.identity()) {
            return Err(boundary("PinnedTask listener Reference has another issuer"));
        }
        retain_object(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
struct LocalContext { object: Arc<ListenerObject>, _source: Reference }
struct LocalTable { send: unsafe fn(*mut c_void, Event) -> Result<(), CallbackFailure> }
static LOCAL: LocalTable = LocalTable { send: local_send };
unsafe fn local_send(context: *mut c_void, event: Event) -> Result<(), CallbackFailure> {
    (*context.cast::<LocalContext>()).object.invoke(event)
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(context: *mut c_void) { drop(Box::from_raw(context.cast::<LocalContext>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(context: *mut c_void) { drop(Box::from_raw(context.cast::<Arc<ListenerObject>>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_object(data: *const c_void) { Arc::increment_strong_count(data.cast::<ListenerObject>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_object(data: *const c_void) { drop(Arc::from_raw(data.cast::<ListenerObject>())); }
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context: *mut c_void, code: u32, data: *const c_void,
    _: *mut c_void, status: *mut i32) -> *mut c_void {
    if !(FIRST_CALL_TRANSACTION..FIRST_CALL_TRANSACTION + 3).contains(&code) {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32;
        return std::ptr::null_mut();
    }
    let Some(parcel) = BorrowedParcel::from_raw(data.cast_mut().cast()) else {
        return boundary("PinnedTask request Parcel is absent").into_owned_handle();
    };
    let result = (|| {
        let event = match code - FIRST_CALL_TRANSACTION {
            0 => Event::Movement(native_binder_death::proxy::read_int(&parcel) != 0),
            1 => Event::Ime(native_binder_death::proxy::read_int(&parcel) != 0,
                native_binder_death::proxy::read_int(&parcel)),
            2 => Event::Hidden(if native_binder_death::proxy::read_int(&parcel) == 0 { None }
                else { Some(ComponentReference::read_from_parcel(&parcel)?) }),
            _ => unreachable!("original generated method"),
        };
        native_binder_failure_sdk::enforce_no_data_avail(&parcel)?;
        (*context.cast::<Arc<ListenerObject>>()).invoke(event)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Stub.asInterface local receiver or remote Proxy on the same Binder.
pub struct Listener { object: Option<Arc<ListenerObject>>, binder: Option<SpIBinder>, local: Option<LocalInterface> }
impl Listener {
    /// Incoming Binder identity is retained unchanged.
    pub fn from_binder(binder: SpIBinder) -> Arc<Self> {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Arc::new(Self { object: None, binder: Some(binder), local })
    }
    /// Same direct class before Binder identity is demanded.
    pub fn from_object(object: Arc<ListenerObject>) -> Arc<Self> {
        Arc::new(Self { object: Some(object), binder: None, local: None })
    }
    /// Same peer used by original linkToDeath, not a second callback identity.
    pub fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        match &self.object { Some(object) => object.as_binder(),
            None => Ok(self.binder.as_ref().expect("incoming original Binder").clone()) }
    }
    fn send(&self, event: Event) -> Result<(), CallFailure> {
        if let Some(object) = &self.object { return object.invoke(event).map_err(CallFailure::local); }
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().send)(local.context(), event) }.map_err(CallFailure::local);
        }
        native_binder_failure_sdk::transact_with_descriptor(self.binder.as_ref().expect("remote Binder"),
            &DESCRIPTOR.to_utf16_vec(), event.code(), FLAG_ONEWAY, false, |mut parcel| {
                match &event {
                    Event::Movement(from_ime) => native_binder_failure_sdk::write_int(&mut parcel, i32::from(*from_ime))?,
                    Event::Ime(visible, height) => {
                        native_binder_failure_sdk::write_int(&mut parcel, i32::from(*visible))?;
                        native_binder_failure_sdk::write_int(&mut parcel, *height)?;
                    },
                    Event::Hidden(component) => {
                        native_binder_failure_sdk::write_int(&mut parcel, i32::from(component.is_some()))?;
                        if let Some(component) = component { component.write_to_parcel(&mut parcel)?; }
                    },
                }
                Ok(())
            }).map(|_| ()).map_err(CallFailure::from)
    }
    /// Original first oneway callback.
    pub fn on_movement_bounds_changed(&self, from_ime: bool) -> Result<(), CallFailure> { self.send(Event::Movement(from_ime)) }
    /// Original second oneway callback.
    pub fn on_ime_visibility_changed(&self, visible: bool, height: i32) -> Result<(), CallFailure> { self.send(Event::Ime(visible, height)) }
    /// Same nullable ComponentName, before a remote CREATOR is required.
    pub fn on_activity_hidden(&self, component: Option<ComponentReference>) -> Result<(), CallFailure> { self.send(Event::Hidden(component)) }
    /// Existing WMS immutable value storage can marshal its actual fields to
    /// the remote APP without creating a copied local ComponentName object.
    /// A same-process positive consumer still needs its original owned issuer;
    /// it is not silently turned into a copied object or successful callback.
    pub fn on_activity_hidden_value(&self, component: &crate::native_intent::ComponentName)
        -> Result<(), CallFailure> {
        if self.object.is_some() || self.local.is_some() {
            return Err(CallFailure::local(boundary(
                "NativeBoundary: local Pinned activity-hidden needs the original ComponentName object issuer")));
        }
        native_binder_failure_sdk::transact_with_descriptor(self.binder.as_ref().expect("remote Binder"),
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 2, FLAG_ONEWAY, false,
            |mut parcel| {
                native_binder_failure_sdk::write_int(&mut parcel, 1)?;
                native_binder_death::proxy::write_string16(&mut parcel,
                    Some(&component.package_name().to_utf16_vec()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_death::proxy::write_string16(&mut parcel,
                    Some(&component.class_name().to_utf16_vec()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }).map(|_| ()).map_err(CallFailure::from)
    }
}
/// Original checked exception fact and same owned failure.
pub struct CallFailure {
    /// Actual producer failure, with unchanged readout/cause/release.
    pub original: CallbackFailure,
    /// Actual RemoteException membership, never inferred from a scalar status/string.
    pub remote_exception: bool,
}
impl CallFailure {
    /// Same direct-call failure membership from its original Throwable owner.
    pub fn local(original: CallbackFailure) -> Self {
        let remote_exception = native_binder_death::is_remote_callback_failure(&original);
        Self { original, remote_exception }
    }
}
impl From<native_binder_failure_sdk::BinderTransactionFailure> for CallFailure {
    fn from(value: native_binder_failure_sdk::BinderTransactionFailure) -> Self {
        Self { original: value.failure, remote_exception: value.remote_exception }
    }
}
/// Original Binder superclass construction, without a synthetic peer or registration.
/// # Safety
/// Callbacks/source are same-version loans; output is exclusive raw memory.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_pinned_task_listener_sdk_new(callbacks: *const ListenerCallbacks,
    source: *const SourceBinding, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let callbacks = callbacks.as_ref().ok_or_else(|| boundary("PinnedTask callbacks missing"))?;
        let source = source.as_ref().ok_or_else(|| boundary("PinnedTask source missing"))?;
        if output.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        output.write(ListenerObject::new(callbacks, source)?.as_reference());
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
extern "C" {
    fn native_binder_sdk_new_attached_rooted(implementation: Implementation, source: *const Reference,
        descriptor: Bytes, class: Bytes, methods: *const Method, count: usize, sid: bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference) -> ConstructorResult;
}
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::InvalidData, message)) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

static OBJECT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
