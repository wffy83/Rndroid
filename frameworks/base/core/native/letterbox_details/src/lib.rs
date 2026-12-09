// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original com.android.internal.statusbar.LetterboxDetails and its two shared Rects.

#[cfg(not(native_framework_libcore))]
extern crate self as native_letterbox_details;

use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex};

/// Original inner/full mutable bounds and appearance fields.
pub struct LetterboxDetails {
    inner_bounds: Arc<Mutex<Rect>>,
    full_bounds: Arc<Mutex<Rect>>,
    appearance: i32,
}
impl LetterboxDetails {
    /// Original generated Parcel constructor. Both nullable Rect bodies and appearance
    /// are consumed before the ordered inner/full NonNull validations.
    pub fn from_parcel(source: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let inner = if native_binder_death::proxy::read_int(source) != 0 {
            Some(Arc::new(Mutex::new(Rect::read_from_parcel(source))))
        } else { None };
        let full = if native_binder_death::proxy::read_int(source) != 0 {
            Some(Arc::new(Mutex::new(Rect::read_from_parcel(source))))
        } else { None };
        let appearance = native_binder_death::proxy::read_int(source);
        Self::new(inner, full, appearance)
    }
    /// Original generated writeToParcel, with typed-object Rect presence and no extra envelope.
    pub fn write_to_parcel(&self, destination: &mut binder::binder_impl::BorrowedParcel<'_>, _flags: i32)
        -> Result<(), CallbackFailure> {
        native_binder_death::proxy::write_int(destination, 1)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let inner = *self.inner_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.write_to_parcel(destination)?;
        native_binder_death::proxy::write_int(destination, 1)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let full = *self.full_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        full.write_to_parcel(destination)?;
        native_binder_death::proxy::write_int(destination, self.appearance)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original generated no-FD contents.
    pub fn describe_contents(&self) -> i32 { 0 }
    /// Retains both original Rect objects, checking inner then full for null.
    pub fn new(inner_bounds: Option<Arc<Mutex<Rect>>>, full_bounds: Option<Arc<Mutex<Rect>>>,
        appearance: i32) -> Result<Self, CallbackFailure> {
        let inner_bounds = inner_bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let full_bounds = full_bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { inner_bounds, full_bounds, appearance })
    }
    /// Retains the same mutable inner bounds object.
    pub fn inner_bounds(&self) -> Arc<Mutex<Rect>> { self.inner_bounds.clone() }
    /// Retains the same mutable full bounds object.
    pub fn full_bounds(&self) -> Arc<Mutex<Rect>> { self.full_bounds.clone() }
    /// Returns this value's original application appearance bits.
    pub fn appearance(&self) -> i32 { self.appearance }
    /// Original generated LetterboxDetails.toString over these same two Rect members.
    pub fn to_string_native(&self) -> String {
        let inner = *self.inner_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let inner = inner.to_string_native();
        let full = *self.full_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let full = full.to_string_native();
        let appearance = crate::native_view_debug::flags_to_string(
            crate::native_view_debug::FlagField::InsetsAppearance, self.appearance);
        format!("LetterboxDetails {{ letterboxInnerBounds = {inner}, letterboxFullBounds = {full}, appAppearance = {appearance} }}")
    }
    /// Original identity shortcuts and current Rect values before appearance equality.
    pub fn equals(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) { return true; }
        if !Arc::ptr_eq(&self.inner_bounds, &other.inner_bounds) {
            let first = *self.inner_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let second = *other.inner_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if first != second { return false; }
        }
        if !Arc::ptr_eq(&self.full_bounds, &other.full_bounds) {
            let first = *self.full_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let second = *other.full_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if first != second { return false; }
        }
        self.appearance == other.appearance
    }
}
