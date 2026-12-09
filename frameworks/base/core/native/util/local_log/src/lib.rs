// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete android.util.LocalLog / ReadOnlyLocalLog from core/java/android/util/LocalLog.java.
//! This bounded diagnostic log is distinct from com.android.internal.util.LocalLog.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_util_local_log;

use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{collections::VecDeque, io::{self, Write}, sync::{Arc, Mutex}};

const NULL: &[u16] = &[110, 117, 108, 108];
const NEWLINE: &[u16] = &[10];

struct Lines {
    entries: VecDeque<Arc<Vec<u16>>>,
    generation: u64,
}
struct Inner {
    max_lines: usize,
    use_local_timestamps: bool,
    // The recursive gate retains the original append/dump serialization domain; the short
    // field mutex is never held across a writer callback. This is not a Java Object monitor.
    gate: ReentrantMutex<()>,
    lines: Mutex<Lines>,
}

/// One original bounded log, with an immutable per-instance timestamp choice.
///
/// Holding table:
/// - inner / shared owning / bounded lines and their serialization domain / last log or read-only view.
/// - inner.lines.entries / owned immutable UTF-16 values / diagnostics / eviction or last view.
/// Actual dump consumers are the clock/time-zone owners' Vec sinks and Net/Connectivity's
/// std::Write sinks. No current writer calls back into this log; the gate also permits native
/// synchronous reentry without holding the deque borrow. Invalid structural iterator mutation
/// is reported at the next read as io::Error, rather than recreating a Java exception object.
/// No Java String identity, emitter thread, process cache or logcat output is introduced.
pub struct LocalLog {
    inner: Arc<Inner>,
}

impl LocalLog {
    /// Original one-argument constructor: use the current Core default time zone.
    pub fn new(max_lines: i32) -> Self {
        Self::with_timestamps(max_lines, true)
    }

    /// Original two-argument constructor. VecDeque supplies the private queue mechanism;
    /// allocation follows the existing Native std allocation contract, not Java ArrayDeque.
    pub fn with_timestamps(max_lines: i32, use_local_timestamps: bool) -> Self {
        Self { inner: Arc::new(Inner {
            max_lines: max_lines.max(0) as usize,
            use_local_timestamps,
            gate: ReentrantMutex::new(()),
            lines: Mutex::new(Lines { entries: VecDeque::new(), generation: 0 }),
        }) }
    }

    /// Native spelling retained for the two clock/time-zone owners' constant false argument.
    pub fn with_utc_timestamps(max_lines: i32) -> Self {
        Self::with_timestamps(max_lines, false)
    }

    /// Existing Native UTF-8 value facade. Timestamp errors retain the actual Core cause.
    pub fn log(&self, message: &str) -> Result<(), CallbackFailure> {
        self.record(message.encode_utf16())
    }

    /// Original nullable UTF-16 input; null is the concatenation text "null", not empty.
    pub fn log_utf16(&self, message: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.record(message.unwrap_or(NULL).iter().copied())
    }

    fn record(&self, message: impl Iterator<Item = u16>) -> Result<(), CallbackFailure> {
        // This test precedes both clock samples and any default-zone lookup.
        if self.inner.max_lines == 0 { return Ok(()); }
        let prefix = if self.inner.use_local_timestamps {
            let now = native_core_oj::native_java_time::LocalDateTime::now()
                .map_err(CallbackFailure::new)?;
            format!("{} - ", now.iso_string())
        } else {
            // Preserve Duration.ofMillis(elapsedRealtime()) then Instant.now(), in that order.
            let elapsed = native_handler_runtime::elapsed_realtime_millis();
            let duration = elapsed_duration(elapsed);
            let instant = chrono::Utc::now()
                .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
            format!("{duration} / {instant} - ")
        };
        // Formatting is complete before entering the original append serialization domain.
        let line = Arc::new(prefix.encode_utf16().chain(message).collect());
        let _gate = self.inner.gate.lock();
        let mut lines = self.inner.lines.lock().unwrap_or_else(|e| e.into_inner());
        while lines.entries.len() >= self.inner.max_lines { lines.entries.pop_front(); }
        lines.entries.push_back(line);
        lines.generation = lines.generation.wrapping_add(1);
        Ok(())
    }

    /// Same ordered diagnostic output; unused FileDescriptor/args overloads fold into this
    /// value operation and do not close any descriptor. Only the actual std::Write boundary
    /// converts UTF-16 to UTF-8 (isolated surrogates become U+FFFD at this byte sink).
    /// Callers needing arbitrary UTF-16 use dump_utf16 instead.
    pub fn dump(&self, indent: &str, writer: &mut dyn Write) -> io::Result<()> {
        let indent: Vec<u16> = indent.encode_utf16().collect();
        self.dump_utf16(Some(&indent), &mut |units| write_utf16(writer, units))
    }

    /// Whole original dump domain, nullable indent and partial output preserved. The sink
    /// borrows only the current immutable line, never the deque or a field/array guard.
    pub fn dump_utf16(&self, indent: Option<&[u16]>,
        write: &mut impl FnMut(&[u16]) -> io::Result<()>) -> io::Result<()> {
        self.inner.dump(false, Some(indent.unwrap_or(NULL)), write)
    }

    /// Dumps newest first through the existing Native UTF-8 byte sink.
    pub fn reverse_dump(&self, writer: &mut dyn Write) -> io::Result<()> {
        self.reverse_dump_utf16(&mut |units| write_utf16(writer, units))
    }

    /// Dumps newest first while preserving every original UTF-16 unit.
    pub fn reverse_dump_utf16(&self,
        write: &mut impl FnMut(&[u16]) -> io::Result<()>) -> io::Result<()> {
        self.inner.dump(true, None, write)
    }

    /// A new read-only view owns the same log state, not a snapshot or second queue.
    pub fn read_only_local_log(&self) -> ReadOnlyLocalLog {
        ReadOnlyLocalLog { inner: Arc::clone(&self.inner) }
    }
}

/// Original read-only forwarding view. Unused fd/args fold into the same output calls.
/// Holding table: inner / shared owning / same bounded log / last mutable or read-only view.
pub struct ReadOnlyLocalLog {
    inner: Arc<Inner>,
}
impl ReadOnlyLocalLog {
    /// Forwards the original ordered dump to this same log state.
    pub fn dump(&self, writer: &mut dyn Write) -> io::Result<()> {
        self.inner.dump(false, Some(&[]), &mut |units| write_utf16(writer, units))
    }
    /// Forwards the original newest-first dump to this same log state.
    pub fn reverse_dump(&self, writer: &mut dyn Write) -> io::Result<()> {
        self.inner.dump(true, None, &mut |units| write_utf16(writer, units))
    }
    /// UTF-16-preserving equivalent of this view's same PrintWriter forwarding operation.
    pub fn dump_utf16(&self,
        write: &mut impl FnMut(&[u16]) -> io::Result<()>) -> io::Result<()> {
        self.inner.dump(false, Some(&[]), write)
    }
    /// Forwards the newest-first dump without UTF-16 conversion.
    pub fn reverse_dump_utf16(&self,
        write: &mut impl FnMut(&[u16]) -> io::Result<()>) -> io::Result<()> {
        self.inner.dump(true, None, write)
    }
}

impl Inner {
    fn dump(&self, reverse: bool, indent: Option<&[u16]>,
        write: &mut impl FnMut(&[u16]) -> io::Result<()>) -> io::Result<()> {
        let _gate = self.gate.lock();
        let (count, generation) = {
            let lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
            (lines.entries.len(), lines.generation)
        };
        for offset in 0..count {
            let line = {
                let lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
                // ArrayDeque's iterator is invalid after structural callback mutation. At
                // this Native value boundary report that misuse as an IO error at the next
                // read, never borrow a stale entry or snapshot the entire mutable queue.
                if lines.generation != generation { None } else {
                    let index = if reverse { count - 1 - offset } else { offset };
                    Some(Arc::clone(&lines.entries[index]))
                }
            };
            let line = line.ok_or_else(|| io::Error::new(
                io::ErrorKind::Other, "LocalLog changed during dump"))?;
            if let Some(indent) = indent { write(indent)?; }
            write(&line)?;
            write(NEWLINE)?;
            // No extra generation check after the last original iterator next().
        }
        Ok(())
    }
}

fn write_utf16(writer: &mut dyn Write, units: &[u16]) -> io::Result<()> {
    writer.write_all(String::from_utf16_lossy(units).as_bytes())
}

// Duration.ofMillis(elapsedRealtime()).toString() for the nonnegative boot clock. Preserve
// ISO units and the shortest fraction; this is a value formatter, not a Java Duration object.
fn elapsed_duration(elapsed: u64) -> String {
    let seconds = elapsed / 1000;
    let (hours, minutes, secs, millis) =
        (seconds / 3600, seconds / 60 % 60, seconds % 60, elapsed % 1000);
    let mut duration = String::from("PT");
    if hours != 0 { duration.push_str(&format!("{hours}H")); }
    if minutes != 0 { duration.push_str(&format!("{minutes}M")); }
    if secs != 0 || millis != 0 || duration.len() == 2 {
        duration.push_str(&secs.to_string());
        if millis != 0 {
            duration.push('.');
            duration.push_str(format!("{millis:03}").trim_end_matches('0'));
        }
        duration.push('S');
    }
    duration
}
