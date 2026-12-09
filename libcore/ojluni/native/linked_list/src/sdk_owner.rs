// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same original Core object; the APP never interprets LinkedList or its nodes.
use native_application_abi::Reference;
use std::{ffi::c_void, rc::Rc};

// API: C:java.util.LinkedList#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Rc::increment_strong_count(data.cast::<crate::native_linked_list::LinkedList>());
}
// API: C:java.util.LinkedList#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Rc::from_raw(data.cast::<crate::native_linked_list::LinkedList>()));
}
/// Original empty constructor, without a backing array, element or new queue.
/// # Safety
/// Original constructing thread; output is a writable owned-reference slot.
// API: C:java.util.LinkedList#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_linked_list_sdk_new(output: *mut Reference) {
    output.write(unsafe { Reference::from_raw_parts( Rc::into_raw(Rc::new(crate::native_linked_list::LinkedList::new())).cast(),
        retain, release ) });
}
