// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HashSet constructor API; no APP backing map or algorithm copy.
#[cfg(native_framework_libcore)]
use crate::native_integer_hash_map;
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};
// API: C:java.util.HashSet#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<super::HashSet>());
}
// API: C:java.util.HashSet#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<super::HashSet>()));
}
/// Same Core-owned HashSet and its own actual HashMap header.
/// # Safety
/// output is exclusively writable aligned storage for one owned API reference.
// API: C:java.util.HashSet#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_sdk_new(output: *mut Reference) -> *mut c_void {
    let set = Arc::new(super::HashSet::new());
    output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(set).cast(), retain, release) });
    std::ptr::null_mut()
}

// API: M:android.content.SharedPreferences#getStringSet(String,java.util.Set<java.lang.String>)
unsafe extern "C" fn retain_strings(data:*const c_void){Arc::increment_strong_count(data.cast::<super::string_set::StringSet>());}
// API: M:android.content.SharedPreferences#getStringSet(String,java.util.Set<java.lang.String>)
unsafe extern "C" fn release_strings(data:*const c_void){drop(Arc::from_raw(data.cast::<super::string_set::StringSet>()));}
/// Original same HashSet API object; Frame does not mint a wrapper identity.
pub fn string_reference(value:&Arc<super::string_set::StringSet>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(),retain_strings,release_strings, STRINGS_REFERENCE_CLASS.identity()) }
}
/// Same Core HashSet collection read at its original SharedPreferences API
/// projection. This ordinary same-platform Rust call creates no C bridge.
/// # Safety
/// data is the retained canonical string_reference object's actual data;
/// its CoreOj lease remains live through this synchronous read.
pub unsafe fn copied_string_values(data:*const c_void)->Vec<Option<Vec<u16>>>{
    (*data.cast::<super::string_set::StringSet>()).copied_values()
}
/// Same Core collection size for the original public collection descriptor.
/// # Safety
/// data is the live canonical string_reference object's data for this call.
pub unsafe fn string_collection_size(data:*const c_void)->i32{
    (*data.cast::<super::string_set::StringSet>()).len()as i32
}
// API: M:java.util.Collection#iterator()
unsafe extern "C" fn retain_string_iterator(data:*const c_void){
    Arc::increment_strong_count(data.cast::<super::string_set::StringIterator>());
}
// API: M:java.util.Collection#iterator()
unsafe extern "C" fn release_string_iterator(data:*const c_void){
    drop(Arc::from_raw(data.cast::<super::string_set::StringIterator>()));
}
/// Opens the same Core HashMap's live read cursor, not an element-array iterator.
/// # Safety
/// data is a live canonical string_reference loan through this call.
pub unsafe fn string_collection_iterator(data:*const c_void)->Reference{
    unsafe { Reference::from_raw_parts(Arc::into_raw((*data.cast::<super::string_set::StringSet>()).iterator()).cast(),
        retain_string_iterator,release_string_iterator) }
}
/// Original hasNext on the same retained Core read cursor.
/// # Safety
/// data is live string_collection_iterator reference data for this call.
pub unsafe fn string_iterator_has_next(data:*const c_void)->bool{
    (*data.cast::<super::string_set::StringIterator>()).has_next()
}
/// Original next/fail-fast, returning only this call's immutable String value.
/// # Safety
/// data is live string_collection_iterator reference data for this call.
pub unsafe fn string_iterator_next(data:*const c_void)->Result<Option<Vec<u16>>,native_handler_runtime::CallbackFailure>{
    (*data.cast::<super::string_set::StringIterator>()).next()
}

unsafe fn strings<'a>(reference:*const Reference)->Result<&'a super::string_set::StringSet,native_handler_runtime::CallbackFailure>{
    let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(STRINGS_REFERENCE_CLASS.identity()){
        return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "NativeBoundary: original String HashSet issuer mismatch")));}
    Ok(&*reference.as_ptr().cast::<super::string_set::StringSet>())
}
fn result(value:Result<(),native_handler_runtime::CallbackFailure>)->*mut c_void{
    value.err().map_or(std::ptr::null_mut(),native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Same default HashSet constructor, specialized to the actual String elements.
/// # Safety
/// Output is exclusively writable storage for one owned canonical reference.
// API: C:java.util.HashSet#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_sdk_new_strings(output:*mut Reference)->*mut c_void{
    output.write(string_reference(&super::string_set::StringSet::new()));std::ptr::null_mut()
}
/// Original add on the same HashSet used by the grouping collector.
/// # Safety
/// The live receiver and present borrowed String span this synchronous call.
// API: M:java.util.Collection#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_sdk_add_string(reference:*const Reference,present:bool,
    units:*const u16,length:usize,output:*mut bool)->*mut c_void{
    result((||{let set=strings(reference)?;
        let value=if present{let mut value=Vec::new();value.try_reserve_exact(length)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            if length!=0{value.extend_from_slice(std::slice::from_raw_parts(units,length));}Some(value)}else{None};
        output.write(set.add(value)?);Ok(())})())
}
/// Original size of this same HashSet.
/// # Safety
/// Receiver is live; output is exclusively writable.
// API: M:java.util.Collection#size()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_sdk_string_size(reference:*const Reference,output:*mut i32)->*mut c_void{
    result((||{output.write(strings(reference)?.len()as i32);Ok(())})())
}
/// Original HashSet.contains on the same nullable String backing map.
/// # Safety
/// Receiver/String projection and writable result span this synchronous call.
// API: M:java.util.Collection#contains(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_sdk_contains_string(reference:*const Reference,present:bool,
    units:*const u16,length:usize,output:*mut bool)->*mut c_void{
    result((||{let set=strings(reference)?;
        let value=if present{let mut value=Vec::new();value.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            if length!=0{value.extend_from_slice(std::slice::from_raw_parts(units,length));}Some(value)}else{None};
        output.write(set.contains(value));Ok(())})())
}
/// Same AbstractCollection.containsAll membership over the original two sets.
/// # Safety
/// Both canonical receivers remain live for the synchronous read.
// API: M:java.util.Collection#containsAll(java.util.Collection<?>)
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_sdk_strings_contains_all(reference:*const Reference,
    other:*const Reference,output:*mut bool)->*mut c_void{
    result((||{output.write(strings(reference)?.contains_all(strings(other)?).map_err(string_iteration_failure)?);Ok(())})())
}
/// Original Set iterator values for ArrayList(Collection)'s toArray projection.
/// # Safety
/// Same serialized set; collector copies the String loan and does not unwind.
// API: M:java.util.Collection#toArray()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_sdk_string_array(reference:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,bool,*const u16,usize)->bool)->*mut c_void{
    result((||{for value in strings(reference)?.copied_values(){let present=value.is_some();
        let units=value.as_deref().unwrap_or(&[]);if !receive(context,present,units.as_ptr(),units.len()){
            return Err(native_throwable_sdk::out_of_memory_failure());}}
        Ok(())})())
}

/// Maps a primitive original read-cursor error only after the caller's data loan ends.
pub fn string_iteration_failure(error:native_integer_hash_map::cursor::CursorError<std::convert::Infallible>)->native_handler_runtime::CallbackFailure{
    use crate::native_integer_hash_map::cursor::CursorError;
    match error{
        CursorError::ConcurrentModification=>native_throwable_sdk::concurrent_modification_failure(),
        CursorError::NoSuchElement=>native_throwable_sdk::runtime_exception_declared_message("java.util.NoSuchElementException",None),
        CursorError::Copy(never)=>match never{},
    }
}

static STRINGS_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
