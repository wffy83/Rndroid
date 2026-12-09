// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Status/stats legacy Parcel version dispatch; Parcel value-read semantics are supplied
//! by libbinder, including the old short-input zero values and cursor position.
use crate::sync_storage::{status::{DayStats, Stats, SyncStatusInfo}, owner::SyncStorageOwner};
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_sync_legacy_parcel_create(data: *const u8, size: usize, status: *mut i32) -> *mut c_void;
    fn native_sync_legacy_parcel_release(parcel: *mut c_void);
    fn native_sync_legacy_parcel_int(parcel: *mut c_void) -> i32;
    fn native_sync_legacy_parcel_long(parcel: *mut c_void) -> i64;
    fn native_sync_legacy_parcel_string(parcel: *mut c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize));
}

struct Parcel(NonNull<c_void>);
impl Drop for Parcel { fn drop(&mut self) { unsafe { native_sync_legacy_parcel_release(self.0.as_ptr()); } } }
impl Parcel {
    fn new(bytes: &[u8]) -> Result<Self, i32> {
        let mut status = 0;
        NonNull::new(unsafe { native_sync_legacy_parcel_create(bytes.as_ptr(), bytes.len(), &mut status) })
            .map(Self).ok_or(status)
    }
    fn int(&mut self) -> i32 { unsafe { native_sync_legacy_parcel_int(self.0.as_ptr()) } }
    fn long(&mut self) -> i64 { unsafe { native_sync_legacy_parcel_long(self.0.as_ptr()) } }
    fn string(&mut self) -> Option<Vec<u16>> {
        unsafe extern "C" fn receive(context: *mut c_void, data: *const u16, length: usize) {
            *context.cast::<Option<Vec<u16>>>() = if data.is_null() { None }
                else { Some(std::slice::from_raw_parts(data, length).to_vec()) };
        }
        let mut value = None;
        unsafe { native_sync_legacy_parcel_string(self.0.as_ptr(),
            (&mut value as *mut Option<Vec<u16>>).cast(), receive); }
        value
    }
}

impl SyncStorageOwner {
    pub(in crate::sync_storage) fn read_legacy_statistics_locked(&self, bytes: &[u8]) -> Result<(), i32> {
        let mut parcel = Parcel::new(bytes)?;
        let mut index = 0;
        loop {
            let token = parcel.int();
            if token == 0 { return Ok(()); }
            if token != 100 && token != 101 {
                log::warn!(target: "SyncManager", "Unknown stats token: {token}");
                return Ok(());
            }
            let mut day = parcel.int();
            if token == 100 { day = day.wrapping_sub(2009).wrapping_add(14245); }
            let stats = DayStats { day, success_count: parcel.int(), success_time: parcel.long(),
                failure_count: parcel.int(), failure_time: parcel.long() };
            if index < 28 { self.state().day_stats[index] = Some(stats); index += 1; }
        }
    }

    /// Keeps Parcel String UTF-16 and nullable event values until the shared proto writer.
    pub(in crate::sync_storage) fn read_legacy_status_locked(&self, bytes: &[u8]) -> Result<(), LegacyStatusError> {
        let mut parcel = Parcel::new(bytes).map_err(LegacyStatusError::Parcel)?;
        loop {
            let token = parcel.int();
            if token == 0 { return Ok(()); }
            if token != 100 {
                log::warn!(target: "SyncManager", "Unknown status token: {token}");
                return Ok(());
            }
            match read_status(&mut parcel) {
                Ok(mut status) => {
                    let mut state = self.state();
                    if state.authorities.contains_key(&status.authority_id) {
                        status.pending = false;
                        state.sync_status.insert(status.authority_id, status);
                    }
                }
                Err(LegacyStatusError::ArrayLength) => {
                    log::error!(target: "SyncManager", "Unable to parse some sync status: bad array lengths");
                }
                Err(error) => return Err(error),
            }
        }
    }
}

#[derive(Debug)]
pub enum LegacyStatusError { Parcel(i32), ArrayLength }
impl std::fmt::Display for LegacyStatusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{self:?}") }
}
impl std::error::Error for LegacyStatusError {}

fn read_status(parcel: &mut Parcel) -> Result<SyncStatusInfo, LegacyStatusError> {
    let version = parcel.int();
    if version != 6 && version != 1 { log::warn!(target: "SyncStatusInfo", "Unknown version: {version}"); }
    let mut status = SyncStatusInfo { authority_id: parcel.int(), ..Default::default() };
    status.total_stats.total_elapsed_time = parcel.long();
    status.total_stats.num_syncs = parcel.int();
    status.total_stats.num_source_poll = parcel.int();
    status.total_stats.num_source_other = parcel.int();
    status.total_stats.num_source_local = parcel.int();
    status.total_stats.num_source_user = parcel.int();
    status.last_success_time = parcel.long();
    status.last_success_source = parcel.int();
    status.last_failure_time = parcel.long();
    status.last_failure_source = parcel.int();
    status.last_failure_message = parcel.string();
    status.initial_failure_time = parcel.long();
    status.pending = parcel.int() != 0;
    status.initialize = parcel.int() != 0;
    if version != 1 {
        let count = parcel.int();
        for _ in 0..count { status.periodic_sync_times.push(parcel.long()); }
        if version >= 3 {
            let count = parcel.int();
            for _ in 0..count {
                let time = parcel.long();
                let message = parcel.string();
                status.last_events.push((time, message));
            }
        }
    }
    if version < 4 {
        status.total_stats.num_source_periodic = status.total_stats.num_syncs
            .wrapping_sub(status.total_stats.num_source_local)
            .wrapping_sub(status.total_stats.num_source_poll)
            .wrapping_sub(status.total_stats.num_source_other)
            .wrapping_sub(status.total_stats.num_source_user).max(0);
    } else { status.total_stats.num_source_periodic = parcel.int(); }
    if version >= 5 {
        status.total_stats.num_source_feed = parcel.int();
        status.total_stats.num_failures = parcel.int();
        status.total_stats.num_cancels = parcel.int();
        status.last_today_reset_time = parcel.long();
        status.today_stats = read_stats(parcel);
        status.yesterday_stats = read_stats(parcel);
    }
    if version >= 6 {
        for target in [&mut status.per_source_last_success_times, &mut status.per_source_last_failure_times] {
            if parcel.int() != target.len() as i32 { return Err(LegacyStatusError::ArrayLength); }
            for time in target { *time = parcel.long(); }
        }
    }
    Ok(status)
}
fn read_stats(parcel: &mut Parcel) -> Stats {
    Stats { total_elapsed_time: parcel.long(), num_syncs: parcel.int(), num_source_poll: parcel.int(),
        num_source_other: parcel.int(), num_source_local: parcel.int(), num_source_user: parcel.int(),
        num_source_periodic: parcel.int(), num_source_feed: parcel.int(), num_failures: parcel.int(),
        num_cancels: parcel.int() }
}
