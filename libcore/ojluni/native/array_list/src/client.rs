// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for the same original Core ArrayList. It stores no elements
//! or list algorithm. Callers retain their actual enclosing field/source graph.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::{ManuallyDrop, MaybeUninit}, marker::PhantomData, rc::Rc};
extern "C" {
    fn native_array_list_sdk_new(output: *mut Reference,resident:bool) -> *mut c_void;
    fn native_array_list_sdk_size(value: *const Reference, output: *mut i32,monitor:*mut *mut c_void) -> *mut c_void;
    fn native_array_list_sdk_index_of_default_object(value: *const Reference, object: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_array_list_sdk_get(value: *const Reference, index: i32, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void;
    fn native_array_list_sdk_add(value: *const Reference, object: *const Reference,  output: *mut bool) -> *mut c_void;
    fn native_array_list_sdk_remove(value: *const Reference, index: i32, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void;
    fn native_array_list_sdk_clear(value: *const Reference) -> *mut c_void;
}
/// MAIN-only SDK reference to the original Core ArrayList allocation.
#[derive(Clone)]
pub struct ArrayList(Reference, PhantomData<Rc<()>>);
/// Original actually resident empty ArrayList, using the existing Core Arc
/// allocation. No MAIN payload/capability is converted or marked Send.
/// Desktop's cold field only constructs/holds/releases it; unused value APIs
/// are deliberately not exposed by this limited resident SDK wrapper.
#[derive(Clone)]
pub struct ResidentArrayList(SharedReference);
/// Reference-only result of the actual selected Collection.toArray operation.
#[repr(C)]
pub struct CollectionElement{
    /// Nullable borrowed reference to the original resident element.
    pub object:*const Reference,
    /// Producer-issued identity of the original object, not this descriptor.
    pub identity:u64}
/// Original Core ArrayList.Itr, retaining the SAME list and expected modCount.
pub struct ResidentIterator(Reference);
impl ResidentIterator{
    /// # Safety
    /// Actual resident list values; caller retains its original enclosing
    /// fields root across this loan/callback/error/final foreign RETURN.
    pub unsafe fn next_resident(&self)->Result<Option<ResidentObjectValue>,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_iterator_next_resident(value:*const Reference,out:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const Reference,u64))->*mut c_void;}
        let mut captured=None;check(native_array_list_sdk_iterator_next_resident(&self.0,
            (&mut captured as *mut Option<ResidentObjectValue>).cast(),receive_resident))?;Ok(captured)
    }
    /// Tests the original iterator cursor against the same list's live size.
    pub fn has_next(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_iterator_has_next(value:*const Reference,out:*mut bool)->*mut c_void;}
        let mut out=false;unsafe{check(native_array_list_sdk_iterator_has_next(&self.0,&mut out))?;}Ok(out)
    }
}
/// Original synchronized(list) acquisition; the real list remains retained.
pub struct ListMonitorGuard{monitor:*mut c_void,_object:Reference,_thread:PhantomData<Rc<()>>}
impl Drop for ListMonitorGuard{fn drop(&mut self){unsafe{
    extern "C"{fn native_monitor_exit(value:*mut c_void)->i32;}
    assert_eq!(native_monitor_exit(self.monitor),0);
}}}
impl ResidentArrayList{
    // These constructors produce the Arc-backed list of resident objects.
    unsafe fn from_resident_reference(value: Reference) -> Self {
        Self(SharedReference::from_owned(value))
    }

    /// Original indexed add.
    /// # Safety
    /// Only resident original values, with the caller's
    /// actual field root retained across growth/store/CF and final release RETURN.
    /// None code is allowed only for actual process-resident Framework values;
    /// APP producers must supply their independent image code.
    pub unsafe fn add_resident_at(&self,index:i32,value:Option<&Reference>,identity:u64)->Result<(),CallbackFailure>{
        extern "C"{fn native_array_list_sdk_add_resident_at(value:*const Reference,index:i32,
            object:*const Reference,identity:u64)->*mut c_void;}
        check(native_array_list_sdk_add_resident_at(self.as_reference(),index,value.map_or(std::ptr::null(),|value|value),identity))
    }
    /// Original fresh toArray of nullable resident object/code loans. This
    /// materializes no second persistent collection or reinterpreted MAIN value.
    /// # Safety
    /// The caller's original field graph covers all captures through RETURN.
    pub unsafe fn to_array_resident(&self)->Result<Vec<Option<ResidentObjectValue>>,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_to_array_resident(value:*const Reference,data:*mut c_void,
            reserve:unsafe extern "C" fn(*mut c_void,usize)->*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const Reference,u64)->*mut c_void)->*mut c_void;}
        let mut values=Vec::new();
        check(native_array_list_sdk_to_array_resident(self.as_reference(),(&mut values as *mut Vec<Option<ResidentObjectValue>>).cast(),
            reserve_resident_array,receive_resident_array))?;
        Ok(values)
    }
    /// # Safety
    /// The source's real toArray result contains only resident original objects
    /// and code; no MAIN Rc or second APP list is converted or stored here.
    pub unsafe fn from_collection_array(values:&[CollectionElement])->Result<Self,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_collection_array(values:*const CollectionElement,count:usize,
            output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();check(native_array_list_sdk_collection_array(values.as_ptr(),values.len(),output.as_mut_ptr()))?;
        Ok(Self::from_resident_reference(output.assume_init()))
    }
    /// Borrow the actual Core object; never interpret its data as an APP value.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Creates the original Core iterator over this same list.
    pub fn iterator(&self)->Result<ResidentIterator,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_iterator(value:*const Reference,out:*mut Reference)->*mut c_void;}
        let mut out=MaybeUninit::uninit();unsafe{check(native_array_list_sdk_iterator(self.as_reference(),out.as_mut_ptr()))?;Ok(ResidentIterator(out.assume_init()))}
    }
    /// Same Core addAll, including its original toArray and single modCount
    /// increment. This is not an APP loop of add calls or another list copy.
    /// # Safety
    /// Both lists contain actual resident values. Retain their original field
    /// sources across copying, growth, errors and every final foreign return.
    pub unsafe fn add_all(&self,source:&Self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_add_all_resident(value:*const Reference,source:*const Reference,out:*mut bool)->*mut c_void;}
        let mut out=false;check(native_array_list_sdk_add_all_resident(self.as_reference(),source.as_reference(),&mut out))?;Ok(out)
    }
    /// Constructs the original list with its checked requested capacity.
    pub fn new_with_capacity(capacity:i32)->Result<Self,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_new_capacity(capacity:i32,out:*mut Reference)->*mut c_void;}
        let mut out=MaybeUninit::uninit();unsafe{check(native_array_list_sdk_new_capacity(capacity,out.as_mut_ptr()))?;Ok(Self::from_resident_reference(out.assume_init()))}
    }
    /// Constructs a new Core list from the source's original live reference array.
    pub fn copy_of(source:&Self)->Result<Self,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_copy_resident(value:*const Reference,out:*mut Reference)->*mut c_void;}
        let mut out=MaybeUninit::uninit();unsafe{check(native_array_list_sdk_copy_resident(source.as_reference(),out.as_mut_ptr()))?;Ok(Self::from_resident_reference(out.assume_init()))}
    }

    /// Constructs the original empty resident Core ArrayList.
    pub fn new()->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();unsafe{
            check(native_array_list_sdk_new(output.as_mut_ptr(),true))?;Ok(Self::from_resident_reference(output.assume_init()))
        }
    }
}
// API: M:java.util.Collection#toArray()
unsafe extern "C" fn reserve_resident_array(data:*mut c_void,count:usize)->*mut c_void{
    (*data.cast::<Vec<Option<ResidentObjectValue>>>()).try_reserve_exact(count)
        .map_err(|_|native_throwable_sdk::out_of_memory_failure()).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: M:java.util.Collection#toArray()
unsafe extern "C" fn receive_resident_array(data:*mut c_void,object:*const Reference,identity:u64)->*mut c_void{
    (*data.cast::<Vec<Option<ResidentObjectValue>>>()).push(unsafe {
        ResidentObjectValue::retain(object, identity)
    });
    std::ptr::null_mut()
}
/// MAIN-only original element loan, retiring the object before its code.
pub struct ObjectValue { object: ManuallyDrop<Reference>,  _main: PhantomData<Rc<()>> }
impl ObjectValue {
    /// Borrows the same original element reference.
    pub fn as_reference(&self) -> &Reference { &self.object } }
impl Drop for ObjectValue { fn drop(&mut self) { unsafe {
    ManuallyDrop::drop(&mut self.object); 
} } }
impl ArrayList {
    /// Constructs the original empty MAIN-only Core ArrayList.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit(); unsafe {
            check(native_array_list_sdk_new(output.as_mut_ptr(),false))?; Ok(Self(output.assume_init(), PhantomData))
        }
    }
    /// Returns the original list's live size.
    pub fn size(&self) -> Result<i32, CallbackFailure> { let mut output = 0;
        unsafe { check(native_array_list_sdk_size(&self.0, &mut output,std::ptr::null_mut()))?; } Ok(output)
    }
    /// # Safety
    /// Same retained whole original Object, with unoverridden Object.equals.
    pub unsafe fn index_of_default_object(&self, value: Option<&Reference>) -> Result<i32, CallbackFailure> {
        let mut output = 0; check(native_array_list_sdk_index_of_default_object(&self.0,
            value.map_or(std::ptr::null(), |value| value), &mut output))?; Ok(output)
    }
    /// # Safety
    /// Same enclosing outer source through the result's release RETURN.
    pub unsafe fn get(&self, index: i32) -> Result<Option<ObjectValue>, CallbackFailure> {
        let mut value = None; check(native_array_list_sdk_get(&self.0, index,
            (&mut value as *mut Option<ObjectValue>).cast(), receive))?; Ok(value)
    }
    /// # Safety
    /// Same original MAIN value and independent code through release RETURN.
    /// Publish its actual field capture in the enclosing graph with this store;
    /// no list, value or payload operation is transported to another thread.
    pub unsafe fn add(&self, value: Option<&Reference>) -> Result<bool, CallbackFailure> {
        let mut output = false; check(native_array_list_sdk_add(&self.0,
            value.map_or(std::ptr::null(), |value| value),  &mut output))?; Ok(output)
    }
    /// # Safety
    /// Same actual list source covers removed object and its final release.
    pub unsafe fn remove(&self, index: i32) -> Result<Option<ObjectValue>, CallbackFailure> {
        let mut value = None; check(native_array_list_sdk_remove(&self.0, index,
            (&mut value as *mut Option<ObjectValue>).cast(), receive))?; Ok(value)
    }
    /// Clears the original list while retaining its backing array.
    pub fn clear(&self) -> Result<(), CallbackFailure> { unsafe { check(native_array_list_sdk_clear(&self.0)) } }
}
// API: M:java.util.ArrayList#get(int), M:java.util.List#remove(int)
unsafe extern "C" fn receive(output: *mut c_void, object: *const Reference) {
    let value = object.as_ref().map(|object| ObjectValue { object: ManuallyDrop::new(object.clone()),
         _main: PhantomData });
    *output.cast::<Option<ObjectValue>>() = value;
}
unsafe fn check(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
}

/// Same resident object and optional supplying code. No MAIN payload is converted.
pub struct ResidentObjectValue{object:SharedReference,identity:u64}
impl ResidentObjectValue{
    // The resident-list owner returns only off-thread-retainable references
    // and keeps a borrowed result alive through the SDK receiver's return.
    unsafe fn retain(object: *const Reference, identity: u64) -> Option<Self> {
        unsafe { object.as_ref() }.map(|object| Self {
            object: unsafe { SharedReference::from_owned(object.clone()) },
            identity,
        })
    }

    /// Borrows the same original resident object reference.
    pub fn as_reference(&self)->&Reference{self.object.as_reference()}
    /// Returns the original object's producer-issued allocation identity.
    pub fn original_identity(&self)->u64{self.identity}}
impl ResidentArrayList{
    /// Returns the same original list's live size.
    pub fn size(&self)->Result<i32,CallbackFailure>{let mut out=0;unsafe{check(native_array_list_sdk_size(self.as_reference(),&mut out,std::ptr::null_mut()))?;}Ok(out)}
    /// Enter THIS list's original recursive Object monitor, not a second APP
    /// synchronization object. The constructor object protects the borrowed
    /// mature Native monitor through exit; this guard cannot leave the thread.
    pub fn monitor_enter(&self)->Result<ListMonitorGuard,CallbackFailure>{unsafe{
        extern "C"{fn native_monitor_enter(value:*mut c_void);}
        let mut count=0;let mut monitor=std::ptr::null_mut();
        check(native_array_list_sdk_size(self.as_reference(),&mut count,&mut monitor))?;
        native_monitor_enter(monitor);
        Ok(ListMonitorGuard{monitor,_object:self.0.clone().into_reference(),_thread:PhantomData})
    }}
    /// Clears the original list without replacing its backing allocation.
    pub fn clear(&self)->Result<(),CallbackFailure>{unsafe{check(native_array_list_sdk_clear(self.as_reference()))}}
    /// # Safety
    /// Actual immutable owner-issued listener identity, inherited Object.equals.
    pub unsafe fn index_of_identity(&self,identity:Option<u64>)->Result<i32,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_index_of_identity(value:*const Reference,identity:u64,present:bool,out:*mut i32)->*mut c_void;}
        let mut out=0;check(native_array_list_sdk_index_of_identity(self.as_reference(),identity.unwrap_or(0),identity.is_some(),&mut out))?;Ok(out)
    }
    /// # Safety
    /// Actual producer is resident Send+Sync; never pass an Rc/ViewLease or use
    /// a descriptor/cap address as its original Android identity.
    /// None code is valid only for actual process-resident Framework values;
    /// APP producers require independent image code through final release RETURN.
    pub unsafe fn add_resident(&self,object:Option<&Reference>,identity:u64)->Result<bool,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_add_resident(value:*const Reference,object:*const Reference,
            identity:u64,out:*mut bool)->*mut c_void;}
        let mut out=false;check(native_array_list_sdk_add_resident(self.as_reference(),object.map_or(std::ptr::null(),|o|o),identity,&mut out))?;Ok(out)
    }
    /// # Safety
    /// Original resident producer and list field source remain live to RETURN.
    pub unsafe fn get_resident(&self,index:i32)->Result<Option<ResidentObjectValue>,CallbackFailure>{self.resident(index,false)}
    /// # Safety
    /// Same original removed value/code/source stay live through release RETURN.
    pub unsafe fn remove_resident(&self,index:i32)->Result<Option<ResidentObjectValue>,CallbackFailure>{self.resident(index,true)}
    unsafe fn resident(&self,index:i32,remove:bool)->Result<Option<ResidentObjectValue>,CallbackFailure>{
        extern "C"{fn native_array_list_sdk_resident(value:*const Reference,index:i32,remove:bool,data:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const Reference,u64))->*mut c_void;}
        let mut out=None;check(native_array_list_sdk_resident(self.as_reference(),index,remove,
            (&mut out as *mut Option<ResidentObjectValue>).cast(),receive_resident))?;Ok(out)
    }
}
// API: M:java.util.ArrayList#get(int), M:java.util.List#remove(int)
unsafe extern "C" fn receive_resident(data:*mut c_void,object:*const Reference,identity:u64){
    unsafe { *data.cast::<Option<ResidentObjectValue>>() = ResidentObjectValue::retain(object, identity) };
}

impl ResidentArrayList{
    /// Original ArrayList.forEach, not Itr.forEachRemaining or an APP loop.
    /// # Safety
    /// Every element is a resident producer; the actual list field's outward
    /// root spans this whole operation, callback/CF and final release RETURN.
    pub unsafe fn for_each_resident(&self,
        callback:&mut dyn FnMut(Option<&ResidentObjectValue>)->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
        extern "C"{fn native_array_list_sdk_for_each_resident(value:*const Reference,data:*mut c_void,
            action:Option<unsafe extern "C" fn(*mut c_void,*const Reference,u64)->*mut c_void>)->*mut c_void;}
        let mut state=ResidentForEach{callback};
        check(native_array_list_sdk_for_each_resident(self.as_reference(),(&mut state as *mut ResidentForEach<'_>).cast(),
            Some(invoke_resident_for_each)))
    }
}
struct ResidentForEach<'a>{
    callback:&'a mut dyn FnMut(Option<&ResidentObjectValue>)->Result<(),CallbackFailure>,
}
// API: M:java.util.ArrayList#forEach(java.util.function.Consumer<?superE>)
unsafe extern "C" fn invoke_resident_for_each(data:*mut c_void,object:*const Reference,identity:u64)->*mut c_void{
    let state=&mut *data.cast::<ResidentForEach<'_>>();
    let value = unsafe { ResidentObjectValue::retain(object, identity) };
    match (state.callback)(value.as_ref()){
        Ok(())=>std::ptr::null_mut(),
        Err(cause)=>cause.into_owned_handle(),
    }
}
