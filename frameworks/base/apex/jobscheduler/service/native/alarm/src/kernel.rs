// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe owner-local wrapper around AOSP's timerfd backend.

use crate::native_alarm::model::AlarmType;
use std::ptr::NonNull;

#[repr(C)]
struct NativeAlarmKernelOpaque {
    _private: [u8; 0],
}

pub(crate) struct KernelAlarmBackend {
    raw: NonNull<NativeAlarmKernelOpaque>,
}

// timerfd_settime/gettime and epoll_wait are safe concurrently. Composition must join the sole
// AlarmManager waiter before dropping this object.
unsafe impl Send for KernelAlarmBackend {}
unsafe impl Sync for KernelAlarmBackend {}

impl KernelAlarmBackend {
    pub(crate) fn open() -> Option<Self> {
        let raw = unsafe { native_alarm_kernel_create() };
        NonNull::new(raw)
            .map(|raw| Self { raw })
    }

    pub(crate) fn set(&self, alarm_type: AlarmType, elapsed_millis: i64) -> i32 {
        // Original Java Injector conversion; timerfd's all-zero special case stays in AlarmImpl.
        let millis = elapsed_millis.max(0);
        unsafe {
            native_alarm_kernel_set(self.raw.as_ptr(), alarm_type as i32,
                millis / 1000, (millis % 1000) * 1_000_000)
        }
    }

    pub(crate) fn wait(&self) -> i32 {
        unsafe { native_alarm_kernel_wait(self.raw.as_ptr()) }
    }
}

impl Drop for KernelAlarmBackend {
    fn drop(&mut self) {
        unsafe { native_alarm_kernel_destroy(self.raw.as_ptr()) };
    }
}

extern "C" {
    fn strerror(error: std::os::raw::c_int) -> *const std::os::raw::c_char;
    fn native_alarm_kernel_create() -> *mut NativeAlarmKernelOpaque;
    fn native_alarm_kernel_destroy(kernel: *mut NativeAlarmKernelOpaque);
    fn native_alarm_kernel_set(
        kernel: *mut NativeAlarmKernelOpaque,
        alarm_type: i32,
        seconds: i64,
        nanoseconds: i64,
    ) -> i32;
    fn native_alarm_kernel_wait(kernel: *mut NativeAlarmKernelOpaque) -> i32;
}

// Os.strerror uses this same mature bionic operation. Copy its thread-local text before callbacks.
pub(crate) fn error_string(error: i32) -> String {
    unsafe { std::ffi::CStr::from_ptr(strerror(error)).to_string_lossy().into_owned() }
}
