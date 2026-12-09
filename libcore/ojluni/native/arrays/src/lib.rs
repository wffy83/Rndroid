// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Arrays.ArrayList backed by the SAME varargs Object array. This
//! finite MAIN object family implements only asList/get/set/size; no APP owns
//! a copied list algorithm, and replacement does not resize or change modCount.

#[cfg(not(native_framework_libcore))]
extern crate self as native_arrays;
#[cfg(not(native_framework_libcore))]
extern crate native_floating_decimal;
#[cfg(not(native_framework_libcore))]
extern crate native_string_builder;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod stream_sort;
mod nullable_string_sort;
pub use nullable_string_sort::sort_nullable_strings;
pub mod byte_array_text;
#[cfg(native_framework_libcore)]
pub(crate) use stream_sort::{sort_indices, sort_locked, sort_snapshot};

/// Stably orders an existing index list using its caller's borrowed values.
#[inline(never)]
pub fn sort_indices_by(
    indices: &mut [usize],
    compare: &mut dyn FnMut(usize, usize) -> std::cmp::Ordering,
) {
    indices.sort_by(|&left, &right| compare(left, right));
}

/// Stably sort large values through a shared index sorter and a linear number
/// of swaps. Lists with up to 16 entries need no index allocation.
pub fn stable_sort_by<T>(results: &mut [T], mut compare: impl FnMut(&T, &T) -> std::cmp::Ordering) {
    if results.len() < 2 {
        return;
    }
    let mut local = [0; 16];
    let mut heap = Vec::new();
    let order = if let Some(order) = local.get_mut(..results.len()) {
        for (index, slot) in order.iter_mut().enumerate() {
            *slot = index;
        }
        order
    } else {
        heap.extend(0..results.len());
        &mut heap
    };
    sort_indices_by(order, &mut |left, right| {
        compare(&results[left], &results[right])
    });

    // order[destination] is the original source index. Once a destination
    // has been visited, reset its index so the outer loop skips that cycle.
    for first in 0..order.len() {
        let mut destination = first;
        loop {
            let source = std::mem::replace(&mut order[destination], destination);
            if source == first {
                break;
            }
            results.swap(destination, source);
            destination = source;
        }
    }
}

mod long_sort;
pub use long_sort::sort_longs;
mod string_format;
pub use string_format::string_array_to_string;
mod array_format;
mod deep_format;
pub use deep_format::{object_array_deep_to_string, DeepElement};
pub use array_format::{boolean_array_to_string, byte_array_to_string, char_array_to_string,
    short_array_to_string, int_array_to_string, int_array_to_string_live, long_array_to_string, float_array_to_string,
    double_array_to_string, object_array_to_string};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{cell::RefCell, ffi::c_void, mem::ManuallyDrop, rc::Rc, sync::Arc};
struct Element { object: ManuallyDrop<Reference> }
impl Drop for Element { fn drop(&mut self) { unsafe { ManuallyDrop::drop(&mut self.object);  } } }
struct ObjectArray(RefCell<Vec<Option<Arc<Element>>>>);
struct ArrayList { array: Rc<ObjectArray> }
fn error(index: i32, length: usize) -> CallbackFailure { native_throwable_sdk::array_index_out_of_bounds_message(Some(
    &format!("length={length}; index={index}").to_utf16_vec())) }
unsafe fn list<'a>(value: *const Reference) -> Result<&'a ArrayList, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "same original Arrays.ArrayList issuer required")));
    }
    Ok(&*value.as_ptr().cast::<ArrayList>())
}
// API: M:java.util.Arrays#asList(T...)
unsafe extern "C" fn retain(data: *const c_void) { Rc::increment_strong_count(data.cast::<ArrayList>()); }
// API: M:java.util.Arrays#asList(T...)
unsafe extern "C" fn release(data: *const c_void) { drop(Rc::from_raw(data.cast::<ArrayList>())); }
/// Original compiler-created nonnull null-filled varargs array, followed by
/// Arrays.asList. The list and its original array are separate original objects.
/// # Safety
/// MAIN owner and writable same-image result slot.
// API: M:java.util.Arrays#asList(T...)
#[no_mangle]
pub unsafe extern "C" fn native_arrays_main_as_list_nulls(length: usize, output: *mut Reference) -> *mut c_void {
    finish((|| { let mut array = Vec::new(); array.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        array.resize_with(length, || None); let array = Rc::new(ObjectArray(RefCell::new(array)));
        output.write(unsafe { Reference::from_class_parts(Rc::into_raw(Rc::new(ArrayList { array })).cast(), retain, release, REFERENCE_CLASS.identity()) }); Ok(()) })())
}
/// # Safety
/// Same MAIN ArrayList/array and writable result, held to callback RETURN.
// API: M:java.util.Collection#size()
#[no_mangle]
pub unsafe extern "C" fn native_arrays_main_list_size(value: *const Reference, output: *mut i32) -> *mut c_void {
    finish((|| { output.write(list(value)?.array.0.borrow().len() as i32); Ok(()) })())
}
type Receive = unsafe extern "C" fn(*mut c_void, *const Reference);
/// # Safety
/// Same actual MAIN array/index/value/code and synchronous original result.
// API: M:java.util.List#get(int), M:java.util.List#set(int,E)
#[no_mangle]
pub unsafe extern "C" fn native_arrays_main_list_element(value: *const Reference, index: i32, store: bool,
    incoming: *const Reference,  data: *mut c_void, receive: Receive) -> *mut c_void {
    finish((|| { let list = list(value)?;
        let length = list.array.0.borrow().len(); if index < 0 || index as usize >= length { return Err(error(index, length)); }
        let incoming = if store { incoming.as_ref().map(|value| Arc::new(Element {
            object: ManuallyDrop::new(value.clone()) })) } else { None };
        let previous = { let mut array = list.array.0.borrow_mut();
            if store { std::mem::replace(&mut array[index as usize], incoming) } else { array[index as usize].clone() } };
        match previous { None => receive(data, std::ptr::null()),
            Some(value) => receive(data, &*value.object) };
        Ok(()) })())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void { result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
