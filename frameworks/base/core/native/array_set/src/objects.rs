// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! Same original Framework ArraySet owner/storage, with the reached default
//! Object, pure WindowBounds and resident DisplayInfo/ActivityRecord profiles. Virtual calls run OUTSIDE the
//! short storage loan. No APP set, equality loop or copied mutable class fields.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "object_abi.rs"]
mod abi;
use super::{CallbackFailure, Reference};
use native_application_abi::SharedReference;
use std::{ffi::c_void, sync::Arc};

/// object / member / canonical same-object reference, never a copied object / last element loan.
/// hash_code / external call declaration / allocating image's original hash virtual / last object loan.
/// equals / external call declaration / allocating image's original equals virtual / last object loan.
/// Those declarations are permitted only for resident image code; they do not own another object graph.
struct Element {
    // Foreign object release completes before its independent optional code.
    object: SharedReference,
    identity: usize,
    hash: i32,
    hash_code: Option<abi::Hash>,
    equals: Option<abi::Equals>,
}
impl Element {
    fn borrowed(&self) -> Value<'_> {
        Value {
            object: &self.object,
            identity: self.identity,
            hash: self.hash,
            hash_code: self.hash_code,
            equals: self.equals,
        }
    }
    fn sdk_value(&self) -> Result<abi::Value, CallbackFailure> {
        Ok(abi::Value {
            object: self.object.clone(),
            identity: self.identity,
            hash: self.hash,
            hash_code: self.hash_code,
            equals: self.equals,
        })
    }
}
#[derive(Clone, Copy)]
struct Value<'a> {
    object: &'a SharedReference,
    identity: usize,
    hash: i32,
    hash_code: Option<abi::Hash>,
    equals: Option<abi::Equals>,
}
impl<'a> From<&'a abi::Value> for Value<'a> {
    fn from(value: &'a abi::Value) -> Self {
        Self {
            object: &value.object,
            identity: value.identity,
            hash: value.hash,
            hash_code: value.hash_code,
            equals: value.equals,
        }
    }
}
/// Same original ArraySet allocation, for finite permanent platform-owner values.
/// No APP SDK/reference is issued by this ordinary-Rust facet.
/// values / member / original physical ArraySet and its actual object references / removal or owner end.
pub struct ResidentObjects {
    values: super::ArraySet<Element>,
}
type Objects = ResidentObjects;
/// A retained same-element loan; it is not the original object's identity.
#[derive(Clone)]
pub struct ResidentValue(Arc<Element>);
impl ResidentValue {
    /// Declares the actual permanent platform object with its real virtuals.
    /// # Safety
    /// object is the constructor-issued SAME Send+Sync platform allocation;
    /// identity denotes that allocation, not this descriptor. Hash/equals and
    /// final release are permanently resident, pure, and do not mutate the set.
    /// Only resident Frame/Services owners are admitted here. APP captures/image
    /// code are NOT permitted through this finite facet.
    pub unsafe fn new(
        object: Reference,
        identity: usize,
        hash_code: abi::Hash,
        equals: abi::Equals,
    ) -> Self {
        Self(Arc::new(Element {
            object: SharedReference::from_owned(object),
            identity,
            hash: 0,
            hash_code: Some(hash_code),
            equals: Some(equals),
        }))
    }
    /// Same canonical object under the complete old toArray loan.
    pub fn as_reference(&self) -> &Reference {
        self.0.object.as_reference()
    }
}
impl ResidentObjects {
    /// Original zero-capacity constructor and SAME Objects allocation as SDK.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            values: super::ArraySet::new(element_hash, element_equals),
        })
    }
    /// Same original add algorithm, equality and first equal resident.
    /// # Safety
    /// Original owner monitor serializes this same set and the finite resident
    /// value's actual constructor/virtual/retirement contract holds.
    pub unsafe fn add(&self, value: Option<&ResidentValue>) -> Result<bool, CallbackFailure> {
        add(self, value.map(|value| value.0.borrowed()))
    }
    /// Original size over this same live set.
    pub fn size(&self) -> i32 {
        self.values.size()
    }
    /// Original size == 0, without a membership copy.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
    /// Original contains using the same actual hash/equality and occupied arrays.
    /// # Safety
    /// Same original serialized resident object family as add.
    pub unsafe fn contains(&self, value: Option<&ResidentValue>) -> Result<bool, CallbackFailure> {
        contains(self, value.map(|value| value.0.borrowed()))
    }
    /// Original remove, sharing the SDK operation and retiring outside storage.
    /// # Safety
    /// Same original serialized resident object family as add.
    pub unsafe fn remove(&self, value: Option<&ResidentValue>) -> Result<bool, CallbackFailure> {
        remove_entry(self, value.map(|value| value.0.borrowed()))
    }
    /// Original clear replaces the occupied backing arrays. Final element/source
    /// retirement occurs after the short set-field guard has returned.
    pub fn clear(&self) {
        super::native_value(self.values.clear());
    }
    /// Same original current valueAt, including null and original bounds failure.
    pub fn value_at(&self, index: i32) -> Result<Option<ResidentValue>, CallbackFailure> {
        at(self, index).map(|value| value.map(ResidentValue))
    }
    /// Original ArraySet.toString, with the consumer's same-object toString call
    /// outside set storage. This is a synchronous platform reader, not an APP ABI.
    /// The old element/source stays admitted through formatter and append failure.
    pub fn to_string_original(
        &self,
        text: &mut dyn FnMut(Option<&ResidentValue>) -> Result<Vec<u16>, CallbackFailure>,
    ) -> Result<Arc<Vec<u16>>, CallbackFailure> {
        self.values.to_string_with(
            |v| v.identity == self as *const Self as usize,
            |v| {
                let value = v.map(|v| ResidentValue(v.clone()));
                text(value.as_ref()).map(Some)
            },
        )
    }
    /// Original ArraySet.toArray: retain the whole same old hash-ordered array
    /// before its consumer starts conversions/null checks. No foreign retain,
    /// virtual call or release occurs under the short storage guard.
    pub fn to_array(&self) -> Result<Vec<Option<ResidentValue>>, CallbackFailure> {
        Ok(self
            .values
            .snapshot()?
            .into_iter()
            .map(|v| v.map(ResidentValue))
            .collect())
    }
}
unsafe fn owner<'a>(set: *const Reference) -> Result<&'a Objects, CallbackFailure> {
    let set = set
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !set.has_class(REFERENCE_CLASS.identity())
    {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ArraySet Object family has another original constructor issuer",
        )));
    }
    Ok(&*set.as_ptr().cast::<Objects>())
}
fn element_hash(value: &Element) -> Result<i32, CallbackFailure> {
    let Some(call) = value.hash_code else {
        return Ok(value.hash);
    };
    let mut output = 0;
    let error = unsafe { call(value.object.as_ptr(), &mut output) };
    if error.is_null() {
        Ok(output)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
fn element_equals(query: &Element, candidate: Option<&Element>) -> Result<bool, CallbackFailure> {
    // indexOf invokes the query's true equals even for the same reference.
    let Some(call) = query.equals else {
        return Ok(candidate.map_or(false, |v| query.identity == v.identity));
    };
    let mut output = false;
    let other = candidate.map_or(std::ptr::null(), |v| v.object.as_reference());
    let error = unsafe { call(query.object.as_ptr(), other, &mut output) };
    if error.is_null() {
        Ok(output)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
fn incoming(value: Option<Value<'_>>) -> Option<Arc<Element>> {
    value.map(|v| {
        Arc::new(Element {
            object: v.object.clone(),
            identity: v.identity,
            hash: v.hash,
            hash_code: v.hash_code,
            equals: v.equals,
        })
    })
}
fn contains(owner: &Objects, value: Option<Value<'_>>) -> Result<bool, CallbackFailure> {
    owner.values.contains(incoming(value).as_ref())
}
fn at(owner: &Objects, index: i32) -> Result<Option<Arc<Element>>, CallbackFailure> {
    owner.values.value_at(index)
}
// API: C:android.util.ArraySet#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Objects>());
}
// API: C:android.util.ArraySet#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Objects>()));
}
/// Original independent default constructor for the actual object element family.
/// # Safety
/// out receives exactly one owned same-Framework ArraySet reference.
// API: C:android.util.ArraySet#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_new_objects(out: *mut Reference) -> *mut c_void {
    let value = Objects::new();
    out.write(unsafe { Reference::from_class_parts(
        Arc::into_raw(value).cast(),
        retain,
        release, REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// Original add, preserving duplicates, original old-size check and OOME prefix.
/// # Safety
/// Same serialized resident declared/default object family and writable output.
// API: M:android.util.ArraySet#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_add_object(
    set: *const Reference,
    value: *const abi::Value,
    out: *mut bool,
) -> *mut c_void {
    let result = (|| {
        out.write(add(owner(set)?, value.as_ref().map(Value::from))?);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn add(owner: &Objects, value: Option<Value<'_>>) -> Result<bool, CallbackFailure> {
    owner.values.add(incoming(value))
}
fn remove_entry(owner: &Objects, value: Option<Value<'_>>) -> Result<bool, CallbackFailure> {
    owner.values.remove(incoming(value).as_ref())
}

/// Original remove changes only membership; independent old loans remain valid.
/// # Safety
/// Same original serialized resident object family and nullable value.
// API: M:android.util.ArraySet#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_remove_object(
    set: *const Reference,
    value: *const abi::Value,
    out: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let removed = remove_entry(owner(set)?, value.as_ref().map(Value::from))?;
        out.write(removed);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original contains with current real hash and original pure equals.
/// # Safety
/// Same original serialized resident object family.
// API: M:android.util.ArraySet#contains(Object)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_contains_object(
    set: *const Reference,
    value: *const abi::Value,
    out: *mut bool,
) -> *mut c_void {
    let result = (|| {
        out.write(contains(owner(set)?, value.as_ref().map(Value::from))?);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original Set.equals for these two actual same-family Set objects.
/// # Safety
/// Same original serialized ArraySets; no arbitrary Set implementation is forged.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_objects_equal(
    set: *const Reference,
    other: *const Reference,
    out: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let this = owner(set)?;
        if other.is_null() {
            out.write(false);
            return Ok(());
        }
        let other = owner(other)?;
        out.write(this.values.equals_with(
            std::ptr::eq(this, other),
            || Ok(other.size()),
            |value| other.values.contains(value),
        )?);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original same set size.
/// # Safety
/// Same valid allocating issuer and writable output.
// API: M:android.util.ArraySet#size()
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_object_size(
    set: *const Reference,
    out: *mut i32,
) -> *mut c_void {
    match owner(set) {
        Ok(owner) => {
            out.write(owner.size());
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
/// Original same occupied valueAt. Caller supplies its valid live index.
/// # Safety
/// Serialized valid-index SDK contract; output only initialized for nonnull.
// API: M:android.util.ArraySet#valueAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_object_at(
    set: *const Reference,
    index: i32,
    present: *mut bool,
    out: *mut abi::Value,
) -> *mut c_void {
    let result = (|| {
        let value = at(owner(set)?, index)?;
        present.write(value.is_some());
        if let Some(value) = value {
            out.write(value.sdk_value()?);
        }
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

pub(super) fn builder_failure(
    error: native_core_oj::native_string_builder::Error,
) -> CallbackFailure {
    use native_core_oj::native_string_builder::Error;
    let units = |text: String| text.to_utf16_vec();
    match error {
        Error::Allocation(message) => native_throwable_sdk::out_of_memory_message(
            message
                .as_ref()
                .map(|value| units(value.clone()))
                .as_deref(),
        ),
        Error::StringBounds(message) => {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&units(message)))
        }
        Error::Bounds(message) => {
            native_throwable_sdk::index_out_of_bounds_message(Some(&units(message)))
        }
        Error::NegativeSize(size) => {
            native_throwable_sdk::negative_array_size_message(Some(&units(size.to_string())))
        }
        Error::ArrayBounds { length, index } => {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(&units(format!(
                "length={length}; index={index}"
            ))))
        }
    }
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
