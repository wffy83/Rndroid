// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original final Long's unique resident operations, paired at its constructor.
use super::Long;
use native_object_sdk::{BorrowedObject, ComparableOperand, ObjectMethods, TextReceive};
use std::ffi::c_void;

pub(super) static METHODS: ObjectMethods = ObjectMethods {
    class_name:native_object_sdk::ClassName::new("java.lang.Long"),
    map:native_object_sdk::MapMembership::NonMap,
    hash_code, identity_hash_code, identity, equals, to_string,
    compare_to: Some(compare_to),
};
unsafe fn original<'a>(view: *const BorrowedObject<'_>) -> &'a Long {
    &*(*view).reference().as_ptr().cast::<Long>()
}
// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn hash_code(view: *const BorrowedObject<'_>, output: *mut i32) -> *mut c_void {
    output.write(original(view).hash_code()); std::ptr::null_mut()
}
// API: M:java.lang.System#identityHashCode(Object)
unsafe extern "C" fn identity_hash_code(view: *const BorrowedObject<'_>, output: *mut i32) -> *mut c_void {
    output.write(original(view).identity_hash_code()); std::ptr::null_mut()
}
// Same original allocation while its complete receiver remains held.
// API: M:java.lang.Long#valueOf(long)
unsafe extern "C" fn identity(view: *const BorrowedObject<'_>) -> usize { original(view).identity() }
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equals(left: *const BorrowedObject<'_>, right: *const BorrowedObject<'_>,
    output: *mut bool) -> *mut c_void {
    let right = right.as_ref().filter(|right| right.is_class(&METHODS));
    output.write(original(left).equals(right.map(|right| original(right))));
    std::ptr::null_mut()
}
// API: M:java.lang.Long#compareTo(Long)
unsafe extern "C" fn compare_to(left: *const BorrowedObject<'_>, right: &ComparableOperand<'_>,
    output: *mut i32) -> *mut c_void {
    let result = right.nullable_class(&METHODS)
        .and_then(|right| original(left).compare_to(right.map(|right| original(right))));
    match result {
        Ok(order) => { output.write(order); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn to_string(view: *const BorrowedObject<'_>, context: *mut c_void,
    receive: TextReceive) -> *mut c_void {
    match original(view).to_string_units() {
        Ok(text) => receive(context, text.as_ptr(), text.len(), true),
        Err(original) => original.into_owned_handle(),
    }
}
