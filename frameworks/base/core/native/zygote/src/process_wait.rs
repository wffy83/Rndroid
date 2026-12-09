// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ZygoteProcess.java
//   Copyright (C) 2016 The Android Open Source Project

//! ZygoteProcess.waitForConnectionToZygote, used by the forkSystemServer child.
use native_handler_runtime::CallbackFailure;
use native_thread_client::{Failure, UncaughtFailure};
use std::ffi::{c_char, c_void, CStr};

extern "C" {
    fn native_zygote_query_abi(socket_name: *const c_char) -> i32;
}

fn wait_for_connection<E>(
    mut query: impl FnMut() -> i32,
    mut warning: impl FnMut(i32),
    mut sleep: impl FnMut(),
    wtf: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    // Android 14 uses an inclusive retry counter and sleeps after the final failure too.
    for _ in 0..=20_000 / 50 {
        let error = query();
        if error == 0 {
            return Ok(());
        }
        warning(error);
        sleep();
    }
    wtf()
}

/// Waits for an actual ABI reply, not merely an init-created listening socket.
/// Returns null on normal completion, or transfers the original WTF failure to C++.
///
/// Holding: the call owns its socket borrow; C++ owns a returned canonical failure
/// until it transfers it to `native_zygote_wait_pend_failure`. No socket, Thread or
/// producer is kept in a second cache, TLS slot or resident owner here.
///
/// # Safety
/// `socket_name` must remain a valid NUL-terminated string for this call.
/// A returned non-null handle must be transferred exactly once before leaving
/// the attached child's existing exception-return boundary.
// ABI-INTEROP: AndroidRuntime::start
#[no_mangle]
pub unsafe extern "C" fn native_zygote_wait_for_connection(
    socket_name: *const c_char,
) -> *mut c_void {
    let result = wait_for_connection(
        || native_zygote_query_abi(socket_name),
        |error| {
            native_log_wtf::warning(
                native_log_wtf::MAIN,
                "ZygoteProcess",
                &format!(
                    "Got error connecting to zygote, retrying. msg= {}",
                    std::io::Error::from_raw_os_error(error)
                ),
            );
        },
        || {
            // Original Thread.sleep clears an interrupted status; the caller ignores it.
            let _ = native_thread_client::sleep(50, 0);
        },
        || {
            native_log_wtf::wtf_message(
                native_log_wtf::SYSTEM,
                "ZygoteProcess",
                &format!(
                    "Failed to connect to Zygote through socket {}",
                    CStr::from_ptr(socket_name).to_string_lossy()
                ),
            )
            .map(|_| ())
            .map_err(|failure| failure.into_callback_failure())
        },
    );
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle(),
    }
}

// ABI-INTEROP: Thread::HandleUncaughtExceptions
unsafe extern "C" fn release_opaque_failure(failure: *mut c_void) {
    drop(CallbackFailure::from_owned_handle(failure));
}

fn uncaught_failure(failure: CallbackFailure) -> UncaughtFailure {
    // A supplied Throwable projection retains its original class, stack and source.
    // An opaque producer keeps its canonical lease; it gains no fabricated Throwable.
    failure.uncaught().unwrap_or_else(|| UncaughtFailure {
        error: Failure {
            payload: failure.into_owned_handle(),
            destroy: Some(release_opaque_failure),
            describe: None,
        },
        ..UncaughtFailure::success()
    })
}

/// Transfers the escaping WTF failure to the existing attached Thread pending slot.
///
/// Holding: this consumes the C++ lease. Thread's existing uncaught dispatch owns
/// the independent original projection (or opaque canonical lease), and releases
/// it at the existing launcher pending completion, including handler failure.
///
/// # Safety
/// `failure` is one non-null owned handle returned above, on the same attached
/// child thread. C++ must immediately finish the current Thread and exit; it must
/// not start SystemServer, release the consumed handle or resume managed work.
// ABI-INTEROP: Thread::HandleUncaughtExceptions
#[no_mangle]
pub unsafe extern "C" fn native_zygote_wait_pend_failure(failure: *mut c_void) {
    native_thread_client::pend_uncaught(uncaught_failure(CallbackFailure::from_owned_handle(
        failure,
    )));
}
