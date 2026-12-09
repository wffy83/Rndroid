// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/usage/UsageStats.java
// Copyright (C) 2014 The Android Open Source Project

//! Stateless references to the single shared `android.app.usage.UsageStats` value DSO.
#[cfg(native_framework_libcore)]
use crate::native_usage_stats_value_abi;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, StatusCode};
use native_usage_stats_value_abi as abi;
use std::{ffi::c_void, ptr::NonNull};

/// One original UsageStats object. Cloning retains its same owner reference; callers needing
/// the Java copy constructor must request a separate value at that original call site.
pub struct UsageStatsValue(NonNull<c_void>);
unsafe impl Send for UsageStatsValue {}
unsafe impl Sync for UsageStatsValue {}

impl UsageStatsValue {
    /// API-34 `new UsageStats(other)`: distinct outer value and sparse activity map,
    /// while chooser action maps retain their original inner shared identities.
    pub fn copy_constructor(&self) -> Self {
        let value = unsafe { abi::native_usage_stats_copy(self.0.as_ptr()) };
        Self(NonNull::new(value.cast_mut()).expect("live UsageStats owner copy"))
    }

    /// Constructs a new value with original default empty chooser, activity and service maps.
    /// Package `None` preserves the Java nullable field rather than substituting empty text.
    pub fn new(package: Option<&str>, scalars: UsageStatsScalars) -> Result<Self, StatusCode> {
        let (data, length) =
            package.map_or((std::ptr::null(), 0), |name| (name.as_ptr(), name.len()));
        let handle = unsafe { abi::native_usage_stats_new(data, length, &scalars) };
        NonNull::new(handle.cast_mut())
            .map(Self)
            .ok_or(StatusCode::BAD_VALUE)
    }

    /// Reads the complete API-34 `UsageStats.CREATOR` body at the current Parcel cursor.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let mut output = std::ptr::null();
        let status = unsafe {
            abi::native_usage_stats_read(parcel.as_native().cast_mut().cast(), &mut output)
        };
        if status != 0 {
            return Err(binder::Status::from(status).transaction_error());
        }
        NonNull::new(output.cast_mut())
            .map(Self)
            .ok_or(StatusCode::UNEXPECTED_NULL)
    }

    /// Writes the complete original `UsageStats.writeToParcel` body, not a CacheQuota-specific
    /// projection. The surrounding `Parcel.writeParcelable` class header remains its caller's.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let status = unsafe {
            abi::native_usage_stats_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        };
        if status == 0 {
            Ok(())
        } else {
            Err(binder::Status::from(status).transaction_error())
        }
    }

    /// `UsageStats.getPackageName`; null is not folded into an empty package.
    pub fn package_name(&self) -> Option<String> {
        unsafe extern "C" fn emit(
            output: *mut c_void,
            bytes: *const u8,
            length: usize,
            present: bool,
        ) {
            let output = &mut *output.cast::<Option<String>>();
            if present {
                let bytes = if length == 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(bytes, length)
                };
                *output = Some(String::from_utf8(bytes.to_vec()).expect("owner package UTF-8"));
            }
        }
        let mut output = None;
        unsafe {
            abi::native_usage_stats_package(
                self.0.as_ptr(),
                (&mut output as *mut Option<String>).cast(),
                emit,
            )
        };
        output
    }

    /// `UsageStats.getTotalTimeInForeground`, consumed by ExtServices cache quota scoring.
    pub fn total_time_in_foreground(&self) -> i64 {
        unsafe { abi::native_usage_stats_total_time_in_foreground(self.0.as_ptr()) }
    }

    /// Populates one API-34 chooser action/category count while this newly constructed value is
    /// still uniquely owned. `UsageStatsProtoV2` deobfuscates token keys before this call; no
    /// service-local Parcelable projection or second map authority is created.
    pub fn put_chooser_count(
        &mut self,
        action: &str,
        category: &str,
        count: i32,
    ) -> Result<(), StatusCode> {
        let status = unsafe {
            abi::native_usage_stats_put_chooser_count(
                self.0.as_ptr(),
                action.as_ptr(),
                action.len(),
                category.as_ptr(),
                category.len(),
                count,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(binder::Status::from(status).transaction_error())
        }
    }

    /// # Safety
    /// `handle` is one transferred strong reference from this same shared value owner.
    pub unsafe fn adopt(handle: *const c_void) -> Option<Self> {
        NonNull::new(handle.cast_mut()).map(Self)
    }

    /// A borrowed C identity for same-process Usage LocalService callbacks. The caller must
    /// retain it before this `UsageStatsValue` is released if it stores the handle.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
}
impl Clone for UsageStatsValue {
    fn clone(&self) -> Self {
        unsafe { abi::native_usage_stats_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for UsageStatsValue {
    fn drop(&mut self) {
        unsafe { abi::native_usage_stats_release(self.0.as_ptr()) };
    }
}

pub use native_usage_stats_value_abi::UsageStatsScalars;
