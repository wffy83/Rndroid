// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original HashSet API; immutable facts identify the real resident
//! ComponentName, not a client table or replacement tuple-key collection.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Borrowed fields emitted by the actual immutable ComponentName API issuer.
pub struct ComponentInput<'a>{
    /// Same original object.
    pub object:&'a Reference,
    /// Same package String's value projection.
    pub package:&'a[u16],
    /// Same class String's value projection.
    pub class:&'a[u16],
    /// Same object's actual hashCode.
    pub hash:i32,
}
#[repr(C)]
struct Key{object:*const Reference,package:*const u16,package_length:usize,class:*const u16,class_length:usize,hash:i32}
impl ComponentInput<'_>{fn abi(&self)->Key{Key{object:self.object,package:self.package.as_ptr(),package_length:self.package.len(),
    class:self.class.as_ptr(),class_length:self.class.len(),hash:self.hash}}}
/// Same resident ComponentName HashSet; Clone keeps the original allocation.
#[derive(Clone)]
pub struct ComponentSet(SharedReference);
impl ComponentSet{
    /// Original HashSet()/new HashMap(), no eagerly populated table.
    pub fn new()->Result<Self,CallbackFailure>{unsafe{extern "C"{fn native_hash_set_component_new(out:*mut Reference)->*mut c_void;}
        let mut out=MaybeUninit::uninit();check(native_hash_set_component_new(out.as_mut_ptr()))?;Ok(Self(SharedReference::from_owned(out.assume_init())))}}
    /// # Safety
    /// Actual immutable resident ComponentName/independent code; not APP Rc.
    pub unsafe fn add(&self,key:Option<&ComponentInput<'_>>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_hash_set_component_add(value:*const Reference,key:*const Key,out:*mut bool)->*mut c_void;}
        let key=key.map(ComponentInput::abi);let mut out=false;check(native_hash_set_component_add(self.0.as_reference(),key.as_ref().map_or(std::ptr::null(),|key|key),&mut out))?;Ok(out)
    }
    /// # Safety
    /// Same actual canonical query class/facts through the synchronous call.
    pub unsafe fn contains(&self,key:Option<&ComponentInput<'_>>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_hash_set_component_contains(value:*const Reference,key:*const Key,out:*mut bool)->*mut c_void;}
        let key=key.map(ComponentInput::abi);let mut out=false;check(native_hash_set_component_contains(self.0.as_reference(),key.as_ref().map_or(std::ptr::null(),|key|key),&mut out))?;Ok(out)
    }
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}}
