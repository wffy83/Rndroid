// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Deflater selected GZIP path; its mature Deflater.c peer owns zlib.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_close_guard as guard;
use native_monitor_client::Monitor;
use std::{cell::{Cell, RefCell}, ffi::{c_char, c_void}, ptr, sync::{Arc, Mutex}};

#[repr(C)]
struct Init { address: *mut c_void, code: i32, message: *const c_char }
#[repr(C)]
struct Step { code: i32, consumed: i32, produced: i32, finished: u8, message: *const c_char }
extern "C" {
    fn native_deflater_init(level: i32, strategy: i32, nowrap: u8) -> Init;
    fn native_deflater_step(address: *mut c_void, input: *const u8, input_length: i32,
        output: *mut u8, output_length: i32, finish: u8) -> Step;
    fn native_deflater_end(address: *mut c_void) -> i32;
}
/// Actual peer outcomes: allocation=1, invalid params=2, InternalError=3,
/// closed Deflater=4, null zsRef=5, reporter failure=7, input bounds=8.
/// Message is the same peer diagnostic, consumed synchronously.
pub struct Outcome { pub code: i32, pub value: i64, pub message: *const c_char,
    pub failure: guard::Failure }
impl Outcome {
    fn value(value: i64) -> Self { Self { code: 0, value, message: ptr::null(),
        failure: guard::Failure::success() } }
    fn error(code: i32, message: *const c_char) -> Self { Self { code, value: 0, message,
        failure: guard::Failure::success() } }
}
enum Input { Bytes(Arc<Vec<u8>>), Buffer(Arc<Mutex<Vec<u8>>>) }
pub struct Deflater {
    zs_monitor: Monitor,
    zs_initialized: bool,
    address: Cell<*mut c_void>,
    input: RefCell<Option<Input>>,
    off: Cell<i32>, len: Cell<i32>,
    finish: Cell<bool>, finished: Cell<bool>,
    bytes_read: Cell<i64>, bytes_written: Cell<i64>,
    guard: guard::CloseGuard,
}
impl Deflater {
    /// GZIP's actual new Deflater(DEFAULT_COMPRESSION, true).
    pub fn new() -> (Self, Outcome) {
        let guard = guard::CloseGuard::get();
        let init = unsafe { native_deflater_init(-1, 0, 1) };
        let owner = Self { zs_monitor: Monitor::new(), zs_initialized: init.code == 0,
            address: Cell::new(init.address),
            input: RefCell::new(None), off: Cell::new(0), len: Cell::new(0),
            finish: Cell::new(false), finished: Cell::new(false),
            bytes_read: Cell::new(0), bytes_written: Cell::new(0), guard };
        let result = if init.code != 0 { Outcome::error(init.code, init.message) }
            else if owner.guard.open_literal(guard::Closer::End, None).is_err() { Outcome::error(1, ptr::null()) }
            else { Outcome::value(0) };
        (owner, result)
    }
    pub fn set_input(&self, input: Arc<Vec<u8>>) {
        let _lock = self.zs_monitor.enter();
        self.len.set(input.len() as i32); self.off.set(0);
        let previous = self.input.replace(Some(Input::Bytes(input))); drop(previous);
    }
    /// Original setInput(byte[], off, len) on the same reusable input array.
    /// The caller's array read/write borrow ends before invoking this method. Its
    /// length remains fixed while retained; no input is copied or retired early.
    pub fn set_input_buffer(&self, input: Arc<Mutex<Vec<u8>>>, off: i32, len: i32) -> Outcome {
        let length = input.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).len();
        if off < 0 || len < 0 || off.checked_add(len).map_or(true, |end| end as usize > length) {
            return Outcome::error(8, ptr::null());
        }
        let _lock = self.zs_monitor.enter();
        self.off.set(off); self.len.set(len);
        let previous = self.input.replace(Some(Input::Buffer(input))); drop(previous);
        Outcome::value(0)
    }
    pub fn needs_input(&self) -> bool {
        let _lock = self.zs_monitor.enter(); self.len.get() <= 0
    }
    pub fn finish(&self) { let _lock = self.zs_monitor.enter(); self.finish.set(true); }
    pub fn finished(&self) -> bool {
        let _lock = self.zs_monitor.enter(); self.finished.get()
    }
    pub fn deflate(&self, output: &mut [u8]) -> Outcome {
        let _lock = self.zs_monitor.enter();
        if self.address.get().is_null() { return Outcome::error(4, ptr::null()); }
        let input = self.input.borrow();
        // Only the synchronous zlib step borrows the array storage. The borrow
        // ends before any output-stream write, policy callback or array refill.
        let mutable = match input.as_ref() {
            Some(Input::Buffer(bytes)) => Some(bytes.lock().unwrap_or_else(|poisoned| poisoned.into_inner())),
            _ => None,
        };
        let bytes: &[u8] = match input.as_ref() {
            Some(Input::Bytes(bytes)) => bytes,
            Some(Input::Buffer(_)) => mutable.as_ref().expect("same retained input array"),
            None => &[],
        };
        let off = self.off.get() as usize;
        let len = self.len.get() as usize;
        // Native callers cannot resize a Java array. Keep the borrowed-pointer
        // boundary safe as well if an internal Rust caller violates that contract.
        let Some(bytes) = off.checked_add(len).and_then(|end| bytes.get(off..end)) else {
            return Outcome::error(8, ptr::null());
        };
        let step = unsafe { native_deflater_step(self.address.get(), bytes.as_ptr(), self.len.get(),
            output.as_mut_ptr(), output.len() as i32, self.finish.get() as u8) };
        drop(mutable); drop(input);
        if step.code != 0 { return Outcome::error(step.code, step.message); }
        self.off.set(self.off.get().wrapping_add(step.consumed));
        self.len.set(self.len.get().wrapping_sub(step.consumed));
        if step.finished != 0 { self.finished.set(true); }
        self.bytes_read.set(self.bytes_read.get().wrapping_add(step.consumed as i64));
        self.bytes_written.set(self.bytes_written.get().wrapping_add(step.produced as i64));
        Outcome::value(step.produced as i64)
    }
    pub fn total_in(&self) -> Outcome {
        let _lock = self.zs_monitor.enter();
        if self.address.get().is_null() { return Outcome::error(4, ptr::null()); }
        Outcome::value(self.bytes_read.get() as i32 as i64)
    }
    /// Original finalize: reporter failure escapes before end, including partial construction.
    pub fn finalize(&self) -> Outcome {
        let failure = self.guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if !failure.payload.is_null() {
            return Outcome { code: 7, value: 0, message: ptr::null(), failure };
        }
        self.end()
    }
    pub fn end(&self) -> Outcome {
        // Failed init never assigned zsRef; original synchronized(null) fails
        // before guard.close, including when called by finalize.
        if !self.zs_initialized { return Outcome::error(5, ptr::null()); }
        let _lock = self.zs_monitor.enter();
        self.guard.close();
        // The original zsRef.clear precedes the peer, also when end throws.
        let address = self.address.replace(ptr::null_mut());
        if !address.is_null() {
            let code = unsafe { native_deflater_end(address) };
            if code != 0 { return Outcome::error(code, ptr::null()); }
            let previous = self.input.take(); drop(previous);
        }
        Outcome::value(0)
    }
}
