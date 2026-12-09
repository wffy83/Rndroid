// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AudioDeviceAttributes: its reached native-type constructor and Parcel value.

#![deny(missing_docs)]
#![deny(warnings)]

use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;

/// One AudioDeviceAttributes instance produced by AudioManager's wired-device overload.
pub struct AudioDeviceAttributes {
    role: i32,
    kind: i32,
    address: String,
    name: String,
    native_type: i32,
}

impl AudioDeviceAttributes {
    /// Original `AudioDeviceAttributes(int nativeType, String address, String name)`.
    pub fn from_native_type(native_type: i32, address: String, name: String) -> Self {
        let role = if native_type & (0x8000_0000_u32 as i32) != 0 { 1 } else { 2 };
        let kind = native_audio_device_info_client::convert_internal_device_to_device_type(native_type);
        Self { role, kind, address, name, native_type }
    }

    /// Writes the AIDL `in AudioDeviceAttributes` typed-object marker and the original
    /// Parcelable field order, including its two independent empty Parcelable arrays.
    pub fn write_typed_object(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&1_i32)?;
        parcel.write(&self.role)?;
        parcel.write(&self.kind)?;
        parcel.write(&self.address)?;
        parcel.write(&self.name)?;
        parcel.write(&self.native_type)?;
        parcel.write(&0_i32)?;
        parcel.write(&0_i32)
    }
}
