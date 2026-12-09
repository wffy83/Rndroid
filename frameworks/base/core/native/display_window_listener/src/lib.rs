// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original six-method IDisplayWindowListener object/weak peer and typed transport.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
/// Display callback's Rect/List projection of the original ArraySet.
pub mod rect_set;
use binder::{SpIBinder, WpIBinder, binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY}};
use native_application_abi::{Reference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use crate::native_configuration::ConfigurationReference;
use crate::native_display_window_listener_sdk::ListenerCallbacks;
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_window_session_client::KeepClearRectList;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

/// Original generated interface descriptor.
pub const DESCRIPTOR: &str = "android.view.IDisplayWindowListener";
/// Original arguments: local calls retain objects; remote CREATOR makes receiver objects.
#[derive(Clone)]
enum Event {
    Added(i32), Changed(i32, Option<ConfigurationReference>), Removed(i32),
    FixedStarted(i32, i32), FixedFinished(i32),
    KeepClear(i32, Option<KeepClearRectList>, Option<KeepClearRectList>),
}
impl Event {
    fn code(&self) -> u32 {
        FIRST_CALL_TRANSACTION + match self { Self::Added(_) => 0, Self::Changed(..) => 1,
            Self::Removed(_) => 2, Self::FixedStarted(..) => 3, Self::FixedFinished(_) => 4,
            Self::KeepClear(..) => 5 }
    }
}
/// Actual original listener subclass, separate from its lazily issued Binder peer.
pub struct ListenerObject {
    callbacks: ListenerCallbacks,
    class_name: String,
    peer: Mutex<Option<WpIBinder>>,
    // Foreign object/release finishes before its independent supplying-code metadata.
    source: SourceBinding,
}
impl ListenerObject {
    /// Original subclass construction. No native peer or identity is issued yet.
    /// # Safety
    /// callbacks belongs to the same-version actual thread-safe APP subclass;
    /// its immutable bytes/operations are covered by source through every release.
    pub unsafe fn new(callbacks: &ListenerCallbacks, source: &SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        if callbacks.object.as_ptr().is_null() || callbacks.class_name.is_null() {
            return Err(boundary("DisplayWindow listener construction receipt is incomplete"));
        }
        let name = std::str::from_utf8(std::slice::from_raw_parts(callbacks.class_name,
            callbacks.class_name_length)).map_err(CallbackFailure::new)?;
        Ok(Arc::new(Self { callbacks: callbacks.clone(), class_name: name.to_owned(),
            peer: Mutex::new(None), source: source.clone() }))
    }
    /// Original asBinder first roots the whole enclosing Application, then promotes
    /// or creates its same object's weak-cached resident Binder identity.
    pub fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("DisplayWindow listener source retired"))?;
        let mut holder = lock(&self.peer);
        if let Some(peer) = holder.as_ref().and_then(WpIBinder::promote) { return Ok(peer); }
        let names = ["onDisplayAdded", "onDisplayConfigurationChanged", "onDisplayRemoved",
            "onFixedRotationStarted", "onFixedRotationFinished", "onKeepClearAreasChanged"];
        let traces = ["AIDL::java::IDisplayWindowListener::onDisplayAdded::server",
            "AIDL::java::IDisplayWindowListener::onDisplayConfigurationChanged::server",
            "AIDL::java::IDisplayWindowListener::onDisplayRemoved::server",
            "AIDL::java::IDisplayWindowListener::onFixedRotationStarted::server",
            "AIDL::java::IDisplayWindowListener::onFixedRotationFinished::server",
            "AIDL::java::IDisplayWindowListener::onKeepClearAreasChanged::server"];
        let methods: Vec<_> = names.iter().zip(traces).enumerate().map(|(index, (name, trace))|
            Method { code: FIRST_CALL_TRANSACTION + index as u32, name: bytes(name), trace: bytes(trace) }).collect();
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &source,
            bytes(DESCRIPTOR), bytes(&self.class_name), methods.as_ptr(), methods.len(), false,std::ptr::null(),std::ptr::null_mut()) };
        if !result.failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) }); }
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }
            .ok_or_else(|| boundary("DisplayWindow Binder omitted its owned peer"))?;
        let local = Box::new(LocalContext { object: self.clone(), _source: source });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(local).cast(), (&LOCAL as *const LocalTable).cast(), release_local) } {
            return Err(boundary("DisplayWindow attachInterface was rejected"));
        }
        *holder = Some(binder.downgrade());
        Ok(binder)
    }
    fn invoke(&self, event: Event) -> Result<(), CallbackFailure> {
        let _source = self.source.rooted().ok_or_else(|| boundary("DisplayWindow callback source retired"))?;
        let data = self.callbacks.object.as_ptr();
        let failure = unsafe { match event {
            Event::Added(id) => (self.callbacks.added)(data, id),
            Event::Changed(id, configuration) => {
                let configuration = configuration.as_ref().map(ConfigurationReference::sdk_reference);
                (self.callbacks.changed)(data, id,
                    configuration.as_ref().map_or(std::ptr::null(), |value| value as *const _))
            }
            Event::Removed(id) => (self.callbacks.removed)(data, id),
            Event::FixedStarted(id, rotation) => (self.callbacks.fixed_started)(data, id, rotation),
            Event::FixedFinished(id) => (self.callbacks.fixed_finished)(data, id),
            Event::KeepClear(id, restricted, unrestricted) => {
                let restricted = restricted.as_ref().map(rect_set::collection_reference);
                let unrestricted = unrestricted.as_ref().map(rect_set::collection_reference);
                (self.callbacks.keep_clear)(data, id,
                    restricted.as_ref().map_or(std::ptr::null(), |value| value as *const _),
                    unrestricted.as_ref().map_or(std::ptr::null(), |value| value as *const _))
            }
        }};
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Same class object; retaining never demands/promotes a peer.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_object, release_object, OBJECT_REFERENCE_CLASS.identity()) }
    }
    /// # Safety
    /// value is a live synchronous loan from this same constructor issuer.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(OBJECT_REFERENCE_CLASS.identity()) {
            return Err(boundary("DisplayWindow listener Reference has another issuer"));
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
    if !(FIRST_CALL_TRANSACTION..FIRST_CALL_TRANSACTION + 6).contains(&code) {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32;
        return std::ptr::null_mut();
    }
    let Some(parcel) = BorrowedParcel::from_raw(data.cast_mut().cast()) else {
        return boundary("DisplayWindow request Parcel is absent").into_owned_handle();
    };
    let result = (|| {
        let id = native_binder_death::proxy::read_int(&parcel);
        let event = match code - FIRST_CALL_TRANSACTION {
            0 => Event::Added(id),
            1 => Event::Changed(id, read_configuration(&parcel)?),
            2 => Event::Removed(id),
            3 => Event::FixedStarted(id, native_binder_death::proxy::read_int(&parcel)),
            4 => Event::FixedFinished(id),
            5 => Event::KeepClear(id, read_rect_list(&parcel), read_rect_list(&parcel)),
            _ => unreachable!("known generated method"),
        };
        native_binder_failure_sdk::enforce_no_data_avail(&parcel)?;
        (*context.cast::<Arc<ListenerObject>>()).invoke(event)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original Stub.asInterface local object or remote proxy on the same Binder.
pub struct Listener { object: Option<Arc<ListenerObject>>, binder: Option<SpIBinder>,
    local: Option<LocalInterface> }
impl Listener {
    /// Incoming native Binder is retained without replacement identity.
    pub fn from_binder(binder: SpIBinder) -> Arc<Self> {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Arc::new(Self { object: None, binder: Some(binder), local })
    }
    /// Same-process direct Java object, before asBinder is first demanded.
    pub fn from_object(object: Arc<ListenerObject>) -> Arc<Self> {
        Arc::new(Self { object: Some(object), binder: None, local: None })
    }
    /// Same identity for original RemoteCallbackList registration/death handling.
    pub fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        match &self.object { Some(object) => object.as_binder(),
            None => Ok(self.binder.as_ref().expect("asInterface incoming binder").clone()) }
    }
    fn send(&self, event: Event) -> Result<(), CallFailure> {
        if let Some(object) = &self.object { return object.invoke(event).map_err(CallFailure::local); }
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().send)(local.context(), event) }.map_err(CallFailure::local);
        }
        let code = event.code();
        native_binder_failure_sdk::transact_with_descriptor(self.binder.as_ref().expect("remote binder"),
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false, |mut parcel| {
                match &event {
                    Event::Added(id) | Event::Removed(id) | Event::FixedFinished(id) =>
                        native_binder_failure_sdk::write_int(&mut parcel, *id)?,
                    Event::FixedStarted(id, rotation) => {
                        native_binder_failure_sdk::write_int(&mut parcel, *id)?;
                        native_binder_failure_sdk::write_int(&mut parcel, *rotation)?;
                    }
                    Event::Changed(id, configuration) => {
                        native_binder_failure_sdk::write_int(&mut parcel, *id)?;
                        native_binder_failure_sdk::write_int(&mut parcel, i32::from(configuration.is_some()))?;
                        if let Some(configuration) = configuration { configuration.write_to_parcel(&mut parcel, 0)?; }
                    }
                    Event::KeepClear(id, restricted, unrestricted) => {
                        native_binder_failure_sdk::write_int(&mut parcel, *id)?;
                        write_rect_list(&mut parcel, restricted.as_ref())?;
                        write_rect_list(&mut parcel, unrestricted.as_ref())?;
                    }
                }
                Ok(())
            }).map(|_| ()).map_err(CallFailure::from)
    }
    /// Original first oneway callback.
    pub fn on_display_added(&self, id: i32) -> Result<(), CallFailure> { self.send(Event::Added(id)) }
    /// Same nullable Configuration object until a remote Parcel CREATOR is needed.
    pub fn on_display_configuration_changed(&self, id: i32, value: Option<ConfigurationReference>)
        -> Result<(), CallFailure> { self.send(Event::Changed(id, value)) }
    /// Original display removal.
    pub fn on_display_removed(&self, id: i32) -> Result<(), CallFailure> { self.send(Event::Removed(id)) }
    /// Original fixed-rotation start.
    pub fn on_fixed_rotation_started(&self, id: i32, rotation: i32) -> Result<(), CallFailure> {
        self.send(Event::FixedStarted(id, rotation))
    }
    /// Original fixed-rotation finish.
    pub fn on_fixed_rotation_finished(&self, id: i32) -> Result<(), CallFailure> { self.send(Event::FixedFinished(id)) }
    /// Same local ArrayList/Rect objects; only a remote call creates typed copies.
    pub fn on_keep_clear_areas_changed(&self, id: i32, restricted: Option<KeepClearRectList>,
        unrestricted: Option<KeepClearRectList>) -> Result<(), CallFailure> {
        self.send(Event::KeepClear(id, restricted, unrestricted))
    }
}
/// Actual original checked-exception fact with the same owned failure.
pub struct CallFailure {
    /// Same owned direct-call or transaction failure, not a status/string reconstruction.
    pub original: CallbackFailure,
    /// Positive RemoteException membership from the actual failure producer.
    pub remote_exception: bool,
}
impl CallFailure {
    /// Original direct-call Throwable membership, not a synthesized RPC status.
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
fn read_configuration(parcel: &BorrowedParcel<'_>) -> Result<Option<ConfigurationReference>, CallbackFailure> {
    if native_binder_death::proxy::read_int(parcel) == 0 { return Ok(None); }
    let object = ConfigurationReference::new();
    object.read_from_parcel(parcel)?;
    Ok(Some(object))
}
fn read_rect_list(parcel: &BorrowedParcel<'_>) -> Option<KeepClearRectList> {
    let count = native_binder_death::proxy::read_int(parcel);
    if count < 0 { return None; }
    let mut entries = Vec::with_capacity(count as usize);
    for _ in 0..count {
        entries.push(if native_binder_death::proxy::read_int(parcel) == 0 { None }
            else { Some(Arc::new(Mutex::new(crate::native_rect::Rect::read_from_parcel(parcel)))) });
    }
    Some(KeepClearRectList::from_elements(entries))
}
fn write_rect_list(parcel: &mut BorrowedParcel<'_>, value: Option<&KeepClearRectList>)
    -> Result<(), CallbackFailure> {
    let Some(value) = value else { return native_binder_failure_sdk::write_int(parcel, -1); };
    let length = value.len();
    native_binder_failure_sdk::write_int(parcel, length as i32)?;
    for index in 0..length {
        let rectangle = value.get(index)?;
        native_binder_failure_sdk::write_int(parcel, i32::from(rectangle.is_some()))?;
        if let Some(rectangle) = rectangle {
            let rectangle = *lock(&rectangle);
            rectangle.write_to_parcel(parcel)?;
        }
    }
    Ok(())
}
/// Original actual Binder superclass construction for the selected subclass.
/// # Safety
/// callbacks/source are synchronous same-version loans; output is writable.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_display_window_listener_sdk_new(callbacks: *const ListenerCallbacks,
    source: *const SourceBinding, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let callbacks = callbacks.as_ref().ok_or_else(|| boundary("DisplayWindow callbacks missing"))?;
        let source = source.as_ref().ok_or_else(|| boundary("DisplayWindow source missing"))?;
        output.write(ListenerObject::new(callbacks, source)?.as_reference());
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
extern "C" {
    fn native_binder_sdk_new_attached_rooted(implementation: Implementation, source: *const Reference,
        descriptor: Bytes, class: Bytes, methods: *const Method, count: usize, sid: bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference) -> ConstructorResult;
}
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

static OBJECT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
