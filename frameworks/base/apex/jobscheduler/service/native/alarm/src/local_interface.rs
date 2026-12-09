// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IAlarmManager's original queryLocalInterface branch, using one narrow C-layout table.
//! The Binder remains the service identity; this table only bypasses same-process Parcel IPC.
use super::native_context_abi::StatusRef;
use super::native_pending_intent_client::NativePendingIntentLocalLease;
use std::ffi::c_void;

pub const DESCRIPTOR: &str = "android.app.IAlarmManager";

pub type SetResult = unsafe extern "C" fn(*mut c_void, StatusRef);
/// Completion of the same-process getNextAlarmClock call. The consumer observes only the
/// trigger time, but the owner still performs its complete incoming-user/permission query.
pub type NextAlarmResult = unsafe extern "C" fn(*mut c_void, StatusRef, bool, i64);

#[repr(C)]
pub struct LocalAlarmManager {
    /// `operation` is null or transfers one source-image lease before invocation.
    pub set: unsafe extern "C" fn(
        *mut c_void,
        *const u8,
        usize,
        i32,
        i64,
        i64,
        i64,
        i32,
        *mut NativePendingIntentLocalLease,
        *mut c_void,
        SetResult,
    ),
    /// Returns nullable AlarmClockInfo's trigger time without a replacement Binder authority.
    pub next_alarm_time: unsafe extern "C" fn(*mut c_void, i32, *mut c_void, NextAlarmResult),
    /// `remove(operation,null)` for the same Framework PendingIntent Binder identity.
    pub cancel_operation: unsafe extern "C" fn(
        *mut c_void, *mut NativePendingIntentLocalLease, *mut c_void, SetResult),
}
