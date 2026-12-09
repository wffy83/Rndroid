// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ISystemGestureExclusionListener.Stub/Proxy. The shared Framework
//! owns the logical Binder and its weak native-peer cache, not the APP callback.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder,binder_impl::{BorrowedParcel,FLAG_ONEWAY}};
use native_application_abi::{Reference, SharedReference};
use native_binder_constructor_abi::{Bytes,Declaration as BinderDeclaration,Implementation,Method};
use native_framework_binder_client::LocalInterface;
use crate::native_graphics_region_client::Region;
use native_handler_runtime::CallbackFailure;
use crate::native_system_gesture_exclusion_listener_abi::Declaration;
use std::{ffi::c_void,sync::{Arc,Mutex}};
/// Original generated ISystemGestureExclusionListener interface descriptor.
pub const DESCRIPTOR:&str="android.view.ISystemGestureExclusionListener";
type RegionObject=Arc<Mutex<Region>>;
type Result<T>=std::result::Result<T,CallbackFailure>;
struct Original { declaration:Declaration }
impl Original {
    fn root(&self)->Result<SharedReference>{
        let mut output=std::mem::MaybeUninit::uninit();
        completed(unsafe{(self.declaration.root)(self.declaration.object.as_ptr(),output.as_mut_ptr())})
            ?;
        Ok(unsafe{output.assume_init()})
    }
    fn changed(&self,display:i32,region:Option<&RegionObject>,unrestricted:Option<&RegionObject>)->Result<()>{
        let _root=self.root()?;
        let region=region.map(|v|crate::native_graphics_region_client::sdk::reference_shared(v.clone()));
        let unrestricted=unrestricted.map(|v|crate::native_graphics_region_client::sdk::reference_shared(v.clone()));
        completed(unsafe{(self.declaration.changed)(self.declaration.object.as_ptr(),display,
            region.as_ref().map_or(std::ptr::null(),|v|v),unrestricted.as_ref().map_or(std::ptr::null(),|v|v))})
    }
}
/// Same original logical Stub before native peer publication.
pub struct Listener { original:Arc<Original>, logical:SharedReference }
impl Listener {
    /// Publishes or promotes this same Stub's native peer with its full enclosing root.
    pub fn as_binder(self:&Arc<Self>)->Result<SpIBinder>{
        let root=self.original.root()?;
        let binder=crate::native_framework_binder::binder_from_logical(self.logical.as_reference())?;
        // attachInterface's direct receiver is part of the same Stub. Reusing a
        // live peer does not replace its original local interface or strong root.
        if LocalInterface::query(&binder,DESCRIPTOR).is_none(){
            let context=Box::new(LocalContext{listener:self.clone(),_root:root});
            if !unsafe{native_framework_binder_client::attach_interface(&binder,DESCRIPTOR,
                Box::into_raw(context).cast(),(&LOCAL as *const LocalTable).cast(),release_local)}{
                return Err(boundary("SystemGestureExclusion Stub attachInterface failed"));
            }
        }
        Ok(binder)
    }
    /// Retains only this Framework owner's constructor-issued logical listener.
    /// # Safety
    /// Value is a live same-version original listener Reference through this
    /// synchronous issuer check/retain; its independent source/code covers RETURN.
    pub unsafe fn from_reference(value:&Reference)->Result<Arc<Self>>{
        if !value.has_class(REFERENCE_CLASS.identity()){
            return Err(boundary("SystemGestureExclusion original Stub issuer mismatch"));}
        retain(value.as_ptr());Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
struct LocalContext{listener:Arc<Listener>,_root:SharedReference}
struct LocalTable{changed:unsafe fn(*mut c_void,i32,Option<&RegionObject>,Option<&RegionObject>)->Result<()>}
static LOCAL:LocalTable=LocalTable{changed:local_changed};
unsafe fn local_changed(data:*mut c_void,display:i32,region:Option<&RegionObject>,unrestricted:Option<&RegionObject>)->Result<()>{
    (&*data.cast::<LocalContext>()).listener.original.changed(display,region,unrestricted)
}
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn release_local(data:*mut c_void){drop(Box::from_raw(data.cast::<LocalContext>()));}
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Listener>());}
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Listener>()));}
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn retain_original(data:*const c_void){Arc::increment_strong_count(data.cast::<Original>());}
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn release_original(data:*const c_void){drop(Arc::from_raw(data.cast::<Original>()));}
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn release_implementation(data:*mut c_void){drop(Box::from_raw(data.cast::<Arc<Original>>()));}
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn root_original(data:*const c_void,output:*mut Reference)->*mut c_void{
    finish((*data.cast::<Original>()).root().map(|root|output.write(root.into_reference())))
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(data:*mut c_void,code:u32,input:*const c_void,_:*mut c_void,status:*mut i32)->*mut c_void{
    if code!=1{status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);return std::ptr::null_mut();}
    finish((||{
        let parcel=BorrowedParcel::from_raw(input.cast_mut().cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display=native_binder_death::proxy::read_int(&parcel);
        let read=||->Result<Option<RegionObject>>{
            if native_binder_death::proxy::read_int(&parcel)==0{return Ok(None);}
            Ok(Some(Arc::new(Mutex::new(Region::read_from_parcel(&parcel)?))))
        };
        let region=read()?;let unrestricted=read()?;
        native_binder_failure_sdk::enforce_no_data_avail(&parcel)?;
        (*data.cast::<Arc<Original>>()).changed(display,region.as_ref(),unrestricted.as_ref())
    })())
}
fn bytes(value:&str)->Bytes{Bytes{data:value.as_ptr(),length:value.len()}}
/// # Safety
/// Same resident finite override/source descriptor, independently retained code;
/// output is exclusive uninitialized storage and written only on success.
// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
#[no_mangle]
pub(crate) unsafe extern "C" fn native_gesture_exclusion_listener_new(input:*const Declaration,output:*mut Reference)->*mut c_void{
    finish((||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let original=Arc::new(Original{declaration:input.clone()});
        let object=unsafe { Reference::from_raw_parts(Arc::into_raw(original.clone()).cast(),retain_original,release_original) };
        let declaration=BinderDeclaration{object,source_root:Some(root_original)};
        let implementation=Implementation{context:Box::into_raw(Box::new(original.clone())).cast(),
            release:release_implementation,on_transact:transact};
        let method=Method{code:1,name:bytes("onSystemGestureExclusionChanged"),
            trace:bytes("AIDL::java::ISystemGestureExclusionListener::onSystemGestureExclusionChanged::server")};
        let logical=crate::native_framework_binder::new_attached_logical(implementation,None,DESCRIPTOR.as_bytes(),
            b"com.android.systemui.shared.system.SystemGestureExclusionListenerCompat$1",&[method],false,Some(&declaration));
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Listener { original, logical: SharedReference::from_owned(logical) })).cast(),retain,release, REFERENCE_CLASS.identity()) });Ok(())
    })())
}
/// Original Stub.asInterface preserves a direct local receiver and nullable wire.
pub struct ListenerReference{object:Option<Arc<Listener>>,binder:Option<SpIBinder>,local:Option<LocalInterface>}
impl ListenerReference{
    /// Original Stub.asInterface over a Binder, preserving its direct local receiver.
    pub fn from_binder(binder:SpIBinder)->Self{let local=LocalInterface::query(&binder,DESCRIPTOR);Self{object:None,binder:Some(binder),local}}
    /// Retains the same original logical Stub, without materializing a native peer.
    pub fn from_object(object:Arc<Listener>)->Self{Self{object:Some(object),binder:None,local:None}}
    /// Returns the same native Binder, materializing only an original logical Stub if needed.
    pub fn as_binder(&self)->Result<SpIBinder>{match &self.object{Some(object)=>object.as_binder(),None=>Ok(self.binder.as_ref().expect("incoming original Binder").clone())}}
    /// Original local direct callback or remote one-way transaction with nullable Regions.
    pub fn on_changed(&self,display:i32,region:Option<&RegionObject>,unrestricted:Option<&RegionObject>)
        ->std::result::Result<(),CallFailure>{
        if let Some(object)=&self.object{return object.original.changed(display,region,unrestricted).map_err(CallFailure::local);}
        if let Some(local)=&self.local{return unsafe{(local.table::<LocalTable>().changed)(local.context(),display,region,unrestricted)}
            .map_err(CallFailure::local);}
        native_binder_failure_sdk::transact_with_descriptor(self.binder.as_ref().expect("remote original Binder"),&DESCRIPTOR.to_utf16_vec(),
            1,FLAG_ONEWAY,false,|mut parcel|{
                native_binder_failure_sdk::write_int(&mut parcel,display)?;
                for region in [region,unrestricted]{
                    native_binder_failure_sdk::write_int(&mut parcel,i32::from(region.is_some()))?;
                    if let Some(region)=region{region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).write_to_parcel(&mut parcel)?;}
                }Ok(())
            }).map(|_|()).map_err(CallFailure::from)
    }
}
/// Same original callback failure and its producer-defined RemoteException catch membership.
pub struct CallFailure{
    /// Owned original Throwable/Native failure, including its independent source.
    pub original:CallbackFailure,
    /// Whether the original producer supplied RemoteException membership.
    pub remote_exception:bool,
}
impl CallFailure{
/// Classifies a direct local failure without guessing from diagnostic text.
pub fn local(original:CallbackFailure)->Self{
    let remote_exception=native_binder_death::is_remote_callback_failure(&original);Self{original,remote_exception}
}}
impl From<native_binder_failure_sdk::BinderTransactionFailure> for CallFailure{
    fn from(value:native_binder_failure_sdk::BinderTransactionFailure)->Self{Self{original:value.failure,remote_exception:value.remote_exception}}
}
fn completed(error:*mut c_void)->Result<()>{if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
fn finish(value:Result<()>)->*mut c_void{value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
fn boundary(value:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,value))}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
