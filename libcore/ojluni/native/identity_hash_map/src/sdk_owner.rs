// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::ffi::c_void;
/// Issues a reference to the same original MAIN allocation, not a copied map.
pub fn reference(value: Rc<IdentityHashMap>) -> Reference { unsafe { Reference::from_class_parts(Rc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) } }
/// # Safety
/// Same live Core-issued Map on its actual MAIN owner through RETURN.
pub unsafe fn acquire(value: &Reference) -> Result<Rc<IdentityHashMap>, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "same Core IdentityHashMap object required")));
    }
    Rc::increment_strong_count(value.as_ptr().cast::<IdentityHashMap>()); Ok(Rc::from_raw(value.as_ptr().cast::<IdentityHashMap>()))
}
// API: C:java.util.IdentityHashMap#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Rc::increment_strong_count(data.cast::<IdentityHashMap>()); }
// API: C:java.util.IdentityHashMap#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Rc::from_raw(data.cast::<IdentityHashMap>())); }
/// # Safety
/// Original MAIN constructor output.
// API: C:java.util.IdentityHashMap#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_identity_hash_map_sdk_new(output: *mut Reference) -> *mut c_void {
    match IdentityHashMap::new() { Ok(value) => { output.write(reference(value)); std::ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
