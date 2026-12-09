// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Parcel.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Parcel methods consumed by android.util.LongSparseArray.StringParcelling.
//! The sparse-array owner keeps its algorithm; this borrow uses the same libbinder wire,
//! UTF-16 codec, native scalar defaults and unchecked write-error producer as Parcel.java.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_sparse_array::StringParcel;
use std::sync::Arc;

/// A synchronous borrow of the original Parcel, with no copied data or independent cursor.
///
/// Holding table: parcel / external borrow / original buffer and cursor / this view ends,
/// before the original Parcel can be accessed again or released.
pub struct ParcelStringParcel<'a> {
    parcel: BorrowedParcel<'a>,
}
impl<'a> ParcelStringParcel<'a> {
    /// Borrows the existing NDK Parcel view; ownership of its buffer stays with its owner.
    pub fn new(parcel: BorrowedParcel<'a>) -> Self {
        Self { parcel }
    }
}

impl StringParcel for ParcelStringParcel<'_> {
    fn write_int(&mut self, value: i32) -> Result<(), CallbackFailure> {
        proxy::write_int(&mut self.parcel, value).map_err(status_to_callback_failure)
    }
    fn write_long_array(&mut self, values: &[i64]) -> Result<(), CallbackFailure> {
        let count = i32::try_from(values.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        self.write_int(count)?;
        for &value in values {
            proxy::write_long(&mut self.parcel, value).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }
    fn write_string_array(
        &mut self,
        values: &[Option<Arc<Vec<u16>>>],
    ) -> Result<(), CallbackFailure> {
        let count = i32::try_from(values.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        self.write_int(count)?;
        for value in values {
            proxy::write_string16(
                &mut self.parcel,
                value.as_ref().map(|value| value.as_slice()),
            )
            .map_err(status_to_callback_failure)?;
        }
        Ok(())
    }
    fn read_int(&mut self) -> Result<i32, CallbackFailure> {
        Ok(proxy::read_int(&self.parcel))
    }
    fn create_long_array(&mut self) -> Result<Option<Vec<i64>>, CallbackFailure> {
        super::value::create_long_array_original(&self.parcel)
    }
    fn create_string_array(
        &mut self,
    ) -> Result<Option<Vec<Option<Arc<Vec<u16>>>>>, CallbackFailure> {
        // String[] has no primitive-array dataAvail preflight. Allocate its slots before
        // reading the first String, then preserve each nullable original UTF-16 read.
        let count = proxy::read_int(&self.parcel);
        if count < 0 {
            return Ok(None);
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(count as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..count {
            values.push(proxy::read_string16_original(&self.parcel)?.map(Arc::new));
        }
        Ok(Some(values))
    }
}
