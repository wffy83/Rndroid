// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/TimeoutRecord.java
//   Copyright (C) 2022 The Android Open Source Project

//! Original TimeoutRecord allocation shared by the timeout producer and AnrHelper.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;
mod latency;
/// Original per-record ANR latency owner.
pub use latency::AnrLatencyTracker;

/// Same timeout fields and per-record latency instance from the actual producer.
#[derive(Debug)]
pub struct TimeoutRecord {
    kind: i32,
    reason: Vec<u16>,
    end_uptime_millis: i64,
    end_taken_before_locks: bool,
    latency: Arc<AnrLatencyTracker>,
}
impl TimeoutRecord {
    fn ending_now(kind:i32, reason:Vec<u16>, before_locks:bool)->Arc<Self> {
        let end = native_handler_runtime::uptime_millis() as i64;
        Arc::new(Self {kind, reason, end_uptime_millis:end,
            end_taken_before_locks:before_locks,
            latency:Arc::new(AnrLatencyTracker::new(kind,end))})
    }
    /// Original forInputDispatchNoFocusedWindow/endingNow, kind 1.
    pub fn for_input_dispatch_no_focused_window(reason:Vec<u16>)->Arc<Self> {
        Self::ending_now(1,reason,true)
    }
    /// Original forInputDispatchWindowUnresponsive/endingNow, kind 2.
    pub fn for_input_dispatch_window_unresponsive(reason:Vec<u16>)->Arc<Self> {
        Self::ending_now(2,reason,true)
    }
    /// Original forJobService/endingNow, kind 9.
    pub fn for_job_service(reason:String)->Arc<Self> { Self::ending_now(9,reason.to_utf16_vec(),true) }
    /// Original forServiceExec/endingNow, kind 5.
    pub fn for_service_exec(reason:String)->Arc<Self> { Self::ending_now(5,reason.to_utf16_vec(),true) }
    /// Original forShortFgsTimeout/endingNow, kind 8.
    pub fn for_short_fgs_timeout(reason:String)->Arc<Self> { Self::ending_now(8,reason.to_utf16_vec(),true) }
    /// Original forContentProvider/endingApproximatelyNow, kind 6.
    pub fn for_content_provider(reason:String)->Arc<Self> { Self::ending_now(6,reason.to_utf16_vec(),false) }
    /// The broadcast owner supplies the original Intent.toString result (including its
    /// original receiver/timeout overload), without a Debug representation of the value.
    pub fn for_broadcast_receiver(reason:String)->Arc<Self> { Self::ending_now(3,reason.to_utf16_vec(),true) }
    /// Original mKind.
    pub fn kind(&self)->i32 {self.kind}
    /// Original mReason supplied by the timeout producer.
    pub fn reason_units(&self)->&[u16] {&self.reason}
    /// Original mEndUptimeMillis, sampled exactly once.
    pub fn end_uptime_millis(&self)->i64 {self.end_uptime_millis}
    /// Original mEndTakenBeforeLocks, including the approximate-provider case.
    pub fn end_taken_before_locks(&self)->bool {self.end_taken_before_locks}
    /// Same original tracker, retained independently by queued and early-dump work.
    pub fn latency(&self)->&Arc<AnrLatencyTracker> {&self.latency}
}
