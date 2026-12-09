// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original android.os.Process signal calls. No PID-generation policy belongs here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_process_signal_client;

extern "C" {
    fn native_process_send_signal(pid: i32, signal: i32);
    fn native_process_send_signal_quiet(pid: i32, signal: i32);
}

/// Original positive-PID logged sendSignal; kernel failure is not a Java exception.
pub fn send_signal(pid: i32, signal: i32) {
    unsafe { native_process_send_signal(pid, signal); }
}

/// Original public killProcess logs through sendSignal.
pub fn kill_process(pid: i32) { send_signal(pid, 9); }

/// Original quiet positive-PID arbitrary signal, without an additional log or error throw.
pub fn send_signal_quiet(pid: i32, signal: i32) {
    unsafe { native_process_send_signal_quiet(pid, signal); }
}

/// Original internal killProcessQuiet, used only after the caller's own kill log.
pub fn kill_process_quiet(pid: i32) {
    send_signal_quiet(pid, 9);
}
