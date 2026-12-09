// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ITransitionPlayer Stub/holder, allocated once by the Frame Binder owner.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::{SpIBinder,WpIBinder};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_application_abi::{Reference,SharedReference,SourceBinding};
use native_binder_constructor_abi::{Bytes,Implementation,Method,Result as ConstructorResult};
use native_handler_runtime::CallbackFailure;
use native_framework_binder_client::LocalInterface;
use crate::native_parcel_owner::typed::write_typed_object;
use crate::native_surface_control_client::{sdk_transaction::TransactionObject, Transaction};
use crate::native_activity_task_manager_framework::{transition_info::{read_typed, TransitionInfo}, transition_request_info::TransitionRequestInfo};
use crate::native_transition_player_sdk::PlayerDeclaration;
use std::{ffi::c_void,sync::{Arc,Mutex}};
struct Player{
    declaration:PlayerDeclaration,
    // SourceBinding.object retains callback code separately from its weak Application.
    source:SourceBinding,
    peer:Mutex<Option<WpIBinder>>,
    stub_hash:once_cell::sync::OnceCell<i32>,
}
struct Root{_object:Reference,_source:Reference}
fn root_reference(object:Reference,source:Reference)->Reference{
    unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(Root{_object:object,_source:source})).cast(),retain_root,release_root) }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data:*const c_void){Arc::increment_strong_count(data.cast::<Root>());}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data:*const c_void){drop(Arc::from_raw(data.cast::<Root>()));}
impl Player{
    fn root(&self)->Result<Reference,CallbackFailure>{
        let source=self.source.rooted().ok_or_else(||boundary("TransitionPlayer actual source retired"))?;
        let mut output=std::mem::MaybeUninit::uninit();
        complete(unsafe{(self.declaration.root)(self.declaration.object.as_ptr(),output.as_mut_ptr())})?;
        Ok(root_reference(unsafe{output.assume_init()},source))
    }
    fn ready(&self, token: Option<&SpIBinder>, info: Option<Arc<TransitionInfo>>,
        start: Option<Arc<TransactionObject>>, finish: Option<Arc<TransactionObject>>,
    ) -> Result<(), CallbackFailure> {
        let _root = self.root()?;
        let info = info.map(|value| value.as_reference());
        let start = start.map(|value| value.as_reference());
        let finish = finish.map(|value| value.as_reference());
        complete(unsafe { (self.declaration.ready)(
            self.declaration.object.as_ptr(),
            token.map_or(std::ptr::null_mut(), |token| token.as_raw()),
            info.as_ref().map_or(std::ptr::null(), |value| value),
            start.as_ref().map_or(std::ptr::null(), |value| value),
            finish.as_ref().map_or(std::ptr::null(), |value| value),
        ) })
    }

    fn request(&self, token: Option<&SpIBinder>, info: Option<Arc<TransitionRequestInfo>>)
        -> Result<(), CallbackFailure> {
        let _root = self.root()?;
        let info = info.map(|value| value.as_reference());
        complete(unsafe { (self.declaration.request)(
            self.declaration.object.as_ptr(),
            token.map_or(std::ptr::null_mut(), |token| token.as_raw()),
            info.as_ref().map_or(std::ptr::null(), |value| value),
        ) })
    }

    fn as_binder(self:&Arc<Self>)->Result<SpIBinder,CallbackFailure>{
        let root=self.root()?;
        let mut peer=self.peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(peer)=peer.as_ref().and_then(WpIBinder::promote){return Ok(peer);}
        let names=["onTransitionReady","requestStartTransition"];
        let traces:Vec<_>=names.iter().map(|name|format!("AIDL::java::ITransitionPlayer::{name}::server")).collect();
        let methods:Vec<_>=names.iter().zip(&traces).enumerate().map(|(index,(name,trace))|
            Method{code:FIRST_CALL_TRANSACTION+index as u32,name:bytes(name),trace:bytes(trace)}).collect();
        let implementation=Implementation{context:Box::into_raw(Box::new(self.clone())).cast(),release:release_peer,on_transact};
        let result=unsafe{native_binder_sdk_new_attached_rooted(implementation,&root,bytes("android.window.ITransitionPlayer"),
            bytes("com.android.wm.shell.transition.Transitions$TransitionPlayerImpl"),methods.as_ptr(),methods.len(), false,std::ptr::null(),std::ptr::null_mut())};
        complete(result.failure)?;
        let mut binder=unsafe{binder::unstable_api::new_spibinder(result.binder.cast())}
            .ok_or_else(||boundary("TransitionPlayer Binder omitted its owned carrier"))?;
        self.stub_hash.get_or_init(||native_binder_death::object_identity_hash_code(&binder));
        let local=Box::new(LocalPlayer{owner:self.clone(),_root:root});
        if !unsafe{native_framework_binder_client::attach_interface(&binder,"android.window.ITransitionPlayer",
            Box::into_raw(local).cast(),(&LOCAL as *const LocalTable).cast(),release_local)}{
            return Err(boundary("TransitionPlayer original attachInterface was rejected"));
        }
        *peer=Some(binder.downgrade());Ok(binder)
    }
}
struct LocalPlayer{owner:Arc<Player>,_root:Reference}
#[repr(C)]
struct LocalTable {
    identity_hash: unsafe fn(*mut c_void) -> i32,
    ready: unsafe fn(*mut c_void, Option<&SpIBinder>, Option<Arc<TransitionInfo>>,
        Option<Arc<TransactionObject>>, Option<Arc<TransactionObject>>) -> Result<(), CallbackFailure>,
    request: unsafe fn(*mut c_void, Option<&SpIBinder>, Option<Arc<TransitionRequestInfo>>) -> Result<(), CallbackFailure>,
}
static LOCAL: LocalTable = LocalTable { identity_hash: local_hash, ready: local_ready, request: local_request };

unsafe fn local_ready(data: *mut c_void, token: Option<&SpIBinder>, info: Option<Arc<TransitionInfo>>,
    start: Option<Arc<TransactionObject>>, finish: Option<Arc<TransactionObject>>,
) -> Result<(), CallbackFailure> {
    (&*data.cast::<LocalPlayer>()).owner.ready(token, info, start, finish)
}

unsafe fn local_request(data: *mut c_void, token: Option<&SpIBinder>, info: Option<Arc<TransitionRequestInfo>>)
    -> Result<(), CallbackFailure> {
    (&*data.cast::<LocalPlayer>()).owner.request(token, info)
}

unsafe fn local_hash(data:*mut c_void)->i32{
    *(&*data.cast::<LocalPlayer>()).owner.stub_hash.get().expect("same Stub hash assigned before attachment")
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(data:*mut c_void){drop(Box::from_raw(data.cast::<LocalPlayer>()));}
/// Same ITransitionPlayer interface identity, retaining its actual local Stub projection.
#[derive(Clone)]
pub struct TransitionPlayerReference{binder:SpIBinder,local:Option<Arc<LocalInterface>>}
impl TransitionPlayerReference{
    /// Original Stub.asInterface, without forcing a true local object through a proxy.
    pub fn from_binder(binder:SpIBinder)->Self{
        let local=LocalInterface::query(&binder,"android.window.ITransitionPlayer").map(Arc::new);
        Self{binder,local}
    }
    /// Original IInterface.asBinder for this same interface.
    pub fn binder(&self)->&SpIBinder{&self.binder}

    /// Original oneway onTransitionReady, or the same local Stub with the actual object aliases.
    pub fn on_transition_ready(&self, token: Option<&SpIBinder>, info: Option<Arc<TransitionInfo>>,
        start: Option<Arc<TransactionObject>>, finish: Option<Arc<TransactionObject>>,
    ) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().ready)(local.context(), token, info, start, finish) };
        }
        send(&self.binder, FIRST_CALL_TRANSACTION, |parcel| {
            native_binder_failure_sdk::write_strong_binder(parcel, token)?;
            write_typed_object(parcel, info.as_deref(), 0, &TransitionInfo::write_to_parcel)?;
            write_typed_object(parcel, start.as_deref(), 0, &write_transaction)?;
            write_typed_object(parcel, finish.as_deref(), 0, &write_transaction)
        })
    }

    /// Original oneway requestStartTransition.
    pub fn request_start_transition(&self, token: Option<&SpIBinder>, request: Option<Arc<TransitionRequestInfo>>)
        -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().request)(local.context(), token, request) };
        }
        send(&self.binder, FIRST_CALL_TRANSACTION + 1, |parcel| {
            native_binder_failure_sdk::write_strong_binder(parcel, token)?;
            write_typed_object(parcel, request.as_deref(), 0, &TransitionRequestInfo::write_to_parcel)
        })
    }
}

fn read_transaction(parcel: &BorrowedParcel<'_>) -> Result<Arc<TransactionObject>, CallbackFailure> {
    Transaction::from_parcel(parcel).map(TransactionObject::new)
}

fn write_transaction(transaction: &TransactionObject, parcel: &mut BorrowedParcel<'_>, flags: i32)
    -> Result<(), CallbackFailure> {
    transaction.with_transaction(|value| value.write_to_parcel(parcel, flags))
}

fn send(binder: &SpIBinder, code: u32,
    write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>,
) -> Result<(), CallbackFailure> {
    let descriptor = "android.window.ITransitionPlayer".encode_utf16().collect::<Vec<_>>();
    native_binder_failure_sdk::transact_with_descriptor(
        binder, &descriptor, code, FLAG_ONEWAY, false, |mut parcel| write(&mut parcel),
    ).map(|_| ()).map_err(|error| error.failure)
}

fn bytes(value:&str)->Bytes{Bytes{data:value.as_ptr(),length:value.len()}}
extern "C"{fn native_binder_sdk_new_attached_rooted(implementation:Implementation,source:*const Reference,
    descriptor:Bytes,binder_class:Bytes,methods:*const Method,method_count:usize,requesting_sid:bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference)->ConstructorResult;}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_player(data:*const c_void){Arc::increment_strong_count(data.cast::<Player>());}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_player(data:*const c_void){drop(Arc::from_raw(data.cast::<Player>()));}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(data:*mut c_void){drop(Box::from_raw(data.cast::<Arc<Player>>()));}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(data: *mut c_void, code: u32, input: *const c_void,
    _reply: *mut c_void, status: *mut i32,
) -> *mut c_void {
    if code != FIRST_CALL_TRANSACTION && code != FIRST_CALL_TRANSACTION + 1 {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32;
        return std::ptr::null_mut();
    }
    let owner = &*data.cast::<Arc<Player>>();
    finished((|| {
        let parcel = BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = native_binder_death::proxy::read_strong_binder(&parcel);
        if code == FIRST_CALL_TRANSACTION {
            let info = read_typed(&parcel, TransitionInfo::read_from_parcel)?;
            let start = read_typed(&parcel, read_transaction)?;
            let finish = read_typed(&parcel, read_transaction)?;
            crate::native_parcel_owner::enforce_no_data_avail(&parcel)?;
            owner.ready(token.as_ref(), info, start, finish)
        } else {
            let request = read_typed(&parcel, TransitionRequestInfo::read_from_parcel)?;
            crate::native_parcel_owner::enforce_no_data_avail(&parcel)?;
            owner.request(token.as_ref(), request)
        }
    })())
}
unsafe fn player(reference:&Reference)->Result<Arc<Player>,CallbackFailure>{
    if !reference.has_class(PLAYER_REFERENCE_CLASS.identity()){
        return Err(boundary("foreign TransitionPlayer constructor reference"));
    }
    retain_player(reference.as_ptr());Ok(Arc::from_raw(reference.as_ptr().cast()))
}
/// Same original Binder superclass/inner Stub holder construction, before native carrier demand.
/// # Safety
/// Declaration/source/output are constructor issuer loans; callbacks retained under its code lease.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_transition_player_sdk_new(declaration:*const PlayerDeclaration,
    source:*const SourceBinding,output:*mut SharedReference)->*mut c_void{
    finished((||{
        let source=source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let declaration=declaration.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let owner=Arc::new(Player{declaration,source,peer:Mutex::new(None),stub_hash:once_cell::sync::OnceCell::new()});
        let reference = Reference::from_class_parts(Arc::into_raw(owner).cast(), retain_player, release_player, PLAYER_REFERENCE_CLASS.identity());
        // The callback body and its independent source both carry shared leases.
        output.write(SharedReference::from_owned(reference));
        Ok(())
    })())
}
/// Original registerTransitionPlayer controller evaluation before player.asBinder/wire.
/// # Safety
/// The player is a live same constructor-issued reference.
// API: M:android.window.WindowOrganizer#registerTransitionPlayer(android.window.ITransitionPlayer)
#[no_mangle]
pub unsafe extern "C" fn native_window_organizer_sdk_register_player(reference:*const Reference)->*mut c_void{
    finished((||{
        let controller=crate::native_activity_task_manager_framework::window_organizer::window_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner=player(reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let binder=owner.as_binder()?;
        // Same internal method is used after Singleton evaluation; it does not construct another controller.
        controller.register_player_for_sdk(Some(&binder))
    })())
}
/// Original WindowOrganizer.shareTransactionQueue on the shared Frame/libgui owner.
/// # Safety
/// output is a synchronous bool result slot.
// API: M:android.window.WindowOrganizer#shareTransactionQueue()
#[no_mangle]
pub unsafe extern "C" fn native_window_organizer_sdk_share_queue(output:*mut bool)->*mut c_void{
    finished(crate::native_activity_task_manager_framework::window_organizer::share_transaction_queue().map(|value|output.write(value)))
}
// API: M:android.window.TransitionMetrics#getInstance()
unsafe extern "C" fn retain_metrics(data:*const c_void){Arc::increment_strong_count(data.cast::<crate::native_activity_task_manager_framework::window_organizer::TransitionMetrics>());}
// API: M:android.window.TransitionMetrics#getInstance()
unsafe extern "C" fn release_metrics(data:*const c_void){drop(Arc::from_raw(data.cast::<crate::native_activity_task_manager_framework::window_organizer::TransitionMetrics>()));}
/// Original singleton preload retains its actual nullable reporter, without report calls.
/// # Safety
/// output receives one original instance reference.
// API: M:android.window.TransitionMetrics#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_transition_metrics_sdk_get_instance(output:*mut Reference)->*mut c_void{
    finished(crate::native_activity_task_manager_framework::window_organizer::transition_metrics_instance().map(|owner|output.write(
        unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(),retain_metrics,release_metrics) })))
}
fn complete(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
fn finished(result:Result<(),CallbackFailure>)->*mut c_void{
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
fn boundary(message:&str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message.to_owned()))}

static PLAYER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
