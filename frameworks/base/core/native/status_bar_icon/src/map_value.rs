// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/statusbar/StatusBarIcon.java
// Copyright (C) 2010 The Android Open Source Project

//! Canonical StatusBarIcon reference in the original shared ArrayMap. The
//! transport holds the actual descriptor; no per-entry DTO or icon copy exists.
use super::*;
use native_array_map_sdk::{MapData, data::{Borrowed, Input}};

/// Owning API reference to the same original StatusBarIcon for native containers.
/// value / member / canonical class allocation / last alias or map element retirement.
#[derive(Clone)]
pub struct StatusBarIconReference(Arc<StatusBarIcon>);
impl StatusBarIconReference {
    /// Retains the supplied actual descriptor; no constructor or field copy runs.
    pub fn new(value: Arc<StatusBarIcon>) -> Self { Self(value) }
    /// Same underlying class object for direct in-platform Rust consumers.
    pub fn object(&self) -> &Arc<StatusBarIcon> { &self.0 }
    /// Original declaring CREATOR body for generated same-platform AIDL calls.
    pub fn from_parcel(source: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        StatusBarIcon::from_parcel(source).map(Self)
    }
    /// Original Parcelable body, retaining the same descriptor through its writer.
    pub fn write_to_parcel(&self, destination: &mut binder::binder_impl::BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> { self.0.write_to_parcel(destination, flags) }
}
// SAFETY: all issuers use the canonical StatusBarIcon Reference. Entity spans
// are empty; retain only increments the existing Arc and never calls back.
unsafe impl MapData for StatusBarIconReference {
    fn with_input<R>(&self, receive: impl FnOnce(&Input<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let owner = self.0.as_reference();
        let input = unsafe { Input::resident(&owner, [].as_ptr(), 0, 0) };
        receive(&input)
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self, CallbackFailure> {
        let owner = value.reference().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "NativeBoundary: StatusBarIcon map element omitted its class owner")))?;
        StatusBarIcon::from_reference(owner).map(Self)
    }
}
