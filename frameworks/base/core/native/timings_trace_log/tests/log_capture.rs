// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Test-only spy on the existing liblog logger API. Records are copied before
//! forwarding to the real Android logd logger; no timing/logging owner is replaced.
use std::{
    ffi::{c_char, CStr},
    sync::Mutex,
};
#[repr(C)]
struct Message {
    size: usize,
    buffer: i32,
    priority: i32,
    tag: *const c_char,
    file: *const c_char,
    line: u32,
    message: *const c_char,
}
extern "C" {
    fn __android_log_set_logger(logger: unsafe extern "C" fn(*const Message));
    fn __android_log_logd_logger(message: *const Message);
    fn __android_log_set_minimum_priority(priority: i32) -> i32;
}
/// Owned observation only; no source pointer, timer or component is retained.
#[derive(Clone, Debug)]
pub struct Record {
    /// Original log buffer.
    pub buffer: i32,
    /// Original log priority.
    pub priority: i32,
    /// Actual modified UTF-8 tag bytes.
    pub tag: Vec<u8>,
    /// Actual modified UTF-8 message bytes.
    pub text: Vec<u8>,
}
static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());
// ABI-INTEROP: __android_log_set_logger
unsafe extern "C" fn capture(raw: *const Message) {
    let value = &*raw;
    let copy = |text: *const c_char| {
        if text.is_null() {
            Vec::new()
        } else {
            CStr::from_ptr(text).to_bytes().to_vec()
        }
    };
    let record = Record {
        buffer: value.buffer,
        priority: value.priority,
        tag: copy(value.tag),
        text: copy(value.message),
    };
    RECORDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(record);
    __android_log_logd_logger(raw);
}
/// Per-program liblog spy. These Android standalone programs begin with liblog's
/// documented logd logger and restore it plus the exact old minimum priority.
pub struct Session {
    priority: i32,
}
impl Session {
    /// Install on the existing mature logger, without a second logging engine.
    pub fn start() -> Self {
        unsafe {
            let priority = __android_log_set_minimum_priority(2);
            __android_log_set_logger(capture);
            Self { priority }
        }
    }
    /// Drain only this program's owned observations.
    pub fn take(&self) -> Vec<Record> {
        std::mem::take(
            &mut *RECORDS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            __android_log_set_logger(__android_log_logd_logger);
            __android_log_set_minimum_priority(self.priority);
        }
    }
}
