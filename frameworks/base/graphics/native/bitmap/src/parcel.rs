// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Bitmap.java
// Copyright (C) 2006 The Android Open Source Project

//! Bitmap Parcelable and the existing HWUI ashmem path used by Icon.
use super::{state, Bitmap, NativeCreation};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use std::sync::{atomic::Ordering, Arc};

#[repr(C)]
#[derive(Default)]
struct ParcelReadError {
    kind: i32,
    detail: i32,
    width: i32,
    height: i32,
    row_bytes: i32,
}

extern "C" {
    // ABI-INTEROP: Bitmap_isBackedByAshmem
    fn native_bitmap_peer_is_shared(peer: *mut c_void) -> bool;
    // ABI-INTEROP: Bitmap_copyAshmem
    fn native_bitmap_peer_copy_ashmem(peer: *mut c_void) -> NativeCreation;
    // ABI-INTEROP: Bitmap_createFromParcel
    fn native_bitmap_peer_read_parcel(parcel: *const c_void, density: *mut i32,
        error: *mut ParcelReadError) -> NativeCreation;
    // ABI-INTEROP: Bitmap_writeToParcel
    fn native_bitmap_peer_write_parcel(peer: *mut c_void, density: i32, parcel: *mut c_void) -> i32;
    // ABI-INTEROP: Bitmap_hasGainmap
    fn native_bitmap_peer_has_gainmap(peer: *mut c_void) -> bool;
}

fn runtime(message: &str) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(&message.to_utf16_vec()))
}

impl ParcelReadError {
    fn into_failure(self) -> CallbackFailure {
        let message = match self.kind {
            1 => format!("Bitmap_createFromParcel unknown colortype: {}\n", self.detail),
            2 => return runtime("Received bad SkImageInfo"),
            3 => format!("Received bad bitmap size: width={}, height={}, rowBytes={}",
                self.width, self.height, self.row_bytes),
            4 => format!("Failed to read from Parcel, error={}", self.detail),
            _ => return runtime("Could not allocate bitmap data."),
        };
        native_throwable_sdk::runtime_exception_declared_message("android.os.BadParcelableException",
            Some(&message.to_utf16_vec()))
    }
}

impl Bitmap {
    /// Original Bitmap.asShared. An immutable ashmem peer keeps its Bitmap identity.
    pub fn as_shared(self: &Arc<Self>) -> Result<Arc<Self>, CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap();
            if fields.recycled { return Err(state("Can't copy a recycled bitmap")); }
            if unsafe { native_bitmap_peer_is_shared(fields.peer) } { return Ok(Arc::clone(self)); }
        }
        self.note_hardware_bitmap_slow_call()?;
        let result = {
            let fields = self.fields.lock().unwrap();
            if fields.recycled { return Err(state("Can't copy a recycled bitmap")); }
            unsafe { native_bitmap_peer_copy_ashmem(fields.peer) }
        };
        let shared = Self::adopt(result, Some(self.density()))?
            .ok_or_else(|| runtime("Failed to create shared Bitmap!"))?;
        let premultiplied = self.requested_premultiplied.load(Ordering::Relaxed);
        shared.requested_premultiplied.store(premultiplied, Ordering::Relaxed);
        unsafe { shared.with_native_peer(|peer| super::native_bitmap_peer_set_premultiplied(peer, premultiplied)); }
        Ok(shared)
    }

    fn note_hardware_bitmap_slow_call(&self) -> Result<(), CallbackFailure> {
        if self.config()? == Some(7) {
            crate::native_strictmode_runtime::NativeStrictMode::note_custom_slow_call(
                "Warning: attempt to read pixels from hardware bitmap, which is very slow operation")
                .map_err(crate::native_strictmode_runtime::NativeStrictModeError::into_callback_failure)?;
        }
        Ok(())
    }

    /// The Bitmap CREATOR body at the current Binder Parcel position.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let mut density = 0;
        let mut failure = ParcelReadError::default();
        let result = unsafe { native_bitmap_peer_read_parcel(parcel.as_native().cast(), &mut density,
            &mut failure) };
        if failure.kind != 0 { return Err(failure.into_failure()); }
        let bitmap = Self::adopt(result, Some(density))?
            .ok_or_else(|| runtime("Failed to unparcel Bitmap"))?;
        if parcel.read::<bool>().map_err(|error| status_to_callback_failure(error.into()))? {
            return Err(super::boundary("Bitmap CREATOR Gainmap parcel is not paired"));
        }
        Ok(bitmap)
    }

    /// Original Bitmap.writeToParcel, retaining the peer for the synchronous HWUI write.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        if self.is_recycled() { return Err(state("Can't parcel a recycled bitmap")); }
        self.note_hardware_bitmap_slow_call()?;
        let fields = self.fields.lock().unwrap();
        if fields.recycled { return Err(state("Can't parcel a recycled bitmap")); }
        let result = unsafe { native_bitmap_peer_write_parcel(fields.peer, self.density(),
            parcel.as_native_mut().cast()) };
        match result {
            0 => {
                let has_gainmap = unsafe { native_bitmap_peer_has_gainmap(fields.peer) };
                parcel.write(&has_gainmap).map_err(|error| status_to_callback_failure(error.into()))?;
                if has_gainmap { return Err(super::boundary("Bitmap.writeToParcel Gainmap is not paired")); }
                Ok(())
            }
            1 => Err(runtime("Could not copy bitmap to parcel blob.")),
            2 => Err(runtime("Could not write bitmap blob file descriptor.")),
            _ => Err(runtime("native writeToParcel failed")),
        }
    }
}
