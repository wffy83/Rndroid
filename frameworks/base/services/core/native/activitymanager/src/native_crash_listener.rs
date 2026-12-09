// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/NativeCrashListener.java
// Copyright (C) 2013 The Android Open Source Project

//! API-34 `NativeCrashListener` debuggerd socket parser and typed carrier.
//!
//! debuggerd sends its native-crash header and tombstone over the fixed
//! `/data/system/ndebugsocket` Unix socket. This module owns source-protocol
//! parsing, the ProcessList receipt sequence, and the exact native `CrashInfo`
//! construction. It owns neither ProcessList records, AppErrors policy, nor
//! AppExitInfo. In particular, AppExitInfo's initial native-crash note remains
//! on the later `handleApplicationCrashInner` / AppErrors `noteAppKill` path,
//! and zygote SIGCHLD remains ProcessList-owned.
//!
//! The concrete socket host lives in `libnative_activity_manager_service`, where it can retain
//! the one `Arc<ActivityManagerComponentOwner>` and call its real
//! `handleApplicationCrashInner` entry directly. This runtime crate deliberately exposes only
//! the narrow parser output needed by that host; it has no reporter callback, mock, local crash
//! handler, PID registry, or AppExitInfo substitute.

use super::process::{ProcessListAuthority, ProcessListNativeCrashReceipt};
use std::ffi::CStr;
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const SOCKET_TIMEOUT: Duration = Duration::from_secs(10);
const CRASH_HEADER_BYTES: usize = 9;
const TOMBSTONE_CHUNK_BYTES: usize = 4_096;

/// The API-34 `handleApplicationCrashInner` event label selected by debuggerd's recoverability
/// bit. It is deliberately not an AppExitInfo reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeCrashListenerEventType {
    /// API-34 debuggerd's non-recoverable `"native_crash"` event.
    NativeCrash,
    /// API-34 recoverable GWP-ASan `"native_recoverable_crash"` event.
    NativeRecoverableCrash,
}

impl NativeCrashListenerEventType {
    /// The exact AMS event-type string consumed by the later native-crash reporter route.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NativeCrash => "native_crash",
            Self::NativeRecoverableCrash => "native_recoverable_crash",
        }
    }
}

/// The exact nine-field API-34 `ApplicationErrorReport.CrashInfo` produced by
/// `NativeCrashListener.NativeCrashReporter`.
///
/// The listener creates this only from the debuggerd signal and raw tombstone. It does not retain
/// it as AMS state or decide AppErrors/AppExitInfo policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeCrashListenerCrashInfo {
    /// Nullable API-34 `ParcelableCrashInfo.exceptionHandlerClassName` field.
    pub exception_handler_class_name: Option<String>,
    /// Nullable API-34 `ParcelableCrashInfo.exceptionClassName` field.
    pub exception_class_name: Option<String>,
    /// Nullable API-34 `ParcelableCrashInfo.exceptionMessage` field.
    pub exception_message: Option<String>,
    /// Nullable API-34 `ParcelableCrashInfo.throwFileName` field.
    pub throw_file_name: Option<String>,
    /// Nullable API-34 `ParcelableCrashInfo.throwClassName` field.
    pub throw_class_name: Option<String>,
    /// Nullable API-34 `ParcelableCrashInfo.throwMethodName` field.
    pub throw_method_name: Option<String>,
    /// API-34 `ParcelableCrashInfo.throwLineNumber` field.
    pub throw_line_number: i32,
    /// Nullable API-34 `ParcelableCrashInfo.stackTrace` field.
    pub stack_trace: Option<String>,
    /// Nullable API-34 `ParcelableCrashInfo.crashTag` field.
    pub crash_tag: Option<String>,
}

impl NativeCrashListenerCrashInfo {
    fn from_debuggerd(signal: i32, tombstone: String) -> Self {
        Self {
            // `new CrashInfo()` leaves these two fields at their Java defaults.
            exception_handler_class_name: None,
            crash_tag: None,
            exception_class_name: Some("Native crash".to_owned()),
            exception_message: signal_description(signal),
            throw_file_name: Some("unknown".to_owned()),
            throw_class_name: Some("unknown".to_owned()),
            throw_method_name: Some("unknown".to_owned()),
            throw_line_number: 0,
            stack_trace: Some(tombstone),
        }
    }
}

/// One debuggerd carrier after ProcessList has supplied a current typed process receipt.
///
/// `process` is intentionally opaque across the eventual AMS reporter boundary: no listener
/// code can synthesize or downgrade it to a PID registry/snapshot. The concrete receiver
/// must consume this report through its original `handleApplicationCrashInner` / AppErrors route.
#[derive(Debug)]
pub struct NativeCrashListenerCrashReport {
    process: ProcessListNativeCrashReceipt,
    event_type: NativeCrashListenerEventType,
    crash_info: NativeCrashListenerCrashInfo,
}

impl NativeCrashListenerCrashReport {
    /// The ProcessList-signed generation selected/revalidated for this native crash.
    pub fn process(&self) -> &ProcessListNativeCrashReceipt {
        &self.process
    }

    /// The revalidated ProcessRecord name that API-34 passes to `handleApplicationCrashInner`.
    pub fn process_name(&self) -> &str {
        self.process.process_name()
    }

    /// The exact source event label for the later AMS report path.
    pub fn event_type(&self) -> NativeCrashListenerEventType {
        self.event_type
    }

    /// The source-created `CrashInfo` payload.
    pub fn crash_info(&self) -> &NativeCrashListenerCrashInfo {
        &self.crash_info
    }

    /// Transfers the exact receipt and debuggerd-derived payload to the real AMS reporter.
    pub fn into_parts(
        self,
    ) -> (
        ProcessListNativeCrashReceipt,
        NativeCrashListenerEventType,
        NativeCrashListenerCrashInfo,
    ) {
        (self.process, self.event_type, self.crash_info)
    }
}

/// One complete socket carrier whose final reporting must run on `NativeCrashReport`.
///
/// The fields remain private: only [`consume_native_crash_data`] can issue this capability from
/// a complete debuggerd input after ProcessList has performed its source-order receipt checks.
/// The service host consumes it once on the API-34 `NativeCrashReport` thread to construct the
/// exact `CrashInfo` payload.
pub struct NativeCrashListenerParsedReport {
    process: ProcessListNativeCrashReceipt,
    event_type: NativeCrashListenerEventType,
    signal: i32,
    tombstone: String,
}

impl NativeCrashListenerParsedReport {
    /// Consumes the parser-issued capability into the exact typed AMS crash report.
    pub fn into_report(self) -> NativeCrashListenerCrashReport {
        NativeCrashListenerCrashReport {
            process: self.process,
            event_type: self.event_type,
            crash_info: NativeCrashListenerCrashInfo::from_debuggerd(self.signal, self.tombstone),
        }
    }
}

/// Parses one accepted debuggerd peer and returns only a fresh canonical ProcessList receipt.
///
/// `None` represents API-34's normal ignored cases: malformed header, negative PID, absent
/// record, persistent record before dump read, or stale generation after dump read. The caller
/// still must acknowledge and close that peer.
pub fn consume_native_crash_data(
    peer: &mut UnixStream,
    processes: &ProcessListAuthority,
) -> io::Result<Option<NativeCrashListenerParsedReport>> {
    peer.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    peer.set_write_timeout(Some(SOCKET_TIMEOUT))?;

    // The socket is protected by the same SELinux rule as API-34's Java listener: only
    // debuggerd crash_dump may connect, so no listener-local PID or credential substitute exists.
    let mut header = [0u8; CRASH_HEADER_BYTES];
    if peer.read_exact(&mut header).is_err() {
        log::error!("NativeCrashListener unable to read debuggerd header");
        return Ok(None);
    }
    let pid = i32::from_be_bytes([header[0], header[1], header[2], header[3]]);
    let signal = i32::from_be_bytes([header[4], header[5], header[6], header[7]]);
    let recoverable_gwp_asan_crash = header[8] != 0;
    if pid < 0 {
        log::error!("NativeCrashListener received bogus debuggerd pid {pid}");
        return Ok(None);
    }

    // This is API-34's mPidsSelfLocked lookup. ProcessList owns the canonical PID record and
    // returns no data for an absent/dead/replaced process; the listener never scans or copies it.
    let Some(receipt) = processes.find_native_crash_process(pid) else {
        log::warn!("NativeCrashListener could not find ProcessRecord for pid {pid}");
        return Ok(None);
    };
    // Source order matters: persistent apps are rejected before even reading the tombstone.
    if receipt.is_persistent() {
        return Ok(None);
    }

    let tombstone = read_tombstone(peer)?;
    // The ProcessList call is the final receipt/generation guard. For nonrecoverable reports it
    // also atomically performs the original ProcessErrorState crashing/force-crash-report
    // preparation under its process lock. The listener owns no error-state mutation itself.
    let receipt = if recoverable_gwp_asan_crash {
        processes.revalidate_native_crash_process(&receipt)
    } else {
        processes.prepare_nonrecoverable_native_crash_report(&receipt)
    };
    let Some(receipt) = receipt else {
        log::warn!("NativeCrashListener discarded stale native crash report for pid {pid}");
        return Ok(None);
    };

    Ok(Some(NativeCrashListenerParsedReport {
        process: receipt,
        event_type: if recoverable_gwp_asan_crash {
            NativeCrashListenerEventType::NativeRecoverableCrash
        } else {
            NativeCrashListenerEventType::NativeCrash
        },
        signal,
        tombstone,
    }))
}

fn read_tombstone(peer: &mut UnixStream) -> io::Result<String> {
    let mut chunk = [0u8; TOMBSTONE_CHUNK_BYTES];
    let mut report = Vec::with_capacity(TOMBSTONE_CHUNK_BYTES);
    loop {
        let bytes = peer.read(&mut chunk)?;
        if bytes == 0 {
            // API-34 accepts EOF after a complete header and reports the accumulated text.
            break;
        }
        if chunk[bytes - 1] == 0 {
            // Match Java exactly: only a NUL at the end of the received chunk is the EOD token.
            report.extend_from_slice(&chunk[..bytes - 1]);
            break;
        }
        report.extend_from_slice(&chunk[..bytes]);
    }
    // `new String(bytes, "UTF-8")` uses replacement decoding for malformed tombstone bytes.
    Ok(String::from_utf8_lossy(&report).into_owned())
}

fn signal_description(signal: i32) -> Option<String> {
    // `Os.strsignal(signal)` is the source mapping. Copy immediately because libc may return a
    // shared C buffer; a null result is kept null rather than manufacturing an error message.
    let description = unsafe { libc::strsignal(signal) };
    if description.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(description) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}
