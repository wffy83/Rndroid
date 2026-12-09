// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InsetsState original readInto and Parcelable order, including nullable geometry
//! and partial mutation before a later creator/Parcel failure.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use super::{InsetsState, InsetsSource, PrivacyIndicatorBounds, Geometry};
fn original<T>(value: binder::Result<T>) -> Result<T, CallbackFailure> {
    value.map_err(native_binder_failure_sdk::status_to_callback_failure)
}
impl InsetsState {
    /// Original existing-instance readInto; no transactional rollback or replaced state.
    pub fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        self.display_frame.left = proxy::read_int(parcel);
        self.display_frame.top = proxy::read_int(parcel);
        self.display_frame.right = proxy::read_int(parcel);
        self.display_frame.bottom = proxy::read_int(parcel);
        self.display_cutout.read_from_parcel(parcel)?;
        self.rounded_corners = if proxy::read_int(parcel) == 0 { None }
            else { Some(Geometry::read_original_from_parcel(parcel, 1)?) };
        self.rounded_corner_frame.left = proxy::read_int(parcel);
        self.rounded_corner_frame.top = proxy::read_int(parcel);
        self.rounded_corner_frame.right = proxy::read_int(parcel);
        self.rounded_corner_frame.bottom = proxy::read_int(parcel);
        self.privacy_indicator_bounds = if proxy::read_int(parcel) == 0 { None }
            else { Some(PrivacyIndicatorBounds::read_from_parcel(parcel)?) };
        self.display_shape = if proxy::read_int(parcel) == 0 { None }
            else { Some(Geometry::read_original_from_parcel(parcel, 0)?) };
        let size = proxy::read_int(parcel);
        self.sources.clear();
        for _ in 0..size {
            if proxy::read_int(parcel) == 0 { return Err(native_throwable_sdk::null_pointer_failure()); }
            let source = InsetsSource::read_from_parcel(parcel);
            // SparseArray.append falls back to put for nonascending/duplicate IDs.
            self.add_source(source);
        }
        Ok(())
    }
    /// Original Parcelable field order. A nullable value is written as null, never
    /// coerced into one of the independent class defaults or a caller-created value.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        for value in [self.display_frame.left, self.display_frame.top,
            self.display_frame.right, self.display_frame.bottom] {
            original(proxy::write_int(parcel, value))?;
        }
        self.display_cutout.write_to_parcel(parcel, flags)?;
        original(proxy::write_int(parcel, i32::from(self.rounded_corners.is_some())))?;
        if let Some(corners) = &self.rounded_corners { corners.write_original_to_parcel(parcel, flags)?; }
        for value in [self.rounded_corner_frame.left, self.rounded_corner_frame.top,
            self.rounded_corner_frame.right, self.rounded_corner_frame.bottom] {
            original(proxy::write_int(parcel, value))?;
        }
        original(proxy::write_int(parcel, i32::from(self.privacy_indicator_bounds.is_some())))?;
        if let Some(bounds) = &self.privacy_indicator_bounds { bounds.write_to_parcel(parcel, flags)?; }
        original(proxy::write_int(parcel, i32::from(self.display_shape.is_some())))?;
        if let Some(shape) = &self.display_shape { shape.write_original_to_parcel(parcel, flags)?; }
        original(proxy::write_int(parcel, self.sources.len() as i32))?;
        for (_, source) in &self.sources {
            original(proxy::write_int(parcel, 1))?;
            source.write_to_parcel(parcel, flags)?;
        }
        Ok(())
    }
}

