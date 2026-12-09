// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! Stateless original ArraySet(Collection) SDK for the reached Rect callback.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
mod objects_sdk;
pub use objects_sdk::{ObjectSet, ObjectValue};

/// Original selected Collection<String> object loan, not a copied collection.
/// Its allocating owner supplies toArray's synchronous immutable String loans.
#[repr(C)]
#[derive(Clone)]
pub struct StringCollection {
    /// Same original Set/collection allocation and its resident owner lease.
    object: SharedReference,
    /// Original toArray/copy read; false from the receiver reports allocation
    /// failure. No receiver call or final foreign release occurs under storage locks.
    copy_strings: unsafe extern "C" fn(
        *const c_void,
        *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> bool,
    ) -> *mut c_void,
    /// Original Collection.size, evaluated before constructor capacity allocation.
    size: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    /// Original live iterator; success transfers one complete owned descriptor.
    open_iterator: unsafe extern "C" fn(*const c_void, *mut StringIterator) -> *mut c_void,
}
/// One synchronous nullable UTF-16 value loan. The producer retains its actual
/// element through the callback's failing return; a failure pointer transfers
/// that SAME CallbackFailure, rather than converting it to an allocation error.
pub type StringReceive = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
/// object / external hold / same live iterator and its original collection / last iterator handle.
/// Function pointers belong to that actual iterator's allocating owner.
#[repr(C)]
#[derive(Clone)]
pub struct StringIterator {
    /// Same actual iterator allocation and code/data hold.
    object: Reference,
    /// Original Iterator.hasNext; only a successful call writes output.
    has_next: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original Iterator.next; null is an element, not an end marker.
    next: unsafe extern "C" fn(*const c_void, *mut c_void, StringReceive) -> *mut c_void,
}
fn completed(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
impl StringIterator {
    /// Binds the allocating owner's actual live iterator and its two operations.
    /// # Safety
    /// Both callbacks interpret exactly object.data, whose retained allocation
    /// and callback code remain live through every cloned handle and call RETURN.
    /// Reference retention and both operations support concurrent cloned handles
    /// on every thread permitted by Reference; aliases use the owner's same locks.
    /// Success initializes output or synchronously delivers exactly one nullable
    /// element; next forwards receiver failure unchanged after its data loans end.
    pub unsafe fn from_parts(
        object: Reference,
        has_next: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
        next: unsafe extern "C" fn(*const c_void, *mut c_void, StringReceive) -> *mut c_void,
    ) -> Self {
        Self { object, has_next, next }
    }
    /// Immutable loan of the same actual iterator, without its dispatch binding.
    pub fn as_reference(&self) -> &Reference { &self.object }
    /// Advances the original iterator and synchronously receives its value loan.
    /// The producing owner finishes data loans before invoking the receiver.
    /// # Safety
    /// context is valid for receive through RETURN. receive may use its String
    /// loan only synchronously and transfers one owned CF on failure; it must
    /// not unwind across this C callback boundary or escape the borrowed value.
    pub unsafe fn next_with(
        &self, context: *mut c_void, receive: StringReceive,
    ) -> Result<(), CallbackFailure> {
        completed((self.next)(self.object.as_ptr(), context, receive))
    }
    /// Calls the live iterator, preserving its original failure.
    pub fn has_next(&self) -> Result<bool, CallbackFailure> {
        let mut value = false;
        completed(unsafe { (self.has_next)(self.object.as_ptr(), &mut value) })?;
        Ok(value)
    }
    /// Receives the next nullable String's UTF-16 VALUE. This existing value
    /// channel does not construct or claim a java.lang.String object identity.
    pub fn next(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: M:java.util.Iterator#next()
        unsafe extern "C" fn receive(
            context: *mut c_void,
            units: *const u16,
            length: usize,
            present: bool,
        ) -> *mut c_void {
            let result = (|| {
                let value = if present {
                    let mut value = Vec::new();
                    value
                        .try_reserve_exact(length)
                        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    if length != 0 {
                        value.extend_from_slice(std::slice::from_raw_parts(units, length));
                    }
                    Some(value)
                } else {
                    None
                };
                *context.cast::<Option<Option<Vec<u16>>>>() = Some(value);
                Ok::<_, CallbackFailure>(())
            })();
            result
                .err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let mut output = None;
        unsafe {
            self.next_with(
                (&mut output as *mut Option<Option<Vec<u16>>>).cast(),
                receive,
            )
        }?;
        output.ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "String iterator success did not deliver its element",
            ))
        })
    }
}
impl StringCollection {
    /// Binds one actual collection to operations supplied by its allocating owner.
    /// # Safety
    /// Every callback interprets exactly object.data. The same allocation and
    /// resident code remain live through cloned handles and call RETURN. All
    /// operations/retains are safe for concurrent cloned handles on the
    /// threads permitted by Reference, using the original owner's same locks.
    /// Success initializes outputs, including a complete valid iterator. Receivers
    /// run synchronously after producer data loans end; CF ownership is transferred
    /// unchanged. The owner must satisfy these obligations for every safe call.
    pub unsafe fn from_parts(
        object: Reference,
        copy_strings: unsafe extern "C" fn(
            *const c_void, *mut c_void,
            unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> bool,
        ) -> *mut c_void,
        size: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
        open_iterator: unsafe extern "C" fn(*const c_void, *mut StringIterator) -> *mut c_void,
    ) -> Self {
        Self { object: SharedReference::from_owned(object), copy_strings, size, open_iterator }
    }
    /// Immutable loan of the same actual collection and its resident owner lease.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
    /// Same original Collection.size, before any iterator or element reads.
    pub fn size(&self) -> Result<i32, CallbackFailure> {
        let mut size = 0;
        completed(unsafe { (self.size)(self.object.as_ptr(), &mut size) })?;
        Ok(size)
    }
    /// Opens the original live iterator, retaining its actual owning collection.
    pub fn iterator(&self) -> Result<StringIterator, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        completed(unsafe { (self.open_iterator)(self.object.as_ptr(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original defensive element-array read used by the actual collection
    /// constructors. The retained source object is not mutated or replaced.
    pub fn copied_strings(&self) -> Result<Vec<Option<Vec<u16>>>, CallbackFailure> {
        // API: C:android.util.ArraySet#<init>(java.util.Collection<?extendsE>)
        unsafe extern "C" fn receive(
            context: *mut c_void,
            units: *const u16,
            length: usize,
            present: bool,
        ) -> bool {
            let output = &mut *context.cast::<Vec<Option<Vec<u16>>>>();
            if output.try_reserve(1).is_err() {
                return false;
            }
            let value = if present {
                let mut value = Vec::new();
                if value.try_reserve_exact(length).is_err() {
                    return false;
                }
                if length != 0 {
                    value.extend_from_slice(std::slice::from_raw_parts(units, length));
                }
                Some(value)
            } else {
                None
            };
            output.push(value);
            true
        }
        let mut output = Vec::new();
        let failure = unsafe {
            (self.copy_strings)(
                self.object.as_ptr(),
                (&mut output as *mut Vec<Option<Vec<u16>>>).cast(),
                receive,
            )
        };
        if failure.is_null() {
            Ok(output)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
/// Same Framework ArraySet<String>; never an APP-local set or preferences map.
#[derive(Clone)]
pub struct StringArraySet(StringCollection);
impl StringArraySet {
    /// Original ArraySet(Collection), including null collection -> empty set.
    pub fn from_collection(collection: Option<&StringCollection>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_array_set_sdk_new_string_collection(
                collection: *const StringCollection,
                output: *mut StringCollection,
            ) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_array_set_sdk_new_string_collection(
                collection.map_or(std::ptr::null(), |value| value),
                output.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(Self(unsafe { output.assume_init() }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original nullable String equality/hash insertion into this SAME set.
    pub fn add(&self, value: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_array_set_sdk_add_string(
                set: *const Reference,
                value: *const u16,
                length: usize,
                present: bool,
                output: *mut bool,
            ) -> *mut c_void;
        }
        let mut output = false;
        let failure = unsafe {
            native_array_set_sdk_add_string(
                self.0.object.as_reference(),
                value.map_or(std::ptr::null(), <[u16]>::as_ptr),
                value.map_or(0, <[u16]>::len),
                value.is_some(),
                &mut output,
            )
        };
        if failure.is_null() {
            Ok(output)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Borrow of the original collection for Editor.putStringSet's copy, at
    /// that Editor operation's actual original lock/copy point.
    pub fn as_collection(&self) -> &StringCollection {
        &self.0
    }
}

/// Same nullable-element collection delivered by the original Binder call.
#[derive(Clone)]
pub struct RectCollection(SharedReference);
impl RectCollection {
    /// Retains the original paired collection, without dereferencing its layout.
    /// # Safety
    /// value is the actual synchronous Reference loan from this callback producer.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self {
        Self(SharedReference::from_owned(value.clone()))
    }
}
/// Original set allocated in Framework at the actual new ArraySet<>(list).
#[derive(Clone)]
pub struct ArraySet(SharedReference);
impl ArraySet {
    /// Original zero-capacity constructor for this actual independent API object.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_array_set_sdk_new(output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original add at the TaskOrganizer's actual LocusId visibility replay.
    /// LocusId is the paired immutable TaskInfo value, not a display/task ID key.
    pub fn add_locus(&self, id: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        self.locus_call(id, native_array_set_sdk_add_locus)
    }
    /// Original remove of the same immutable LocusId, retaining null distinctions.
    pub fn remove_locus(&self, id: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        self.locus_call(id, native_array_set_sdk_remove_locus)
    }
    fn locus_call(
        &self,
        id: Option<&[u16]>,
        call: unsafe extern "C" fn(
            *const Reference,
            *const u16,
            usize,
            bool,
            *mut bool,
        ) -> *mut c_void,
    ) -> Result<bool, CallbackFailure> {
        let mut result = false;
        let failure = unsafe {
            call(
                self.0.as_reference(),
                id.map_or(std::ptr::null(), <[u16]>::as_ptr),
                id.map_or(0, <[u16]>::len),
                id.is_some(),
                &mut result,
            )
        };
        if failure.is_null() {
            Ok(result)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original null collection constructs an empty set; null members are retained.
    pub fn from_rect_collection(
        collection: Option<&RectCollection>,
    ) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_array_set_sdk_new_rect_collection(
                collection.map_or(std::ptr::null(), |value| value.0.as_reference()),
                output.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// The same original set allocation, for actual subsequent Set consumers.
    pub fn as_reference(&self) -> &Reference {
        self.0.as_reference()
    }
}
extern "C" {
    fn native_array_set_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_array_set_sdk_add_locus(
        set: *const Reference,
        id: *const u16,
        length: usize,
        present: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_array_set_sdk_remove_locus(
        set: *const Reference,
        id: *const u16,
        length: usize,
        present: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_array_set_sdk_new_rect_collection(
        collection: *const Reference,
        output: *mut Reference,
    ) -> *mut c_void;
}
