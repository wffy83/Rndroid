// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The process-wide Compatibility callbacks and shared default behavior.
use std::{ffi::{c_char, CString}, sync::{Arc, RwLock}};

/// The original Compatibility delegate, retained across each invocation.
pub trait Callbacks: Send + Sync {
    /// Reads the change through the selected delegate.
    fn is_change_enabled(&self, change: i64) -> bool;
    /// Reports the change through the same selected delegate.
    fn report_unconditional_change(&self, change: i64);
}

static CALLBACKS: RwLock<Option<Arc<dyn Callbacks>>> = RwLock::new(None);

fn current() -> Option<Arc<dyn Callbacks>> {
    CALLBACKS.read().unwrap().clone()
}

fn warn(operation: &str, change: i64) {
    extern "C" { fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32; }
    let text = CString::new(format!("No Compatibility callbacks set! {operation} change {change}"))
        .expect("constant/decimal System.logW message");
    unsafe { __android_log_write(5, b"System\0".as_ptr().cast(), text.as_ptr()); }
}
/// Replaces the originally installed delegate. Retire the previous callback outside the lock.
pub fn set_delegate(delegate: Arc<dyn Callbacks>) {
    let old = CALLBACKS.write().unwrap().replace(delegate);
    drop(old);
}

/// Reads a change from the current delegate.
pub fn is_change_enabled(change: i64) -> bool {
    match current() {
        Some(delegate) => delegate.is_change_enabled(change),
        None => {
            warn("Querying", change);
            true
        }
    }
}

/// Reports a change to the current delegate.
pub fn report_unconditional_change(change: i64) {
    match current() {
        Some(delegate) => delegate.report_unconditional_change(change),
        None => warn("Reporting", change),
    }
}

/// Native SDK entry for a compatibility query.
#[no_mangle]
pub extern "C" fn native_compatibility_query(change: i64) -> bool {
    is_change_enabled(change)
}

/// Native SDK entry for an unconditional compatibility report.
#[no_mangle]
pub extern "C" fn native_compatibility_report(change: i64) {
    report_unconditional_change(change);
}
