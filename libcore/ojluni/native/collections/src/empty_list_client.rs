// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure view of the same Core Collections.EMPTY_LIST; no local list state.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Reference to the same original Core Collections empty-list singleton.
#[derive(Clone)]
pub struct EmptyList(SharedReference);
impl EmptyList{
    /// Acquires the original empty-list singleton without a client-side list.
    pub fn get()->Self{extern "C"{fn native_collections_sdk_empty_list(output:*mut Reference);}
        let mut output=MaybeUninit::uninit();unsafe{native_collections_sdk_empty_list(output.as_mut_ptr());Self(SharedReference::from_owned(output.assume_init()))}}
    /// Reads the original empty list's size through its canonical reference.
    pub fn size(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_collections_sdk_empty_list_size(value:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=0;let error=unsafe{native_collections_sdk_empty_list_size(self.0.as_reference(),&mut output)};
        if error.is_null(){Ok(output)}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
    }
}
