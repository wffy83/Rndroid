// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/usage/UsageStats.java
// Copyright (C) 2014 The Android Open Source Project

//! Original API-34 UsageStats value and Parcel owner, shared by system-server and APP readers.
#[cfg(native_framework_libcore)]
use crate::native_usage_stats_value_abi;
use binder::{binder_impl::BorrowedParcel, StatusCode};
use crate::native_bundle::{Bundle, BundleWriteEntry, BundleWriteValue};
pub use native_usage_stats_value_abi::UsageStatsScalars;
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex, PoisonError}};

/// Original same SparseIntArray held by a UsageStats and its rollover continuation local.
pub type ActivityStates = Arc<Mutex<BTreeMap<i32, i32>>>;
/// Original same foreground-service ArrayMap held through rollover reload.
pub type ForegroundServiceStates = Arc<Mutex<Vec<(String, i32)>>>;

/// Original UsageStats object, including its live per-instance activity state.
pub struct UsageStats {
    package_name: Option<String>,
    scalars: UsageStatsScalars,
    // ArrayMap insertion/hash ordering is applied by the shared Bundle owner at write time.
    // UsageStats copy constructor clones the outer ArrayMap but shares each inner
    // action-count ArrayMap reference. Preserve that alias without sharing the outer value.
    chooser_counts: Vec<(String, Arc<Mutex<Vec<(String, i32)>>>)>,
    // SparseIntArray.put sorts by key and replaces an existing key.
    activities: ActivityStates,
    foreground_services: ForegroundServiceStates,
}

impl Clone for UsageStats {
    fn clone(&self) -> Self {
        Self { package_name: self.package_name.clone(), scalars: self.scalars,
            chooser_counts: self.chooser_counts.clone(),
            activities: Arc::new(Mutex::new(self.activities.lock()
                .unwrap_or_else(PoisonError::into_inner).clone())),
            foreground_services: Arc::new(Mutex::new(self.foreground_services.lock()
                .unwrap_or_else(PoisonError::into_inner).clone())) }
    }
}

mod activity_update;

impl Default for UsageStats {
    fn default() -> Self { Self::new(None, UsageStatsScalars::default()) }
}
impl From<UsageStatsScalars> for UsageStats {
    fn from(scalars: UsageStatsScalars) -> Self { Self::new(None, scalars) }
}
impl std::ops::Deref for UsageStats {
    type Target = UsageStatsScalars;
    fn deref(&self) -> &Self::Target { &self.scalars }
}
impl std::ops::DerefMut for UsageStats {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.scalars }
}

impl UsageStats {
    /// Original copy constructor returned through this same owner's existing SDK.
    /// The caller supplies the name resolved by original IntervalStats.deobfuscateData.
    pub fn copy_for_package(&self, package: &str) -> Self {
        let mut copy = self.clone();
        copy.package_name = Some(package.to_owned());
        copy
    }
    /// Transfers this original allocation to the existing same-owner SDK adopt operation.
    pub fn into_sdk_reference(self) -> *const c_void { Arc::into_raw(Arc::new(self)).cast() }
    fn new(package_name: Option<String>, scalars: UsageStatsScalars) -> Self {
        Self {
            package_name,
            scalars,
            chooser_counts: Vec::new(),
            activities: Arc::new(Mutex::new(BTreeMap::new())),
            foreground_services: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let package_name: Option<String> = parcel.read()?;
        let scalars = UsageStatsScalars {
            begin_time_stamp: parcel.read()?,
            end_time_stamp: parcel.read()?,
            last_time_used: parcel.read()?,
            last_time_visible: parcel.read()?,
            last_time_component_used: parcel.read()?,
            last_time_foreground_service_used: parcel.read()?,
            total_time_in_foreground: parcel.read()?,
            total_time_visible: parcel.read()?,
            total_time_foreground_service_used: parcel.read()?,
            launch_count: parcel.read()?,
            app_launch_count: parcel.read()?,
            last_event: parcel.read()?,
        };
        let mut value = Self::new(package_name, scalars);
        if let Some(outer) = Bundle::read_nullable(parcel)? {
            for (action, current) in outer.usage_stats_nested_bundle_entries()? {
                let mut counts = Vec::new();
                if let Some(current) = current {
                    for (key, count) in current.usage_stats_integer_entries()? {
                        // UsageStats.CREATOR discards non-positive chooser counts.
                        if count > 0 {
                            counts.push((key, count));
                        }
                    }
                }
                value.chooser_counts.push((action, Arc::new(Mutex::new(counts))));
            }
        }
        let count: i32 = parcel.read()?;
        // CREATOR's `for (i = 0; i < size; i++)` makes a negative size an empty array.
        for _ in 0..count {
            value.activities.lock().unwrap_or_else(PoisonError::into_inner)
                .insert(parcel.read()?, parcel.read()?);
        }
        if let Some(bundle) = Bundle::read_nullable(parcel)? {
            *value.foreground_services.lock().unwrap_or_else(PoisonError::into_inner) =
                bundle.usage_stats_integer_entries()?;
        }
        Ok(value)
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.package_name)?;
        let s = &self.scalars;
        parcel.write(&s.begin_time_stamp)?;
        parcel.write(&s.end_time_stamp)?;
        parcel.write(&s.last_time_used)?;
        parcel.write(&s.last_time_visible)?;
        parcel.write(&s.last_time_component_used)?;
        parcel.write(&s.last_time_foreground_service_used)?;
        parcel.write(&s.total_time_in_foreground)?;
        parcel.write(&s.total_time_visible)?;
        parcel.write(&s.total_time_foreground_service_used)?;
        parcel.write(&s.launch_count)?;
        parcel.write(&s.app_launch_count)?;
        parcel.write(&s.last_event)?;

        let inner_bundles = self
            .chooser_counts
            .iter()
            .map(|(_, counts)| {
                let counts = counts.lock().unwrap_or_else(PoisonError::into_inner);
                let entries = counts
                    .iter()
                    .map(|(key, count)| BundleWriteEntry {
                        key,
                        value: BundleWriteValue::Integer(*count),
                    })
                    .collect::<Vec<_>>();
                Bundle::from_typed_entries(&entries)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let chooser_entries = self
            .chooser_counts
            .iter()
            .zip(inner_bundles.iter())
            .map(|((action, _), inner)| BundleWriteEntry {
                key: action,
                value: BundleWriteValue::NestedBundle(inner),
            })
            .collect::<Vec<_>>();
        let chooser = Bundle::from_typed_entries(&chooser_entries)?;
        Bundle::write_nullable(parcel, Some(&chooser))?;

        let activities = self.activities.lock().unwrap_or_else(PoisonError::into_inner);
        parcel.write(&i32::try_from(activities.len()).map_err(|_| StatusCode::BAD_VALUE)?)?;
        for (key, event) in activities.iter() {
            parcel.write(key)?;
            parcel.write(event)?;
        }
        drop(activities);
        let foreground_services = self.foreground_services.lock().unwrap_or_else(PoisonError::into_inner);
        let service_entries = foreground_services
            .iter()
            .map(|(key, event)| BundleWriteEntry {
                key,
                value: BundleWriteValue::Integer(*event),
            })
            .collect::<Vec<_>>();
        let services = Bundle::from_typed_entries(&service_entries)?;
        Bundle::write_nullable(parcel, Some(&services))
    }
}

/// # Safety
/// `package` is a borrowed UTF-8 slice of `length` bytes or null for the original null field;
/// `scalars` is a readable snapshot. Invalid input returns null without publishing a value.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_new(
    package: *const u8,
    length: usize,
    scalars: *const UsageStatsScalars,
) -> *const c_void {
    if scalars.is_null() || (package.is_null() && length != 0) {
        return std::ptr::null();
    }
    let name = if package.is_null() {
        None
    } else {
        let bytes = std::slice::from_raw_parts(package, length);
        match std::str::from_utf8(bytes) {
            Ok(name) => Some(name.to_owned()),
            Err(_) => return std::ptr::null(),
        }
    };
    Arc::into_raw(Arc::new(UsageStats::new(name, *scalars))).cast()
}

/// # Safety
/// `value` is a live reference to this same UsageStats owner.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<UsageStats>());
}

/// # Safety
/// `value` is a live original UsageStats owner reference. The result owns a distinct
/// outer value while preserving the copy constructor's shared inner chooser maps.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_copy(value: *const c_void) -> *const c_void {
    Arc::into_raw(Arc::new((*value.cast::<UsageStats>()).clone())).cast()
}

/// # Safety
/// `value` is one owned reference to this same UsageStats owner.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<UsageStats>()));
}

/// # Safety
/// `value` is live and `parcel` is an exclusively writable AParcel.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_write(
    value: *const c_void,
    parcel: *mut c_void,
) -> i32 {
    let result = (|| -> Result<(), StatusCode> {
        let mut parcel =
            BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        (*value.cast::<UsageStats>()).write(&mut parcel)
    })();
    result.err().map_or(0, |error| error as i32)
}

/// # Safety
/// `parcel` has an exclusively readable cursor and `output` is writable. On success it receives
/// one strong owner reference; on error it remains null.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_read(
    parcel: *mut c_void,
    output: *mut *const c_void,
) -> i32 {
    if output.is_null() {
        return StatusCode::UNEXPECTED_NULL as i32;
    }
    output.write(std::ptr::null());
    let result = (|| -> Result<(), StatusCode> {
        let parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        let value = UsageStats::read(&parcel)?;
        output.write(Arc::into_raw(Arc::new(value)).cast());
        Ok(())
    })();
    result.err().map_or(0, |error| error as i32)
}

/// # Safety
/// `value` is live and `emit` consumes the borrowed package slice synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_package(
    value: *const c_void,
    output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool),
) {
    match &(*value.cast::<UsageStats>()).package_name {
        Some(name) => emit(output, name.as_ptr(), name.len(), true),
        None => emit(output, std::ptr::null(), 0, false),
    }
}

/// # Safety
/// `value` is a live UsageStats owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_total_time_in_foreground(value: *const c_void) -> i64 {
    (*value.cast::<UsageStats>())
        .scalars
        .total_time_in_foreground
}

/// # Safety
/// `value` is one live, uniquely owned reference from this value DSO. The borrowed UTF-8 slices
/// remain readable for this synchronous call; no pointer escapes into the stored maps.
#[no_mangle]
pub unsafe extern "C" fn native_usage_stats_put_chooser_count(
    value: *const c_void,
    action: *const u8,
    action_length: usize,
    category: *const u8,
    category_length: usize,
    count: i32,
) -> i32 {
    if value.is_null()
        || (action.is_null() && action_length != 0)
        || (category.is_null() && category_length != 0)
    {
        return StatusCode::BAD_VALUE as i32;
    }
    let action = if action_length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(action, action_length)
    };
    let category = if category_length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(category, category_length)
    };
    let result = (|| -> Result<(), StatusCode> {
        let action = std::str::from_utf8(action).map_err(|_| StatusCode::BAD_VALUE)?;
        let category = std::str::from_utf8(category).map_err(|_| StatusCode::BAD_VALUE)?;
        // Reconstitute the one existing strong reference temporarily. Arc::get_mut rejects a
        // cloned/in-flight value rather than silently mutating another consumer's snapshot.
        let mut owner = Arc::from_raw(value.cast::<UsageStats>());
        let result = match Arc::get_mut(&mut owner) {
            Some(usage) => {
                let index = usage
                    .chooser_counts
                    .iter()
                    .position(|(name, _)| name == action)
                    .unwrap_or_else(|| {
                        usage.chooser_counts.push((action.to_owned(),
                            Arc::new(Mutex::new(Vec::new()))));
                        usage.chooser_counts.len() - 1
                    });
                let mut counts = usage.chooser_counts[index].1.lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if let Some((_, old)) = counts.iter_mut().find(|(name, _)| name == category) {
                    *old = count;
                } else {
                    counts.push((category.to_owned(), count));
                }
                Ok(())
            }
            None => Err(StatusCode::BAD_VALUE),
        };
        let _ = Arc::into_raw(owner);
        result
    })();
    result.err().map_or(0, |cause| cause as i32)
}
