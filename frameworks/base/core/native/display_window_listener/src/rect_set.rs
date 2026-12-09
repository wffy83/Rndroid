// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Rect/List projection at the original display-window callback owner. All Set
//! algorithms, physical buffers and class caches remain in native_array_set.
use super::{lock, CallbackFailure, Reference};
use crate::native_array_set::ArraySet;
use crate::native_window_session_client::{KeepClearRect, KeepClearRectList};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};

/// elements / member / same physical ArraySet storage and original mutable Rect objects / removal or owner end.
pub struct RectArraySet {
    elements: ArraySet<Mutex<crate::native_rect::Rect>>,
}
fn rect_hash(value: &Mutex<crate::native_rect::Rect>) -> Result<i32, CallbackFailure> {
    let v = *lock(value);
    Ok(v.left
        .wrapping_mul(31)
        .wrapping_add(v.top)
        .wrapping_mul(31)
        .wrapping_add(v.right)
        .wrapping_mul(31)
        .wrapping_add(v.bottom))
}
fn rect_equals(
    a: &Mutex<crate::native_rect::Rect>,
    b: Option<&Mutex<crate::native_rect::Rect>>,
) -> Result<bool, CallbackFailure> {
    let Some(b) = b else { return Ok(false) };
    if std::ptr::eq(a, b) {
        return Ok(true);
    }
    let a = *lock(a);
    let b = *lock(b);
    Ok(a == b)
}
impl RectArraySet {
    /// Original default constructor.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            elements: ArraySet::new(rect_hash, rect_equals),
        })
    }
    /// Original nullable Collection constructor: size/capacity precede live iterator.
    pub fn from_collection(
        collection: Option<&KeepClearRectList>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let set = Self::new();
        if let Some(collection) = collection {
            set.elements.ensure_capacity(collection.len() as i32)?;
            let mut it = collection.for_each_iterator();
            while let Some(value) = it.next_for_each()? {
                set.elements.add(value)?;
            }
        }
        Ok(set)
    }
    /// Original fallible add of the same mutable object.
    pub fn try_add(&self, value: Option<KeepClearRect>) -> Result<bool, CallbackFailure> {
        self.elements.add(value)
    }
    /// Original same-family Set.equals.
    pub fn equals(&self, other: &Self) -> Result<bool, CallbackFailure> {
        self.elements.equals_with(
            std::ptr::eq(self, other),
            || Ok(other.elements.size()),
            |v| other.elements.contains(v),
        )
    }
    /// Original current mutable Rect hash/equals.
    pub fn contains(&self, value: Option<&KeepClearRect>) -> Result<bool, CallbackFailure> {
        self.elements.contains(value)
    }
    /// Independent toArray membership retaining the same Rect objects.
    pub fn elements(&self) -> Result<Vec<Option<KeepClearRect>>, CallbackFailure> {
        self.elements.snapshot()
    }
    /// Same actual object at an occupied index.
    pub fn value_at(&self, index: i32) -> Result<Option<KeepClearRect>, CallbackFailure> {
        self.elements.value_at(index)
    }
    /// Original size.
    pub fn len(&self) -> usize {
        self.elements.size() as usize
    }
    /// Original isEmpty.
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
    /// Same original set allocation for its public constructor API.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.clone()).cast(),
            retain_set,
            release_set,
        ) }
    }
}

/// Same actual ArrayList/nullable Rect membership from the paired Binder call.
/// Only its representation is retained; cloning this projection retains the
/// original list's shared mutable allocation, not a collection snapshot.
pub fn collection_reference(collection: &KeepClearRectList) -> Reference {
    unsafe { Reference::from_class_parts(
        Arc::into_raw(Arc::new(collection.clone())).cast(),
        retain_collection,
        release_collection, COLLECTION_REFERENCE_CLASS.identity()) }
}
unsafe fn collection_from_reference(
    reference: &Reference,
) -> Result<Arc<KeepClearRectList>, CallbackFailure> {
    if !reference.has_class(COLLECTION_REFERENCE_CLASS.identity())
    {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ArraySet Collection has another allocating issuer",
        )));
    }
    retain_collection(reference.as_ptr());
    Ok(Arc::from_raw(reference.as_ptr().cast()))
}
// API: M:android.view.IDisplayWindowListener#onKeepClearAreasChanged(int,java.util.List,java.util.List)
unsafe extern "C" fn retain_collection(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<KeepClearRectList>());
}
// API: M:android.view.IDisplayWindowListener#onKeepClearAreasChanged(int,java.util.List,java.util.List)
unsafe extern "C" fn release_collection(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<KeepClearRectList>()));
}
// API: C:android.util.ArraySet#<init>(java.util.Collection<?extendsE>)
unsafe extern "C" fn retain_set(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RectArraySet>());
}
// API: C:android.util.ArraySet#<init>(java.util.Collection<?extendsE>)
unsafe extern "C" fn release_set(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RectArraySet>()));
}
/// Actual reached constructor at the original Shell runnable, not Binder-thread conversion.
/// # Safety
/// collection is a live paired list Reference or null; output is writable uninitialized storage.
// API: C:android.util.ArraySet#<init>(java.util.Collection<?extendsE>)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_new_rect_collection(
    collection: *const Reference,
    output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let collection = collection
            .as_ref()
            .map(|value| unsafe { collection_from_reference(value) })
            .transpose()?;
        let set = RectArraySet::from_collection(collection.as_deref())?;
        output.write(set.as_reference());
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static COLLECTION_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
