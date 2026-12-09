// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SyncStatusProto/SyncStatisticsProto field dispatch. Unknown fields, wire
//! failures, bounded messages and stream skipping remain in shared ProtoInputStream.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sync_storage::owner::SyncStorageOwner;
use native_framework::native_proto_input::{Error, Input};
use native_framework::native_proto_output::{Error as OutputError, Output};

#[derive(Clone, Default, Debug)]
pub struct Stats {
    pub total_elapsed_time: i64,
    pub num_syncs: i32,
    pub num_failures: i32,
    pub num_cancels: i32,
    pub num_source_other: i32,
    pub num_source_local: i32,
    pub num_source_poll: i32,
    pub num_source_user: i32,
    pub num_source_periodic: i32,
    pub num_source_feed: i32,
}

#[derive(Clone, Default, Debug)]
pub struct SyncStatusInfo {
    pub authority_id: i32,
    pub last_success_time: i64,
    pub last_success_source: i32,
    pub last_failure_time: i64,
    pub last_failure_source: i32,
    pub last_failure_message: Option<Vec<u16>>,
    pub initial_failure_time: i64,
    pub pending: bool,
    pub initialize: bool,
    pub periodic_sync_times: Vec<i64>,
    pub last_events: Vec<(i64, Option<Vec<u16>>)>,
    pub last_today_reset_time: i64,
    pub total_stats: Stats,
    pub today_stats: Stats,
    pub yesterday_stats: Stats,
    pub per_source_last_success_times: [i64; 6],
    pub per_source_last_failure_times: [i64; 6],
}

#[derive(Clone, Default, Debug)]
pub struct DayStats {
    pub day: i32,
    pub success_count: i32,
    pub success_time: i64,
    pub failure_count: i32,
    pub failure_time: i64,
}

impl SyncStorageOwner {
    pub(in crate::sync_storage) fn write_status_info_locked(&self, output: &mut Output) -> Result<(), OutputError> {
        let mut index = 0;
        loop {
            let status = self.state().sync_status.values().nth(index).cloned();
            let Some(status) = status else { break; };
            index += 1;
            output.repeated(1, |out| {
                out.int32(2, status.authority_id)?;
                out.int64(3, status.last_success_time)?;
                out.int32(4, status.last_success_source)?;
                out.int64(5, status.last_failure_time)?;
                out.int32(6, status.last_failure_source)?;
                if let Some(message) = &status.last_failure_message { out.string_utf16(7, message)?; }
                out.int64(8, status.initial_failure_time)?;
                out.boolean(9, status.pending)?;
                out.boolean(10, status.initialize)?;
                for time in &status.periodic_sync_times { out.repeated_int64(11, *time)?; }
                for (time, message) in &status.last_events {
                    out.repeated(12, |out| {
                        out.int64(1, *time)?;
                        if let Some(message) = message { out.string_utf16(2, message)?; }
                        Ok(())
                    })?;
                }
                out.int64(13, status.last_today_reset_time)?;
                out.message(14, |out| write_stats(out, &status.total_stats))?;
                out.message(15, |out| write_stats(out, &status.today_stats))?;
                out.message(16, |out| write_stats(out, &status.yesterday_stats))?;
                for time in status.per_source_last_success_times { out.repeated_int64(17, time)?; }
                for time in status.per_source_last_failure_times { out.repeated_int64(18, time)?; }
                Ok(())
            })?;
        }
        let migrated = self.state().is_job_namespace_migrated;
        output.boolean(2, migrated)?;
        let fixed = self.state().is_job_attribution_fixed;
        output.boolean(3, fixed)
    }

    pub(in crate::sync_storage) fn write_day_stats_locked(&self, output: &mut Output) -> Result<(), OutputError> {
        for index in 0..28 {
            let stats = self.state().day_stats[index].clone();
            let Some(stats) = stats else { break; };
            output.repeated(1, |out| {
                out.int32(1, stats.day)?;
                out.int32(2, stats.success_count)?;
                out.int64(3, stats.success_time)?;
                out.int32(4, stats.failure_count)?;
                out.int64(5, stats.failure_time)
            })?;
        }
        Ok(())
    }
    /// Callers choose the original monitor boundary; construction does not acquire it.
    /// Successful entries are installed immediately;
    /// a later malformed record must not undo this prefix in the outer Exception catch.
    pub(in crate::sync_storage) fn read_status_info_locked(&self, input: &mut Input<'_>) -> Result<(), Error> {
        loop {
            match input.next_field()? {
                -1 => return Ok(()),
                1 => {
                    let token = input.start(1)?;
                    let mut status = read_status(input)?;
                    input.end(token)?;
                    let mut state = self.state();
                    if state.authorities.contains_key(&status.authority_id) {
                        status.pending = false;
                        state.sync_status.insert(status.authority_id, status);
                    }
                }
                2 => {
                    let value = input.read_boolean(2)?;
                    self.state().is_job_namespace_migrated = value;
                }
                3 => {
                    let value = input.read_boolean(3)?;
                    self.state().is_job_attribution_fixed = value;
                }
                _ => {}
            }
        }
    }

    pub(in crate::sync_storage) fn read_day_stats_locked(&self, input: &mut Input<'_>) -> Result<(), Error> {
        let mut count = 0;
        loop {
            match input.next_field()? {
                -1 => return Ok(()),
                1 => {
                    let token = input.start(1)?;
                    let stats = read_day_stats(input)?;
                    input.end(token)?;
                    self.state().day_stats[count] = Some(stats);
                    count += 1;
                    // AOSP stops without parsing a 29th entry or malformed trailing input.
                    if count == 28 { return Ok(()); }
                }
                _ => {}
            }
        }
    }
}

fn write_stats(output: &mut Output, stats: &Stats) -> Result<(), OutputError> {
    output.int64(1, stats.total_elapsed_time)?;
    for (field, value) in [stats.num_syncs, stats.num_failures, stats.num_cancels,
        stats.num_source_other, stats.num_source_local, stats.num_source_poll,
        stats.num_source_user, stats.num_source_periodic, stats.num_source_feed].iter().enumerate() {
        output.int32(field as u32 + 2, *value)?;
    }
    Ok(())
}

fn read_status(input: &mut Input<'_>) -> Result<SyncStatusInfo, Error> {
    let mut status = SyncStatusInfo::default();
    let mut field = input.next_field()?;
    if field == 2 {
        status.authority_id = input.read_int(2)?;
        field = input.next_field()?;
    }
    // nextField(fieldId) leaves an unmatched field fresh. Process it here; do not
    // consume it twice and accidentally skip the first non-authority field.
    let mut success_count = 0;
    let mut failure_count = 0;
    loop {
        match field {
            -1 => return Ok(status),
            2 => {
                log::warn!(target: "SyncManager", "Failed to read the authority id via fast-path; some data might not have been read.");
                status.authority_id = input.read_int(2)?;
            }
            3 => status.last_success_time = input.read_long(3)?,
            4 => status.last_success_source = input.read_int(4)?,
            5 => status.last_failure_time = input.read_long(5)?,
            6 => status.last_failure_source = input.read_int(6)?,
            7 => status.last_failure_message = Some(input.read_string(7)?.to_utf16_vec()),
            8 => status.initial_failure_time = input.read_long(8)?,
            9 => status.pending = input.read_boolean(9)?,
            10 => status.initialize = input.read_boolean(10)?,
            11 => status.periodic_sync_times.push(input.read_long(11)?),
            12 => {
                let token = input.start(12)?;
                let mut time = 0;
                let mut message = None;
                loop {
                    match input.next_field()? {
                        -1 => break,
                        1 => time = input.read_long(1)?,
                        2 => message = Some(input.read_string(2)?),
                        _ => {}
                    }
                }
                input.end(token)?;
                if let Some(message) = message { status.last_events.push((time, Some(message.to_utf16_vec()))); }
            }
            13 => status.last_today_reset_time = input.read_long(13)?,
            14..=16 => {
                let token = input.start(field)?;
                read_stats(input, match field {
                    14 => &mut status.total_stats,
                    15 => &mut status.today_stats,
                    _ => &mut status.yesterday_stats,
                })?;
                input.end(token)?;
            }
            17 => {
                let time = input.read_long(17)?;
                if success_count < 6 {
                    status.per_source_last_success_times[success_count] = time;
                    success_count += 1;
                } else { log::warn!(target: "SyncManager", "Attempted to read more per source last success times than expected; data might be corrupted."); }
            }
            18 => {
                let time = input.read_long(18)?;
                if failure_count < 6 {
                    status.per_source_last_failure_times[failure_count] = time;
                    failure_count += 1;
                } else { log::warn!(target: "SyncManager", "Attempted to read more per source last failure times than expected; data might be corrupted."); }
            }
            _ => {}
        }
        field = input.next_field()?;
    }
}

fn read_stats(input: &mut Input<'_>, stats: &mut Stats) -> Result<(), Error> {
    loop {
        match input.next_field()? {
            -1 => return Ok(()),
            1 => stats.total_elapsed_time = input.read_long(1)?,
            2 => stats.num_syncs = input.read_int(2)?,
            3 => stats.num_failures = input.read_int(3)?,
            4 => stats.num_cancels = input.read_int(4)?,
            5 => stats.num_source_other = input.read_int(5)?,
            6 => stats.num_source_local = input.read_int(6)?,
            7 => stats.num_source_poll = input.read_int(7)?,
            8 => stats.num_source_user = input.read_int(8)?,
            9 => stats.num_source_periodic = input.read_int(9)?,
            10 => stats.num_source_feed = input.read_int(10)?,
            _ => {}
        }
    }
}

fn read_day_stats(input: &mut Input<'_>) -> Result<DayStats, Error> {
    let mut stats = DayStats::default();
    let mut field = input.next_field()?;
    if field == 1 {
        stats.day = input.read_int(1)?;
        field = input.next_field()?;
    }
    loop {
        match field {
            -1 => return Ok(stats),
            1 => {
                log::warn!(target: "SyncManager", "Failed to read the day via fast-path; some data might not have been read.");
                stats.day = input.read_int(1)?;
            }
            2 => stats.success_count = input.read_int(2)?,
            3 => stats.success_time = input.read_long(3)?,
            4 => stats.failure_count = input.read_int(4)?,
            5 => stats.failure_time = input.read_long(5)?,
            _ => {}
        }
        field = input.next_field()?;
    }
}
