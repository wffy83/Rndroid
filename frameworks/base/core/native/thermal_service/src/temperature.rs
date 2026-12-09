// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Temperature.java
//   Copyright (c) 2017 The Android Open Source Project

//! Complete core/java/android/os/Temperature.java in the existing Framework owner.
//! Holding table: name / immutable UTF-16 member / transferred at construction,
//! borrowed by getters and released with this value; no service or HAL state.
//! Parcel / call-scoped external borrow / same storage and helper / call end.
//! CREATOR / immutable class-static / process lifetime. The existing typed name
//! API exposes UTF-16 values, not a new String Object identity representation.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;

use crate::native_thermal_service_interface::value_support;
use binder::binder_impl::BorrowedParcel;
use crate::native_parcel_value_io::{Read, Write};

/// Original immutable thermal measurement, without a second thermal authority.
#[derive(Clone, Debug)]
pub struct Temperature {
    value: f32,
    kind: i32,
    name: Vec<u16>,
    status: i32,
}
impl Temperature {
    /// Original ThrottlingSeverity.NONE.
    pub const THROTTLING_NONE: i32 = 0;
    /// Original ThrottlingSeverity.LIGHT.
    pub const THROTTLING_LIGHT: i32 = 1;
    /// Original ThrottlingSeverity.MODERATE.
    pub const THROTTLING_MODERATE: i32 = 2;
    /// Original ThrottlingSeverity.SEVERE.
    pub const THROTTLING_SEVERE: i32 = 3;
    /// Original ThrottlingSeverity.CRITICAL.
    pub const THROTTLING_CRITICAL: i32 = 4;
    /// Original ThrottlingSeverity.EMERGENCY.
    pub const THROTTLING_EMERGENCY: i32 = 5;
    /// Original ThrottlingSeverity.SHUTDOWN.
    pub const THROTTLING_SHUTDOWN: i32 = 6;
    /// Original TemperatureType.UNKNOWN.
    pub const TYPE_UNKNOWN: i32 = -1;
    /// Original TemperatureType.CPU.
    pub const TYPE_CPU: i32 = 0;
    /// Original TemperatureType.GPU.
    pub const TYPE_GPU: i32 = 1;
    /// Original TemperatureType.BATTERY.
    pub const TYPE_BATTERY: i32 = 2;
    /// Original TemperatureType.SKIN.
    pub const TYPE_SKIN: i32 = 3;
    /// Original TemperatureType.USB_PORT.
    pub const TYPE_USB_PORT: i32 = 4;
    /// Original TemperatureType.POWER_AMPLIFIER.
    pub const TYPE_POWER_AMPLIFIER: i32 = 5;
    /// Original TemperatureType.BCL_VOLTAGE.
    pub const TYPE_BCL_VOLTAGE: i32 = 6;
    /// Original TemperatureType.BCL_CURRENT.
    pub const TYPE_BCL_CURRENT: i32 = 7;
    /// Original TemperatureType.BCL_PERCENTAGE.
    pub const TYPE_BCL_PERCENTAGE: i32 = 8;
    /// Original TemperatureType.NPU.
    pub const TYPE_NPU: i32 = 9;
    /// Original TemperatureType.TPU.
    pub const TYPE_TPU: i32 = 10;
    /// Original TemperatureType.DISPLAY.
    pub const TYPE_DISPLAY: i32 = 11;
    /// Original TemperatureType.MODEM.
    pub const TYPE_MODEM: i32 = 12;
    /// Original TemperatureType.SOC.
    pub const TYPE_SOC: i32 = 13;
    /// Original inclusive TemperatureType range.
    pub fn is_valid_type(kind: i32) -> bool {
        (Self::TYPE_UNKNOWN..=Self::TYPE_SOC).contains(&kind)
    }
    /// Original inclusive ThrottlingSeverity range.
    pub fn is_valid_status(status: i32) -> bool {
        (Self::THROTTLING_NONE..=Self::THROTTLING_SHUTDOWN).contains(&status)
    }
    /// Original validation order: type, status, then non-null/nonempty name.
    /// Float NaN/infinity and whitespace-only names are accepted unchanged.
    pub fn new(value: f32, kind: i32, name: Option<Vec<u16>>, status: i32) -> binder::Result<Self> {
        if !Self::is_valid_type(kind) {
            return Err(value_support::invalid(Some("Invalid Type")));
        }
        if !Self::is_valid_status(status) {
            return Err(value_support::invalid(Some("Invalid Status")));
        }
        let name = name
            .filter(|name| !name.is_empty())
            .ok_or_else(|| value_support::invalid(None))?;
        Ok(Self {
            value,
            kind,
            name,
            status,
        })
    }
    /// Original getValue, including its unchanged float bits.
    pub fn value(&self) -> f32 {
        self.value
    }
    /// Original getType.
    pub fn kind(&self) -> i32 {
        self.kind
    }
    /// Original getName's same immutable UTF-16 field loan.
    pub fn name(&self) -> &[u16] {
        &self.name
    }
    /// Original getStatus.
    pub fn status(&self) -> i32 {
        self.status
    }
    /// Original float `==`: NaN is unequal even to itself; signed zeros compare equal.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| self == other)
    }
    /// Original String.hashCode, canonical Float.hashCode, type and status, wrapping i32.
    pub fn hash_code(&self) -> i32 {
        let bits = if self.value.is_nan() {
            0x7fc00000
        } else {
            self.value.to_bits()
        };
        value_support::string_hash(&self.name)
            .wrapping_mul(31)
            .wrapping_add(bits as i32)
            .wrapping_mul(31)
            .wrapping_add(self.kind)
            .wrapping_mul(31)
            .wrapping_add(self.status)
    }
    /// Original toString uses the existing shared Float SDK/Formatting owner.
    /// That formatter and Rust numeric formatting allocate infallibly; only the
    /// final UTF-16 allocation is fallible. No injected formatter OOM is claimed.
    pub fn to_string_native(&self) -> binder::Result<Vec<u16>> {
        value_support::named_string(
            &format!(
                "Temperature{{mValue={}, mType={}, mName=",
                native_float_sdk::to_string(self.value),
                self.kind
            ),
            &self.name,
            &format!(", mStatus={}}}", self.status),
        )
    }
    /// Original describeContents; this value has no file descriptors.
    pub fn describe_contents(&self) -> i32 {
        0
    }
    /// Original writeToParcel, with flags ignored and original failures/prefix retained.
    pub fn write_to_parcel(&self, parcel: &mut impl Write, _flags: i32) -> binder::Result<()> {
        parcel.write_float(self.value)?;
        parcel.write_int(self.kind)?;
        parcel.write_string(Some(&self.name))?;
        parcel.write_int(self.status)
    }
    pub(in crate::native_thermal_service_interface) fn read(parcel: &BorrowedParcel<'_>) -> binder::Result<Self> {
        CREATOR.create_from_parcel(&mut &*parcel)
    }
    /// Existing Binder typed-array writer, using the same original body algorithm.
    pub fn write(&self, parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        self.write_to_parcel(parcel, 0)
    }
}
impl PartialEq for Temperature {
    fn eq(&self, other: &Self) -> bool {
        other.value == self.value
            && other.kind == self.kind
            && other.name == self.name
            && other.status == self.status
    }
}
/// Original Parcelable.Creator<Temperature>.
pub struct Creator {
    _identity: u8,
}
/// Original process-lifetime CREATOR.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Reads every field before entering the validating constructor.
    pub fn create_from_parcel(&self, parcel: &mut impl Read) -> binder::Result<Temperature> {
        let value = parcel.read_float();
        let kind = parcel.read_int();
        let name = parcel.read_string()?;
        let status = parcel.read_int();
        Temperature::new(value, kind, name, status)
    }
    /// Original nullable-slot array allocation and negative-size exception.
    pub fn new_array(&self, size: i32) -> binder::Result<Vec<Option<Temperature>>> {
        value_support::new_array(size)
    }
}
