// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/SparseArray.java
// Copyright (C) 2006 The Android Open Source Project

//! SparseArray SDK calls for resident and MAIN object values.
use native_application_abi::{LocalFieldValue,Reference,SharedReference};
mod long_client;
pub use long_client::SparseLongArray;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::{ManuallyDrop,MaybeUninit},marker::PhantomData,rc::Rc};

/// A loan of the SAME original Object. A MAIN result retains its actual field
/// root independently and releases the original object before that root.
pub struct ObjectValue{object:ManuallyDrop<Reference>,source:Option<Reference>,_local:PhantomData<Rc<()>>}
impl ObjectValue{
    /// Borrow the original allocation, without changing Reference.data/identity.
    pub fn as_reference(&self)->&Reference{&self.object}
    unsafe fn borrowed(object:*const Reference,source:*const Reference)->Option<Self>{
        object.as_ref().map(|object|Self{object:ManuallyDrop::new(object.clone()),source:source.as_ref().cloned(),_local:PhantomData})
    }
}
impl Clone for ObjectValue{fn clone(&self)->Self{Self{
    object:ManuallyDrop::new((*self.object).clone()),source:self.source.clone(),_local:PhantomData,
}}}
impl Drop for ObjectValue{fn drop(&mut self){unsafe{ManuallyDrop::drop(&mut self.object);}

}}
type ObjectReceive=unsafe extern "C" fn(*mut c_void,*const Reference,*const Reference);

/// Same original SparseArray allocation for plain resident business objects.
#[derive(Clone)]
pub struct SparseArray(SharedReference);
impl SparseArray{
    /// Same original array, with the actual declaring field's source metadata.
    /// # Safety
    /// Construct once on MAIN for this original MAIN-valued field. Stored
    /// values use that same owner's constructor-issued LocalFieldValue.
    pub unsafe fn new_main()->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();check(native_sparse_array_sdk_new(output.as_mut_ptr()))?;
        Ok(Self(SharedReference::from_owned(output.assume_init())))
    }
    /// Original put of a MAIN value; its local Rc never becomes a Send payload.
    /// # Safety
    /// Same MAIN owner. A plain array accepts self-owned data only; a legacy
    /// declaring array retains its existing field protocol.
    pub unsafe fn put_local_object(&self,key:i32,value:Option<&LocalFieldValue>)->Result<(),CallbackFailure>{
        check(native_sparse_array_sdk_put_object(self.0.as_reference(),key,std::ptr::null(),
            value.map_or(std::ptr::null(),|value|value)))
    }
    /// Constructs this same original empty, plain-object SparseArray in Frame.
    pub fn new()->Result<Self,CallbackFailure>{let mut output=MaybeUninit::uninit();unsafe{
        check(native_sparse_array_sdk_new(output.as_mut_ptr()))?;
        Ok(Self(SharedReference::from_owned(output.assume_init())))
    }}
    /// Original nullable get. The loan retains original identity and actual data.
    /// # Safety
    /// Same serialized array; original outer Application remains rooted through
    /// use/release or transfers an escaping result under that same outer root.
    pub unsafe fn get_object(&self,key:i32)->Result<Option<ObjectValue>,CallbackFailure>{
        self.read_object(key,false)
    }
    /// Same original valueAt, with its pre-gc bounds and the actual MAIN loan.
    /// # Safety
    /// Same declaring owner/root and local-value owner contract as get_object.
    pub unsafe fn value_at_object(&self,index:i32)->Result<Option<ObjectValue>,CallbackFailure>{
        self.read_object(index,true)
    }
    unsafe fn read_object(&self,key:i32,indexed:bool)->Result<Option<ObjectValue>,CallbackFailure>{
        // API: M:android.util.SparseArray#get(int), M:android.util.SparseArray#valueAt(int)
        unsafe extern "C" fn receive(context:*mut c_void,object:*const Reference,source:*const Reference){
            *context.cast::<Option<ObjectValue>>()=ObjectValue::borrowed(object,source);
        }
        let mut value=None;
        check(native_sparse_array_sdk_get_object(self.0.as_reference(),key,indexed,(&mut value as *mut Option<ObjectValue>).cast(),receive))?;
        Ok(value)
    }
    /// Reads the original sorted key after its bounds/compaction behavior.
    pub fn key_at(&self,index:i32)->Result<i32,CallbackFailure>{
        let mut key=0;unsafe{check(native_sparse_array_sdk_key_at(self.0.as_reference(),index,&mut key))?;}Ok(key)
    }
    /// Original put on this same array, not an APP-local object table.
    /// # Safety
    /// Value is an original Send business allocation with no View/Activity
    /// backedge. The caller supplies its real outer Application operation root;
    /// the loader guarantees code residency.
    pub unsafe fn put_object(&self,key:i32,value:Option<&Reference>)->Result<(),CallbackFailure>{
        check(native_sparse_array_sdk_put_object(self.0.as_reference(),key,value.map_or(std::ptr::null(),|value|value),
            std::ptr::null()))
    }
    /// Same original deferred-garbage size gate.
    pub fn size(&self)->Result<i32,CallbackFailure>{let mut output=0;unsafe{
        check(native_sparse_array_sdk_size(self.0.as_reference(),&mut output))?;}Ok(output)}
    /// Same original nullable field removal, with the same owner-thread retirement.
    pub fn remove(&self,key:i32)->Result<(),CallbackFailure>{unsafe{check(native_sparse_array_sdk_remove(self.0.as_reference(),key))}}
    /// Same original clear retaining its backing-array ownership/capacity.
    pub fn clear(&self)->Result<(),CallbackFailure>{unsafe{check(native_sparse_array_sdk_clear(self.0.as_reference()))}}
}

fn check(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
extern "C"{
    fn native_sparse_array_sdk_new(output:*mut Reference)->*mut c_void;
    fn native_sparse_array_sdk_put_object(value:*const Reference,key:i32,object:*const Reference,
        local:*const LocalFieldValue)->*mut c_void;
    fn native_sparse_array_sdk_get_object(value:*const Reference,key:i32,indexed:bool,context:*mut c_void,receive:ObjectReceive)->*mut c_void;
    fn native_sparse_array_sdk_key_at(value:*const Reference,index:i32,output:*mut i32)->*mut c_void;
    fn native_sparse_array_sdk_size(value:*const Reference,output:*mut i32)->*mut c_void;
    fn native_sparse_array_sdk_remove(value:*const Reference,key:i32)->*mut c_void;
    fn native_sparse_array_sdk_clear(value:*const Reference)->*mut c_void;
}
