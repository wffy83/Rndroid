// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure API SDK; list/backing/TimSort state never resides in an APP comparator.
use native_application_abi::Reference;
use native_array_list_client::ResidentArrayList;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// This finite comparator is pure, total and nonthrowing on its actual resident
/// objects. The original enclosing outer source/code remains held to RETURN.
pub unsafe fn sort_resident_pure(list:&ResidentArrayList,
    compare:&mut dyn FnMut(Option<&Reference>,Option<&Reference>)->Result<i32,CallbackFailure>)->Result<(),CallbackFailure>{
    struct Call<'a>{compare:&'a mut dyn FnMut(Option<&Reference>,Option<&Reference>)->Result<i32,CallbackFailure>}
    // API: M:java.util.Collections#sort(java.util.List<T>,java.util.Comparator<?superT>)
    unsafe extern "C" fn invoke(data:*mut c_void,first:*const Reference,second:*const Reference,out:*mut i32)->*mut c_void{
        match ((*data.cast::<Call<'_>>()).compare)(first.as_ref(),second.as_ref()){
            Ok(value)=>{out.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
    }
    extern "C"{fn native_collections_sdk_sort_resident_pure(list:*const Reference,data:*mut c_void,
        compare:unsafe extern "C" fn(*mut c_void,*const Reference,*const Reference,*mut i32)->*mut c_void)->*mut c_void;}
    let mut call=Call{compare};let error=native_collections_sdk_sort_resident_pure(list.as_reference(),(&mut call as *mut Call<'_>).cast(),invoke);
    if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}
}
