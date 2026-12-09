// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Collections.sort -> same ArrayList.sort -> shared Arrays TimSort.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Same resident original list; finite pure/total comparator (IDP distances),
/// synchronous data/roots/code through every callback and final foreign RETURN.
// API: M:java.util.Collections#sort(java.util.List<T>,java.util.Comparator<?superT>)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_sort_resident_pure(list:*const Reference,data:*mut c_void,
    compare:unsafe extern "C" fn(*mut c_void,*const Reference,*const Reference,*mut i32)->*mut c_void)->*mut c_void{
    let result=(||{
        let list=list.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let list=crate::native_array_list::acquire_resident_reference(list)?;
        list.sort_resident(&mut|first,second|{
            let first=first.map(|value|value.as_reference());
            let second=second.map(|value|value.as_reference());
            let mut out=0;let error=compare(data,first.map_or(std::ptr::null(),|object|object),
                second.map_or(std::ptr::null(),|object|object),&mut out);
            if error.is_null(){Ok(out)}else{Err(CallbackFailure::from_owned_handle(error))}
        })
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
