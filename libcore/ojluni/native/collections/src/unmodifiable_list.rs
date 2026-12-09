// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UnmodifiableRandomAccessList around the SAME ArrayList. No copied
//! membership or mutation methods are exposed by this reached read-only view.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_array_list::ArrayList;
use std::{ffi::c_void,sync::Arc};
struct UnmodifiableList{list:Arc<ArrayList>}
// API: M:java.util.Collections#unmodifiableList(java.util.List<?extendsT>)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<UnmodifiableList>());}
// API: M:java.util.Collections#unmodifiableList(java.util.List<?extendsT>)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<UnmodifiableList>()));}
unsafe fn view<'a>(value:*const Reference)->Result<&'a UnmodifiableList,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"same original Collections.UnmodifiableRandomAccessList required".to_utf16_vec())));
    }Ok(&*value.as_ptr().cast::<UnmodifiableList>())
}
/// # Safety
/// Actual resident ArrayList API loan and writable result, retained to RETURN.
// API: M:java.util.Collections#unmodifiableList(java.util.List<?extendsT>)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_unmodifiable_list(value:*const Reference,out:*mut Reference)->*mut c_void{
    let result=(||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let list=crate::native_array_list::acquire_resident_reference(value)?;
        out.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(UnmodifiableList{list})).cast(),retain,release, REFERENCE_CLASS.identity()) });Ok(())})();finish(result)
}
/// # Safety
/// Same retained list wrapper and writable original size/get result loans.
// API: M:java.util.Collection#size()
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_unmodifiable_size(value:*const Reference,out:*mut i32)->*mut c_void{
    finish((||{out.write(view(value)?.list.size());Ok(())})())
}
type Receive=unsafe extern "C" fn(*mut c_void,*const Reference);
/// # Safety
/// Same retained resident wrapper, synchronous receiver and actual value/code.
// API: M:java.util.List#get(int)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_unmodifiable_get(value:*const Reference,index:i32,data:*mut c_void,receive:Receive)->*mut c_void{
    finish((||{let element=view(value)?.list.get(index)?;
        receive(data, element.as_ref().map_or(std::ptr::null(), |element| element.as_reference()));
        Ok(())})())
}
fn finish(result:Result<(),CallbackFailure>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
