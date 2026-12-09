// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/RemoteTransition.java
// Copyright (C) 2021 The Android Open Source Project

//! Stateless RemoteTransition/TransitionFilter/Requirement SDK.
use native_application_abi::{Reference, SharedReference};
use binder::{binder_impl::BorrowedParcel, unstable_api::{AIBinder, AsNative}, SpIBinder};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
#[path="stub_client.rs"]mod stub;
pub use stub::new_stub;
type Result<T>=std::result::Result<T,CallbackFailure>;
#[derive(Clone)]
/// Same original RemoteTransition object, with constructor-issued identity/hash facts.
pub struct RemoteTransition{object:SharedReference,identity:u64,hash:i32}
#[derive(Clone)]
/// Original mutable TransitionFilter, resident in its Framework owner.
pub struct TransitionFilter(SharedReference);
#[derive(Clone)]
/// One original TransitionFilter.Requirement object and its actual mutable fields.
pub struct Requirement(Reference);
impl RemoteTransition{
    /// Adopts an existing owner reference and its original identity metadata.
    /// # Safety
    /// These values must have been emitted together by the allocating Framework.
    pub unsafe fn from_owned_parts(object: Reference, identity: u64, hash: i32) -> Self {
        Self { object: SharedReference::from_owned(object), identity, hash }
    }

    /// Framework CREATOR after the AIDL typed-object marker.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        let mut object = MaybeUninit::uninit();
        let mut identity = 0;
        let mut hash = 0;
        unsafe {
            checked(native_remote_transition_sdk_read(parcel.as_native().cast(),
                object.as_mut_ptr(), &mut identity, &mut hash))?;
            Ok(Self::from_owned_parts(object.assume_init(), identity, hash))
        }
    }

    /// Framework Parcelable body. The caller writes the typed-object marker.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        unsafe { checked(native_remote_transition_sdk_write(self.as_reference(), parcel.as_native_mut().cast())) }
    }

    /// Original IRemoteTransition Binder identity, materialized only when requested.
    pub fn as_binder(&self) -> Result<SpIBinder> {
        let mut binder = std::ptr::null_mut();
        unsafe {
            checked(native_remote_transition_sdk_binder(self.as_reference(), &mut binder))?;
            Ok(binder::unstable_api::new_spibinder(binder).expect("successful RemoteTransition.asBinder"))
        }
    }
    /// Original constructor with the same runner/thread Binder and nullable UTF-16 debug name.
    pub fn new(remote:Option<&binder::SpIBinder>,thread:Option<&binder::SpIBinder>,name:Option<&[u16]>)->Result<Self>{
        extern "C"{fn native_remote_transition_sdk_new(remote:*mut binder::unstable_api::AIBinder,thread:*mut binder::unstable_api::AIBinder,
            name:*const u16,count:usize,present:bool,out:*mut Reference,identity:*mut u64,hash:*mut i32,logical:*const SharedReference)->*mut c_void;}
        let mut object=MaybeUninit::uninit();let mut identity=0;let mut hash=0;
        unsafe{checked(native_remote_transition_sdk_new(remote.map_or(std::ptr::null_mut(),|value|value.as_raw()),
            thread.map_or(std::ptr::null_mut(),|value|value.as_raw()),name.map_or(std::ptr::null(),<[u16]>::as_ptr),
            name.map_or(0,<[u16]>::len),name.is_some(),object.as_mut_ptr(),&mut identity,&mut hash,std::ptr::null()))?;
            Ok(Self::from_owned_parts(object.assume_init(), identity, hash))}
    }
    /// Same constructor, retaining the runner's original logical Binder until real transport.
    pub fn new_logical(remote:Option<&native_binder_constructor_sdk::LogicalBinder>,thread:Option<&binder::SpIBinder>,name:Option<&[u16]>)->Result<Self>{
        extern "C"{fn native_remote_transition_sdk_new(remote:*mut binder::unstable_api::AIBinder,thread:*mut binder::unstable_api::AIBinder,
            name:*const u16,count:usize,present:bool,out:*mut Reference,identity:*mut u64,hash:*mut i32,logical:*const SharedReference)->*mut c_void;}
        let mut object=MaybeUninit::uninit();let mut identity=0;let mut hash=0;
        unsafe{checked(native_remote_transition_sdk_new(std::ptr::null_mut(),thread.map_or(std::ptr::null_mut(),|v|v.as_raw()),
            name.map_or(std::ptr::null(),<[u16]>::as_ptr),name.map_or(0,<[u16]>::len),name.is_some(),
            object.as_mut_ptr(),&mut identity,&mut hash,remote.map_or(std::ptr::null(),|v|v.as_shared_reference())))?;
            Ok(Self::from_owned_parts(object.assume_init(), identity, hash))}
    }
    /// Borrows this same canonical RemoteTransition.
    pub fn as_reference(&self)->&Reference{self.object.as_reference()}
    /// Original complete allocation identity issued by the Framework constructor.
    pub fn original_identity(&self)->u64{self.identity}
    /// Original Object hash issued independently of temporary SDK references.
    pub fn object_hash_code(&self)->i32{self.hash}
}
impl TransitionFilter{
    /// Framework CREATOR reconstructs the original nullable requirement array.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_transition_filter_sdk_read(parcel.as_native().cast(), output.as_mut_ptr()))?;
            Ok(Self(SharedReference::from_owned(output.assume_init())))
        }
    }

    /// Framework Parcelable body used by IShellTransitions.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        unsafe { checked(native_transition_filter_sdk_write(self.0.as_reference(), parcel.as_native_mut().cast())) }
    }
    /// Original empty filter constructor; fields remain at their actual owner defaults.
    pub fn new()->Result<Self>{extern "C"{fn native_transition_filter_sdk_new(out:*mut Reference);}
        let mut out=MaybeUninit::uninit();unsafe{native_transition_filter_sdk_new(out.as_mut_ptr());Ok(Self(SharedReference::from_owned(out.assume_init())))}}
    /// Borrows this same original filter object.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Assigns the original filter's excluded transition flags.
    pub fn set_not_flags(&self,flags:i32)->Result<()>{extern "C"{fn native_transition_filter_sdk_not_flags(value:*const Reference,flags:i32)->*mut c_void;}
        unsafe{checked(native_transition_filter_sdk_not_flags(self.0.as_reference(),flags))}}
    /// Assigns the original nullable requirement array and its same nullable elements.
    pub fn set_requirements(&self,values:Option<&[Option<&Requirement>]>)->Result<()>{
        extern "C"{fn native_transition_filter_sdk_requirements(value:*const Reference,values:*const *const Reference,count:usize,present:bool,
            construct:Option<unsafe extern "C" fn(*mut c_void,usize,*mut Reference)->*mut c_void>,context:*mut c_void)->*mut c_void;}
        let values_view=values.unwrap_or(&[]).iter().map(|value|value.map_or(std::ptr::null(),|value|&value.0 as *const Reference)).collect::<Vec<_>>();
        unsafe{checked(native_transition_filter_sdk_requirements(self.0.as_reference(),values_view.as_ptr(),values_view.len(),values.is_some(),None,std::ptr::null_mut()))}
    }
    /// Preserve `new Requirement[]{new Requirement(), ...}`: the one original
    /// array is allocated before evaluating its element constructors, and the
    /// field is assigned only after every constructor succeeds. The synchronous
    /// argument continuation transports no stored callback or additional array.
    pub fn set_requirements_with<const N:usize>(&self,mut create:impl FnMut(usize)->Result<Requirement>)->Result<[Requirement;N]>{
        struct Input<'a,F,const N:usize>{create:&'a mut F,values:[Option<Requirement>;N]}
        // API: F:android.window.TransitionFilter#mRequirements
        unsafe extern "C" fn construct<F:FnMut(usize)->Result<Requirement>,const N:usize>(context:*mut c_void,index:usize,out:*mut Reference)->*mut c_void{
            let input=&mut *context.cast::<Input<'_,F,N>>();
            match (input.create)(index){Ok(value)=>{out.write(value.0.clone());input.values[index]=Some(value);std::ptr::null_mut()},
                Err(error)=>error.into_owned_handle()}
        }
        extern "C"{fn native_transition_filter_sdk_requirements(value:*const Reference,values:*const *const Reference,count:usize,present:bool,
            construct:Option<unsafe extern "C" fn(*mut c_void,usize,*mut Reference)->*mut c_void>,context:*mut c_void)->*mut c_void;}
        fn invoke<F:FnMut(usize)->Result<Requirement>,const N:usize>(filter:&TransitionFilter,create:&mut F)->Result<[Requirement;N]>{
            let mut input=Input{create,values:std::array::from_fn(|_|None)};
            unsafe{checked(native_transition_filter_sdk_requirements(filter.as_reference(),std::ptr::null(),N,true,
                Some(construct::<F,N>),(&mut input as *mut Input<'_,F,N>).cast()))?;}
            Ok(input.values.map(|value|value.expect("successful original constructor initialized every slot")))
        }
        invoke(self,&mut create)
    }
}

extern "C" {
    fn native_remote_transition_sdk_write(value: *const Reference, parcel: *mut c_void) -> *mut c_void;
    fn native_remote_transition_sdk_read(parcel: *const c_void, value: *mut Reference,
        identity: *mut u64, hash: *mut i32) -> *mut c_void;
    fn native_remote_transition_sdk_binder(value: *const Reference, binder: *mut *mut AIBinder) -> *mut c_void;
    fn native_transition_filter_sdk_write(value: *const Reference, parcel: *mut c_void) -> *mut c_void;
    fn native_transition_filter_sdk_read(parcel: *const c_void, value: *mut Reference) -> *mut c_void;
}
impl Requirement{
    /// Original default Requirement constructor, without a synthetic activity or mode.
    pub fn new()->Result<Self>{extern "C"{fn native_transition_requirement_sdk_new(out:*mut Reference);}
        let mut out=MaybeUninit::uninit();unsafe{native_transition_requirement_sdk_new(out.as_mut_ptr());Ok(Self(out.assume_init()))}}
    /// Assigns this requirement's actual activity type field.
    pub fn set_activity_type(&self,value:i32)->Result<()>{self.int(0,value)}
    /// Assigns this requirement's actual order field.
    pub fn set_order(&self,value:i32)->Result<()>{self.int(1,value)}
    fn int(&self,field:u32,value:i32)->Result<()>{extern "C"{fn native_transition_requirement_sdk_int(input:*const Reference,field:u32,value:i32)->*mut c_void;}
        unsafe{checked(native_transition_requirement_sdk_int(&self.0,field,value))}}
    /// Assigns the same nullable canonical top-activity ComponentName.
    pub fn set_top_activity(&self,value:Option<&native_component_name_sdk::ComponentName>)->Result<()>{
        extern "C"{fn native_transition_requirement_sdk_top(input:*const Reference,value:*const Reference)->*mut c_void;}
        unsafe{checked(native_transition_requirement_sdk_top(&self.0,value.map_or(std::ptr::null(),|value|value.as_reference()as *const Reference)))}}
    /// Assigns the original nullable integer modes array through its owner.
    pub fn set_modes(&self,value:Option<&[i32]>)->Result<()>{
        extern "C"{fn native_transition_requirement_sdk_modes(input:*const Reference,value:*const i32,count:usize,present:bool)->*mut c_void;}
        unsafe{checked(native_transition_requirement_sdk_modes(&self.0,value.map_or(std::ptr::null(),<[i32]>::as_ptr),
            value.map_or(0,<[i32]>::len),value.is_some()))}}
}
unsafe fn checked(error:*mut c_void)->Result<()>{if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}}
