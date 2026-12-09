// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for the selected original MAIN WeakHashMap field; the map's
//! actual identity/entries/weak expunge are owned once in CoreOj.
//! Core retires removed values outside its mutable borrow; values own their data.
#[path="weak_api.rs"]mod abi;
pub use abi::IdentityWeakKey;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,marker::PhantomData,mem::{ManuallyDrop,MaybeUninit},rc::Rc};
/// Same original MAIN map; weak keys and expunge remain in Core.
pub struct WeakHashMap{object:Reference,_main:PhantomData<Rc<()>>}
/// Returned strong value data, still confined to its original MAIN owner.
pub struct ObjectValue{object:ManuallyDrop<Reference>,_main:PhantomData<Rc<()>>}
impl ObjectValue{
    /// Borrows the same original stored object without promoting its weak key.
    pub fn as_reference(&self)->&Reference{&self.object}
}
impl Drop for ObjectValue{fn drop(&mut self){unsafe{ManuallyDrop::drop(&mut self.object);}}}
impl WeakHashMap{
    /// Original default constructor and fallible initial table allocation.
    pub fn new()->Result<Self,CallbackFailure>{unsafe{let mut output=MaybeUninit::uninit();check(native_weak_hash_map_sdk_new(output.as_mut_ptr()))?;
        Ok(Self{object:output.assume_init(),_main:PhantomData})}}
    /// Same original nonnull identity-key object and actual strong value data.
    /// # Safety
    /// Caller is on the actual MAIN owner and retains those original captures to return.
    pub unsafe fn get(&self,key:&IdentityWeakKey)->Result<Option<ObjectValue>,CallbackFailure>{
        let mut present=false;let mut output=MaybeUninit::uninit();check(native_weak_hash_map_sdk_get(&self.object,key,&mut present,output.as_mut_ptr()))?;
        Ok(receive(present,output))
    }
    /// Original put, including whether its store survived a later growth failure.
    /// # Safety
    /// Same original MAIN key/value data survive callback/release return.
    pub unsafe fn put(&self,key:&IdentityWeakKey,value:&Reference)->(bool,Result<Option<ObjectValue>,CallbackFailure>){
        let mut stored=false;let mut present=false;let mut output=MaybeUninit::uninit();
        let result=check(native_weak_hash_map_sdk_put(&self.object,key,value,&mut stored,&mut present,output.as_mut_ptr()))
            .map(|()|receive(present,output));(stored,result)
    }
    /// Original weak-key removal and nullable old strong value.
    /// # Safety
    /// Caller is on the actual MAIN owner with old key/value captures retained through return.
    pub unsafe fn remove(&self,key:&IdentityWeakKey)->Result<Option<ObjectValue>,CallbackFailure>{
        let mut present=false;let mut output=MaybeUninit::uninit();check(native_weak_hash_map_sdk_remove(&self.object,key,&mut present,output.as_mut_ptr()))?;
        Ok(receive(present,output))
    }
}
unsafe fn receive(present:bool,output:MaybeUninit<abi::Value>)->Option<ObjectValue>{
    if !present{return None;}let value=output.assume_init();Some(ObjectValue{object:ManuallyDrop::new(value.object),_main:PhantomData})
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}}
extern "C"{
    fn native_weak_hash_map_sdk_new(output:*mut Reference)->*mut c_void;
    fn native_weak_hash_map_sdk_get(receiver:*const Reference,key:*const IdentityWeakKey,present:*mut bool,output:*mut abi::Value)->*mut c_void;
    fn native_weak_hash_map_sdk_put(receiver:*const Reference,key:*const IdentityWeakKey,value:*const Reference,stored:*mut bool,present:*mut bool,output:*mut abi::Value)->*mut c_void;
    fn native_weak_hash_map_sdk_remove(receiver:*const Reference,key:*const IdentityWeakKey,present:*mut bool,output:*mut abi::Value)->*mut c_void;
}
