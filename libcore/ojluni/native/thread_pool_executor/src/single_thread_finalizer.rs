// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original FinalizableDelegatedExecutorService shutdown failure logging.
use native_handler_runtime::CallbackFailure;

pub(super) fn log(original: CallbackFailure) {
    // Daemons.doFinalize catches Throwable and logs it without setting a pending exception.
    let text = format!("Uncaught exception thrown by finalizer: {}\nP1: original Throwable printing unavailable at this boundary", original);
    let message = std::ffi::CString::new(text.replace('\0', "\\0"))
        .expect("sanitized System log text");
    extern "C" {
        fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, message: *const std::ffi::c_char) -> i32;
    }
    unsafe {
        __android_log_write(6, b"System\0".as_ptr().cast(), message.as_ptr());
    }
}
