/*
 * Copyright (C) 2016 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations under it.
 */
//! Original libcore.io.IoTracker per-stream state, not a process policy or central I/O manager.

#[cfg(not(native_core_libart_image))]
extern crate self as native_io_tracker;

use native_block_guard_abi::{Failure, Operation};
#[cfg(native_framework_libcore)]
use crate::native_block_guard::thread_operation;
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::thread_operation;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
/// Original counters are not synchronized; separate atomic loads/stores only avoid Rust data
/// races, without adding a callback lock or making the original increments transactional.
pub struct IoTracker { operations: AtomicI32, bytes: AtomicI32, open: AtomicBool, writing: AtomicBool }
impl Default for IoTracker {
    fn default() -> Self { Self { operations: AtomicI32::new(0), bytes: AtomicI32::new(0),
        open: AtomicBool::new(true), writing: AtomicBool::new(false) } }
}
impl IoTracker {
    /// Selected FileOutputStream WRITE branch; default READ changes to WRITE on the first call.
    /// Non-null failure retains the original policy payload; the isOpen update is skipped if it fails.
    pub fn track_write(&self, count: i32) -> Failure {
        self.track(count, true)
    }
    /// Original FileInputStream READ branch. Reuses this stream's counters and one-shot gate.
    pub fn track_read(&self, count: i32) -> Failure { self.track(count, false) }
    fn track(&self, count: i32, writing: bool) -> Failure {
        if self.writing.load(Relaxed) != writing {
            self.operations.store(0, Relaxed); self.bytes.store(0, Relaxed); self.writing.store(writing, Relaxed);
        }
        self.operations.store(self.operations.load(Relaxed).wrapping_add(1), Relaxed);
        self.bytes.store(self.bytes.load(Relaxed).wrapping_add(count), Relaxed);
        if self.open.load(Relaxed) && self.operations.load(Relaxed) > 10 && self.bytes.load(Relaxed) < 5120 {
            let failure = thread_operation(Operation::UnbufferedIo);
            if !failure.payload.is_null() { return failure; }
            self.open.store(false, Relaxed);
        }
        Failure::success()
    }
}
