// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original com.android.internal.view.AppearanceRegion's value and mutable Rect identity.

#[cfg(not(native_framework_libcore))]
extern crate self as native_appearance_region;

use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex};

/// Original appearance bits paired with the same mutable bounds object.
pub struct AppearanceRegion {
    appearance: i32,
    bounds: Arc<Mutex<Rect>>,
}
impl AppearanceRegion {
    /// Original generated Parcel constructor: read all fields before NonNull validation.
    /// A Rect uses typed-object presence, without a class-name or value envelope.
    pub fn from_parcel(source: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let appearance = native_binder_death::proxy::read_int(source);
        let bounds = if native_binder_death::proxy::read_int(source) != 0 {
            Some(Arc::new(Mutex::new(Rect::read_from_parcel(source))))
        } else { None };
        Self::new(appearance, bounds)
    }
    /// Original generated writeToParcel, retaining the same bounds until its writer returns.
    pub fn write_to_parcel(&self, destination: &mut binder::binder_impl::BorrowedParcel<'_>, _flags: i32)
        -> Result<(), CallbackFailure> {
        native_binder_death::proxy::write_int(destination, self.appearance)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_death::proxy::write_int(destination, 1)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let bounds = *self.bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        bounds.write_to_parcel(destination)
    }
    /// Original generated no-FD contents.
    pub fn describe_contents(&self) -> i32 { 0 }
    /// Retains the caller's same Rect, preserving the original non-null check.
    pub fn new(appearance: i32, bounds: Option<Arc<Mutex<Rect>>>) -> Result<Self, CallbackFailure> {
        Ok(Self { appearance, bounds: bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)? })
    }
    /// Returns this region's original appearance bits.
    pub fn appearance(&self) -> i32 { self.appearance }
    /// Retains the actual mutable bounds rather than returning a Rect snapshot.
    pub fn bounds(&self) -> Arc<Mutex<Rect>> { self.bounds.clone() }
    /// Original AppearanceRegion.toString, using the shared declared InsetsFlags mapping.
    pub fn to_string_native(&self) -> String {
        let appearance = crate::native_view_debug::flags_to_string(
            crate::native_view_debug::FlagField::InsetsAppearance, self.appearance);
        let bounds = *self.bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        format!("AppearanceRegion{{{appearance} bounds={}}}", bounds.to_short_string_native())
    }
    /// Original identity shortcut followed by appearance and current bounds equality.
    pub fn equals(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) { return true; }
        if self.appearance != other.appearance { return false; }
        let first = *self.bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let second = *other.bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        first == second
    }
}
