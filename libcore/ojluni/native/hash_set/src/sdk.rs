// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original HashSet<String> API facade, using the one Core owner.
#![deny(missing_docs)]
use native_application_abi::Reference;
#[path = "main_client.rs"]
mod main_client;
/// Original MAIN object-value HashSet/iterator APIs, backed by the same Core map.
pub use main_client::{MainHashSet, Iterator as MainIterator, ObjectLoan};
mod component_set_client;
/// Actual resident ComponentName/null HashSet API and immutable key facts.
pub use component_set_client::{ComponentSet,ComponentInput};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C"{
    fn native_hash_set_sdk_new_strings(output:*mut Reference)->*mut c_void;
    fn native_hash_set_sdk_add_string(reference:*const Reference,present:bool,units:*const u16,length:usize,output:*mut bool)->*mut c_void;
    fn native_hash_set_sdk_string_size(reference:*const Reference,output:*mut i32)->*mut c_void;
    fn native_hash_set_sdk_strings_contains_all(reference:*const Reference,other:*const Reference,output:*mut bool)->*mut c_void;
    fn native_hash_set_sdk_string_array(reference:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,bool,*const u16,usize)->bool)->*mut c_void;
}
/// Same original String-element HashSet. Clone retains it, not its elements copy.
#[derive(Clone)]
pub struct StringSet(Reference);
impl StringSet{
    /// Original default construction, including its lazy backing HashMap.
    pub fn new()->Result<Self,CallbackFailure>{
        let mut output=std::mem::MaybeUninit::uninit();
        success(unsafe{native_hash_set_sdk_new_strings(output.as_mut_ptr())})
            .map(|()|Self(unsafe{output.assume_init()}))
    }
    /// Adopt the original canonical owner-issued object from a map value.
    /// # Safety
    /// This value is the original Core String HashSet, not an arbitrary Object.
    pub unsafe fn from_owned_reference(reference:Reference)->Self{Self(reference)}
    /// Same original object for a map insertion or synchronous parameter loan.
    pub fn as_reference(&self)->&Reference{&self.0}
    /// Original Set.add with its nullable immutable String.
    pub fn add(&self,value:Option<&[u16]>)->Result<bool,CallbackFailure>{
        let mut output=false;let units=value.unwrap_or(&[]);
        success(unsafe{native_hash_set_sdk_add_string(&self.0,value.is_some(),units.as_ptr(),units.len(),&mut output)})
            .map(|()|output)
    }
    /// Original Set.size on the same backing table.
    pub fn size(&self)->Result<i32,CallbackFailure>{let mut output=0;
        success(unsafe{native_hash_set_sdk_string_size(&self.0,&mut output)}).map(|()|output)}
    /// Original nullable String membership in this same Core HashSet.
    pub fn contains(&self,value:Option<&[u16]>)->Result<bool,CallbackFailure>{unsafe{
        extern "C"{fn native_hash_set_sdk_contains_string(reference:*const Reference,present:bool,units:*const u16,length:usize,out:*mut bool)->*mut c_void;}
        let mut out=false;let units=value.unwrap_or(&[]);success(native_hash_set_sdk_contains_string(&self.0,value.is_some(),units.as_ptr(),units.len(),&mut out))?;Ok(out)
    }}
    /// Original AbstractCollection.containsAll, without replacing it with equals.
    pub fn contains_all(&self,other:&Self)->Result<bool,CallbackFailure>{let mut output=false;
        success(unsafe{native_hash_set_sdk_strings_contains_all(&self.0,&other.0,&mut output)}).map(|()|output)}
    /// Original iterator/toArray order of this same HashSet's elements.
    pub fn to_array(&self)->Result<Vec<Option<Vec<u16>>>,CallbackFailure>{
        // API: M:java.util.Collection#toArray()
        unsafe extern "C" fn collect(context:*mut c_void,present:bool,units:*const u16,length:usize)->bool{
            let output=&mut *context.cast::<Vec<Option<Vec<u16>>>>();if output.try_reserve(1).is_err(){return false;}
            let value=if present{let mut value=Vec::new();if value.try_reserve_exact(length).is_err(){return false;}
                if length!=0{value.extend_from_slice(std::slice::from_raw_parts(units,length));}Some(value)}else{None};
            output.push(value);true
        }
        let mut output=Vec::new();success(unsafe{native_hash_set_sdk_string_array(&self.0,
            (&mut output as *mut Vec<Option<Vec<u16>>>).cast(),collect)}).map(|()|output)
    }
}
fn success(failure:*mut c_void)->Result<(),CallbackFailure>{if failure.is_null(){Ok(())}
    else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}}
