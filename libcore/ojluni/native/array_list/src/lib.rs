// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Core ArrayList's selected live-array operations.
//! Platform owners use this one CoreOj allocation; APPs never link this Rust
//! owner. Opaque elements retain their original producer and independent code.

#[cfg(not(native_framework_libcore))]
extern crate self as native_array_list;
#[cfg(not(native_framework_libcore))]
extern crate native_arrays_support;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};
mod sdk_owner;

/// A same original Object reference. `object` retires before independent code.
pub struct Element { storage:ElementStorage, identity:u64 }
enum ElementStorage {
    Resident(SharedReference),
    TypedObject(native_object_sdk::Object),
}
impl Element {
    /// Retains the SAME resident object plus its constructor-issued static
    /// class declaration. No wrapper object/identity is allocated here beyond
    /// this existing Element slot carrier. The original List/Slots are unchanged.
    pub fn from_object(object:native_object_sdk::Object)->Arc<Self>{
        let identity=object.identity() as u64;
        Arc::new(Self{storage:ElementStorage::TypedObject(object),identity})
    }
    /// Preserves positive class admission for this actual typed object family.
    /// An erased resident reference carries no declared Object methods.
    pub fn borrowed_object(&self)->Option<native_object_sdk::BorrowedObject<'_>>{
        match &self.storage{ElementStorage::TypedObject(object)=>Some(object.borrow()),_=>None}
    }
    /// # Safety
    /// This is a resident Send+Sync producer-issued capability, not raw APP Rc.
    /// Its counter callbacks do not invoke an APP operation while storage moves.
    pub unsafe fn new(object:Reference)->Arc<Self>{
        let identity=object.as_ptr() as usize as u64;
        Self::resident(object,identity)
    }
    /// # Safety
    /// The resident value is a transport facet of THIS original allocation.
    /// Its producer-issued identity is not its envelope/capability address.
    /// None is valid only for an actual process-resident Framework producer;
    /// APP payloads require their independent supplying image code.
    pub unsafe fn new_with_original_identity(object:Reference,identity:u64)->Arc<Self>{
        Self::resident(object,identity)
    }
    unsafe fn resident(object:Reference,identity:u64)->Arc<Self>{
        Arc::new(Self{storage:ElementStorage::Resident(unsafe { SharedReference::from_owned(object) }),identity})
    }
    /// Same original object token for reference comparison while both handles
    /// remain retained. This compares the constructor's original identity,
    /// including two distinct Element transport envelopes of the same object.
    pub fn same_object(&self,other:&Self)->bool{self.identity==other.identity}
    /// Borrows the original resident object.
    pub fn as_reference(&self)->&Reference{match &self.storage{
        ElementStorage::Resident(object)=>object.as_reference(),
        ElementStorage::TypedObject(object)=>object.reference(),
    }}
}

struct Slots<E> { values: Mutex<Vec<Option<Arc<E>>>> }
struct Fields<E> { data: Arc<Slots<E>>, size: i32, mod_count: i32, default_empty: bool }
// Shared ArrayList storage in the CoreOj owner. Resident objects, MAIN-only
// SDK objects, and same-Framework typed consumers use their own element
// types with these same list operations.
pub(crate) struct List<E> { fields: Mutex<Fields<E>>, monitor: Monitor }
impl<E> List<E> {
    /// Collections.sort pins the actual backing array across comparator callbacks.
    /// For target SDK 25 and older it sorts that array without updating modCount.
    #[cfg(native_framework_libcore)]
    pub(crate) fn sort_for_collections(&self, compare: &mut dyn FnMut(&Option<Arc<E>>, &Option<Arc<E>>) -> Result<i32, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let check_mod_count = crate::native_vm_runtime::target_sdk_version() > 25;
        let (expected, data, length) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.mod_count, fields.data.clone(), fields.size as usize)
        };
        crate::native_arrays::sort_locked(&data.values, length, compare)?;
        if !check_mod_count {
            return Ok(());
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if expected != fields.mod_count {
            return Err(native_throwable_sdk::concurrent_modification_failure());
        }
        fields.mod_count = fields.mod_count.wrapping_add(1);
        Ok(())
    }

    /// Original no-arg constructor's DEFAULTCAPACITY_EMPTY_ELEMENTDATA. The
    /// zero-size Native slice removes only the VM backing-array allocation.
    pub(crate) fn new() -> Self {
        Self { fields: Mutex::new(Fields { data: Arc::new(Slots { values: Mutex::new(Vec::new()) }),
            size: 0, mod_count: 0, default_empty: true }), monitor: Monitor::new() }
    }
    pub(crate) fn from_collection_array(values: Vec<Option<Arc<E>>>) -> Self {
        let size = values.len() as i32;
        Self {
            fields: Mutex::new(Fields { data: Arc::new(Slots { values: Mutex::new(values) }),
                size, mod_count: 0, default_empty: false }),
            monitor: Monitor::new(),
        }
    }

    /// Borrows the captured backing array for an internal projection. The reader
    /// must finish before calling any element method or external code.
    pub(crate) fn with_elements<R>(&self, read: impl FnOnce(&[Option<Arc<E>>]) -> R) -> R {
        let (data, size) = self.capture_array();
        let data = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        read(&data[..size])
    }

    pub(crate) fn to_array(&self) -> Result<Vec<Option<Arc<E>>>, CallbackFailure> {
        let (data, size) = self.capture_array();
        let mut values = Vec::new();
        values.try_reserve_exact(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let data = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values.extend_from_slice(&data[..size]);
        Ok(values)
    }

    fn capture_array(&self) -> (Arc<Slots<E>>, usize) {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (fields.data.clone(), fields.size as usize)
    }

    fn with_capacity(capacity:i32)->Result<Self,CallbackFailure>{
        if capacity<0{return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Illegal Capacity: {capacity}").to_utf16_vec())));}
        let mut values=Vec::new();values.try_reserve_exact(capacity as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(capacity as usize,||None);
        Ok(Self{fields:Mutex::new(Fields{data:Arc::new(Slots{values:Mutex::new(values)}),size:0,mod_count:0,default_empty:false}),monitor:Monitor::new()})
    }
    fn copy_of(original:&Self)->Result<Self,CallbackFailure>{
        let (data,size)={let fields=original.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);(fields.data.clone(),fields.size)};
        let mut copied=Vec::new();copied.try_reserve_exact(size as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        {let values=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);copied.extend(values[..size as usize].iter().cloned());}
        Ok(Self{fields:Mutex::new(Fields{data:Arc::new(Slots{values:Mutex::new(copied)}),size,mod_count:0,default_empty:false}),monitor:Monitor::new()})
    }
    pub(crate) fn set(&self,index:i32,value:Option<Arc<E>>)->Result<Option<Arc<E>>,CallbackFailure>{
        let data={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);check_index(index,fields.size)?;fields.data.clone()};
        let old={let mut slots=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);std::mem::replace(&mut slots[index as usize],value)};Ok(old)
    }
    pub(crate) fn add_all(&self,source:&Self)->Result<bool,CallbackFailure>{
        // Original c.toArray() happens BEFORE this.modCount++, even for self.
        let (data,count)={let fields=source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);(fields.data.clone(),fields.size)};
        let mut copied=Vec::new();copied.try_reserve_exact(count as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        {let values=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);copied.extend(values[..count as usize].iter().cloned());}
        let (mut data,old_size,default_empty)={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.mod_count=fields.mod_count.wrapping_add(1);if count==0{return Ok(false);}
            (fields.data.clone(),fields.size,fields.default_empty)};
        let minimum=old_size.wrapping_add(count);
        let capacity=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32;
        if count>capacity.wrapping_sub(old_size){
            let length=if capacity>0||!default_empty{crate::native_arrays_support::new_length(capacity,minimum.wrapping_sub(capacity),capacity>>1)?}
                else{minimum.max(10)};
            let mut replacement=Vec::new();replacement.try_reserve_exact(length as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            replacement.resize_with(length as usize,||None);
            {let old=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);replacement[..old.len()].clone_from_slice(&old);}
            let replacement=Arc::new(Slots{values:Mutex::new(replacement)});
            let old={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.default_empty=false;std::mem::replace(&mut fields.data,replacement.clone())};
            data=replacement;drop(old);
        }
        {let mut values=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (index,value) in copied.into_iter().enumerate(){values[old_size as usize+index]=value;}}
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size=minimum;Ok(true)
    }
    /// The same original object monitor used by Observable.mObservers.
    pub fn monitor(&self) -> &Monitor { &self.monitor }
    pub fn size(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size }
    pub(crate) fn get(&self, index: i32) -> Result<Option<Arc<E>>, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        check_index(index, fields.size)?;
        let data = fields.data.clone(); drop(fields);
        let value = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index as usize).cloned();
        value.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))
    }
    /// Original indexOfRange captures elementData and end ONCE; equality
    /// callbacks run without any storage guard, and late same-array stores are
    /// observed by subsequent slots. A callback does not receive a cloned list.
    pub(crate) fn index_of(&self, equals: &mut dyn FnMut(Option<&Arc<E>>) -> Result<bool, CallbackFailure>)
        -> Result<i32, CallbackFailure> {
        let (data, end) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.data.clone(), fields.size)
        };
        for index in 0..end {
            let element = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index as usize).cloned().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))?;
            if equals(element.as_ref())? { return Ok(index); }
        }
        Ok(-1)
    }
    /// Original remove(Object): capture elementData/end once, run receiver
    /// equals without a data loan, and fastRemove from that captured array.
    pub(crate) fn remove_where(&self,equals:&mut dyn FnMut(Option<&Arc<E>>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{
        let (data,end)={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);(fields.data.clone(),fields.size)};
        for index in 0..end{
            let value=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index as usize).cloned().ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(index))?;
            if equals(value.as_ref())?{
                let new_size={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.mod_count=fields.mod_count.wrapping_add(1);fields.size.wrapping_sub(1)};
                let retired={
                    let mut values=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if new_size>index{
                        // The original arraycopy checks the WHOLE source and
                        // destination range before altering any slot. Rotation
                        // moves the removed hold to the tail without cloning
                        // payloads or running a final release under this loan.
                        if index<0||new_size as usize>=values.len(){return Err(native_throwable_sdk::array_index_out_of_bounds(new_size));}
                        values[index as usize..=new_size as usize].rotate_left(1);
                    }
                    // Java commits size inside es[size=newSize], BEFORE the
                    // final indexed store can throw (e.g. equals cleared it).
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size=new_size;
                    values.get_mut(new_size as usize).ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(new_size))?.take()
                };
                drop(retired);return Ok(true)
            }
        }
        Ok(false)
    }
    /// Original ArrayList.forEach captures the same backing, size and modCount
    /// once. Reentrant callbacks see live slots in that backing; no storage
    /// guard spans foreign code, and the final check also covers the last slot.
    fn for_each(&self, action:&mut dyn FnMut(Option<&Arc<E>>)->Result<(),CallbackFailure>)
        ->Result<(),CallbackFailure>{
        let (expected,data,size)={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.mod_count,fields.data.clone(),fields.size)};
        let mut index=0;
        loop{
            let unchanged={self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count==expected};
            if !unchanged || index>=size{break;}
            let element=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index as usize).cloned().ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(index))?;
            action(element.as_ref())?;
            index+=1;
        }
        let changed={self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count!=expected};
        if changed{
            return Err(native_throwable_sdk::concurrent_modification_failure());
        }
        Ok(())
    }
    /// Native metadata inspection only. This neither changes Android data nor
    /// implements a substitute for a live get/iterator in an Android consumer.
    fn retained_elements(&self) -> Vec<Arc<E>> {
        let (data, size) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.data.clone(), fields.size)
        };
        let values = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values[..size as usize].iter().flatten().cloned().collect()
    }
    /// Original add: modCount increments BEFORE growth/possible OOME, element
    /// store precedes size. Only reference arrays move; no payload fields copy.
    pub(crate) fn add(&self, element: Option<Arc<E>>) -> Result<bool, CallbackFailure> {
        let (data, size, default_empty) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.mod_count = fields.mod_count.wrapping_add(1);
            (fields.data.clone(), fields.size, fields.default_empty)
        };
        let data=self.grow_for_add(data,size,default_empty)?;
        let old = {
            let mut values = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let slot = values.get_mut(size as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(size))?;
            std::mem::replace(slot, element)
        };
        drop(old);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size = size.wrapping_add(1);
        Ok(true)
    }
    /// Original rangeCheckForAdd -> modCount -> grow -> arraycopy -> store -> size.
    /// Moving slots under the short storage guard implements the reference
    /// arraycopy; no foreign reference operation or final release runs there.
    pub(crate) fn add_at(&self,index:i32,element:Option<Arc<E>>)->Result<(),CallbackFailure>{
        let (data,size,default_empty)={
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if index>fields.size||index<0{return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index: {index}, Size: {}",fields.size).to_utf16_vec())));}
            fields.mod_count=fields.mod_count.wrapping_add(1);
            (fields.data.clone(),fields.size,fields.default_empty)
        };
        let data=self.grow_for_add(data,size,default_empty)?;
        let retired={let mut values=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let end=values.get_mut(size as usize).ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(size))?;
            let retired=end.take();
            for current in (index..size).rev(){values[(current+1)as usize]=values[current as usize].take();}
            values[index as usize]=element;retired};
        drop(retired);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size=size.wrapping_add(1);Ok(())
    }
    // Same original ArrayList.grow used by append and indexed add. The body is
    // mechanically extracted; modCount and any failed growth prefix stay put.
    fn grow_for_add(&self,mut data:Arc<Slots<E>>,size:i32,default_empty:bool)->Result<Arc<Slots<E>>,CallbackFailure>{
        let old_capacity = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32;
        if size == old_capacity {
            let minimum = size.wrapping_add(1);
            let length = if old_capacity > 0 || !default_empty {
                crate::native_arrays_support::new_length(old_capacity, minimum.wrapping_sub(old_capacity), old_capacity >> 1)?
            } else { minimum.max(10) };
            let mut replacement = Vec::new();
            replacement.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            replacement.resize_with(length as usize, || None);
            {
                let old = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                replacement[..old.len()].clone_from_slice(&old);
            }
            let replacement = Arc::new(Slots { values: Mutex::new(replacement) });
            let old = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.default_empty = false;
                std::mem::replace(&mut fields.data, replacement.clone())
            };
            data = replacement; drop(old);
        }
        Ok(data)
    }
    /// Original remove(index)/fastRemove: bounds first, modCount, shifting,
    /// size store, then vacated slot=null. The removed reference retires outside.
    pub(crate) fn remove(&self, index: i32) -> Result<Option<Arc<E>>, CallbackFailure> {
        let (data, size) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            check_index(index, fields.size)?;
            fields.mod_count = fields.mod_count.wrapping_add(1);
            (fields.data.clone(), fields.size)
        };
        let mut values = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = values[index as usize].take();
        let new_size = size - 1;
        for current in index..new_size { values[current as usize] = values[(current + 1) as usize].take(); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size = new_size;
        values[new_size as usize] = None; drop(values);
        Ok(old)
    }
    /// Original allocation-free clear: modCount, same backing/end, size=0,
    /// then each slot=null. A removed reference retires outside Core storage.
    /// Actual MAIN callers retain old loans across their metadata store; a
    /// resident caller must not hold a metadata/publication guard over releases.
    pub(crate) fn clear(&self) -> Result<(), CallbackFailure> {
        let (data, end) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.mod_count = fields.mod_count.wrapping_add(1);
            let end = fields.size; fields.size = 0; (fields.data.clone(), end)
        };
        for index in 0..end {
            let old = data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index as usize].take();
            drop(old);
        }
        Ok(())
    }
}
/// Same original Core ArrayList of resident capabilities. These ordinary,
/// concrete methods keep even the platform algorithm in the CoreOj product;
/// Framework neither monomorphizes nor republishes its storage implementation.
pub struct ArrayList(List<Element>);
impl ArrayList {
    /// Sorts this original resident list through Collections.sort.
    #[cfg(native_framework_libcore)]
    pub(crate) fn sort_resident(
        &self,
        compare: &mut dyn FnMut(Option<&Element>, Option<&Element>) -> Result<i32, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        self.0.sort_for_collections(&mut |first, second| compare(first.as_deref(), second.as_deref()))
    }
    /// Original Collection constructor's toArray result: exact reference array,
    /// size=length and modCount=0, including EMPTY_ELEMENTDATA when length=0.
    /// The caller transfers that actual freshly produced array, not a source
    /// class's mutable backing or a second persistent collection.
    pub fn from_collection_array(values:Vec<Option<Arc<Element>>>)->Arc<Self>{
        Arc::new(Self(List::from_collection_array(values)))
    }

    /// Original ArrayList.toArray(T[]) for Animator's actual cached Object[].
    /// # Safety
    /// All replaced destination references are independently retained outside
    /// this short storage loan. The selected Animator cache is entirely null.
    /// The returned fresh array (when destination is too small) is distinct;
    /// callers must preserve the original Java ignored/used return choice.
    pub unsafe fn to_array_into(&self,destination:&mut[Option<Arc<Element>>])
        ->Result<Option<Vec<Option<Arc<Element>>>>,CallbackFailure>{
        let (data,size)={let fields=self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.data.clone(),fields.size as usize)};
        if destination.len()<size{
            let mut copy=Vec::new();copy.try_reserve_exact(size).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            let slots=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            copy.extend_from_slice(&slots[..size]);return Ok(Some(copy));
        }
        {let slots=data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            destination[..size].clone_from_slice(&slots[..size]);}
        if destination.len()>size{destination[size]=None;}
        Ok(None)
    }
    /// Constructs the original list with its default-empty backing state.
    pub fn new() -> Arc<Self> { Arc::new(Self(List::new())) }
    /// Constructs the original list with the requested capacity and errors.
    pub fn with_capacity(capacity:i32)->Result<Arc<Self>,CallbackFailure>{Ok(Arc::new(Self(List::with_capacity(capacity)?)))}
    /// Copies the original list's live reference array into a new list.
    pub fn copy_of(original:&Self)->Result<Arc<Self>,CallbackFailure>{Ok(Arc::new(Self(List::copy_of(&original.0)?)))}
    /// Replaces one live slot and returns its previous nullable element.
    pub fn set(&self,index:i32,value:Option<Arc<Element>>)->Result<Option<Arc<Element>>,CallbackFailure>{self.0.set(index,value)}
    /// Borrows this original list's recursive Object monitor.
    pub fn monitor(&self) -> &Monitor { self.0.monitor() }
    /// Returns the original list's live size.
    pub fn size(&self) -> i32 { self.0.size() }
    fn mod_count(&self)->i32{self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count}
    /// Returns the indexed original nullable element after the live bounds check.
    pub fn get(&self, index: i32) -> Result<Option<Arc<Element>>, CallbackFailure> { self.0.get(index) }
    /// Searches the captured backing range with equality outside storage guards.
    pub fn index_of(&self, equals: &mut dyn FnMut(Option<&Arc<Element>>) -> Result<bool, CallbackFailure>) -> Result<i32, CallbackFailure> {
        self.0.index_of(equals)
    }
    /// Original remove(Object), using the actual query's virtual equals. The
    /// callback supplies the original null/query branch and may reenter this
    /// same list; its first scan and fastRemove keep the captured old array.
    pub fn remove_where(&self,equals:&mut dyn FnMut(Option<&Arc<Element>>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{self.0.remove_where(equals)}
    /// Retains live nonnull element metadata without replacing Android traversal.
    pub fn retained_elements(&self) -> Vec<Arc<Element>> { self.0.retained_elements() }
    /// Appends an original nullable element with the original growth prefix.
    pub fn add(&self, element: Option<Arc<Element>>) -> Result<bool, CallbackFailure> { self.0.add(element) }
    /// Inserts an original nullable element at the checked index.
    pub fn add_at(&self,index:i32,element:Option<Arc<Element>>)->Result<(),CallbackFailure>{self.0.add_at(index,element)}
    /// Original fresh toArray() reference array. The existing same-owner copy
    /// routine captures backing/size once and copies original nullable elements.
    pub fn to_array(&self)->Result<Vec<Option<Arc<Element>>>,CallbackFailure>{ self.0.to_array() }

    /// Adds the source's original `toArray` result with one modification update.
    pub fn add_all(&self,source:&Self)->Result<bool,CallbackFailure>{self.0.add_all(&source.0)}
    /// Removes one checked slot and returns the original nullable element.
    pub fn remove(&self, index: i32) -> Result<Option<Arc<Element>>, CallbackFailure> { self.0.remove(index) }
    /// Clears the original backing slots with releases outside storage guards.
    pub fn clear(&self) -> Result<(), CallbackFailure> { self.0.clear() }
}
fn check_index(index: i32, size: i32) -> Result<(), CallbackFailure> {
    if index < 0 || index >= size { Err(native_throwable_sdk::index_out_of_bounds_message(Some(
        &format!("Index {index} out of bounds for length {size}").to_utf16_vec()))) }
    else { Ok(()) }
}

/// Same actual resident Core object for in-platform Collections operations.
/// # Safety
/// Original canonical SDK reference and matching original constructor issuer.
pub unsafe fn acquire_resident_reference(value:&Reference)->Result<Arc<ArrayList>,CallbackFailure>{sdk_owner::resident(value)}
