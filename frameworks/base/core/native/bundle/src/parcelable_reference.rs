// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Bundle.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless lifetime operations for original Parcelable references. There is no registry,
//! creator cache or class state here; every call returns to the original Parcelable owner.
use native_bundle_object_abi::{ParcelableReference, ParcelResult};
use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::AsNative;

/// One owned reference. Neither copying a Bundle nor passing it locally copies this object.
pub struct Parcelable(ParcelableReference);
// Producers provide cross-thread-safe reference operations; mutable methods retain their
// own original Android synchronization rather than a new generic Parcelable mutex.
unsafe impl Send for Parcelable {}
unsafe impl Sync for Parcelable {}
impl Parcelable {
    /// # Safety
    /// Transfers one live non-null reference. Operations remain valid for all its clones and
    /// obey the ABI's original-owner, no-unwind and cross-thread lifetime contracts.
    pub unsafe fn from_owned(reference: ParcelableReference) -> Self {
        assert!(!reference.object.is_null() && !reference.operations.is_null());
        Self(reference)
    }
    /// Borrows this owned reference; the receiver must clone it before retaining it.
    pub fn as_borrowed(&self) -> ParcelableReference { self.0 }
    /// Same two borrowed capabilities through the synchronous Content argument view.
    pub fn as_reference(&self) -> &ParcelableReference { &self.0 }
    /// # Safety
    /// The producer's original non-null object and operations are live through return.
    pub unsafe fn retain(reference: &ParcelableReference) -> Self {
        Self::from_owned(ParcelableReference {
            object: ((*reference.operations).clone_reference)(reference.object),
            operations: reference.operations,
        })
    }
    /// Transfers this reference without serialization or another reference count change.
    pub fn into_owned(self) -> ParcelableReference {
        let reference = self.0;
        std::mem::forget(self);
        reference
    }
    /// Original class-owner metadata; not a typed Bundle getter or a class-loader surrogate.
    pub fn class_name(&self) -> &str {
        let text = unsafe { ((*self.0.operations).class_name)(self.0.object) };
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(text.data, text.length)) }
    }
    /// Calls the original owner on the current thread and transfers any original exception.
    pub fn write(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> ParcelResult {
        unsafe { ((*self.0.operations).write)(self.0.object, parcel.as_native_mut().cast(), flags) }
    }
}
impl Clone for Parcelable {
    fn clone(&self) -> Self {
        unsafe { Self::retain(&self.0) }
    }
}
impl std::fmt::Debug for Parcelable {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("Parcelable").field("class", &self.class_name()).finish_non_exhaustive()
    }
}
impl PartialEq for Parcelable {
    fn eq(&self, other: &Self) -> bool {
        self.0.object == other.0.object && self.0.operations == other.0.operations
    }
}
impl Drop for Parcelable {
    fn drop(&mut self) { unsafe { ((*self.0.operations).release)(self.0.object); } }
}
