// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IDisplayWindowInsetsController object, weak-cached peer and five oneway methods.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, WpIBinder, binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY}};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use crate::native_display_window_insets_sdk::{Callbacks, ControlArrayLoan};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_insets_source_control::ControlList;
use crate::native_insets_state::InsetsStateObject;
use crate::native_intent::component_reference::ComponentReference;
use crate::native_ime_tracker_token::Token;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

/// Original generated interface descriptor.
pub const DESCRIPTOR: &str = "android.view.IDisplayWindowInsetsController";
#[derive(Clone)]
enum Event {
    Focused(Option<ComponentReference>, i32), Changed(Option<Reference>),
    ControlChanged(Option<Reference>, Option<Arc<ControlList>>),
    Show(i32, bool, Option<Arc<Token>>), Hide(i32, bool, Option<Arc<Token>>),
}
impl Event {
    fn code(&self) -> u32 {
        FIRST_CALL_TRANSACTION + match self { Self::Focused(..) => 0, Self::Changed(_) => 1,
            Self::ControlChanged(..) => 2, Self::Show(..) => 3, Self::Hide(..) => 4 }
    }
}
// Same Java Binder global-reference role: object fields release before supplying
// application/code metadata, including foreign callbacks during final release.
struct OutwardRoot { _object: Reference, _source: Reference }
fn combined_root(object: Reference, source: Reference) -> Reference {
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(OutwardRoot { _object: object, _source: source })).cast(),
        retain_root, release_root ) }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<OutwardRoot>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data: *const c_void) { drop(Arc::from_raw(data.cast::<OutwardRoot>())); }

/// Original subclass object; it does not issue a peer at field initialization.
pub struct ControllerObject {
    callbacks: Callbacks,
    class_name: String,
    peer: Mutex<Option<WpIBinder>>,
    source: SourceBinding,
}
impl ControllerObject {
    /// Original generated Stub constructor, keeping the actual APP subclass.
    /// # Safety
    /// callbacks is the same-version thread-safe immutable declaration and its
    /// callbacks/source metadata cover every foreign invocation and release.
    pub unsafe fn new(callbacks: &Callbacks, source: &SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        if callbacks.object.as_ptr().is_null() || callbacks.class_name.is_null() {
            return Err(boundary("DisplayWindowInsets constructor receipt is incomplete"));
        }
        let class_name = std::str::from_utf8(std::slice::from_raw_parts(callbacks.class_name,
            callbacks.class_name_length)).map_err(CallbackFailure::new)?.to_owned();
        Ok(Arc::new(Self { callbacks: callbacks.clone(), class_name,
            peer: Mutex::new(None), source: source.clone() }))
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("DisplayWindowInsets source retired"))?;
        let mut object = std::mem::MaybeUninit::uninit();
        let failure = unsafe { (self.callbacks.root)(self.callbacks.object.as_ptr(), object.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(combined_root(unsafe { object.assume_init() }, source))
    }
    /// Original asBinder: preserve one weak-cached peer for this actual object.
    /// Each outward peer owns its whole original enclosing class and source.
    pub fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let root = self.rooted()?;
        let mut holder = lock(&self.peer);
        if let Some(peer) = holder.as_ref().and_then(WpIBinder::promote) { return Ok(peer); }
        let names = ["topFocusedWindowChanged", "insetsChanged", "insetsControlChanged", "showInsets", "hideInsets"];
        let traces = ["AIDL::java::IDisplayWindowInsetsController::topFocusedWindowChanged::server",
            "AIDL::java::IDisplayWindowInsetsController::insetsChanged::server",
            "AIDL::java::IDisplayWindowInsetsController::insetsControlChanged::server",
            "AIDL::java::IDisplayWindowInsetsController::showInsets::server",
            "AIDL::java::IDisplayWindowInsetsController::hideInsets::server"];
        let methods: Vec<_> = names.iter().zip(traces).enumerate().map(|(index, (name, trace))|
            Method { code: FIRST_CALL_TRANSACTION + index as u32, name: bytes(name), trace: bytes(trace) }).collect();
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &root,
            bytes(DESCRIPTOR), bytes(&self.class_name), methods.as_ptr(), methods.len(), false,std::ptr::null(),std::ptr::null_mut()) };
        if !result.failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) }); }
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }
            .ok_or_else(|| boundary("DisplayWindowInsets Binder omitted its owned peer"))?;
        let local = Box::new(LocalContext { object: self.clone(), _root: root });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(local).cast(), (&LOCAL as *const LocalTable).cast(), release_local) } {
            return Err(boundary("DisplayWindowInsets attachInterface was rejected"));
        }
        *holder = Some(binder.downgrade());
        Ok(binder)
    }
    fn invoke(&self, event: Event) -> Result<(), CallbackFailure> {
        let _root = self.rooted()?;
        let data = self.callbacks.object.as_ptr();
        let is_show = matches!(&event, Event::Show(..));
        let failure = unsafe { match event {
            Event::Focused(component, visible) => (self.callbacks.focused)(data,
                component.as_ref().map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), visible),
            Event::Changed(state) => (self.callbacks.changed)(data,
                state.as_ref().map_or(std::ptr::null(), |value| value as *const Reference)),
            Event::ControlChanged(state, controls) => {
                let controls = controls.as_ref().map(|controls| ControlArrayLoan {
                    object: SharedReference::from_owned(controls.as_reference()),
                    length: controls.len(), element: control_element });
                (self.callbacks.control_changed)(data,
                    state.as_ref().map_or(std::ptr::null(), |value| value as *const Reference),
                    controls.as_ref().map_or(std::ptr::null(), |value| value as *const ControlArrayLoan))
            }
            Event::Show(types, from_ime, token) | Event::Hide(types, from_ime, token) => {
                let callback = if is_show { self.callbacks.show } else { self.callbacks.hide };
                let token = token.as_ref().map(Token::as_reference);
                callback(data, types, from_ime,
                    token.as_ref().map_or(std::ptr::null(), |value| value as *const Reference))
            }
        }};
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Same class object, without demanding a peer or outward parent lease.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_object, release_object, OBJECT_REFERENCE_CLASS.identity()) }
    }
    /// Retain the same resident class object after verifying its actual issuer.
    /// # Safety
    /// value is a live synchronous constructor-issued loan from this version.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(OBJECT_REFERENCE_CLASS.identity()) {
            return Err(boundary("DisplayWindowInsets Reference has another issuer"));
        }
        retain_object(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
struct LocalContext { object: Arc<ControllerObject>, _root: Reference }
// Original insetsControlChanged API loan's array decode. Fixed length is copied,
// but every control is read only when the actual consuming callback reaches it.
// API: M:android.view.IDisplayWindowInsetsController#insetsControlChanged(android.view.InsetsState,android.view.InsetsSourceControl[])
unsafe extern "C" fn control_element(list: *const Reference, index: usize, output: *mut Reference, present: *mut bool) -> *mut c_void {
    present.write(false);
    let result = (|| {
        let list = ControlList::from_borrowed_reference(list.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        if index >= list.len() { return Err(boundary("insetsControlChanged argument index exceeds its original fixed array")); }
        if let Some(control) = list.get(index) { output.write(control.as_reference()); present.write(true); }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
struct LocalTable { send: unsafe fn(*mut c_void, Event) -> Result<(), CallbackFailure> }
static LOCAL: LocalTable = LocalTable { send: local_send };
unsafe fn local_send(context: *mut c_void, event: Event) -> Result<(), CallbackFailure> {
    (*context.cast::<LocalContext>()).object.invoke(event)
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(context: *mut c_void) { drop(Box::from_raw(context.cast::<LocalContext>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(context: *mut c_void) { drop(Box::from_raw(context.cast::<Arc<ControllerObject>>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_object(data: *const c_void) { Arc::increment_strong_count(data.cast::<ControllerObject>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_object(data: *const c_void) { drop(Arc::from_raw(data.cast::<ControllerObject>())); }
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context: *mut c_void, code: u32, data: *const c_void,
    _: *mut c_void, status: *mut i32) -> *mut c_void {
    if !(FIRST_CALL_TRANSACTION..FIRST_CALL_TRANSACTION + 5).contains(&code) {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32; return std::ptr::null_mut();
    }
    let Some(parcel) = BorrowedParcel::from_raw(data.cast_mut().cast()) else {
        return boundary("DisplayWindowInsets request Parcel is absent").into_owned_handle();
    };
    let result = (|| {
        let event = match code - FIRST_CALL_TRANSACTION {
            0 => {
                let component = if native_binder_death::proxy::read_int(&parcel) == 0 { None }
                    else { Some(ComponentReference::read_from_parcel(&parcel)?) };
                Event::Focused(component, native_binder_death::proxy::read_int(&parcel))
            }
            1 => Event::Changed(read_state(&parcel)?),
            2 => Event::ControlChanged(read_state(&parcel)?, ControlList::read_from_parcel(&parcel)?),
            3 | 4 => {
                let types = native_binder_death::proxy::read_int(&parcel);
                let from_ime = native_binder_death::proxy::read_int(&parcel) != 0;
                let token = crate::native_ime_tracker_token::read_typed(&parcel)?;
                if code - FIRST_CALL_TRANSACTION == 3 { Event::Show(types, from_ime, token) }
                else { Event::Hide(types, from_ime, token) }
            }
            _ => unreachable!("known generated method"),
        };
        native_binder_failure_sdk::enforce_no_data_avail(&parcel)?;
        (*context.cast::<Arc<ControllerObject>>()).invoke(event)
        })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn read_state(parcel: &BorrowedParcel<'_>) -> Result<Option<Reference>, CallbackFailure> {
    if native_binder_death::proxy::read_int(parcel) == 0 { return Ok(None); }
    let state = InsetsStateObject::new();
    state.with_state(|state| state.read_from_parcel(parcel))?;
    Ok(Some(state.as_reference()))
}
/// Original asInterface result retaining either the same local object or remote Binder.
pub struct Controller { object: Option<Arc<ControllerObject>>, binder: Option<SpIBinder>,
    local: Option<LocalInterface>, _root: Option<SharedReference> }
impl Controller {
    /// Same-process Java IInterface before its original asBinder demand.
    pub fn from_object(object: Arc<ControllerObject>) -> Result<Arc<Self>, CallbackFailure> {
        let root = object.rooted()?;
        Ok(Arc::new(Self { object: Some(object), binder: None, local: None, _root: Some(unsafe { SharedReference::from_owned(root) }) }))
    }
    /// Same received Binder identity and original queryLocalInterface result.
    pub fn from_binder(binder: SpIBinder) -> Arc<Self> {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Arc::new(Self { object: None, binder: Some(binder), local, _root: None })
    }
    /// Same original native Binder identity used for linkToDeath/unlinkToDeath.
    pub fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        match &self.object { Some(object) => object.as_binder(), None => Ok(self.binder.as_ref().expect("incoming binder").clone()) }
    }
    fn send(&self, event: Event) -> Result<(), CallFailure> {
        if let Some(object) = &self.object { return object.invoke(event).map_err(CallFailure::local); }
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().send)(local.context(), event) }.map_err(CallFailure::local);
        }
        native_binder_failure_sdk::transact_with_descriptor(self.binder.as_ref().expect("remote binder"),
            &DESCRIPTOR.to_utf16_vec(), event.code(), FLAG_ONEWAY, false, |mut parcel| {
                match &event {
                    Event::Focused(component, types) => {
                        native_binder_failure_sdk::write_int(&mut parcel, i32::from(component.is_some()))?;
                        if let Some(component) = component { component.write_to_parcel(&mut parcel)?; }
                        native_binder_failure_sdk::write_int(&mut parcel, *types)?;
                    }
                    Event::Changed(state) => write_state(&mut parcel, state.as_ref())?,
                    Event::ControlChanged(state, controls) => {
                        write_state(&mut parcel, state.as_ref())?;
                        ControlList::write_to_parcel(controls.as_deref(), &mut parcel)?;
                    }
                    Event::Show(types, from_ime, token) | Event::Hide(types, from_ime, token) => {
                        native_binder_failure_sdk::write_int(&mut parcel, *types)?;
                        native_binder_failure_sdk::write_int(&mut parcel, i32::from(*from_ime))?;
                        crate::native_ime_tracker_token::write_typed(&mut parcel, token.as_deref())
                            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                    }
                }
                Ok(())
            }).map(|_| ()).map_err(CallFailure::from)
    }
    /// Same nullable original immutable component object and visible mask.
    pub fn top_focused_window_changed(&self, component: Option<ComponentReference>, types: i32)
        -> Result<(), CallFailure> { self.send(Event::Focused(component, types)) }
    /// SAME state allocation, not an APP or WMS snapshot.
    pub fn insets_changed(&self, state: Option<Reference>) -> Result<(), CallFailure> { self.send(Event::Changed(state)) }
    /// SAME nullable state and fixed-length control array.
    pub fn insets_control_changed(&self, state: Option<Reference>, controls: Option<Arc<ControlList>>)
        -> Result<(), CallFailure> { self.send(Event::ControlChanged(state, controls)) }
    /// Original oneway show request and same nullable tracking token.
    pub fn show_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> Result<(), CallFailure> { self.send(Event::Show(types, from_ime, token)) }
    /// Original oneway hide request and same nullable tracking token.
    pub fn hide_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> Result<(), CallFailure> { self.send(Event::Hide(types, from_ime, token)) }
}
fn write_state(parcel: &mut BorrowedParcel<'_>, state: Option<&Reference>) -> Result<(), CallbackFailure> {
    native_binder_failure_sdk::write_int(parcel, i32::from(state.is_some()))?;
    if let Some(state) = state {
        let state = unsafe { InsetsStateObject::from_borrowed_reference(state) }?;
        state.with_state(|state| state.write_to_parcel(parcel, 0))?;
    }
    Ok(())
}
/// Same owned original failure and positive producer RemoteException membership.
pub struct CallFailure {
    /// Original local Throwable or transaction failure, never a scalar reconstruction.
    pub original: CallbackFailure,
    /// Only positive actual producer membership; unknown is not caught as Remote.
    pub remote_exception: bool,
}
impl CallFailure {
    /// Preserve original local call membership and same object.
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
/// Actual original generated Binder superclass construction at field initialization.
/// # Safety
/// callbacks/source are live same-version synchronous loans; output is writable.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_display_window_insets_sdk_new(callbacks: *const Callbacks,
    source: *const SourceBinding, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let callbacks = callbacks.as_ref().ok_or_else(|| boundary("DisplayWindowInsets callbacks missing"))?;
        let source = source.as_ref().ok_or_else(|| boundary("DisplayWindowInsets source missing"))?;
        output.write(ControllerObject::new(callbacks, source)?.as_reference());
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
