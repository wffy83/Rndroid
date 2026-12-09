// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/usage/UsageStats.java
// Copyright (C) 2014 The Android Open Source Project

//! C-layout transport for the one shared API-34 UsageStats value owner.
use std::ffi::c_void;

/// Original scalar fields, in `UsageStats.writeToParcel` order after package name.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct UsageStatsScalars {
    /// `mBeginTimeStamp`.
    pub begin_time_stamp: i64,
    /// `mEndTimeStamp`.
    pub end_time_stamp: i64,
    /// `mLastTimeUsed`.
    pub last_time_used: i64,
    /// `mLastTimeVisible`.
    pub last_time_visible: i64,
    /// `mLastTimeComponentUsed`.
    pub last_time_component_used: i64,
    /// `mLastTimeForegroundServiceUsed`.
    pub last_time_foreground_service_used: i64,
    /// `mTotalTimeInForeground`.
    pub total_time_in_foreground: i64,
    /// `mTotalTimeVisible`.
    pub total_time_visible: i64,
    /// `mTotalTimeForegroundServiceUsed`.
    pub total_time_foreground_service_used: i64,
    /// `mLaunchCount`.
    pub launch_count: i32,
    /// `mAppLaunchCount`.
    pub app_launch_count: i32,
    /// `mLastEvent`.
    pub last_event: i32,
}

extern "C" {
    /// # Safety
    /// `package` is borrowed for `length` bytes, `scalars` is readable, and both are valid.
    pub fn native_usage_stats_new(
        package: *const u8,
        length: usize,
        scalars: *const UsageStatsScalars,
    ) -> *const c_void;
    /// # Safety
    /// `value` is an owner reference that remains live during this call.
    pub fn native_usage_stats_retain(value: *const c_void);
    /// # Safety
    /// `value` is a live owner reference; success transfers one independent outer value.
    pub fn native_usage_stats_copy(value: *const c_void) -> *const c_void;
    /// # Safety
    /// `value` is one owned reference to the original value.
    pub fn native_usage_stats_release(value: *const c_void);
    /// # Safety
    /// `value` is live and `parcel` is an exclusively writable AParcel.
    pub fn native_usage_stats_write(value: *const c_void, parcel: *mut c_void) -> i32;
    /// # Safety
    /// `parcel` has an exclusively readable cursor and `output` is writable; success transfers
    /// one strong owner reference to `output`.
    pub fn native_usage_stats_read(parcel: *mut c_void, output: *mut *const c_void) -> i32;
    /// # Safety
    /// `value` is live; `emit` consumes a borrowed package UTF-8 slice before returning.
    pub fn native_usage_stats_package(
        value: *const c_void,
        output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool),
    );
    /// # Safety
    /// `value` is a live UsageStats owner reference.
    pub fn native_usage_stats_total_time_in_foreground(value: *const c_void) -> i64;
    /// # Safety
    /// `value` is the caller's sole strong owner reference; action/category are borrowed UTF-8
    /// slices (or null only for zero length). The mutation is synchronous and never retains them.
    pub fn native_usage_stats_put_chooser_count(
        value: *const c_void,
        action: *const u8,
        action_length: usize,
        category: *const u8,
        category_length: usize,
        count: i32,
    ) -> i32;
}
