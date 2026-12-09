// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputDevice.java
// Copyright (C) 2010 The Android Open Source Project

//! Original immutable android.hardware.input.InputDeviceIdentifier Parcelable.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;

/// Actual identifier value, shared by InputDevice's final field and its consumers.
#[derive(Debug, PartialEq, Eq)]
pub struct InputDeviceIdentifier {
    descriptor: Option<Vec<u16>>,
    vendor: i32,
    product: i32,
}

impl InputDeviceIdentifier {
    /// Original constructor stores fields without adding runtime annotation checks.
    pub fn new(descriptor: Option<Vec<u16>>, vendor: i32, product: i32) -> Self {
        Self { descriptor, vendor, product }
    }
    /// Original descriptor, including a nullable malformed Parcel value.
    pub fn descriptor(&self) -> Option<&[u16]> { self.descriptor.as_deref() }
    /// Original vendor ID.
    pub fn vendor_id(&self) -> i32 { self.vendor }
    /// Original product ID.
    pub fn product_id(&self) -> i32 { self.product }
    /// Original writeToParcel order and UTF-16 encoding.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        proxy::write_string16(parcel, self.descriptor.as_deref())?;
        proxy::write_int(parcel, self.vendor)?;
        proxy::write_int(parcel, self.product)
    }
    /// Original CREATOR with the same string/int/int field order.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let descriptor = proxy::read_string16_original(parcel)?;
        Ok(Self::new(descriptor, proxy::read_int(parcel), proxy::read_int(parcel)))
    }
}
