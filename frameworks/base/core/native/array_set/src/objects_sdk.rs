// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! Stateless API SDK for the same Framework ArraySet of actual resident objects.
#[path = "object_abi.rs"]
mod abi;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit, sync::Arc};

/// Same actual object and image lease, not a listener facet/wrapper identity.
pub struct ObjectValue(abi::Value);
impl ObjectValue {
    /// Issues the actual Arc allocation with typed retain/release operations.
    /// # Safety
    /// This reached Android class inherits Object.equals/hashCode unchanged;
    /// original_hash is this same instance's original Object hash, generated
    /// by its real owner slot; an address or per-insertion ID is not a hash.
    /// its complete original instance is this T allocation. code is independent
    /// image-only residency; the caller supplies the full outward field source.
    pub unsafe fn resident_arc<T: Send + Sync + 'static>(same: Arc<T>, original_hash: i32) -> Self {
        // API: M:android.util.ArraySet#add(E)
        unsafe extern "C" fn retain<T>(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<T>());
        }
        // API: M:android.util.ArraySet#add(E)
        unsafe extern "C" fn release<T>(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<T>()));
        }
        let identity = Arc::as_ptr(&same) as usize;
        Self(abi::Value {
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(same).cast(), retain::<T>, release::<T>,
            )) },
            identity,
            hash: original_hash,
            hash_code: None,
            equals: None,
        })
    }
    /// Retains the producer's SAME canonical original object/hash/equals.
    /// # Safety
    /// object is constructor-issued for this actual resident Send+Sync class,
    /// not an erased MAIN Rc. identity is its whole allocation (not a facade).
    /// Both thunks borrow object.data, preserve real failures and do not unwind.
    /// This reached WindowBounds class has pure original hash/equals, not
    /// arbitrary reentrant collection-mutating overrides. code is image-only.
    pub unsafe fn declared(
        object: &Reference,
        identity: usize,
        hash_code: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
        equals: unsafe extern "C" fn(*const c_void, *const Reference, *mut bool) -> *mut c_void,
    ) -> Self {
        Self(abi::Value {
            object: SharedReference::from_owned(object.clone()),
            identity,
            hash: 0,
            hash_code: Some(hash_code),
            equals: Some(equals),
        })
    }
    /// Same Android object allocation identity, independent of returned carriers.
    pub fn identity(&self) -> usize {
        self.0.identity
    }
    /// Same producer-issued original object, under the caller's field/queue root.
    pub fn as_reference(&self) -> &Reference {
        self.0.object.as_reference()
    }
}
impl Clone for ObjectValue {
    fn clone(&self) -> Self {
        Self(abi::Value {
            object: self.0.object.clone(),
            identity: self.0.identity,
            hash: self.0.hash,
            hash_code: self.0.hash_code,
            equals: self.0.equals,
        })
    }
}
/// Same independent Framework set; no APP membership array or set algorithm.
#[derive(Clone)]
pub struct ObjectSet(SharedReference);
impl ObjectSet {
    /// Original default constructor with genuinely empty membership.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut out = MaybeUninit::uninit();
        success(unsafe { native_array_set_sdk_new_objects(out.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(out.assume_init()) }))
    }
    /// Original add keeps the first equal object and returns false on duplicate.
    /// # Safety
    /// Original caller serializes this non-thread-safe Android set; all actual
    /// values belong to the resident default-Object family documented above.
    pub unsafe fn add(&self, value: Option<&ObjectValue>) -> Result<bool, CallbackFailure> {
        let mut out = false;
        success(native_array_set_sdk_add_object(
            self.0.as_reference(),
            value.map_or(std::ptr::null(), |v| &v.0),
            &mut out,
        ))?;
        Ok(out)
    }
    /// Original remove changes membership only, not queued/escaped old loans.
    /// # Safety
    /// Same original serialized/default-Object contract as add.
    pub unsafe fn remove(&self, value: Option<&ObjectValue>) -> Result<bool, CallbackFailure> {
        let mut out = false;
        success(native_array_set_sdk_remove_object(
            self.0.as_reference(),
            value.map_or(std::ptr::null(), |v| &v.0),
            &mut out,
        ))?;
        Ok(out)
    }
    /// Original contains invokes the actual query's current hash and equals.
    /// # Safety
    /// Original serialized set and declared/default object contracts above.
    pub unsafe fn contains(&self, value: Option<&ObjectValue>) -> Result<bool, CallbackFailure> {
        let mut out = false;
        success(native_array_set_sdk_contains_object(
            self.0.as_reference(),
            value.map_or(std::ptr::null(), |v| &v.0),
            &mut out,
        ))?;
        Ok(out)
    }
    /// Original Set.equals loop in Framework, not an APP membership algorithm.
    /// # Safety
    /// Both are this actual serialized Framework ArraySet object family.
    pub unsafe fn equals(&self, other: &Self) -> Result<bool, CallbackFailure> {
        let mut out = false;
        success(native_array_set_sdk_objects_equal(
            self.0.as_reference(), other.0.as_reference(), &mut out,
        ))?;
        Ok(out)
    }
    /// Same live membership size, not a cached listener count.
    pub fn size(&self) -> Result<i32, CallbackFailure> {
        let mut out = 0;
        success(unsafe { native_array_set_sdk_object_size(self.0.as_reference(), &mut out) })?;
        Ok(out)
    }
    /// Same indexed element in signed-hash/collision order. Real null stays null.
    /// # Safety
    /// Caller serializes size/index on this SAME set. This finite internal
    /// consumer supplies a valid index; no legacy invalid-index policy is chosen.
    pub unsafe fn value_at(&self, index: i32) -> Result<Option<ObjectValue>, CallbackFailure> {
        let mut present = false;
        let mut out = MaybeUninit::uninit();
        success(native_array_set_sdk_object_at(
            self.0.as_reference(),
            index,
            &mut present,
            out.as_mut_ptr(),
        ))?;
        Ok(present.then(|| ObjectValue(out.assume_init())))
    }
}
fn success(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(value) })
    }
}
extern "C" {
    fn native_array_set_sdk_new_objects(out: *mut Reference) -> *mut c_void;
    fn native_array_set_sdk_add_object(
        set: *const Reference,
        value: *const abi::Value,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_array_set_sdk_remove_object(
        set: *const Reference,
        value: *const abi::Value,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_array_set_sdk_contains_object(
        set: *const Reference,
        value: *const abi::Value,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_array_set_sdk_objects_equal(
        set: *const Reference,
        other: *const Reference,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_array_set_sdk_object_size(set: *const Reference, out: *mut i32) -> *mut c_void;
    fn native_array_set_sdk_object_at(
        set: *const Reference,
        index: i32,
        present: *mut bool,
        out: *mut abi::Value,
    ) -> *mut c_void;
}
