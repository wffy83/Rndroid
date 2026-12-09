// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CoreOj CopyOnWriteArrayList. Both finite value families share this
//! one Core-private COW algorithm. MAIN values remain Rc/!Send; resident Frame
//! capabilities are typed Arc objects, never MAIN references with a flag.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{cell::Cell, ffi::c_void, marker::PhantomData, rc::Rc, sync::{Arc, Mutex}};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Identity { Null, Main(usize, usize, usize), Resident(usize) }
trait Item: Clone { fn identity(&self) -> Identity; }
struct Array<E> { elements: Vec<E> }
#[derive(Clone)]
struct CoreSnapshot<E: Item>(Arc<Array<E>>);
impl<E: Item> CoreSnapshot<E> {
    fn elements(&self) -> &[E] { &self.0.elements }
    fn len(&self) -> usize { self.0.elements.len() }
    fn is_empty(&self) -> bool { self.0.elements.is_empty() }
    fn same_array(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}
struct CoreRemoval<E: Item> { snapshot: CoreSnapshot<E>, index: usize, identity: Identity }
struct CoreChange<E: Item> { before: CoreSnapshot<E>, after: CoreSnapshot<E> }
struct CoreRetired<E: Item> { _before: CoreSnapshot<E> }
// This generic is instantiated ONLY inside this original CoreOj owner. Frame
// sees the concrete resident wrappers below, never a generic collection engine.
struct Store<E: Item> { array: Mutex<CoreSnapshot<E>>, lock: Monitor }
fn oom() -> CallbackFailure { native_throwable_sdk::out_of_memory_failure() }
impl<E: Item> Store<E> {
    fn new() -> Self {
        Self { array: Mutex::new(CoreSnapshot(Arc::new(Array { elements: Vec::new() }))), lock: Monitor::new() }
    }
    fn snapshot(&self) -> CoreSnapshot<E> {
        self.array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn find_remove(&self, identity: Identity) -> Option<CoreRemoval<E>> {
        // Original unlocked remove(Object) search, before entering writer lock.
        let snapshot = self.snapshot();
        let index = snapshot.elements().iter().position(|element| element.identity() == identity)?;
        Some(CoreRemoval { snapshot, index, identity })
    }
    fn prepare_add(&self, element: E) -> Result<CoreChange<E>, CallbackFailure> {
        let before = self.snapshot(); let mut elements = Vec::new();
        elements.try_reserve_exact(before.len().checked_add(1).ok_or_else(oom)?).map_err(|_| oom())?;
        elements.extend(before.elements().iter().cloned()); elements.push(element);
        Ok(CoreChange { before, after: CoreSnapshot(Arc::new(Array { elements })) })
    }
    fn prepare_remove(&self, removal: &CoreRemoval<E>) -> Result<Option<CoreChange<E>>, CallbackFailure> {
        let before = self.snapshot(); let mut index = removal.index;
        if !before.same_array(&removal.snapshot) {
            let prefix = index.min(before.len());
            let changed_match = (0..prefix).find(|&i|
                before.elements()[i].identity() != removal.snapshot.elements()[i].identity()
                    && before.elements()[i].identity() == removal.identity);
            if let Some(found) = changed_match { index = found; }
            else if index >= before.len() { return Ok(None); }
            else if before.elements()[index].identity() != removal.identity {
                let Some(found) = before.elements()[index..].iter().position(|value| value.identity() == removal.identity)
                    else { return Ok(None); };
                index += found;
            }
        }
        let mut elements = Vec::new(); elements.try_reserve_exact(before.len() - 1).map_err(|_| oom())?;
        elements.extend(before.elements()[..index].iter().cloned());
        elements.extend(before.elements()[index + 1..].iter().cloned());
        Ok(Some(CoreChange { before, after: CoreSnapshot(Arc::new(Array { elements })) }))
    }
    fn prepare_add_all(&self, source: &CoreSnapshot<E>) -> Result<Option<CoreChange<E>>, CallbackFailure> {
        // Exact COW source getArray is captured before target monitor. Empty
        // destination adopts that SAME original source array; nulls/duplicates stay.
        if source.is_empty() { return Ok(None); }
        let before = self.snapshot();
        let after = if before.is_empty() { source.clone() } else {
            let mut elements = Vec::new();
            elements.try_reserve_exact(before.len().checked_add(source.len()).ok_or_else(oom)?)
                .map_err(|_| oom())?;
            elements.extend(before.elements().iter().cloned()); elements.extend(source.elements().iter().cloned());
            CoreSnapshot(Arc::new(Array { elements }))
        };
        Ok(Some(CoreChange { before, after }))
    }
    fn publish(&self, change: CoreChange<E>) -> Result<CoreRetired<E>, CoreChange<E>> {
        let mut array = self.array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !array.same_array(&change.before) { drop(array); return Err(change); }
        let before = std::mem::replace(&mut *array, change.after); drop(array);
        // The retired array stays strong beyond every short storage guard, so
        // actual foreign object release cannot run under that guard.
        Ok(CoreRetired { _before: before })
    }
}

// Original AllApps MAIN family and SDK entry signatures/issuers remain intact.
#[derive(Clone)]
struct MainElement { object: Option<Reference>, source:Option<Reference>, _main: PhantomData<Rc<()>> }
fn main_identity(object: Option<&Reference>) -> Identity {
    object.map_or(Identity::Null, |object| Identity::Main(object.as_ptr() as usize, object.retain_operation() as usize, object.release_operation() as usize))
}
impl Item for MainElement { fn identity(&self) -> Identity { main_identity(self.object.as_ref()) } }
struct List { store: Store<MainElement> }
struct Iterator { snapshot: CoreSnapshot<MainElement>, cursor: Cell<usize> }
type Receive = unsafe extern "C" fn(*mut c_void, *const Reference, *const Reference);
// API: C:java.util.concurrent.CopyOnWriteArrayList#<init>()
unsafe extern "C" fn retain_list(data: *const c_void) { Rc::increment_strong_count(data.cast::<List>()); }
// API: C:java.util.concurrent.CopyOnWriteArrayList#<init>()
unsafe extern "C" fn release_list(data: *const c_void) { drop(Rc::from_raw(data.cast::<List>())); }
// API: M:java.util.concurrent.CopyOnWriteArrayList#iterator()
unsafe extern "C" fn retain_iterator(data: *const c_void) { Rc::increment_strong_count(data.cast::<Iterator>()); }
// API: M:java.util.concurrent.CopyOnWriteArrayList#iterator()
unsafe extern "C" fn release_iterator(data: *const c_void) { drop(Rc::from_raw(data.cast::<Iterator>())); }
unsafe fn list(value: *const Reference) -> Result<&'static List, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(LIST_REFERENCE_CLASS.identity()) { return Err(unpaired()); }
    Ok(&*value.as_ptr().cast::<List>())
}
/// # Safety
/// Original MAIN constructor output, retained by its allocating SDK wrapper.
// API: C:java.util.concurrent.CopyOnWriteArrayList#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_new(output: *mut Reference) -> *mut c_void {
    let value = Rc::new(List { store: Store::new() });
    output.write(unsafe { Reference::from_class_parts(Rc::into_raw(value).cast(), retain_list, release_list, LIST_REFERENCE_CLASS.identity()) }); std::ptr::null_mut()
}
/// # Safety
/// Same MAIN list; the iterator keeps the exact original immutable array.
// API: M:java.util.concurrent.CopyOnWriteArrayList#iterator()
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_iterator(value: *const Reference, output: *mut Reference) -> *mut c_void {
    finish((|| { let snapshot = list(value)?.store.snapshot();
        let value = Rc::new(Iterator { snapshot, cursor: Cell::new(0) });
        output.write(unsafe { Reference::from_class_parts(Rc::into_raw(value).cast(), retain_iterator, release_iterator, ITERATOR_REFERENCE_CLASS.identity()) }); Ok(()) })())
}
/// # Safety
/// Same captured MAIN iterator; receiver only retains Object/code counters.
// API: M:java.util.Iterator#hasNext(), M:java.util.Iterator#next()
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_step(value: *const Reference, output: *mut c_void, receive: Receive,
    present: *mut bool) -> *mut c_void {
    finish((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(ITERATOR_REFERENCE_CLASS.identity()) { return Err(unpaired()); }
        let value = &*value.as_ptr().cast::<Iterator>();
        if value.cursor.get() < value.snapshot.len() {
            let index = value.cursor.get(); value.cursor.set(index + 1); let element = &value.snapshot.elements()[index];
            present.write(true); receive(output, element.object.as_ref().map_or(std::ptr::null(), |value| value),element.source.as_ref().map_or(std::ptr::null(),|v|v));
        } else { present.write(false); receive(output, std::ptr::null(),std::ptr::null()); }
        Ok(())
    })())
}
/// # Safety
/// Same MAIN inherited-Object family; caller retains incoming/old field source.
// API: M:java.util.Collection#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_add(value: *const Reference, object: *const Reference,
     source:*const Reference, out: *mut bool) -> *mut c_void {
    finish((|| {
        let list = list(value)?; let _monitor = list.store.lock.enter();
        
        loop {
            let change = list.store.prepare_add(MainElement { object: object.as_ref().cloned(), source:source.as_ref().cloned(), _main: PhantomData })?;
            match list.store.publish(change) { Ok(retired) => { drop(retired); out.write(true); return Ok(()); }, Err(change) => drop(change) }
        }
    })())
}
/// # Safety
/// Same MAIN inherited Object.equals; no arbitrary virtual equality promised.
// API: M:java.util.Collection#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_remove(value: *const Reference, object: *const Reference,
    out: *mut bool) -> *mut c_void {
    finish((|| {
        let list = list(value)?;
        let Some(removal) = list.store.find_remove(main_identity(object.as_ref())) else { out.write(false); return Ok(()); };
        let _monitor = list.store.lock.enter();
        loop {
            let Some(change) = list.store.prepare_remove(&removal)? else { out.write(false); return Ok(()); };
            match list.store.publish(change) { Ok(retired) => { drop(retired); out.write(true); return Ok(()); }, Err(change) => drop(change) }
        }
    })())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void { result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
fn unpaired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "same Core COW list/iterator issuer required")) }

/// Resident original-object capability. Identity is the declaring object, not
/// this transport allocation. No MAIN object can enter this typed family.
pub struct Element { object: SharedReference, identity: usize }
impl Element {
    /// # Safety
    /// Producer-issued Send+Sync Arc capability; counters never access APP Rc.
    /// Its real code/source survives all foreign release RETURN. The finite
    /// selected family inherits Object.equals and supplies that stable identity.
    pub unsafe fn new(object: Reference, identity: usize) -> Arc<Self> { Arc::new(Self { object: SharedReference::from_owned(object), identity }) }
    /// Borrows the same producer-issued original object capability.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
    /// The producer's original object identity, independent of this capability.
    pub fn identity(&self) -> usize { self.identity }
}
type Resident = Option<Arc<Element>>;
impl Item for Resident { fn identity(&self) -> Identity { self.as_ref().map_or(Identity::Null, |element| Identity::Resident(element.identity)) } }
#[derive(Clone)]
/// Strong snapshot of the same immutable resident backing array.
pub struct Snapshot(CoreSnapshot<Resident>);
impl Snapshot {
    /// Same captured nullable elements in their original array order.
    pub fn elements(&self) -> &[Resident] { self.0.elements() }
    /// Number of captured slots, including nulls and duplicates.
    pub fn len(&self) -> usize { self.0.len() }
    /// Whether this captured original array has no slots.
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    /// Compares backing-array allocation identity, not element equality.
    pub fn same_array(&self, other: &Self) -> bool { self.0.same_array(&other.0) }
}
/// Original unlocked removal search and the array on which it ran.
pub struct Removal(CoreRemoval<Resident>);
/// Prepared replacement array with its exact prior-array identity.
pub struct Change { before: Snapshot, after: Snapshot }
impl Change {
    fn from_core(change: CoreChange<Resident>) -> Self { Self { before: Snapshot(change.before), after: Snapshot(change.after) } }
    fn into_core(self) -> CoreChange<Resident> { CoreChange { before: self.before.0, after: self.after.0 } }
    /// Borrows the prepared replacement without publishing it.
    pub fn after(&self) -> &Snapshot { &self.after }
}
/// Keeps the replaced array alive until its caller retires it outside storage.
pub struct Retired { _core: CoreRetired<Resident> }
/// Original resident list, using the same Core-private COW store algorithm.
pub struct CopyOnWriteArrayList { store: Store<Resident> }
impl CopyOnWriteArrayList {
    /// Allocates the original empty list and its writer monitor.
    pub fn new() -> Self { Self { store: Store::new() } }
    /// Same original recursive writer monitor.
    pub fn monitor(&self) -> &Monitor { &self.store.lock }
    /// Retains the current original array without copying its elements.
    pub fn snapshot(&self) -> Snapshot { Snapshot(self.store.snapshot()) }
    /// Reads the current backing-array length.
    pub fn size(&self) -> usize { self.store.snapshot().len() }
    /// Finds the first original object identity or real null before writer lock.
    pub fn find_remove(&self, identity: Option<usize>) -> Option<Removal> {
        self.store.find_remove(identity.map_or(Identity::Null, Identity::Resident)).map(Removal)
    }
    /// Hold the original monitor through prepare/admission/publication. Source
    /// callbacks and final retirements do not run under the short array lock.
    pub fn prepare_add(&self, element: Resident) -> Result<Change, CallbackFailure> {
        self.store.prepare_add(element).map(Change::from_core)
    }
    /// Rechecks the original removal search against the current writer array.
    pub fn prepare_remove(&self, removal: &Removal) -> Result<Option<Change>, CallbackFailure> {
        self.store.prepare_remove(&removal.0).map(|change| change.map(Change::from_core))
    }
    /// Prepares the original addAll, retaining source-array aliasing when empty.
    pub fn prepare_add_all(&self, source: &Snapshot) -> Result<Option<Change>, CallbackFailure> {
        self.store.prepare_add_all(&source.0).map(|change| change.map(Change::from_core))
    }
    /// Publishes only against the same prior array and returns its retirement.
    pub fn publish(&self, change: Change) -> Result<Retired, Change> {
        self.store.publish(change.into_core()).map(|retired| Retired { _core: retired }).map_err(Change::from_core)
    }
}
impl Default for CopyOnWriteArrayList { fn default() -> Self { Self::new() } }

// The same resident Core object projected through Android's COW API SDK. No
// MAIN List/Iterator or Rc element can enter these independently typed issuers.
// Each SDK Element owns object before code, including final release RETURN.
struct ResidentIterator { snapshot: Snapshot, cursor: Mutex<usize> }
type ResidentReceive = unsafe extern "C" fn(*mut c_void, *const Reference, usize);
// API: C:java.util.concurrent.CopyOnWriteArrayList#<init>()
unsafe extern "C" fn retain_resident_list(data: *const c_void) { Arc::increment_strong_count(data.cast::<CopyOnWriteArrayList>()); }
// API: C:java.util.concurrent.CopyOnWriteArrayList#<init>()
unsafe extern "C" fn release_resident_list(data: *const c_void) { drop(Arc::from_raw(data.cast::<CopyOnWriteArrayList>())); }
// API: M:java.util.concurrent.CopyOnWriteArrayList#iterator()
unsafe extern "C" fn retain_resident_iterator(data: *const c_void) { Arc::increment_strong_count(data.cast::<ResidentIterator>()); }
// API: M:java.util.concurrent.CopyOnWriteArrayList#iterator()
unsafe extern "C" fn release_resident_iterator(data: *const c_void) { drop(Arc::from_raw(data.cast::<ResidentIterator>())); }
unsafe fn resident_list(value: *const Reference) -> Result<&'static CopyOnWriteArrayList, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(RESIDENT_LIST_REFERENCE_CLASS.identity()) { return Err(unpaired()); }
    Ok(&*value.as_ptr().cast::<CopyOnWriteArrayList>())
}
/// # Safety
/// Original COW constructor with the finite Send+Sync callback family.
// API: C:java.util.concurrent.CopyOnWriteArrayList#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_resident_new(output: *mut Reference) -> *mut c_void {
    let value = Arc::new(CopyOnWriteArrayList::new());
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain_resident_list, release_resident_list, RESIDENT_LIST_REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// # Safety
/// Same resident list. Capture clones its exact original immutable array.
// API: M:java.util.concurrent.CopyOnWriteArrayList#iterator()
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_resident_iterator(value: *const Reference, output: *mut Reference) -> *mut c_void {
    finish((|| {
        let snapshot = resident_list(value)?.snapshot();
        let value = Arc::new(ResidentIterator { snapshot, cursor: Mutex::new(0) });
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain_resident_iterator, release_resident_iterator, RESIDENT_ITERATOR_REFERENCE_CLASS.identity()) });
        Ok(())
    })())
}
/// # Safety
/// Same resident iterator. Receiver only retains actual Object/code counters;
/// business callbacks and field/source admission occur after this API RETURN.
// API: M:java.util.Iterator#hasNext(), M:java.util.Iterator#next()
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_resident_step(value: *const Reference, output: *mut c_void,
    receive: ResidentReceive, present: *mut bool) -> *mut c_void {
    finish((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(RESIDENT_ITERATOR_REFERENCE_CLASS.identity()) { return Err(unpaired()); }
        let value = &*value.as_ptr().cast::<ResidentIterator>();
        let index = {
            let mut cursor = value.cursor.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if *cursor < value.snapshot.len() { let index = *cursor; *cursor += 1; Some(index) } else { None }
        };
        if let Some(index) = index {
            present.write(true);
            if let Some(element) = &value.snapshot.elements()[index] {
                receive(output, element.as_reference(), element.identity);
            } else { receive(output, std::ptr::null(), 0); }
        } else { present.write(false); receive(output, std::ptr::null(), 0); }
        Ok(())
    })())
}
/// # Safety
/// Producer-issued actual Arc callback Reference/identity/code. No MAIN Rc,
/// arbitrary virtual equals or borrowed callback layout is admitted. Caller
/// holds original old-array and dynamic Fields source through publication.
// API: M:java.util.Collection#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_resident_add(value: *const Reference,
    object: *const Reference, identity: usize,  out: *mut bool) -> *mut c_void {
    finish((|| {
        let list = resident_list(value)?;
        // Retain foreign incoming object/code before any Core storage/monitor.
        let element = match object.as_ref() {
            Some(object) => {
                if object.as_ptr().is_null() || identity == 0 { return Err(unpaired()); }
                
                Some(Element::new(object.clone(), identity))
            },
            None => None,
        };
        let _monitor = list.monitor().enter();
        loop {
            let change = list.prepare_add(element.clone())?;
            match list.publish(change) {
                Ok(retired) => { drop(retired); out.write(true); return Ok(()); },
                Err(change) => drop(change),
            }
        }
    })())
}
/// # Safety
/// Same actual resident callback identity, not its envelope/facet/vtable. Null
/// is a separate identity. Old snapshots/source survive remove and its RETURN.
// API: M:java.util.Collection#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_resident_remove(value: *const Reference,
    object: *const Reference, identity: usize, out: *mut bool) -> *mut c_void {
    finish((|| {
        let list = resident_list(value)?;
        let identity = match object.as_ref() {
            Some(object) => { if object.as_ptr().is_null() || identity == 0 { return Err(unpaired()); } Some(identity) },
            None => None,
        };
        let Some(removal) = list.find_remove(identity) else { out.write(false); return Ok(()); };
        let _monitor = list.monitor().enter();
        loop {
            let Some(change) = list.prepare_remove(&removal)? else { out.write(false); return Ok(()); };
            match list.publish(change) {
                Ok(retired) => { drop(retired); out.write(true); return Ok(()); },
                Err(change) => drop(change),
            }
        }
    })())
}
/// # Safety
/// Same actual resident list and inherited-Object identity/null family.
// API: M:java.util.Collection#contains(Object)
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_resident_contains(value:*const Reference,
    object:*const Reference,identity:usize,out:*mut bool)->*mut c_void{
    finish((||{let list=resident_list(value)?;let identity=match object.as_ref(){
        Some(object)=>{if object.as_ptr().is_null()||identity==0{return Err(unpaired());}Some(identity)},None=>None};
        out.write(list.find_remove(identity).is_some());Ok(())})())
}
/// # Safety
/// Same actual list; mArray length is captured by its original Core owner.
// API: M:java.util.Collection#isEmpty()
#[no_mangle]
pub unsafe extern "C" fn native_copy_on_write_array_list_sdk_resident_is_empty(value:*const Reference,out:*mut bool)->*mut c_void{
    finish((||{out.write(resident_list(value)?.size()==0);Ok(())})())
}

static ITERATOR_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static LIST_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static RESIDENT_ITERATOR_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static RESIDENT_LIST_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
