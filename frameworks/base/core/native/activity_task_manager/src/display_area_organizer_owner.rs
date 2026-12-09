// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayAreaOrganizer final anonymous Stub/weak BBinder carrier.
use super::display_area_organizer::{self as api, DisplayAreaAppearedInfo, DisplayAreaOrganizerReference, LocalDisplayAreaOrganizer};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use crate::native_display_area_info::DisplayAreaInfo;
use crate::native_display_area_organizer_sdk::{Callbacks, InfoLoan, AppearedLoan, ListLoan};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_surface_control_client::SurfaceControl;
use binder::{SpIBinder, WpIBinder, binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION}};
use std::{ffi::c_void, sync::{Arc, Mutex}};
const DESCRIPTOR: &str = "android.window.IDisplayAreaOrganizer";
struct Outward { _object: Reference, _source: Reference }
struct OrganizerObject { callbacks: Callbacks, source: SourceBinding, peer: Mutex<Option<WpIBinder>>, hash: once_cell::sync::OnceCell<i32> }
#[derive(Clone)]
enum Event { Appeared(Option<Arc<DisplayAreaInfo>>, Option<Arc<SurfaceControl>>), Vanished(Option<Arc<DisplayAreaInfo>>), Changed(Option<Arc<DisplayAreaInfo>>) }
impl OrganizerObject {
    fn root(&self) -> Result<Reference, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(retired)?;
        let mut object = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.callbacks.root)(self.callbacks.object.as_ptr(), object.as_mut_ptr()) })?;
        let object = unsafe { object.assume_init() };
        let outward = Arc::new(Outward { _object: object, _source: source });
        Ok(unsafe { Reference::from_raw_parts(Arc::into_raw(outward).cast(), retain_outward, release_outward) })
    }
    fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let root = self.root()?;
        let mut slot = self.peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(peer) = slot.as_ref().and_then(WpIBinder::promote) { return Ok(peer); }
        let names = ["onDisplayAreaAppeared", "onDisplayAreaVanished", "onDisplayAreaInfoChanged"];
        let traces = names.iter().map(|name| format!("AIDL::java::IDisplayAreaOrganizer::{name}::server")).collect::<Vec<_>>();
        let methods = names.iter().zip(&traces).enumerate().map(|(at,(name,trace))|
            Method { code: FIRST_CALL_TRANSACTION + at as u32, name: bytes(name), trace: bytes(trace) }).collect::<Vec<_>>();
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(), release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &root, bytes(DESCRIPTOR),
            bytes("android.window.DisplayAreaOrganizer$1"), methods.as_ptr(), methods.len(), false,std::ptr::null(),std::ptr::null_mut()) };
        complete(result.failure)?;
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }.ok_or_else(retired)?;
        self.hash.get_or_init(|| native_binder_death::object_identity_hash_code(&binder));
        let local = Box::new(Local { object: self.clone(), _root: root });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(local).cast(), (&TABLE as *const LocalTable).cast(), release_local) } { return Err(retired()); }
        *slot = Some(binder.downgrade()); Ok(binder)
    }
    fn invoke(&self, event: Event) -> Result<(), CallbackFailure> {
        let _root = self.root()?;
        let failure = unsafe { match event {
            Event::Appeared(info, leash) => {
                let info = info.as_ref().map(info_loan); let leash = leash.as_ref().map(SurfaceControl::as_reference);
                (self.callbacks.appeared)(self.callbacks.object.as_ptr(), nullable(info.as_ref()), nullable(leash.as_ref()))
            }
            Event::Vanished(info) => {
                let info = info.as_ref().map(info_loan);
                (self.callbacks.vanished)(self.callbacks.object.as_ptr(), nullable(info.as_ref()))
            }
            Event::Changed(info) => {
                let info = info.as_ref().map(info_loan);
                (self.callbacks.changed)(self.callbacks.object.as_ptr(), nullable(info.as_ref()))
            }
        }};
        complete(failure)
    }
}
struct Local { object: Arc<OrganizerObject>, _root: Reference }
struct LocalTable { invoke: unsafe fn(*mut c_void, Event) -> Result<(), CallbackFailure>, hash: unsafe fn(*mut c_void) -> i32 }
static TABLE: LocalTable = LocalTable { invoke: local_invoke, hash: local_hash };
unsafe fn local_invoke(context: *mut c_void, event: Event) -> Result<(), CallbackFailure> { (*context.cast::<Local>()).object.invoke(event) }
unsafe fn local_hash(context: *mut c_void) -> i32 { *(&*context.cast::<Local>()).object.hash.get().expect("same final Stub hash") }
struct LocalOrganizer(LocalInterface);
impl LocalDisplayAreaOrganizer for LocalOrganizer {
    fn identity_hash_code(&self) -> i32 { unsafe { (self.0.table::<LocalTable>().hash)(self.0.context()) } }
    fn appeared(&self, info: Option<Arc<DisplayAreaInfo>>, leash: Option<Arc<SurfaceControl>>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::Appeared(info,leash)) }
    }
    fn vanished(&self, info: Option<Arc<DisplayAreaInfo>>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::Vanished(info)) }
    }
    fn changed(&self, info: Option<Arc<DisplayAreaInfo>>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::Changed(info)) }
    }
}
pub(in crate::native_activity_task_manager_framework) fn query_local(binder: &SpIBinder) -> Option<Arc<dyn LocalDisplayAreaOrganizer>> {
    LocalInterface::query(binder, DESCRIPTOR).map(|local| Arc::new(LocalOrganizer(local)) as Arc<dyn LocalDisplayAreaOrganizer>)
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_outward(data: *const c_void) { Arc::increment_strong_count(data.cast::<Outward>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_outward(data: *const c_void) { drop(Arc::from_raw(data.cast::<Outward>())); }
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(data: *mut c_void) { drop(Box::from_raw(data.cast::<Local>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(data: *mut c_void) { drop(Box::from_raw(data.cast::<Arc<OrganizerObject>>())); }
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn retain_object(data: *const c_void) { Arc::increment_strong_count(data.cast::<OrganizerObject>()); }
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn release_object(data: *const c_void) { drop(Arc::from_raw(data.cast::<OrganizerObject>())); }
unsafe fn from_object(value: *const Reference) -> Result<Arc<OrganizerObject>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(OBJECT_REFERENCE_CLASS.identity()) {
        return Err(retired());
    }
    retain_object(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context: *mut c_void, code: u32, raw: *const c_void, _: *mut c_void, status: *mut i32) -> *mut c_void {
    if !(FIRST_CALL_TRANSACTION..FIRST_CALL_TRANSACTION+3).contains(&code) {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32; return std::ptr::null_mut();
    }
    finished((|| {
        let parcel = BorrowedParcel::from_raw(raw.cast_mut().cast()).ok_or_else(retired)?;
        let info = api::read_info(&parcel)?;
        let event = match code-FIRST_CALL_TRANSACTION {
            0 => {
                let leash = if native_binder_death::proxy::read_int(&parcel) != 0 {
                    let value = SurfaceControl::new_uninitialized(); value.read_from_parcel(Some(&parcel))?; Some(value)
                } else { None }; Event::Appeared(info,leash)
            },
            1 => Event::Vanished(info), _ => Event::Changed(info),
        };
        crate::native_parcel_owner::enforce_no_data_avail(&parcel)?;
        (*context.cast::<Arc<OrganizerObject>>()).invoke(event)
    })())
}
/// Original constructor creates its final Stub holder before any registration/getController.
pub(in crate::native_activity_task_manager_framework) fn info_loan(value: &Arc<DisplayAreaInfo>) -> InfoLoan {
    InfoLoan { object: unsafe { SharedReference::from_owned(value.as_reference()) }, display_id: info_display, feature_id: info_feature,
        configuration: info_configuration, object_string: info_string, token: info_token }
}
// API: F:android.window.DisplayAreaInfo#token
unsafe extern "C" fn info_token(data: *const c_void, output: *mut Reference) {
    output.write((*data.cast::<DisplayAreaInfo>()).token.as_reference());
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn info_string(data: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), output: *mut c_void) -> *mut c_void {
    finished((|| {
        let text = (*data.cast::<DisplayAreaInfo>()).object_to_string()?;
        receive(output, text.as_ptr(), text.len()); Ok(())
    })())
}
// API: F:android.window.DisplayAreaInfo#displayId
unsafe extern "C" fn info_display(data: *const c_void) -> i32 { (*data.cast::<DisplayAreaInfo>()).display_id }
// API: F:android.window.DisplayAreaInfo#featureId
unsafe extern "C" fn info_feature(data: *const c_void) -> i32 { (*data.cast::<DisplayAreaInfo>()).feature_id }
// API: F:android.window.DisplayAreaInfo#configuration
unsafe extern "C" fn info_configuration(data: *const c_void, output: *mut crate::native_configuration::ConfigurationSdkReference) {
    output.write((*data.cast::<DisplayAreaInfo>()).configuration.sdk_reference());
}
fn appeared_loan(value: &Arc<DisplayAreaAppearedInfo>) -> AppearedLoan {
    AppearedLoan { object: unsafe { Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(), retain_appeared, release_appeared) },
        info: appeared_info, leash: appeared_leash }
}
// API: M:android.window.DisplayAreaAppearedInfo#getDisplayAreaInfo()
unsafe extern "C" fn retain_appeared(data: *const c_void) { Arc::increment_strong_count(data.cast::<DisplayAreaAppearedInfo>()); }
// API: M:android.window.DisplayAreaAppearedInfo#getDisplayAreaInfo()
unsafe extern "C" fn release_appeared(data: *const c_void) { drop(Arc::from_raw(data.cast::<DisplayAreaAppearedInfo>())); }
// API: M:android.window.DisplayAreaAppearedInfo#getDisplayAreaInfo()
unsafe extern "C" fn appeared_info(data: *const c_void, output: *mut InfoLoan, present: *mut bool) {
    let info = &(*data.cast::<DisplayAreaAppearedInfo>()).info; present.write(info.is_some());
    if let Some(info) = info { output.write(info_loan(info)); }
}
// API: M:android.window.DisplayAreaAppearedInfo#getLeash()
unsafe extern "C" fn appeared_leash(data: *const c_void, output: *mut Reference, present: *mut bool) {
    let leash = &(*data.cast::<DisplayAreaAppearedInfo>()).leash; present.write(leash.is_some());
    if let Some(leash) = leash { output.write(leash.as_reference()); }
}
type List = Mutex<Vec<Arc<DisplayAreaAppearedInfo>>>;
// API: M:android.window.DisplayAreaOrganizer#registerOrganizer(int)
unsafe extern "C" fn retain_list(data: *const c_void) { Arc::increment_strong_count(data.cast::<List>()); }
// API: M:android.window.DisplayAreaOrganizer#registerOrganizer(int)
unsafe extern "C" fn release_list(data: *const c_void) { drop(Arc::from_raw(data.cast::<List>())); }
// API: M:android.window.DisplayAreaOrganizer#registerOrganizer(int)
unsafe extern "C" fn list_length(data: *const c_void) -> usize { (*data.cast::<List>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() }
// API: M:android.window.DisplayAreaOrganizer#registerOrganizer(int)
unsafe extern "C" fn list_element(data: *const c_void, index: usize, output: *mut AppearedLoan) -> *mut c_void {
    finished((|| {
        let value = (*data.cast::<List>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        output.write(appeared_loan(&value)); Ok(())
    })())
}
/// Original constructor with actual Executor callback binding.
/// # Safety
/// Same-version callbacks/source/output are live through construction.
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
#[no_mangle]
pub unsafe extern "C" fn native_display_area_organizer_sdk_new(callbacks: *const Callbacks, source: *const SourceBinding, output: *mut SharedReference) -> *mut c_void {
    finished((|| {
        let callbacks = callbacks.as_ref().ok_or_else(retired)?;
        if callbacks.object.as_ptr().is_null() { return Err(retired()); }
        let source = source.as_ref().ok_or_else(retired)?;
        let object = Arc::new(OrganizerObject { callbacks: callbacks.clone(), source: source.clone(),
            peer: Mutex::new(None), hash: once_cell::sync::OnceCell::new() });
        let reference = Reference::from_class_parts(Arc::into_raw(object).cast(), retain_object, release_object, OBJECT_REFERENCE_CLASS.identity());
        // The same synchronized Binder owner and callback lease can retire on a Binder thread.
        output.write(SharedReference::from_owned(reference));
        Ok(())
    })())
}
/// Original register with this same final anonymous Stub.
/// # Safety
/// object/output are live issuer loans.
// API: M:android.window.DisplayAreaOrganizer#registerOrganizer(int)
#[no_mangle]
pub unsafe extern "C" fn native_display_area_organizer_sdk_register(object: *const Reference, feature: i32, output: *mut ListLoan) -> *mut c_void {
    finished((|| {
        let object = from_object(object)?;
        let controller = crate::native_activity_task_manager_framework::window_organizer::display_area_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let organizer = DisplayAreaOrganizerReference::from_binder(object.as_binder()?);
        let list = Arc::new(Mutex::new(controller.register(&organizer, feature)?));
        output.write(ListLoan { object: unsafe { Reference::from_raw_parts(Arc::into_raw(list).cast(), retain_list, release_list) },
            length: list_length, element: list_element }); Ok(())
    })())
}
/// Original unregister with this same final anonymous Stub.
/// # Safety
/// object is a live same-owner loan.
// API: M:android.window.DisplayAreaOrganizer#unregisterOrganizer()
#[no_mangle]
pub unsafe extern "C" fn native_display_area_organizer_sdk_unregister(object: *const Reference) -> *mut c_void {
    finished((|| {
        let object = from_object(object)?;
        let controller = crate::native_activity_task_manager_framework::window_organizer::display_area_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let organizer = DisplayAreaOrganizerReference::from_binder(object.as_binder()?);
        controller.unregister(&organizer)
    })())
}
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
fn nullable<T>(value: Option<&T>) -> *const T { value.map_or(std::ptr::null(), |value| value) }
fn complete(value: *mut c_void) -> Result<(), CallbackFailure> { if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) } }
fn finished(value: Result<(), CallbackFailure>) -> *mut c_void { value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected, "DisplayAreaOrganizer source or issuer retired")) }
extern "C" { fn native_binder_sdk_new_attached_rooted(implementation: Implementation, root: *const Reference,
    descriptor: Bytes, class: Bytes, methods: *const Method, length: usize, vintf: bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference) -> ConstructorResult; }

static OBJECT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
