// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original Collections.unmodifiableList API, over the SAME Core list.
use native_application_abi::{Reference, SharedReference};
use native_array_list_client::ResidentArrayList;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::{ManuallyDrop,MaybeUninit}};
/// Reference to the original unmodifiable wrapper over the same Core list.
#[derive(Clone)]
pub struct UnmodifiableList(SharedReference);
/// Original resident element loan, releasing the object before independent code.
pub struct ObjectValue{object:ManuallyDrop<Reference>}
impl ObjectValue{
    /// Borrows the same original resident element reference.
    pub fn as_reference(&self)->&Reference{&self.object}}
impl Drop for ObjectValue{fn drop(&mut self){unsafe{ManuallyDrop::drop(&mut self.object);}}}
impl UnmodifiableList{
    /// Constructs the original unmodifiable wrapper without copying list storage.
    pub fn new(list:&ResidentArrayList)->Result<Self,CallbackFailure>{unsafe{
        extern "C"{fn native_collections_sdk_unmodifiable_list(value:*const Reference,out:*mut Reference)->*mut c_void;}
        let mut out=MaybeUninit::uninit();check(native_collections_sdk_unmodifiable_list(list.as_reference(),out.as_mut_ptr()))?;
        Ok(Self(SharedReference::from_owned(out.assume_init())))
    }}
    /// Returns the wrapped original list's live size.
    pub fn size(&self)->Result<i32,CallbackFailure>{unsafe{
        extern "C"{fn native_collections_sdk_unmodifiable_size(value:*const Reference,out:*mut i32)->*mut c_void;}
        let mut out=0;check(native_collections_sdk_unmodifiable_size(self.0.as_reference(),&mut out))?;Ok(out)
    }}
    /// # Safety
    /// Actual elements are resident; retain the original outer field source
    /// through this API loan and the final target/code release RETURN.
    pub unsafe fn get(&self,index:i32)->Result<Option<ObjectValue>,CallbackFailure>{
        extern "C"{fn native_collections_sdk_unmodifiable_get(value:*const Reference,index:i32,data:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void;}
        let mut out=None;check(native_collections_sdk_unmodifiable_get(self.0.as_reference(),index,(&mut out as *mut Option<ObjectValue>).cast(),receive))?;Ok(out)
    }
}
// API: M:java.util.List#get(int)
unsafe extern "C" fn receive(data:*mut c_void,value:*const Reference){
    *data.cast::<Option<ObjectValue>>()=value.as_ref().map(|value|ObjectValue{object:ManuallyDrop::new(value.clone())});
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}}
