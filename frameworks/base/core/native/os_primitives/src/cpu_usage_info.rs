// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/CpuUsageInfo.java
//   Copyright (C) 2015 The Android Open Source Project

//! Complete core/java/android/os/CpuUsageInfo.java.
//! Holding table: active, total / two instance-owned signed long scalars / CPU
//! snapshot / instance end; CREATOR / immutable static / process lifetime.
//! Parcel / external call-scoped borrow / same original cursor and storage /
//! call end. There is no HardwarePropertiesManager, HAL or counter authority.
use crate::native_parcel_value_io::{Read, Write};

/// Original CPU usage snapshot; neither signed long is validated or clamped.
pub struct CpuUsageInfo {
    active: i64,
    total: i64,
}
impl CpuUsageInfo {
    /// Original public constructor.
    pub fn new(active_time: i64, total_time: i64) -> Self {
        Self {
            active: active_time,
            total: total_time,
        }
    }
    fn from_parcel(parcel: &mut impl Read) -> Self {
        let mut value = Self {
            active: 0,
            total: 0,
        };
        value.read_from_parcel(parcel);
        value
    }
    fn read_from_parcel(&mut self, parcel: &mut impl Read) {
        self.active = parcel.read_long();
        self.total = parcel.read_long();
    }
    /// Original getActive, in milliseconds since boot.
    pub fn active(&self) -> i64 {
        self.active
    }
    /// Original getTotal, without deriving or recomputing active/idle time.
    pub fn total(&self) -> i64 {
        self.total
    }
    /// Original describeContents: no file descriptor is present.
    pub fn describe_contents(&self) -> i32 {
        0
    }
    /// Original two-long body and order; flags are ignored. Any write failure
    /// retains the committed prefix in the supplied same real Parcel.
    pub fn write_to_parcel(&self, parcel: &mut impl Write, _flags: i32) -> binder::Result<()> {
        parcel.write_long(self.active)?;
        parcel.write_long(self.total)
    }
}
/// Original Creator implementation, with no independent issuer construction.
pub struct Creator {
    _identity: u8,
}
/// Original process-lifetime CREATOR.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Original private Parcel constructor, including value-returning short reads.
    pub fn create_from_parcel(&self, parcel: &mut impl Read) -> CpuUsageInfo {
        CpuUsageInfo::from_parcel(parcel)
    }
    /// Original reference array: null slots, negative size exception, then allocation.
    pub fn new_array(&self, size: i32) -> binder::Result<Vec<Option<CpuUsageInfo>>> {
        crate::native_os_primitives::value_support::new_array(size)
    }
}
