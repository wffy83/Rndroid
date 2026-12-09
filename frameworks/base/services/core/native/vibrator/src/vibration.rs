// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vibrator/Vibration.java
// Copyright (C) 2020 The Android Open Source Project

//! Original Vibration instance identity, attribution and per-instance statistics.
//! HalVibration/effects and service/conductor composition remain separate, not success stubs.
#![allow(missing_docs)]
use native_framework::native_vibration_attributes::VibrationAttributes;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
#[cfg(not(native_services_image))]
#[allow(dead_code)] // This constructor uses only the message-less NPE path.
mod settings_exception;
#[cfg(native_services_image)]
use crate::vibrator_controller::settings_exception;
pub mod vibration_stats;
pub mod framework_stats_logger;
pub mod hal_vibration;
use vibration_stats::VibrationStats;
use native_framework::native_vibration_effect::combined::CombinedVibration;

/// Original immutable debug record. In particular this must not retain the Vibration or its
/// Binder token. Formatting/Parcel/dump APIs are not implied by this value constructor.
#[allow(dead_code)]
pub struct DebugInfo {
    create_time: i64, start_time: i64, end_time: i64, duration_ms: i64,
    effect: Option<Arc<CombinedVibration>>, original_effect: Option<Arc<CombinedVibration>>,
    scale: f32, caller_info: Arc<CallerInfo>, status: Status,
}
impl DebugInfo {
    // The admitted HalVibration caller has an already validated non-null CallerInfo.
    pub(crate) fn new(status: Status, stats: &VibrationStats, effect: Option<Arc<CombinedVibration>>,
        original_effect: Option<Arc<CombinedVibration>>, scale: f32, caller_info: Arc<CallerInfo>) -> Self {
        let create_time = stats.create_time_debug();
        let start_time = stats.start_time_debug();
        let end_time = stats.end_time_debug();
        let duration_ms = stats.duration_debug();
        Self { create_time, start_time, end_time, duration_ms, effect, original_effect,
            scale, caller_info, status }
    }
}

// This original service-local static is linked into SystemServer only, never APP images.
// AOSP uses AtomicInteger, then sign-extends the result into Vibration.id (long).
static NEXT_VIBRATION_ID: AtomicI32 = AtomicI32::new(1);
pub struct Vibration {
    id: i64,
    caller_info: Arc<CallerInfo>,
    caller_token: binder::SpIBinder,
    stats: VibrationStats,
}
impl Vibration {
    pub fn new(token: Option<binder::SpIBinder>, caller_info: Option<Arc<CallerInfo>>) -> binder::Result<Self> {
        // Field initializer precedes both requireNonNull calls, which precede ID allocation.
        let stats = VibrationStats::new();
        let null = || settings_exception::exception_optional_message(
            "java.lang.NullPointerException", binder::ExceptionCode::NULL_POINTER, None);
        let caller_token = token.ok_or_else(null)?;
        let caller_info = caller_info.ok_or_else(null)?;
        let id = i64::from(NEXT_VIBRATION_ID.fetch_add(1, SeqCst));
        Ok(Self { id, caller_info, caller_token, stats })
    }
    pub fn id(&self) -> i64 { self.id }
    pub fn caller_info(&self) -> &CallerInfo { &self.caller_info }
    pub fn caller_token(&self) -> &binder::SpIBinder { &self.caller_token }
    pub fn stats(&self) -> &VibrationStats { &self.stats }
}

/// Values from android/server/vibrator/vibratormanagerservice.proto, not invented error codes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Status {
    Unknown = 0,
    Running = 1,
    Finished = 2,
    FinishedUnexpected = 3,
    ForwardedToInputDevices = 4,
    CancelledBinderDied = 5,
    CancelledByScreenOff = 6,
    CancelledBySettingsUpdate = 7,
    CancelledByUser = 8,
    CancelledByUnknownReason = 9,
    CancelledSuperseded = 10,
    IgnoredErrorAppOps = 11,
    IgnoredErrorCancelling = 12,
    IgnoredErrorScheduling = 13,
    IgnoredErrorToken = 14,
    IgnoredAppOps = 15,
    IgnoredBackground = 16,
    IgnoredUnknownVibration = 17,
    IgnoredUnsupported = 18,
    IgnoredForExternal = 19,
    IgnoredForHigherImportance = 20,
    IgnoredForOngoing = 21,
    IgnoredForPower = 22,
    IgnoredForRingerMode = 23,
    IgnoredForSettings = 24,
    IgnoredSuperseded = 25,
    IgnoredFromVirtualDevice = 26,
}

/// Lightweight immutable attribution. Like the original, it must not retain a caller Binder,
/// service, Context or other resource-linked owner. Strings preserve null and UTF-16 contents.
#[derive(Debug, Eq, PartialEq)]
pub struct CallerInfo {
    attributes: Arc<VibrationAttributes>,
    uid: i32,
    display_id: i32,
    op_package: Option<Vec<u16>>,
    reason: Option<Vec<u16>>,
}
impl CallerInfo {
    /// A non-null attributes reference is selected by the original caller, never synthesized.
    pub fn new(attributes: Arc<VibrationAttributes>, uid: i32, display_id: i32,
        op_package: Option<Vec<u16>>, reason: Option<Vec<u16>>) -> Self {
        Self { attributes, uid, display_id, op_package, reason }
    }
    pub fn attributes(&self) -> &Arc<VibrationAttributes> { &self.attributes }
    pub fn uid(&self) -> i32 { self.uid }
    pub fn display_id(&self) -> i32 { self.display_id }
    pub fn op_package(&self) -> Option<&[u16]> { self.op_package.as_deref() }
    pub fn reason(&self) -> Option<&[u16]> { self.reason.as_deref() }
}

/// Original completion/cancellation value; retaining the caller info preserves endedBy's
/// object identity. Worker-created unexpected/token-error values use new(status) with null.
#[derive(Debug, Eq, PartialEq)]
pub struct EndInfo {
    status: Status,
    ended_by: Option<Arc<CallerInfo>>,
}
impl EndInfo {
    pub fn new(status: Status) -> Self { Self::with_ended_by(status, None) }
    pub fn with_ended_by(status: Status, ended_by: Option<Arc<CallerInfo>>) -> Self {
        Self { status, ended_by }
    }
    pub fn status(&self) -> Status { self.status }
    pub fn ended_by(&self) -> Option<&Arc<CallerInfo>> { self.ended_by.as_ref() }
}
