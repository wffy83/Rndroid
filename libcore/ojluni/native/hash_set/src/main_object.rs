// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HashSet MAIN family. Its backing Object map is the SAME Core
//! HashMap owner; no table/iterator algorithm or callback list is copied here.
use crate::native_integer_hash_map::sdk_owner::object_api::{OriginalMap, Key, KeyIterator};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::{ffi::c_void, rc::Rc, cell::RefCell, sync::Arc};
struct Present { _object: u8 }
static PRESENT: Lazy<Arc<Present>> = Lazy::new(|| Arc::new(Present { _object: 0 }));
pub(super) fn present_reference()->Reference{
    unsafe { Reference::from_raw_parts(Arc::into_raw(PRESENT.clone()).cast(),retain_present,release_present) }
}
struct Set { map: OriginalMap }
struct Iter { iterator: RefCell<KeyIterator>, _set: Rc<Set> }
// API: M:java.util.AbstractCollection#add(E)
unsafe extern "C" fn retain_present(data: *const c_void) { Arc::increment_strong_count(data.cast::<Present>()); }
// API: M:java.util.AbstractCollection#add(E)
unsafe extern "C" fn release_present(data: *const c_void) { drop(Arc::from_raw(data.cast::<Present>())); }
// API: C:java.util.HashSet#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Rc::increment_strong_count(data.cast::<Set>()); }
// API: C:java.util.HashSet#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Rc::from_raw(data.cast::<Set>())); }
// API: M:java.util.HashSet#iterator()
unsafe extern "C" fn retain_iterator(data: *const c_void) { Rc::increment_strong_count(data.cast::<Iter>()); }
// API: M:java.util.HashSet#iterator()
unsafe extern "C" fn release_iterator(data: *const c_void) { drop(Rc::from_raw(data.cast::<Iter>())); }
unsafe fn receiver(value: *const Reference) -> Result<Rc<Set>, CallbackFailure> {
    let value = value.as_ref().filter(|value| value.has_class(REFERENCE_CLASS.identity()))
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Rc::increment_strong_count(value.as_ptr().cast::<Set>()); Ok(Rc::from_raw(value.as_ptr().cast::<Set>()))
}
/// # Safety
/// This actual MAIN family is never transported as a Send object; its APP
/// fields/code and final raw-object releases stay on that original owner.
// API: C:java.util.HashSet#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_main_sdk_new(output: *mut Reference) -> *mut c_void {
    Lazy::force(&PRESENT);
    output.write(unsafe { Reference::from_class_parts(Rc::into_raw(Rc::new(Set { map: OriginalMap::new() })).cast(), retain, release, REFERENCE_CLASS.identity()) }); std::ptr::null_mut()
}
/// # Safety
/// Same original MAIN set, actual hash/equals and original input/code retained
/// externally until every removed/duplicate key's foreign release RETURN.
// API: M:java.util.AbstractCollection#add(E), M:java.util.AbstractCollection#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_main_sdk_update(value: *const Reference, key: *const Key, add: bool, output: *mut bool) -> *mut c_void {
    finish((|| { let set = receiver(value)?;
        let present = unsafe { Reference::from_raw_parts(Arc::into_raw(PRESENT.clone()).cast(), retain_present, release_present) };
        output.write(if add { set.map.put_original(key.as_ref(), &present)? } else { set.map.remove_original(key.as_ref())? }); Ok(()) })())
}
/// # Safety
/// Same original MAIN set; iterator remains on this original serialized owner.
// API: M:java.util.HashSet#iterator()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_main_sdk_iterator(value: *const Reference, output: *mut Reference) -> *mut c_void {
    finish((|| { let set = receiver(value)?; let iterator = set.map.key_iterator();
        output.write(unsafe { Reference::from_class_parts(Rc::into_raw(Rc::new(Iter { iterator: RefCell::new(iterator), _set: set })).cast(), retain_iterator, release_iterator, ITERATOR_REFERENCE_CLASS.identity()) }); Ok(()) })())
}
/// # Safety
/// Same live MAIN iterator and non-unwinding synchronous result collector.
// API: M:java.util.Iterator#hasNext(), M:java.util.Iterator#next()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_main_sdk_next(value: *const Reference, advance: bool, has: *mut bool,
    data: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void {
    finish((|| { let value = value.as_ref().filter(|value| value.has_class(ITERATOR_REFERENCE_CLASS.identity()))
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let iterator = &*value.as_ptr().cast::<Iter>();
        if !advance { has.write(iterator.iterator.borrow().has_next()); return Ok(()); }
        let next = iterator.iterator.borrow_mut().next_key()?;
        receive(data, next.object.as_ref().map_or(std::ptr::null(), |value| value)); Ok(()) })())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void { result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static ITERATOR_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
