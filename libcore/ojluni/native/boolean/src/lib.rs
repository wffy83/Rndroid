// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Boolean.TRUE/FALSE and valueOf/booleanValue in the single core-oj
//! owner. These immutable class constants have process lifetime and stable
//! object identities; no caller-local boolean object or registry is created.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
struct Boolean{value:bool}
static TRUE:Boolean=Boolean{value:true};
static FALSE:Boolean=Boolean{value:false};
// API: M:java.lang.Boolean#valueOf(boolean)
unsafe extern "C" fn retain(_data:*const c_void){}
// API: M:java.lang.Boolean#valueOf(boolean)
unsafe extern "C" fn release(_data:*const c_void){}
/// Same original Boolean.TRUE/FALSE allocation for in-product Core consumers.
/// This does not create another box or duplicate the two class constants.
pub fn value_of(value:bool)->Reference{
    let object=if value{&TRUE}else{&FALSE};
    unsafe { Reference::from_class_parts((object as *const Boolean).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
/// # Safety
/// Writable uninitialized original Object capability output.
// API: M:java.lang.Boolean#valueOf(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_boolean_sdk_value_of(value:bool,output:*mut Reference){
    output.write(value_of(value));
}
/// # Safety
/// Actual receiver from this same original class, retained through RETURN.
// API: M:java.lang.Boolean#booleanValue()
#[no_mangle]
pub unsafe extern "C" fn native_boolean_sdk_boolean_value(value:*const Reference,output:*mut bool)->*mut c_void{
    let result=(||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(REFERENCE_CLASS.identity())
            || !(value.as_ptr()==(&TRUE as *const Boolean).cast()||value.as_ptr()==(&FALSE as *const Boolean).cast()){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Boolean receiver has another original issuer")));}
        output.write((*value.as_ptr().cast::<Boolean>()).value);Ok(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
