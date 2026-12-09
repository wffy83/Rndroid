// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original MAIN HashSet object APIs. The one backing map and its
//! original iterator stay in CoreOj; no APP collection algorithm is included.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_hash_map_sdk::ObjectKey;
use std::{ffi::c_void, marker::PhantomData, mem::{MaybeUninit, ManuallyDrop}, rc::Rc};
/// MAIN-only SDK reference to the original Core HashSet.
#[derive(Clone)]
pub struct MainHashSet { object: Reference, _main: PhantomData<Rc<()>> }
/// MAIN-only reference to the original backing-map iterator.
pub struct Iterator { object: Reference, _main: PhantomData<Rc<()>> }
/// Nullable original element loan, releasing its object before independent code.
pub struct ObjectLoan { object: Option<ManuallyDrop<Reference>>,  _main: PhantomData<Rc<()>> }
impl ObjectLoan {
    /// Borrows the original element reference, or `None` for a null element.
    pub fn as_reference(&self) -> Option<&Reference> { self.object.as_deref() } }
impl Drop for ObjectLoan { fn drop(&mut self) { if let Some(object) = &mut self.object { unsafe { ManuallyDrop::drop(object) }; }  } }
impl MainHashSet {
    /// Constructs the original empty Core set without a second client-side map.
    pub fn new() -> Result<Self, CallbackFailure> {
        extern "C" { fn native_hash_set_main_sdk_new(output: *mut Reference) -> *mut c_void; }
        unsafe { let mut output = MaybeUninit::uninit(); check(native_hash_set_main_sdk_new(output.as_mut_ptr()))?;
            Ok(Self { object: output.assume_init(), _main: PhantomData }) }
    }
    /// # Safety
    /// Actual MAIN key object/hash/equals/code. The declaring field source is
    /// independently prepared by the real containing View before this store.
    pub unsafe fn add(&self, key: Option<&ObjectKey>) -> Result<bool, CallbackFailure> { self.update(key, true) }
    /// # Safety
    /// Same original MAIN key/source through every removed object release RETURN.
    pub unsafe fn remove(&self, key: Option<&ObjectKey>) -> Result<bool, CallbackFailure> { self.update(key, false) }
    unsafe fn update(&self, key: Option<&ObjectKey>, add: bool) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_hash_set_main_sdk_update(value: *const Reference, key: *const ObjectKey, add: bool, output: *mut bool) -> *mut c_void; }
        let mut output = false; check(native_hash_set_main_sdk_update(&self.object, key.map_or(std::ptr::null(), |key| key), add, &mut output))?; Ok(output)
    }
    /// Returns the original backing-map iterator with its modification count.
    pub fn iterator(&self) -> Result<Iterator, CallbackFailure> {
        extern "C" { fn native_hash_set_main_sdk_iterator(value: *const Reference, output: *mut Reference) -> *mut c_void; }
        unsafe { let mut output = MaybeUninit::uninit(); check(native_hash_set_main_sdk_iterator(&self.object, output.as_mut_ptr()))?;
            Ok(Iterator { object: output.assume_init(), _main: PhantomData }) }
    }
}
extern "C" { fn native_hash_set_main_sdk_next(value: *const Reference, advance: bool, has: *mut bool, data: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void; }
// API: M:java.util.Iterator#next()
unsafe extern "C" fn collect(data: *mut c_void, object: *const Reference) {
    data.cast::<MaybeUninit<ObjectLoan>>().as_mut().expect("synchronous original collector").write(ObjectLoan {
        object: object.as_ref().cloned().map(ManuallyDrop::new),  _main: PhantomData });
}
impl Iterator {
    /// Tests whether the original iterator has another element without advancing.
    pub fn has_next(&self) -> Result<bool, CallbackFailure> {
        unsafe { let mut has = false; check(native_hash_set_main_sdk_next(&self.object, false, &mut has, std::ptr::null_mut(), collect))?; Ok(has) }
    }
    /// Advances the original iterator and returns its nullable element loan.
    pub fn next(&self) -> Result<ObjectLoan, CallbackFailure> {
        unsafe { let mut output = MaybeUninit::uninit(); let mut unused = false;
            check(native_hash_set_main_sdk_next(&self.object, true, &mut unused, (&mut output as *mut MaybeUninit<ObjectLoan>).cast(), collect))?;
            Ok(output.assume_init()) }
    }
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> { if value.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(value)) } }
