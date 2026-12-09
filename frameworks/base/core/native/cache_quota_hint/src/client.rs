// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/usage/CacheQuotaHint.java
// Copyright (C) 2017 The Android Open Source Project

//! References to the one shared API-34 `android.app.usage.CacheQuotaHint` value owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_cache_quota_hint_client;

use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, StatusCode};
use native_usage_stats_value_client::UsageStatsValue;
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_cache_quota_hint_new(
        uuid: *const u8,
        uuid_len: usize,
        uuid_present: bool,
        uid: i32,
        usage: *const c_void,
        quota: i64,
    ) -> *const c_void;
    fn native_cache_quota_hint_retain(value: *const c_void);
    fn native_cache_quota_hint_release(value: *const c_void);
    fn native_cache_quota_hint_read(parcel: *mut c_void, output: *mut *const c_void) -> i32;
    fn native_cache_quota_hint_write(value: *const c_void, parcel: *mut c_void) -> i32;
    fn native_cache_quota_hint_uid(value: *const c_void) -> i32;
    fn native_cache_quota_hint_quota(value: *const c_void) -> i64;
    fn native_cache_quota_hint_uuid(
        value: *const c_void,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool),
    );
    fn native_cache_quota_hint_usage(value: *const c_void) -> *const c_void;
    fn native_cache_quota_hint_with_quota(value: *const c_void, quota: i64) -> *const c_void;
}

/// One immutable original CacheQuotaHint. Cloning retains the same value owner reference;
/// `with_quota` creates the distinct Builder-copy result used by ExtServices.
pub struct CacheQuotaHint(NonNull<c_void>);
unsafe impl Send for CacheQuotaHint {}
unsafe impl Sync for CacheQuotaHint {}

impl CacheQuotaHint {
    /// The same immutable Framework CacheQuotaHint as an original Parcelable reference.
    /// These stateless API callbacks dispatch only to its resident allocating owner. The
    /// ExtServices sender's original process/image root outlives its synchronous sendResult;
    /// true remote delivery parcels the values, never exports APP operation tables cross-process.
    pub fn as_parcelable(&self) -> native_bundle_object_client::Parcelable {
        use native_bundle_object_client::{Parcelable, ParcelableOps, ParcelableReference, ParcelResult, Text};
        // API: M:android.app.usage.CacheQuotaHint#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn clone_reference(value: *const c_void) -> *const c_void {
            native_cache_quota_hint_retain(value); value
        }
        // API: M:android.app.usage.CacheQuotaHint#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn release(value: *const c_void) { native_cache_quota_hint_release(value); }
        // API: M:android.app.usage.CacheQuotaHint#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn class_name(_: *const c_void) -> Text {
            let name = "android.app.usage.CacheQuotaHint";
            Text { data: name.as_ptr(), length: name.len() }
        }
        // API: M:android.app.usage.CacheQuotaHint#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn write(value: *const c_void, parcel: *mut c_void, _: i32) -> ParcelResult {
            ParcelResult { status: native_cache_quota_hint_write(value, parcel), failure: std::ptr::null_mut() }
        }
        // API: M:android.app.usage.CacheQuotaHint#describeContents()
        unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }
        static OPS: ParcelableOps = ParcelableOps { clone_reference, release, class_name, write, describe_contents };
        unsafe {
            native_cache_quota_hint_retain(self.0.as_ptr());
            Parcelable::from_owned(ParcelableReference { object: self.0.as_ptr(), operations: &OPS })
        }
    }
    /// Original Builder checks UID >= 0 and quota >= -1 before constructing the value.
    pub fn new(
        uuid: Option<&str>,
        uid: i32,
        usage: Option<&UsageStatsValue>,
        quota: i64,
    ) -> Result<Self, StatusCode> {
        if uid < 0 || quota < -1 {
            return Err(StatusCode::BAD_VALUE);
        }
        let (bytes, len, present) = uuid.map_or((std::ptr::null(), 0, false), |text| {
            (text.as_ptr(), text.len(), true)
        });
        let usage = usage.map_or(std::ptr::null(), UsageStatsValue::as_owner_reference);
        let value = unsafe { native_cache_quota_hint_new(bytes, len, present, uid, usage, quota) };
        NonNull::new(value.cast_mut())
            .map(Self)
            .ok_or(StatusCode::BAD_VALUE)
    }

    /// Reads the exact `CacheQuotaHint.CREATOR` body at the Parcel cursor.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let mut value = std::ptr::null();
        let status = unsafe {
            native_cache_quota_hint_read(parcel.as_native().cast_mut().cast(), &mut value)
        };
        if status != 0 {
            return Err(binder::Status::from(status).transaction_error());
        }
        NonNull::new(value.cast_mut())
            .map(Self)
            .ok_or(StatusCode::UNEXPECTED_NULL)
    }

    /// Writes the exact `CacheQuotaHint.writeToParcel` body, not a Bundle/list envelope.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let status = unsafe {
            native_cache_quota_hint_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        };
        if status == 0 {
            Ok(())
        } else {
            Err(binder::Status::from(status).transaction_error())
        }
    }

    /// Original UID field.
    pub fn uid(&self) -> i32 {
        unsafe { native_cache_quota_hint_uid(self.0.as_ptr()) }
    }

    /// Original quota field, including -1 for QUOTA_NOT_SET.
    pub fn quota(&self) -> i64 {
        unsafe { native_cache_quota_hint_quota(self.0.as_ptr()) }
    }

    /// Original nullable volume UUID; an empty string stays distinct from null.
    pub fn volume_uuid(&self) -> Option<String> {
        unsafe extern "C" fn emit(
            context: *mut c_void,
            bytes: *const u8,
            len: usize,
            present: bool,
        ) {
            if present {
                let bytes = if len == 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(bytes, len)
                };
                *context.cast::<Option<String>>() = Some(
                    String::from_utf8(bytes.to_vec()).expect("CacheQuotaHint owner UUID UTF-8"),
                );
            }
        }
        let mut output = None;
        unsafe {
            native_cache_quota_hint_uuid(
                self.0.as_ptr(),
                (&mut output as *mut Option<String>).cast(),
                emit,
            )
        };
        output
    }

    /// Retains the same nullable UsageStats object, preserving full Parcel fields.
    pub fn usage_stats(&self) -> Option<UsageStatsValue> {
        let handle = unsafe { native_cache_quota_hint_usage(self.0.as_ptr()) };
        unsafe { UsageStatsValue::adopt(handle) }
    }

    /// Original `new CacheQuotaHint.Builder(existing).setQuota(quota).build()`.
    pub fn with_quota(&self, quota: i64) -> Result<Self, StatusCode> {
        if quota < -1 {
            return Err(StatusCode::BAD_VALUE);
        }
        let value = unsafe { native_cache_quota_hint_with_quota(self.0.as_ptr(), quota) };
        NonNull::new(value.cast_mut())
            .map(Self)
            .ok_or(StatusCode::BAD_VALUE)
    }
}

impl Clone for CacheQuotaHint {
    fn clone(&self) -> Self {
        unsafe { native_cache_quota_hint_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for CacheQuotaHint {
    fn drop(&mut self) {
        unsafe { native_cache_quota_hint_release(self.0.as_ptr()) };
    }
}
