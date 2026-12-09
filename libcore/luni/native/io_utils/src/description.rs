// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original IoBridge/Os message readout; not a downstream consumer's errno formatter.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::{
    native_io_utils_input_abi,
};
use super::*;
use native_throwable_text_abi::Description;

unsafe fn policy_message(failure: &guard::Failure) -> Description {
    match failure.describe {
        Some(describe) => Description::described("", failure.payload.cast_const(), describe),
        None => Description::failed(1),
    }
}
/// # Safety
/// result borrows the original IoBridge.open error and any policy payload it owns.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_open_description(result: *const c_void) -> Description {
    open_description(result)
}

/// # Safety
/// result borrows the original IoBridge.open error and any policy payload it owns.
pub(crate) unsafe fn open_description(result: *const c_void) -> Description {
    match &*result.cast::<Outcome>() {
        Err(error) => match error.kind {
            Kind::NotFound => Description::utf16(
                "java.io.FileNotFoundException",
                Some(&error.not_found_message),
            ),
            Kind::Allocation => Description::utf8("java.lang.OutOfMemoryError", None),
            Kind::Policy => policy_message(&error.policy.as_ref().expect("policy outcome").0),
            Kind::NullPath => Description::utf8("java.lang.NullPointerException", None),
            _ => Description::failed(1), // not emitted by the admitted open producer
        },
        _ => Description::failed(1),
    }
}
fn io_message(function: &str, kind: i32, errno: i32, failure: &guard::Failure) -> Description {
    match kind {
        1 => Description::utf8(
            "java.io.IOException",
            Some(&native_errno_exception_message::message(function, errno)),
        ),
        2 => Description::utf8(
            "java.io.InterruptedIOException",
            Some(&format!("{function} interrupted")),
        ),
        3 => unsafe { policy_message(failure) },
        _ => Description::failed(1), // valid original caller arrays cannot produce null/bounds here
    }
}
/// # Safety
/// result and its policy payload remain borrowed; does not consume or reclassify the cause.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_read_description(
    result: *const native_io_utils_input_abi::ReadResult,
) -> Description {
    read_description(&*result)
}

pub(crate) fn read_description(result: &native_io_utils_input_abi::ReadResult) -> Description {
    io_message("read", result.kind, result.errno, &result.failure)
}
/// # Safety
/// Same original message ownership contract as the read projection.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_write_description(
    result: *const native_io_utils_output_abi::WriteResult,
) -> Description {
    write_description(&*result)
}

pub(crate) fn write_description(result: &native_io_utils_output_abi::WriteResult) -> Description {
    io_message("write", result.kind, result.errno, &result.failure)
}
