// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Parcelable.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original android/os/Parcelable.java declarations over each real Parcel/value owner.
//!
//! Holding table: this interface has no instance/static owned references. Each receiver and
//! Parcel is borrowed for its original synchronous call; a returned value/array is owned by
//! its declaring class's existing producer. No buffer, creator cache, type lookup or object
//! allocation is introduced here. The write/contents/stability IntDef annotations were SOURCE
//! only, so these integers receive no new runtime validation.
//!
//! ClassLoaderCreator's extra ClassLoader argument/dispatch is a retired VM mechanism. Its
//! ordinary Creator operations remain below; Native callers use the real declaring creator.
//! This declaration does not implement Parcel's separate class-name header or creator lookup.

/// Original writeToParcel return-value flag. Resource release remains in each actual writer.
pub const PARCELABLE_WRITE_RETURN_VALUE: i32 = 0x0001;
/// Original parent-managed duplicate-state flag; its meaning remains value-owner specific.
pub const PARCELABLE_ELIDE_DUPLICATES: i32 = 0x0002;
/// Original describeContents bit for flattened file descriptors.
pub const CONTENTS_FILE_DESCRIPTOR: i32 = 0x0001;
/// Original default stability, local to a compilation boundary.
pub const PARCELABLE_STABILITY_LOCAL: i32 = 0x0000;
/// Original system/vendor-stable parcelable declaration.
pub const PARCELABLE_STABILITY_VINTF: i32 = 0x0001;

/// The original Parcelable virtual calls. P is the caller's same actual Parcel view, never a
/// new serialization protocol. No Send/Sync or lifetime requirement is added to the receiver.
/// Existing Binder/AIDL body traits retain their own signatures; they are not Java flags,
/// describeContents or Creator implementations merely because their names resemble these.
pub trait Parcelable<P: ?Sized> {
    /// The actual declaring owner's failure carrier, preserving any original Throwable lease.
    type Error;
    /// Original virtual describeContents, including failures in a concrete override.
    fn describe_contents(&self) -> Result<i32, Self::Error>;
    /// Original default method. Overrides keep the actual owner's stability fact.
    fn get_stability(&self) -> Result<i32, Self::Error> {
        Ok(PARCELABLE_STABILITY_LOCAL)
    }
    /// Original virtual writeToParcel. Pass every flag bit unchanged and retain the same
    /// Parcel's committed prefix on failure; the interface adds no envelope or cleanup.
    fn write_to_parcel(&self, destination: &mut P, flags: i32) -> Result<(), Self::Error>;
}

/// Original class-owned Creator operations. The actual declaration supplies its unchanged
/// value and nullable reference-array types, constructors and error/allocation behavior.
/// There is no default constructor, alternate issuer, global registry or fallback creator.
pub trait Creator<P: ?Sized> {
    /// The original created value, including a nullable result where that creator permits it.
    type Value;
    /// The declaring owner's existing nullable-element reference array representation.
    type Array;
    /// The actual creator's failure carrier, without text or status reconstruction here.
    type Error;
    /// Original createFromParcel on that same source; all reads/validation stay in the owner.
    fn create_from_parcel(&self, source: &mut P) -> Result<Self::Value, Self::Error>;
    /// Original newArray; the owner allocates size null slots with its original failures.
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error>;
}
