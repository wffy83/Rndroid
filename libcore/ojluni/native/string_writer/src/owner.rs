// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! StringWriter.java's default constructor, char[] append and toString used by CrashInfo.
//! The private StringBuffer is UTF-16 storage; its append/snapshot operations stay serialized.
//! This path never exposes getBuffer, invokes user code under its lock, or throws IOException.
//! flush/close have no effect in the original StringWriter; release only frees Native storage.
#![allow(missing_docs)]

use std::sync::Mutex;
struct Writer {
    // StringWriter's object monitor is independent of Writer.lock=buf/StringBuffer storage.
    object_monitor: native_monitor_client::Monitor,
    buffer: Mutex<Vec<u16>>,
}
/// Same original StringWriter allocation for same-Core Rust consumers.
pub struct StringWriter(Box<Writer>);
fn new_writer() -> Option<Box<Writer>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(16).ok()?;
    Some(Box::new(Writer { object_monitor: native_monitor_client::Monitor::new(),
        buffer: Mutex::new(buffer) }))
}
impl StringWriter {
    /// Original default constructor; None is the original allocation failure.
    pub fn new() -> Option<Self> { new_writer().map(Self) }
    /// Same StringWriter object monitor used by PrintWriter.lock=out.
    pub fn with_object_lock<T>(&self, body: impl FnOnce() -> T) -> T {
        let _monitor = self.0.object_monitor.enter();
        body()
    }
    /// The SAME StringBuffer append; false is its original allocation failure.
    pub fn write_units(&self, units: &[u16]) -> bool { self.0.write_units(units) }
    /// Original toString snapshots UTF16 under the same StringBuffer storage lock.
    pub fn snapshot(&self) -> Option<Vec<u16>> { self.0.snapshot() }
}
impl Writer {
    fn write_units(&self, units: &[u16]) -> bool {
        if units.is_empty() { return true; }
        let mut buffer = self.buffer.lock().unwrap();
        if buffer.try_reserve(units.len()).is_err() { return false; }
        buffer.extend_from_slice(units);
        true
    }
    fn snapshot(&self) -> Option<Vec<u16>> {
        let buffer = self.buffer.lock().unwrap();
        let mut copy = Vec::new();
        copy.try_reserve_exact(buffer.len()).ok()?;
        copy.extend_from_slice(&buffer);
        Some(copy)
    }
}
