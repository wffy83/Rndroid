// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Collections.EMPTY_LIST. This one Core class-static object is used
//! by every caller; it is not a newly allocated APP list or prediction state.
use native_application_abi::Reference;
use std::ffi::c_void;
struct EmptyList(u8);
static EMPTY_LIST:EmptyList=EmptyList(0);
// API: M:java.util.Collections#emptyList()
unsafe extern "C" fn retain(_: *const c_void){}
// API: M:java.util.Collections#emptyList()
unsafe extern "C" fn release(_: *const c_void){}
/// # Safety
/// Writable owned reference to the same original immutable class-static list.
// API: M:java.util.Collections#emptyList()
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_empty_list(output:*mut Reference){
    output.write(unsafe { Reference::from_class_parts((&EMPTY_LIST as *const EmptyList).cast(),retain,release, REFERENCE_CLASS.identity()) });
}
/// # Safety
/// Same issued immutable empty-list reference and writable primitive output.
// API: M:java.util.Collection#size()
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_empty_list_size(value:*const Reference,output:*mut i32)->*mut c_void{
    let result=(||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if value.as_ptr()!=(&EMPTY_LIST as *const EmptyList).cast()||!value.has_class(REFERENCE_CLASS.identity()){return Err(native_throwable_sdk::class_cast_message(None));}
        output.write(0);Ok(())})();
    result.err().map_or(std::ptr::null_mut(),native_handler_runtime::CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
