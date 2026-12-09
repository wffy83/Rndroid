// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/usage/CacheQuotaHint.java
// Copyright (C) 2017 The Android Open Source Project

//! One shared API-34 `android.app.usage.CacheQuotaHint` value and Parcelable owner.

#[cfg(native_framework_libcore)]
use crate::native_usage_stats_value_abi;
use binder::{binder_impl::BorrowedParcel, StatusCode};
use native_usage_stats_value_client::UsageStatsValue;
use std::{ffi::c_void, sync::Arc};

const USAGE_STATS_CLASS: &str = "android.app.usage.UsageStats";

struct Hint {
    uuid: Option<String>,
    uid: i32,
    quota: i64,
    usage: Option<UsageStatsValue>,
}

impl Hint {
    fn new(
        uuid: Option<String>,
        uid: i32,
        quota: i64,
        usage: Option<UsageStatsValue>,
    ) -> Result<Self, StatusCode> {
        // CacheQuotaHint.Builder.setUid/setQuota reject these even when unmarshalling.
        if uid < 0 || quota < -1 {
            return Err(StatusCode::BAD_VALUE);
        }
        Ok(Self {
            uuid,
            uid,
            quota,
            usage,
        })
    }

    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let uuid: Option<String> = parcel.read()?;
        let uid: i32 = parcel.read()?;
        let quota: i64 = parcel.read()?;
        // Parcel.readParcelable first reads the class name, then invokes its CREATOR.
        let class: Option<String> = parcel.read()?;
        let usage = match class.as_deref() {
            None => None,
            Some(USAGE_STATS_CLASS) => Some(UsageStatsValue::read_from_parcel(parcel)?),
            Some(_) => return Err(StatusCode::BAD_VALUE),
        };
        Self::new(uuid, uid, quota, usage)
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.uuid)?;
        parcel.write(&self.uid)?;
        parcel.write(&self.quota)?;
        if let Some(usage) = &self.usage {
            parcel.write(&Some(USAGE_STATS_CLASS.to_owned()))?;
            usage.write_to_parcel(parcel)
        } else {
            parcel.write(&Option::<String>::None)
        }
    }
}

/// # Safety
/// UTF-8 `uuid` is borrowed for `uuid_len` bytes when present. `usage` is a borrowed live
/// UsageStats owner reference. Success transfers one CacheQuotaHint owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_new(
    uuid: *const u8,
    uuid_len: usize,
    uuid_present: bool,
    uid: i32,
    usage: *const c_void,
    quota: i64,
) -> *const c_void {
    let uuid = if !uuid_present {
        None
    } else {
        if uuid_len > 0 && uuid.is_null() {
            return std::ptr::null();
        }
        let bytes = if uuid_len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(uuid, uuid_len)
        };
        match std::str::from_utf8(bytes) {
            Ok(value) => Some(value.to_owned()),
            Err(_) => return std::ptr::null(),
        }
    };
    let usage = if usage.is_null() {
        None
    } else {
        native_usage_stats_value_abi::native_usage_stats_retain(usage);
        UsageStatsValue::adopt(usage)
    };
    match Hint::new(uuid, uid, quota, usage) {
        Ok(value) => Arc::into_raw(Arc::new(value)).cast(),
        Err(_) => std::ptr::null(),
    }
}

/// # Safety
/// `value` is a live CacheQuotaHint owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<Hint>());
}

/// # Safety
/// `value` transfers one CacheQuotaHint owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<Hint>()));
}

/// # Safety
/// `parcel` is a readable AParcel cursor; `output` is writable for one pointer. Success
/// transfers one owner reference and failure leaves output null.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_read(
    parcel: *mut c_void,
    output: *mut *const c_void,
) -> i32 {
    if output.is_null() {
        return StatusCode::UNEXPECTED_NULL as i32;
    }
    output.write(std::ptr::null());
    let result = (|| -> Result<(), StatusCode> {
        let parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        output.write(Arc::into_raw(Arc::new(Hint::read(&parcel)?)).cast());
        Ok(())
    })();
    result.err().map_or(0, |error| error as i32)
}

/// # Safety
/// `value` is live and `parcel` is an exclusively writable AParcel cursor.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_write(
    value: *const c_void,
    parcel: *mut c_void,
) -> i32 {
    let result = (|| -> Result<(), StatusCode> {
        if value.is_null() {
            return Err(StatusCode::UNEXPECTED_NULL);
        }
        let mut parcel =
            BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        (*value.cast::<Hint>()).write(&mut parcel)
    })();
    result.err().map_or(0, |error| error as i32)
}

/// # Safety
/// `value` is a live CacheQuotaHint owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_uid(value: *const c_void) -> i32 {
    (*value.cast::<Hint>()).uid
}

/// # Safety
/// `value` is a live CacheQuotaHint owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_quota(value: *const c_void) -> i64 {
    (*value.cast::<Hint>()).quota
}

/// # Safety
/// `value` is live and `emit` consumes the borrowed UUID bytes synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_uuid(
    value: *const c_void,
    context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool),
) {
    match &(*value.cast::<Hint>()).uuid {
        Some(uuid) => emit(context, uuid.as_ptr(), uuid.len(), true),
        None => emit(context, std::ptr::null(), 0, false),
    }
}

/// # Safety
/// `value` is live; success transfers one retained UsageStats owner reference, or null.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_usage(value: *const c_void) -> *const c_void {
    let Some(usage) = &(*value.cast::<Hint>()).usage else { return std::ptr::null(); };
    let cloned = usage.clone();
    let handle = cloned.as_owner_reference();
    std::mem::forget(cloned);
    handle
}

/// # Safety
/// `value` is live; success transfers a new Builder-copy owner reference with this quota.
#[no_mangle]
pub unsafe extern "C" fn native_cache_quota_hint_with_quota(
    value: *const c_void,
    quota: i64,
) -> *const c_void {
    if value.is_null() || quota < -1 {
        return std::ptr::null();
    }
    let original = &*value.cast::<Hint>();
    Arc::into_raw(Arc::new(Hint {
        uuid: original.uuid.clone(),
        uid: original.uid,
        quota,
        usage: original.usage.clone(),
    }))
    .cast()
}
