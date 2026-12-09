// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/SliceSpec.java
// Copyright 2017 The Android Open Source Project

//! android.app.slice.SliceSpec, retaining the original String units and Parcelable body.

#[cfg(not(native_framework_libcore))]
extern crate self as native_slice_spec;

use binder::binder_impl::BorrowedParcel;
use native_binder_death::{failure::status_to_callback_failure, proxy};
use native_bundle_object_client::{ParcelResult, Parcelable, ParcelableOps, ParcelableReference, Text};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::Arc};

/// Declaring name used by Parcel.writeParcelable and readParcelable.
pub const CLASS_NAME: &str = "android.app.slice.SliceSpec";

/// The original String and revision are immutable and shared by local callers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SliceSpec {
    kind: Option<Vec<u16>>,
    revision: i32,
}

impl SliceSpec {
    /// Original constructor retains the supplied type and revision.
    pub fn new(kind: Option<Vec<u16>>, revision: i32) -> Self {
        Self { kind, revision }
    }

    /// Original nullable type String as UTF-16 units.
    pub fn kind(&self) -> Option<&[u16]> { self.kind.as_deref() }

    /// Original version of this type.
    pub fn revision(&self) -> i32 { self.revision }

    /// A host can render a candidate of the same type at its revision or a lower one.
    pub fn can_render(&self, candidate: &Self) -> Result<bool, CallbackFailure> {
        let kind = self.kind().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(candidate.kind() == Some(kind) && self.revision >= candidate.revision)
    }

    /// Original CREATOR body, following the caller-owned presence or class header.
    pub fn read_from_parcel(input: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        // Java Parcel.readString retains nullable String16 and every UTF-16 unit.
        let kind = proxy::read_string16_original(input)?;
        let revision = proxy::read_int(input);
        Ok(Self { kind, revision })
    }

    /// Original writeToParcel body.
    pub fn write_to_parcel(&self, output: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        proxy::write_string16(output, self.kind())
            .and_then(|()| proxy::write_int(output, self.revision))
            .map_err(status_to_callback_failure)
    }

    /// The sealed declaring owner is the issuer of this capability. Local transport
    /// retains the same object; a remote read allocates the receiver's original value.
    pub fn into_parcelable(self: Arc<Self>) -> Parcelable {
        unsafe {
            Parcelable::from_owned(ParcelableReference {
                object: Arc::into_raw(self).cast(),
                operations: &OPERATIONS,
            })
        }
    }

    /// Retains the same SliceSpec if its live object was issued by this class.
    pub fn from_parcelable(value: &Parcelable) -> Option<Arc<Self>> {
        let reference = value.as_borrowed();
        if !ptr::eq(reference.operations, &OPERATIONS) {
            return None;
        }
        let object = reference.object.cast::<Self>();
        unsafe {
            Arc::increment_strong_count(object);
            Some(Arc::from_raw(object))
        }
    }
}

/// Reads getters from the original SliceSpec referenced by a typed Parcelable.
/// # Safety
/// The reference is live for the call. The receiver must consume the borrowed
/// UTF-16 units synchronously and write only into its prepared result storage.
// API: M:android.app.slice.SliceSpec#getType(), M:android.app.slice.SliceSpec#getRevision()
#[no_mangle]
pub unsafe extern "C" fn native_slice_spec_sdk_read(
    value: *const ParcelableReference,
    output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, i32),
) -> bool {
    let Some(value) = value.as_ref() else { return false; };
    if value.object.is_null() || !ptr::eq(value.operations, &OPERATIONS) {
        return false;
    }
    let spec = &*value.object.cast::<SliceSpec>();
    let (text, length) = spec.kind().map_or((ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    receive(output, text, length, spec.revision());
    true
}

static OPERATIONS: ParcelableOps = ParcelableOps {
    clone_reference,
    release,
    class_name,
    write,
    describe_contents,
};

// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn clone_reference(object: *const c_void) -> *const c_void {
    Arc::<SliceSpec>::increment_strong_count(object.cast());
    object
}

// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn release(object: *const c_void) {
    Arc::<SliceSpec>::decrement_strong_count(object.cast());
}

// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn class_name(_: *const c_void) -> Text {
    Text { data: CLASS_NAME.as_ptr(), length: CLASS_NAME.len() }
}

// API: M:android.app.slice.SliceSpec#describeContents()
unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }

// API: M:android.app.slice.SliceSpec#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(object: *const c_void, raw: *mut c_void, _: i32) -> ParcelResult {
    let Some(mut output) = BorrowedParcel::from_raw(raw.cast()) else {
        return ParcelResult { status: binder::StatusCode::BAD_VALUE as i32, failure: ptr::null_mut() };
    };
    match (*object.cast::<SliceSpec>()).write_to_parcel(&mut output) {
        Ok(()) => ParcelResult::success(),
        Err(original) => ParcelResult { status: 0, failure: original.into_owned_handle() },
    }
}
