// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ArrayList API projection. These limited actual RecyclerView
//! list/results remain on the original MAIN owner. This actual list family is
//! !Send/!Sync; unlike Frame's resident capability list, it cannot retire APP
//! payloads on a foreign thread. Both use the same Core-only List algorithm.
use super::*;
use std::{ffi::c_void, marker::PhantomData, rc::Rc};
type Receive = unsafe extern "C" fn(*mut c_void, *const Reference);
struct MainElement { object: Reference,  _main: PhantomData<Rc<()>> }
impl MainElement {
    fn as_reference(&self) -> &Reference { &self.object }
    
}
type MainList = List<MainElement>;
/// Actual resident elements of the original Collection.toArray result.
#[repr(C)]
pub struct CollectionElement{pub object:*const Reference,pub identity:u64}
/// # Safety
/// This array is the selected source Collection's fresh toArray result. Every
/// nonnull entry is its original resident producer/identity. Code may be absent
/// only for actual process-resident Framework values, never APP values.
// API: C:java.util.ArrayList#<init>(java.util.Collection<?extendsE>)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_collection_array(values:*const CollectionElement,count:usize,
    output:*mut Reference)->*mut c_void{
    finish((||{let input=if count==0{&[]}else{std::slice::from_raw_parts(values,count)};
        let mut elements=Vec::new();elements.try_reserve_exact(count).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for value in input{elements.push(value.object.as_ref().map(|object|Element::new_with_original_identity(
            object.clone(),value.identity)));}
        let value=ArrayList::from_collection_array(elements);
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),retain_resident,release_resident, RESIDENT_REFERENCE_CLASS.identity()) });Ok(())})())
}
// API: C:java.util.ArrayList#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Rc::increment_strong_count(data.cast::<MainList>()); }
// API: C:java.util.ArrayList#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Rc::from_raw(data.cast::<MainList>())); }
// API: C:java.util.ArrayList#<init>()
unsafe extern "C" fn retain_resident(data:*const c_void){Arc::<ArrayList>::increment_strong_count(data.cast());}
// API: C:java.util.ArrayList#<init>()
unsafe extern "C" fn release_resident(data:*const c_void){drop(Arc::<ArrayList>::from_raw(data.cast()));}
unsafe fn receiver(value: *const Reference) -> Result<Rc<MainList>, CallbackFailure> {
    let value = value.as_ref().filter(|value| value.has_class(REFERENCE_CLASS.identity()))
        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "same Core ArrayList constructor object required")))?;
    Rc::increment_strong_count(value.as_ptr().cast::<MainList>());
    Ok(Rc::from_raw(value.as_ptr().cast::<MainList>()))
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn give(value: Option<Arc<MainElement>>, output: *mut c_void, receive: Receive) {
    receive(output, value.as_ref().map_or(std::ptr::null(), |value| value.as_reference()));
}
/// # Safety
/// Writable output for an original Core object. The SDK uses no owner layout.
// API: C:java.util.ArrayList#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_new(output: *mut Reference, resident:bool) -> *mut c_void {
    if resident{
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(ArrayList::new()).cast(),retain_resident,release_resident, RESIDENT_REFERENCE_CLASS.identity()) });
        return std::ptr::null_mut();
    }
    output.write(unsafe { Reference::from_class_parts(Rc::into_raw(Rc::new(MainList::new())).cast(), retain, release, REFERENCE_CLASS.identity()) }); std::ptr::null_mut()
}
/// # Safety
/// Same live receiver and primitive output, no size cache in the caller.
// API: M:java.util.ArrayList#size()
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_size(value: *const Reference, output: *mut i32,
    monitor:*mut *mut c_void) -> *mut c_void {
    finish((|| {if is_resident(value){let same=resident(value)?;output.write(same.size());
        if !monitor.is_null(){monitor.write(same.monitor().borrowed_native_handle());}}
        else{let same=receiver(value)?;output.write(same.size());
            if !monitor.is_null(){monitor.write(same.monitor().borrowed_native_handle());}}Ok(())})())
}
/// # Safety
/// This selected original class inherits Object.equals unchanged. The caller
/// provides the retained whole original allocation, not an API wrapper's data.
// API: M:java.util.List#indexOf(Object)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_index_of_default_object(value: *const Reference, object: *const Reference,
    output: *mut i32) -> *mut c_void {
    finish((|| { let expected = object.as_ref();
        let index = receiver(value)?.index_of(&mut |element| Ok(match (expected, element) {
            (None, None) => true, (Some(expected), Some(element)) => expected.as_ptr() == element.object.as_ptr(), _ => false,
        }))?;
        output.write(index); Ok(()) })())
}
/// # Safety
/// Actual field/outward root covers this same list and original elements;
/// receiver synchronously retains any escaping object AND its independent code.
// API: M:java.util.ArrayList#get(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_get(value: *const Reference, index: i32,
    output: *mut c_void, receive: Receive) -> *mut c_void {
    finish((|| { give(receiver(value)?.get(index)?, output, receive); Ok(()) })())
}
/// # Safety
/// Input is a real MAIN object, same code and owner for invocation and retirement.
/// Its actual declaring field source is prepared before this original list store.
// API: M:java.util.Collection#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_add(value: *const Reference, object: *const Reference,
     output: *mut bool) -> *mut c_void {
    finish((|| { let object = match object.as_ref() {
        None => None, Some(object) => Some(Arc::new(MainElement { object: object.clone(),
             _main: PhantomData })),
    }; output.write(receiver(value)?.add(object)?); Ok(()) })())
}
/// # Safety
/// Same original field and synchronous result collector, rooted until RETURN.
// API: M:java.util.List#remove(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_remove(value: *const Reference, index: i32,
    output: *mut c_void, receive: Receive) -> *mut c_void {
    finish((|| { give(receiver(value)?.remove(index)?, output, receive); Ok(()) })())
}
/// # Safety
/// Same list field source remains live through all original element releases.
// API: M:java.util.Collection#clear()
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_clear(value: *const Reference) -> *mut c_void {
    finish(if is_resident(value){resident(value).and_then(|value|value.clear())}else{receiver(value).and_then(|value|value.clear())})
}

unsafe fn is_resident(value:*const Reference)->bool{value.as_ref().map_or(false,|value|
    value.has_class(RESIDENT_REFERENCE_CLASS.identity()))}
pub(super) unsafe fn resident(value:*const Reference)->Result<Arc<ArrayList>,CallbackFailure>{
    if !is_resident(value){return Err(element_family());}
    let value=&*value;Arc::increment_strong_count(value.as_ptr().cast::<ArrayList>());Ok(Arc::from_raw(value.as_ptr().cast::<ArrayList>()))
}
fn element_family()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
    "Core ArrayList element/receiver has a different actual constructor family"))}
struct ResidentIterator{list:Arc<ArrayList>,limit:i32,cursor:std::sync::atomic::AtomicI32,expected_mod_count:i32}
// API: M:java.lang.Iterable#iterator()
unsafe extern "C" fn retain_iterator(data:*const c_void){Arc::increment_strong_count(data.cast::<ResidentIterator>());}
// API: M:java.lang.Iterable#iterator()
unsafe extern "C" fn release_iterator(data:*const c_void){drop(Arc::from_raw(data.cast::<ResidentIterator>()));}
unsafe fn iterator(value:*const Reference)->Result<Arc<ResidentIterator>,CallbackFailure>{
    let value=value.as_ref().filter(|v|v.has_class(ITERATOR_REFERENCE_CLASS.identity())).ok_or_else(element_family)?;
    Arc::increment_strong_count(value.as_ptr().cast::<ResidentIterator>());Ok(Arc::from_raw(value.as_ptr().cast()))
}
/// # Safety
/// Original resident list reference and writable result, same Core issuer.
// API: M:java.lang.Iterable#iterator()
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_iterator(value:*const Reference,out:*mut Reference)->*mut c_void{
    finish((||{let list=resident(value)?;let limit=list.size();let expected_mod_count=list.mod_count();
        out.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(ResidentIterator{list,limit,cursor:std::sync::atomic::AtomicI32::new(0),expected_mod_count})).cast(),retain_iterator,release_iterator, ITERATOR_REFERENCE_CLASS.identity()) });Ok(())})())
}
/// # Safety
/// Same actual Android Itr: hasNext uses its captured limit, not live list size.
// API: M:java.util.Iterator#hasNext()
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_iterator_has_next(value:*const Reference,out:*mut bool)->*mut c_void{
    finish((||{let value=iterator(value)?;out.write(value.cursor.load(std::sync::atomic::Ordering::Relaxed)<value.limit);Ok(())})())
}
fn next_element(value:&ResidentIterator)->Result<Option<Arc<Element>>,CallbackFailure>{
    if value.list.mod_count()!=value.expected_mod_count{return Err(native_throwable_sdk::concurrent_modification_failure());}
    let index=value.cursor.load(std::sync::atomic::Ordering::Relaxed);
    if index>=value.limit{return Err(native_throwable_sdk::runtime_exception_declared_message("java.util.NoSuchElementException",None));}
    let element=value.list.get(index)?;value.cursor.store(index.wrapping_add(1),std::sync::atomic::Ordering::Relaxed);Ok(element)
}
/// # Safety
/// Actual resident values/code and enclosing LIVE field root span the whole
/// iterator operation/collector and final foreign release RETURN.
// API: M:java.util.Iterator#next()
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_iterator_next_resident(value:*const Reference,out:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const Reference,u64))->*mut c_void{
    finish((||{let value=iterator(value)?;let element=next_element(&value)?;
        match element.as_ref(){None=>receive(out,std::ptr::null(),0),
            Some(element)=>receive(out,element.as_reference(),element.identity)}
        Ok(())})())
}
/// # Safety
/// Both receivers are the actual resident lists, with their enclosing original
/// field sources retained through the toArray/growth/store and foreign RETURN.
// API: M:java.util.Collection#addAll(java.util.Collection<?extendsE>)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_add_all_resident(value:*const Reference,source:*const Reference,out:*mut bool)->*mut c_void{
    finish((||{let receiver=resident(value)?;let source=resident(source)?;out.write(receiver.add_all(&source)?);Ok(())})())
}
/// # Safety
/// Immutable actual resident producer is Send+Sync. A MAIN Rc/lease envelope
/// is not an original object/identity. Real captures stay in its declaring graph.
/// Null code is valid only for actual process-resident Framework values.
// API: M:java.util.Collection#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_add_resident(value:*const Reference,
    object:*const Reference,identity:u64,output:*mut bool)->*mut c_void{
    finish((||{let element=object.as_ref().map(|object|Element::resident(object.clone(),
        identity));
        output.write(resident(value)?.add(element)?);Ok(())})())
}
/// # Safety
/// Same resident producer-issued object/identity/code as add(E); the actual
/// declaring field root spans this single original store, failure and RETURN.
/// Null code is valid only for actual process-resident Framework values.
// API: M:java.util.List#add(int,E)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_add_resident_at(value:*const Reference,index:i32,
    object:*const Reference,identity:u64)->*mut c_void{
    finish((||{let element=object.as_ref().map(|object|Element::resident(object.clone(),
        identity));
        resident(value)?.add_at(index,element)})())
}
/// # Safety
/// Only actual resident values, not MAIN Rc/capabilities. The bounded collector
/// retains its same object AND independent code synchronously. Complete caller
/// field roots stay live through the original array, collector/CF/release RETURN.
// API: M:java.util.Collection#toArray()
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_to_array_resident(value:*const Reference,data:*mut c_void,
    reserve:unsafe extern "C" fn(*mut c_void,usize)->*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const Reference,u64)->*mut c_void)->*mut c_void{
    finish((||{
        let array=resident(value)?.to_array()?;
        let error=reserve(data,array.len());
        if !error.is_null(){return Err(CallbackFailure::from_owned_handle(error));}
        for element in &array{
            let error=match element.as_ref(){None=>receive(data,std::ptr::null(),0),
                Some(element)=>receive(data,element.as_reference(),element.identity)};
            if !error.is_null(){return Err(CallbackFailure::from_owned_handle(error));}
        }Ok(())
    })())
}
/// # Safety
/// Original classes inherit Object.equals; identity is owner-issued, not an
/// API lease/capability address. Null matches only null.
// API: M:java.util.List#indexOf(Object)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_index_of_identity(value:*const Reference,
    identity:u64,present:bool,output:*mut i32)->*mut c_void{
    finish((||{output.write(resident(value)?.index_of(&mut |element|Ok(match element{
        None=>!present,Some(element)=>present&&element.identity==identity}))?);Ok(())})())
}
/// # Safety
/// Same resident original producer and independent code, retained by the
/// collector after the short array loan; no MAIN Rc is borrowed.
// API: M:java.util.ArrayList#get(int), M:java.util.List#remove(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_resident(value:*const Reference,index:i32,remove:bool,
    output:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const Reference,u64))->*mut c_void{
    finish((||{let list=resident(value)?;let selected=if remove{list.remove(index)?}else{list.get(index)?};
        match selected.as_ref(){None=>receive(output,std::ptr::null(),0),
            Some(element)=>receive(output,element.as_reference(),element.identity)}
        Ok(())})())
}

/// # Safety
/// Writable output and this original explicit initial-capacity constructor.
// API: C:java.util.ArrayList#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_new_capacity(capacity:i32,output:*mut Reference)->*mut c_void{
    finish((||{let value=ArrayList::with_capacity(capacity)?;output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),retain_resident,release_resident, RESIDENT_REFERENCE_CLASS.identity()) });Ok(())})())
}
/// # Safety
/// Same resident source list remains rooted throughout its original toArray
/// shallow reference copy. No payload or source class algorithm is duplicated.
// API: C:java.util.ArrayList#<init>(java.util.Collection<?extendsE>)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_copy_resident(value:*const Reference,output:*mut Reference)->*mut c_void{
    finish((||{let original=resident(value)?;let copy=ArrayList::copy_of(&original)?;
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(copy).cast(),retain_resident,release_resident, RESIDENT_REFERENCE_CLASS.identity()) });Ok(())})())
}

/// # Safety
/// The same resident list and declaring field root remain live through every
/// callback and release RETURN. Nullable element arguments are not filtered.
// API: M:java.util.ArrayList#forEach(java.util.function.Consumer<?superE>)
#[no_mangle]
pub unsafe extern "C" fn native_array_list_sdk_for_each_resident(value:*const Reference,data:*mut c_void,
    action:Option<unsafe extern "C" fn(*mut c_void,*const Reference,u64)->*mut c_void>)->*mut c_void{
    finish((||{
        let action=action.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        resident(value)?.0.for_each(&mut |element|{
            let failure=match element{
                None=>action(data,std::ptr::null(),0),
                Some(element)=>action(data,element.as_reference(),element.identity),
            };
            if failure.is_null(){Ok(())}else{
                Err(CallbackFailure::from_owned_handle(failure))
            }
        })
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static ITERATOR_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static RESIDENT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
