// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless MAIN SDK for the actual Core captured-array iterator.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, mem::{MaybeUninit}, rc::Rc};
/// Same original MAIN-local list; it cannot be transported to another thread.
pub struct CopyOnWriteArrayList(Reference, PhantomData<Rc<()>>);
/// Original MAIN iterator retaining its captured immutable Core array.
pub struct Snapshot(Reference, PhantomData<Rc<()>>);
/// MAIN element loan whose object retires before its producer-owned source.
pub struct ObjectValue { object: Reference, _source:Option<Reference>, _main: PhantomData<Rc<()>> }
impl ObjectValue {
    /// Borrows the same captured original object, not its transport identity.
    pub fn as_reference(&self) -> &Reference { &self.object }
    /// The same optional producer-owned data/source supplied with this entry.
    /// Its producer determines the source's thread/release contract; this is
    /// not permission to send an arbitrary MAIN object reference to a worker.
    pub fn source_reference(&self) -> Option<&Reference> { self._source.as_ref() }
}
impl CopyOnWriteArrayList {
    /// Calls the original MAIN empty-list constructor.
    pub fn new() -> Result<Self, CallbackFailure> { let mut output = MaybeUninit::uninit(); unsafe {
        check(native_copy_on_write_array_list_sdk_new(output.as_mut_ptr()))?; Ok(Self(output.assume_init(), PhantomData)) } }
    /// Captures the original iterator over this list's current immutable array.
    pub fn snapshot(&self) -> Result<Snapshot, CallbackFailure> { let mut output = MaybeUninit::uninit(); unsafe {
        check(native_copy_on_write_array_list_sdk_iterator(&self.0, output.as_mut_ptr()))?; Ok(Snapshot(output.assume_init(), PhantomData)) } }
    /// # Safety
    /// Actual MAIN value/code and independently held prior array/field source
    /// cover the store and all foreign release RETURN. Same default equals.
    pub unsafe fn add(&self,value:Option<&Reference>,source:Option<&Reference>)->Result<bool,CallbackFailure>{
        let mut added=false;check(native_copy_on_write_array_list_sdk_add(&self.0,
            value.map_or(std::ptr::null(),|value|value),source.map_or(std::ptr::null(),|v|v),&mut added))?;Ok(added)}
    /// # Safety
    /// Selected MAIN inherited Object.equals, not a virtual override. Prior
    /// captured array and its actual source remain held through remove RETURN.
    pub unsafe fn remove_default_object(&self,value:Option<&Reference>)->Result<bool,CallbackFailure>{
        let mut removed=false;check(native_copy_on_write_array_list_sdk_remove(&self.0,
            value.map_or(std::ptr::null(),|value|value),&mut removed))?;Ok(removed)}
}
impl Snapshot {
    /// End of iterator is distinct from an actual nullable element.
    pub fn next_slot(&self)->Result<Option<Option<ObjectValue>>,CallbackFailure>{let mut output=None;let mut present=false;unsafe{
        check(native_copy_on_write_array_list_sdk_step(&self.0,(&mut output as *mut Option<ObjectValue>).cast(),receive,&mut present))?;
        Ok(if present{Some(output)}else{None})}}
    /// Advances once, flattening a real null slot and exhaustion to None.
    pub fn next_if_present(&self) -> Result<Option<ObjectValue>, CallbackFailure> {Ok(self.next_slot()?.flatten())}
}
// API: M:java.util.Iterator#hasNext(), M:java.util.Iterator#next()
unsafe extern "C" fn receive(output: *mut c_void, object: *const Reference,source:*const Reference) {
    *output.cast::<Option<ObjectValue>>() = object.as_ref().map(|object| ObjectValue { object: object.clone(),
         _source:source.as_ref().cloned(),_main: PhantomData });
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> { if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) } }
extern "C" {
    fn native_copy_on_write_array_list_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_copy_on_write_array_list_sdk_iterator(value: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_copy_on_write_array_list_sdk_step(value: *const Reference, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference,*const Reference),present:*mut bool) -> *mut c_void;
    fn native_copy_on_write_array_list_sdk_add(value:*const Reference,object:*const Reference,source:*const Reference,out:*mut bool)->*mut c_void;
    fn native_copy_on_write_array_list_sdk_remove(value:*const Reference,object:*const Reference,out:*mut bool)->*mut c_void;
}

/// Same Core resident COW object. This is not the MAIN !Send List above.
pub struct ResidentCopyOnWriteArrayList(SharedReference);
/// Original iterator holding the SAME immutable Core array, not toArray/Vec.
pub struct ResidentSnapshot(SharedReference);
/// Actual producer-issued callback and its independent code, with original
/// Android Object identity separate from a finite interface/Reference envelope.
pub struct ResidentObjectValue { object: SharedReference, identity: usize }
impl ResidentObjectValue {
    /// # Safety
    /// Constructor-issued actual Send+Sync Arc callback capability. identity is
    /// that allocation's nonzero inherited-Object identity (fat Arc data pointer
    /// for a dyn callback), never this Reference envelope, thunk or vtable. Code
    /// has resident operations outside the APP and survives foreign release.
    /// The callback's captures/dynamic Fields remain the original owner’s job.
    pub unsafe fn from_reference(object: &Reference, identity: usize) -> Self {
        Self { object: SharedReference::from_owned(object.clone()), identity }
    }
    /// Borrows the same resident callback object capability.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
    /// Returns the original allocation identity supplied by that producer.
    pub fn identity(&self) -> usize { self.identity }
}
impl Clone for ResidentObjectValue {
    fn clone(&self) -> Self { unsafe { Self::from_reference(self.object.as_reference(), self.identity) } }
}
impl ResidentCopyOnWriteArrayList {
    /// # Safety
    /// Same producer-issued actual Object identity, not the transport envelope.
    pub unsafe fn contains_default_object(&self,value:Option<&ResidentObjectValue>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_copy_on_write_array_list_sdk_resident_contains(value:*const Reference,object:*const Reference,identity:usize,out:*mut bool)->*mut c_void;}
        let mut out=false;check(native_copy_on_write_array_list_sdk_resident_contains(self.0.as_reference(),
            value.map_or(std::ptr::null(),|v|v.as_reference()),value.map_or(0,|v|v.identity),&mut out))?;Ok(out)
    }
    /// Reads the current original Core backing-array emptiness.
    pub fn is_empty(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_copy_on_write_array_list_sdk_resident_is_empty(value:*const Reference,out:*mut bool)->*mut c_void;}
        let mut out=false;unsafe{check(native_copy_on_write_array_list_sdk_resident_is_empty(self.0.as_reference(),&mut out))?;}Ok(out)
    }
    /// Calls the resident empty-list constructor, never the MAIN Rc issuer.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit(); unsafe {
            check(native_copy_on_write_array_list_sdk_resident_new(output.as_mut_ptr()))?;
            Ok(Self(SharedReference::from_owned(output.assume_init())))
        }
    }
    /// Retains the same original immutable Core array in a resident iterator.
    pub fn snapshot(&self) -> Result<ResidentSnapshot, CallbackFailure> {
        let mut output = MaybeUninit::uninit(); unsafe {
            check(native_copy_on_write_array_list_sdk_resident_iterator(self.0.as_reference(), output.as_mut_ptr()))?;
            Ok(ResidentSnapshot(SharedReference::from_owned(output.assume_init())))
        }
    }
    /// # Safety
    /// Every actual payload was issued by the constructor's Send+Sync callback
    /// family. Original dynamic fields are admitted before the store; original
    /// old snapshot/source stay live through retirement and this API RETURN.
    pub unsafe fn add(&self, value: Option<&ResidentObjectValue>) -> Result<bool, CallbackFailure> {
        let mut added = false;
        check(native_copy_on_write_array_list_sdk_resident_add(self.0.as_reference(),
            value.map_or(std::ptr::null(), |value| value.as_reference()), value.map_or(0, |value| value.identity),
            &mut added))?;
        Ok(added)
    }
    /// # Safety
    /// Same constructor-issued inherited-Object identity family. Holds all old
    /// callback/source obligations; removal does not invalidate previous loans.
    pub unsafe fn remove_default_object(&self, value: Option<&ResidentObjectValue>) -> Result<bool, CallbackFailure> {
        let mut removed = false;
        check(native_copy_on_write_array_list_sdk_resident_remove(self.0.as_reference(),
            value.map_or(std::ptr::null(), |value| value.as_reference()), value.map_or(0, |value| value.identity), &mut removed))?;
        Ok(removed)
    }
}
impl ResidentSnapshot {
    /// Borrow the SAME Core iterator's opaque lease, retaining its whole old
    /// array and independent element code. Cloning it does not recapture the
    /// current list or create another iterator/cursor.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }

    /// None is exhaustion; Some(None) is a real original null element. Cursor
    /// advances before receive. Actual business init runs after this API RETURN.
    pub fn next_slot(&self) -> Result<Option<Option<ResidentObjectValue>>, CallbackFailure> {
        let mut output = None; let mut present = false;
        unsafe {
            check(native_copy_on_write_array_list_sdk_resident_step(self.0.as_reference(),
                (&mut output as *mut Option<ResidentObjectValue>).cast(), receive_resident, &mut present))?;
        }
        Ok(if present { Some(output) } else { None })
    }
}
// API: M:java.util.Iterator#hasNext(), M:java.util.Iterator#next()
unsafe extern "C" fn receive_resident(output: *mut c_void, object: *const Reference, identity: usize) {
    *output.cast::<Option<ResidentObjectValue>>() = object.as_ref().map(|object|
        ResidentObjectValue::from_reference(object, identity));
}
extern "C" {
    fn native_copy_on_write_array_list_sdk_resident_new(output: *mut Reference) -> *mut c_void;
    fn native_copy_on_write_array_list_sdk_resident_iterator(value: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_copy_on_write_array_list_sdk_resident_step(value: *const Reference, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference, usize), present: *mut bool) -> *mut c_void;
    fn native_copy_on_write_array_list_sdk_resident_add(value: *const Reference, object: *const Reference,
        identity: usize,  out: *mut bool) -> *mut c_void;
    fn native_copy_on_write_array_list_sdk_resident_remove(value: *const Reference, object: *const Reference,
        identity: usize, out: *mut bool) -> *mut c_void;
}
