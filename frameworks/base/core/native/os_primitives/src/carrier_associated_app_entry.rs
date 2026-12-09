// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/CarrierAssociatedAppEntry.java
//   Copyright (C) 2020 The Android Open Source Project

//! Complete core/java/android/os/CarrierAssociatedAppEntry.java.
//! Holding table: packageName / nullable owned immutable UTF-16 value / exact
//! constructor or readString value, getter lends it / instance end; CREATOR /
//! immutable static / process lifetime; Parcel / external borrow / original
//! helper and cursor / call end. This typed string-value API does not claim a
//! separate java.lang.String object identity, and owns no SystemConfig state.
use crate::native_parcel_value_io::{Read, Write};

/// Original immutable carrier-associated application entry.
pub struct CarrierAssociatedAppEntry {
    package_name: Option<Vec<u16>>,
    added_in_sdk: i32,
}
impl CarrierAssociatedAppEntry {
    /// Original addedInSdk sentinel; other negative values are accepted too.
    pub const SDK_UNSPECIFIED: i32 = -1;
    /// Original constructor accepts nullable, empty and malformed UTF-16 names.
    pub fn new(package_name: Option<Vec<u16>>, added_in_sdk: i32) -> Self {
        Self {
            package_name,
            added_in_sdk,
        }
    }
    /// Original public Parcel constructor: readString (and its helper failure)
    /// finishes before readInt; no validation or second wire envelope is added.
    pub fn from_parcel(parcel: &mut impl Read) -> binder::Result<Self> {
        let package_name = parcel.read_string()?;
        let added_in_sdk = parcel.read_int();
        Ok(Self {
            package_name,
            added_in_sdk,
        })
    }
    /// Original final packageName field, lent from this immutable same entry.
    pub fn package_name(&self) -> Option<&[u16]> {
        self.package_name.as_deref()
    }
    /// Original final addedInSdk field; no SDK filtering is performed here.
    pub fn added_in_sdk(&self) -> i32 {
        self.added_in_sdk
    }
    /// Original describeContents: no descriptor is present.
    pub fn describe_contents(&self) -> i32 {
        0
    }
    /// Original writeString then writeInt; flags are ignored. The same real
    /// ReadWriteHelper is used, and its original failure/prefix is retained.
    pub fn write_to_parcel(&self, parcel: &mut impl Write, _flags: i32) -> binder::Result<()> {
        parcel.write_string(self.package_name.as_deref())?;
        parcel.write_int(self.added_in_sdk)
    }
}
/// Original Creator implementation, without a public issuer constructor.
pub struct Creator {
    _identity: u8,
}
/// Original process-lifetime CREATOR.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Original creator invokes the public Parcel constructor directly.
    pub fn create_from_parcel(
        &self,
        parcel: &mut impl Read,
    ) -> binder::Result<CarrierAssociatedAppEntry> {
        CarrierAssociatedAppEntry::from_parcel(parcel)
    }
    /// Original reference array: null slots, negative size exception, then allocation.
    pub fn new_array(&self, size: i32) -> binder::Result<Vec<Option<CarrierAssociatedAppEntry>>> {
        crate::native_os_primitives::value_support::new_array(size)
    }
}
