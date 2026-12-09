// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 com.android.server.am.TraceErrorLogger, used by Watchdog's one report ID.

#[cfg(not(native_services_image))]
extern crate self as native_trace_error_logger;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_trace_client::{trace_counter, TAG_ACTIVITY_MANAGER};
use uuid::Uuid;

const COUNTER_PREFIX: &str = "ErrorId:";
const PLACEHOLDER_VALUE: i64 = 1;

/// Stateless original owner; a Watchdog instance retains its own value of this type.
pub struct TraceErrorLogger;

impl TraceErrorLogger {
    /// The Android 14 flag is unconditionally enabled.
    pub fn is_add_error_id_enabled(&self) -> bool { true }

    /// One RFC-4122 random version-4 ID per report, reused by traces and DropBox.
    pub fn generate_error_id(&self) -> Uuid { Uuid::new_v4() }

    /// Original process counter, through the shared android.os.Trace/libcutils client.
    pub fn add_process_info_and_error_id_to_trace(&self, process: &str, pid: i32, id: Uuid) {
        trace_counter(TAG_ACTIVITY_MANAGER,
            Some(&format!("{COUNTER_PREFIX}{process} {pid}#{id}")), PLACEHOLDER_VALUE);
    }

    /// Original subject counter from a UTF-16 timeout producer. The trace owner
    /// applies its original name limit/encoding only at this output boundary.
    pub fn add_subject_to_trace_utf16(&self, subject: &[u16], id: Uuid) {
        let mut name=format!("Subject(for ErrorId {id}):").to_utf16_vec();
        name.extend_from_slice(subject);
        native_framework::native_trace_client::trace_counter_utf16(
            TAG_ACTIVITY_MANAGER, Some(&name), PLACEHOLDER_VALUE);
    }

    /// Original subject counter, with the same ID as the process counter and report.
    pub fn add_subject_to_trace(&self, subject: &str, id: Uuid) {
        trace_counter(TAG_ACTIVITY_MANAGER,
            Some(&format!("Subject(for ErrorId {id}):{subject}")), PLACEHOLDER_VALUE);
    }
}
