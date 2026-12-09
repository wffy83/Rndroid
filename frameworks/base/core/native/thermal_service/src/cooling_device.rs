// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/CoolingDevice.java
//   Copyright (c) 2019 The Android Open Source Project

//! Complete core/java/android/os/CoolingDevice.java in the same thermal value owner.
//! Holding table: name / immutable UTF-16 member / transferred at construction,
//! borrowed by getters and released with this value; Parcel / call-scoped loan /
//! same original storage/helper / call end; CREATOR / class-static / process lifetime.
//! No HAL state, cooling policy, String identity layer or service cache is added.
use crate::native_thermal_service_interface::value_support;
use binder::binder_impl::BorrowedParcel;
use crate::native_parcel_value_io::{Read, Write};

/// Original immutable cooling-device snapshot, distinct from the vendor HAL object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoolingDevice {
    value: i64,
    kind: i32,
    name: Vec<u16>,
}
impl CoolingDevice {
    /// Original CoolingType.FAN.
    pub const TYPE_FAN: i32 = 0;
    /// Original CoolingType.BATTERY.
    pub const TYPE_BATTERY: i32 = 1;
    /// Original CoolingType.CPU.
    pub const TYPE_CPU: i32 = 2;
    /// Original CoolingType.GPU.
    pub const TYPE_GPU: i32 = 3;
    /// Original CoolingType.MODEM.
    pub const TYPE_MODEM: i32 = 4;
    /// Original CoolingType.NPU.
    pub const TYPE_NPU: i32 = 5;
    /// Original CoolingType.COMPONENT.
    pub const TYPE_COMPONENT: i32 = 6;
    /// Original CoolingType.TPU.
    pub const TYPE_TPU: i32 = 7;
    /// Original CoolingType.POWER_AMPLIFIER.
    pub const TYPE_POWER_AMPLIFIER: i32 = 8;
    /// Original CoolingType.DISPLAY.
    pub const TYPE_DISPLAY: i32 = 9;
    /// Original CoolingType.SPEAKER.
    pub const TYPE_SPEAKER: i32 = 10;
    /// Original inclusive CoolingType range.
    pub fn is_valid_type(kind: i32) -> bool {
        (Self::TYPE_FAN..=Self::TYPE_SPEAKER).contains(&kind)
    }
    /// Original constructor checks type before name and imposes no value/range check.
    pub fn new(value: i64, kind: i32, name: Option<Vec<u16>>) -> binder::Result<Self> {
        if !Self::is_valid_type(kind) {
            return Err(value_support::invalid(Some("Invalid Type")));
        }
        let name = name
            .filter(|name| !name.is_empty())
            .ok_or_else(|| value_support::invalid(None))?;
        Ok(Self { value, kind, name })
    }
    /// Original getValue; the signed long is not narrowed or clamped.
    pub fn value(&self) -> i64 {
        self.value
    }
    /// Original getType.
    pub fn kind(&self) -> i32 {
        self.kind
    }
    /// Same immutable UTF-16 name field loan.
    pub fn name(&self) -> &[u16] {
        &self.name
    }
    /// Original equals; null/non-CoolingDevice is handled by typed dispatch.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| self == other)
    }
    /// Original String.hashCode then Long.hashCode and type, wrapping signed int.
    pub fn hash_code(&self) -> i32 {
        let long_hash = (self.value as u64 ^ ((self.value as u64) >> 32)) as i32;
        value_support::string_hash(&self.name)
            .wrapping_mul(31)
            .wrapping_add(long_hash)
            .wrapping_mul(31)
            .wrapping_add(self.kind)
    }
    /// Original text with its unmodified UTF-16 name, including isolated surrogates.
    /// Existing integer formatting allocates infallibly; the final UTF-16 allocation is fallible.
    pub fn to_string_native(&self) -> binder::Result<Vec<u16>> {
        value_support::named_string(
            &format!(
                "CoolingDevice{{mValue={}, mType={}, mName=",
                self.value, self.kind
            ),
            &self.name,
            "}",
        )
    }
    /// Original describeContents.
    pub fn describe_contents(&self) -> i32 {
        0
    }
    /// Original long/int/String body, ignoring flags and preserving a failed prefix.
    pub fn write_to_parcel(&self, parcel: &mut impl Write, _flags: i32) -> binder::Result<()> {
        parcel.write_long(self.value)?;
        parcel.write_int(self.kind)?;
        parcel.write_string(Some(&self.name))
    }
    /// Existing service Binder writer, sharing the same writeToParcel body.
    pub fn write(&self, parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        self.write_to_parcel(parcel, 0)
    }
}
/// Original Parcelable.Creator<CoolingDevice>.
pub struct Creator {
    _identity: u8,
}
/// Original process-lifetime CREATOR.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// All three reads complete before original constructor validation.
    pub fn create_from_parcel(&self, parcel: &mut impl Read) -> binder::Result<CoolingDevice> {
        let value = parcel.read_long();
        let kind = parcel.read_int();
        let name = parcel.read_string()?;
        CoolingDevice::new(value, kind, name)
    }
    /// Original nullable-slot array allocation and negative-size exception.
    pub fn new_array(&self, size: i32) -> binder::Result<Vec<Option<CoolingDevice>>> {
        value_support::new_array(size)
    }
}
