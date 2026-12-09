// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ParcelableParcel.java
//   Copyright (C) 2013 The Android Open Source Project

//! Original android.os.ParcelableParcel. The contained object is a real Parcel,
//! including its Binder/FD table, not a marshalled byte-vector surrogate.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_parcelable_parcel;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::{BorrowedParcel, Parcel}, unstable_api::AsNative};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Same original ParcelableParcel allocation and its final mParcel.
pub struct ParcelableParcel { parcel: Mutex<Parcel> }
/// An original getParcel result, retaining that SAME native Parcel allocation.
/// This is only an in-platform borrowing capability, not another Android object.
#[derive(Clone)]
pub struct ParcelAccess { owner: Arc<ParcelableParcel> }

impl ParcelableParcel {
    /// Original obtain(), with no class-loader state emulation in Native.
    pub fn new() -> Arc<Self> { Arc::new(Self { parcel: Mutex::new(Parcel::new()) }) }

    /// Original creator: obtain before source dereference, read size, advance
    /// source, then appendFrom. Errors never roll back the input cursor.
    pub fn from_parcel(source: Option<&BorrowedParcel<'_>>) -> Result<Arc<Self>, CallbackFailure> {
        let value = Self::new();
        let result: Result<(), CallbackFailure> = (|| {
            let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let size = proxy::read_int(source);
            if size < 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Negative size read from parcel".to_utf16_vec()))); }
            let position = source.get_data_position();
            let end = position.checked_add(size).ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                &format!("Addition overflow: {position} + {size}").to_utf16_vec())))?;
            // The original Java setter has no status result. Bounds are checked
            // by appendFrom below, after the original cursor write attempt.
            unsafe { let _ = source.set_data_position(end); }
            value.parcel.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .append_from(source, position, size).map_err(|status|
                    native_binder_failure_sdk::status_to_callback_failure(status.into()))
        })();
        result?;
        Ok(value)
    }

    /// Original getParcel resets the contained Parcel, not a copy, to zero.
    pub fn get_parcel(self: &Arc<Self>) -> ParcelAccess {
        // Zero is always valid for the live obtained Parcel. Original Java's
        // void setter does not turn a status into a new exception here.
        unsafe { let _ = self.parcel.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_data_position(0); }
        ParcelAccess { owner: self.clone() }
    }

    /// Original writeInt(dataSize), then appendFrom(0, freshly read dataSize).
    /// It does not call getParcel or reset the source object's current cursor.
    pub fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, _flags: i32)
        -> Result<(), CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let size = self.parcel.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_data_size();
        proxy::write_int(destination, size).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let parcel = self.parcel.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        destination.append_from(&*parcel, 0, parcel.get_data_size())
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))
    }

    /// Original contents declaration, independent of the contained Parcel data.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl ParcelAccess {
    /// Borrow the SAME obtained Parcel for the original serialized consumer.
    /// No Rust field loan or mutex guard spans UndoOperation/Creator callbacks.
    /// # Safety
    /// For this entire invocation the caller must have exclusive native Parcel
    /// access, including against another access handle and reentrant getParcel,
    /// writer or creator on this same ParcelableParcel. Subcalls may use the
    /// provided BorrowedParcel/reborrows only. Editor save uses a not-yet-issued
    /// new container; restore uses its concrete EditOperationCreator. This is
    /// not a published foreign ParcelableParcel SDK or arbitrary creator API.
    pub unsafe fn with_parcel<R>(&self,
        action: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let raw = {
            let mut parcel = self.owner.parcel.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            parcel.as_native_mut()
        };
        // SAFETY: The access contract above gives this single mutable native
        // borrow; the owner, not a stack copy or raw address, retains mParcel.
        let mut parcel = BorrowedParcel::from_raw(raw).expect("owned Parcel is nonnull");
        action(&mut parcel)
    }
}
