// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK of the original Core LinkedHashMap cold family.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
#[derive(Clone)]
/// Same original Core map, with its original key family and access-order policy.
pub struct LinkedHashMap{object:Reference}
/// Original returned value plus its independent supplying code to release RETURN.
pub struct ObjectLoan{object:std::mem::ManuallyDrop<Reference>}
impl ObjectLoan{
    /// Borrows the same returned object while its independent code remains held.
    pub fn as_reference(&self)->&Reference{&self.object}
}
impl Drop for ObjectLoan{fn drop(&mut self){unsafe{std::mem::ManuallyDrop::drop(&mut self.object);}}}
impl LinkedHashMap{
    /// Original capacity constructor for the reached Integer-key family.
    pub fn new_integer_capacity(capacity:i32)->Result<Self,CallbackFailure>{
        extern "C"{fn native_linked_hash_map_sdk_new_integer_capacity(capacity:i32,out:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();unsafe{check(native_linked_hash_map_sdk_new_integer_capacity(capacity,output.as_mut_ptr()))?;
            Ok(Self{object:output.assume_init()})}
    }
    /// # Safety
    /// identity/hash are issued by THIS original default-Object key's owner.
    pub unsafe fn contains_identity(&self,key:&Reference,identity:u64,hash:i32)->Result<bool,CallbackFailure>{
        extern "C"{fn native_linked_hash_map_sdk_contains_identity(value:*const Reference,key:*const Reference,
            id:u64,hash:i32,out:*mut bool)->*mut c_void;}
        let mut out=false;check(native_linked_hash_map_sdk_contains_identity(&self.object,key,identity,hash,&mut out))?;Ok(out)
    }
    /// # Safety
    /// Same original default-Object identity/hash, actual value and supplying code.
    pub unsafe fn put_identity(&self,key:&Reference,identity:u64,hash:i32,value:Option<&Reference>)
        ->Result<Option<ObjectLoan>,CallbackFailure>{
        extern "C"{fn native_linked_hash_map_sdk_put_identity(value:*const Reference,key:*const Reference,
            id:u64,hash:i32,input:*const Reference,data:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void;}
        let mut old=None;check(native_linked_hash_map_sdk_put_identity(&self.object,key,identity,hash,
            value.map_or(std::ptr::null(),|v|v),(&mut old as *mut Option<ObjectLoan>).cast(),receive_object))?;Ok(old)
    }
    /// # Safety
    /// Same original key, alive through stored-key and old-value release RETURN.
    pub unsafe fn remove_identity(&self,key:&Reference,identity:u64,hash:i32)->Result<Option<ObjectLoan>,CallbackFailure>{
        extern "C"{fn native_linked_hash_map_sdk_remove_identity(value:*const Reference,key:*const Reference,id:u64,
            hash:i32,data:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void;}
        let mut old=None;check(native_linked_hash_map_sdk_remove_identity(&self.object,key,identity,hash,
            (&mut old as *mut Option<ObjectLoan>).cast(),receive_object))?;Ok(old)
    }
    /// Original default constructor; allocation/first-table behavior remains in Core.
    pub fn new()->Self{extern "C"{fn native_linked_hash_map_sdk_new(output:*mut Reference);}
        let mut output=MaybeUninit::uninit();unsafe{native_linked_hash_map_sdk_new(output.as_mut_ptr());Self{object:output.assume_init()}}}
    /// Original Integer-key access-order constructor, retaining the same map owner.
    pub fn new_integer_access_order()->Result<Self,CallbackFailure>{
        extern "C"{fn native_linked_hash_map_sdk_new_access_order(output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();unsafe{check(native_linked_hash_map_sdk_new_access_order(output.as_mut_ptr()))?;
            Ok(Self{object:output.assume_init()})}}
    /// Current original mapping count.
    pub fn size(&self)->Result<i32,CallbackFailure>{extern "C"{fn native_linked_hash_map_sdk_size(value:*const Reference,out:*mut i32)->*mut c_void;}
        let mut out=0;unsafe{check(native_linked_hash_map_sdk_size(&self.object,&mut out))?;}Ok(out)}
    /// Original Integer-key lookup, including the map's selected access-order update.
    pub fn get_integer(&self,key:i32)->Result<Option<Reference>,CallbackFailure>{self.integer(key,false)}
    /// Original Integer-key removal and nullable returned value.
    pub fn remove_integer(&self,key:i32)->Result<Option<Reference>,CallbackFailure>{self.integer(key,true)}
    /// Original Integer-key put, returning the previous original value.
    pub fn put_integer(&self, key: i32, value: Option<&Reference>)
        -> Result<Option<Reference>, CallbackFailure> {
        extern "C" {
            fn native_linked_hash_map_sdk_put_integer(map: *const Reference, key: i32,
                input: *const Reference, data: *mut c_void,
                receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void;
        }
        let mut old = None;
        unsafe { check(native_linked_hash_map_sdk_put_integer(&self.object, key,
            value.map_or(std::ptr::null(), |value| value),
            (&mut old as *mut Option<Reference>).cast(), receive))?; }
        Ok(old)
    }
    /// First original access/insertion-order entry's Integer key.
    pub fn first_integer_key(&self) -> Result<Option<i32>, CallbackFailure> {
        extern "C" {
            fn native_linked_hash_map_sdk_first_integer_key(map: *const Reference,
                present: *mut bool, key: *mut i32) -> *mut c_void;
        }
        let (mut present, mut key) = (false, 0);
        unsafe { check(native_linked_hash_map_sdk_first_integer_key(&self.object, &mut present, &mut key))?; }
        Ok(present.then_some(key))
    }
    fn integer(&self,key:i32,remove:bool)->Result<Option<Reference>,CallbackFailure>{
        extern "C"{fn native_linked_hash_map_sdk_integer(value:*const Reference,key:i32,remove:bool,data:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void;}
        let mut out=None;unsafe{check(native_linked_hash_map_sdk_integer(&self.object,key,remove,(&mut out as *mut Option<Reference>).cast(),receive))?;}Ok(out)
    }
    /// Clears the same original entries and ordering links.
    pub fn clear(&self)->Result<(),CallbackFailure>{extern "C"{fn native_linked_hash_map_sdk_clear(value:*const Reference)->*mut c_void;}
        unsafe{check(native_linked_hash_map_sdk_clear(&self.object))}}
}
impl Default for LinkedHashMap{fn default()->Self{Self::new()}}
// API: M:java.util.Map#get(Object), M:java.util.Map#remove(Object)
unsafe extern "C" fn receive(data:*mut c_void,value:*const Reference){*data.cast::<Option<Reference>>()=value.as_ref().cloned();}
unsafe fn check(cause:*mut c_void)->Result<(),CallbackFailure>{if cause.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(cause))}}
// API: M:java.util.Map#put(K,V), M:java.util.Map#remove(Object)
unsafe extern "C" fn receive_object(data:*mut c_void,object:*const Reference){
    *data.cast::<Option<ObjectLoan>>()=object.as_ref().map(|object|ObjectLoan{
        object:std::mem::ManuallyDrop::new(object.clone())});
}

