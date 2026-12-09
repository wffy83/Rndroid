// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor error readout stays with FileInputStream/IoBridge, not an ICU substitute.
use super::*;
use native_throwable_text_abi as text;
use text::Description;
#[cfg(native_framework_libcore)]
use io::{open_description, open_error_text, read_description};
#[cfg(not(native_framework_libcore))]
use io::{native_io_bridge_open_description as open_description,
    native_io_bridge_open_error_text as open_error_text};
#[cfg(not(native_framework_libcore))]
use input::native_io_bridge_read_description as read_description;
/// # Safety
/// error and its original IoBridge/policy payload remain borrowed throughout description.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_open_description(
    error: *const OpenResult,
) -> Description {
    let error = &*error;
    match error.code {
        1 => Description::utf8("java.lang.NullPointerException", None),
        2 => Description::utf8("java.io.FileNotFoundException", Some("Invalid file path")),
        3 => Description::utf8("java.lang.OutOfMemoryError", None),
        4 => open_description(error.io_error),
        5 => Description::utf8("java.lang.NullPointerException", Some("fdObj == null")),
        7 => constructor_description(error),
        _ => Description::failed(1),
    }
}
extern "C" {
    fn native_file_input_stream_available_error(
        errno: i32,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const std::os::raw::c_char),
    );
}
unsafe extern "C" fn available_message(context: *mut c_void, message: *const std::os::raw::c_char) {
    let output = &mut *context.cast::<Option<Description>>();
    *output = Some(if message.is_null() {
        Description::utf8("java.io.IOException", None)
    } else {
        match std::ffi::CStr::from_ptr(message).to_str() {
            Ok(message) => Description::utf8("java.io.IOException", Some(message)),
            Err(_) => Description::failed(3),
        }
    });
}
/// # Safety
/// error borrows a failed FIS read/available result; retains its original cause/policy owner.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_read_description(
    error: *const ReadResult,
) -> Description {
    let error = &*error;
    match error.kind {
        6 => Description::utf8("java.io.IOException", Some("Stream Closed")),
        7 => {
            let mut output = None;
            native_file_input_stream_available_error(
                error.errno,
                (&mut output as *mut Option<Description>).cast(),
                available_message,
            );
            output.expect("original available error callback")
        }
        _ => read_description(error),
    }
}
unsafe extern "C" fn seek_message(context: *mut c_void, message: *const std::os::raw::c_char) {
    let output = &mut *context.cast::<Option<Description>>();
    *output = Some(if message.is_null() {
        Description::utf8("java.io.IOException", Some("Seek error"))
    } else {
        match std::ffi::CStr::from_ptr(message).to_str() {
            Ok(message) => Description::utf8("java.io.IOException", Some(message)),
            Err(_) => Description::failed(3),
        }
    });
}
/// Original skip/skip0 exception, including the retained BlockGuard callback and the errno
/// captured immediately after the failed seek. ESPIPE from the first seek is not an error here.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_skip_description(
    error: *const SkipResult,
) -> Description {
    let error = &*error;
    match error.kind {
        2 => Description::utf8("java.io.IOException", Some("Stream Closed")),
        3 => match error.policy.describe {
            Some(describe) => Description::described("", error.policy.payload.cast_const(), describe),
            None => Description::failed(1),
        },
        4 => {
            let mut output = None;
            native_file_input_stream_available_error(error.errno,
                (&mut output as *mut Option<Description>).cast(), seek_message);
            output.expect("original skip seek-error callback")
        }
        _ => Description::failed(1),
    }
}
/// # Safety
/// error borrows one unchanged failed constructor outcome, including its live io_error.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_open_error_text(
    error: *const OpenResult,
) -> text::TextResult {
    let error = &*error;
    match error.code {
        5 => {
            let class = "java.lang.NullPointerException";
            let message = (*b"fdObj == null").map(u16::from);
            text::native_throwable_text_utf16(
                class.as_ptr(),
                class.len(),
                message.as_ptr(),
                message.len(),
                true,
            )
        }
        2 => {
            let class = "java.io.FileNotFoundException";
            let message = (*b"Invalid file path").map(u16::from);
            text::native_throwable_text_utf16(
                class.as_ptr(),
                class.len(),
                message.as_ptr(),
                message.len(),
                true,
            )
        }
        4 => open_error_text(error.io_error),
        7 => constructor_description(error).text(),
        _ => text::TextResult::failed(1),
    }
}
/// # Safety
/// Borrows the original IOException from this stream's close path. Does not consume it.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_close_error_text(
    failure: *const Failure,
) -> text::TextResult {
    let failure = &*failure;
    let class = "java.io.IOException";
    text::native_throwable_text_described(
        class.as_ptr(),
        class.len(),
        failure.payload.cast_const(),
        failure
            .describe
            .expect("original close IOException message"),
    )
}
