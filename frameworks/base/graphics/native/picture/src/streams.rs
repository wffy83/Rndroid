// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original 16KiB synchronous SkStream/SkWStream adapters; no byte-only picture loader.
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_output_stream::Error as CanonicalFileOutputError;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_client::Error as CanonicalFileOutputError;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{CallbackFailure, Picture};
use native_core_oj::native_buffered_input_stream::InputStream;
use std::{ffi::c_void, sync::Arc};
extern "C" {
    // ABI-INTEROP: android_graphics_Picture_deserialize
    fn native_hwui_picture_read_stream(
        data: *mut c_void,
        read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i32,
        skip: unsafe extern "C" fn(*mut c_void, i64) -> i64,
    ) -> *mut c_void;
    // ABI-INTEROP: android_graphics_Picture_serialize
    fn native_hwui_picture_write_stream(
        picture: *mut c_void,
        data: *mut c_void,
        write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
        flush: unsafe extern "C" fn(*mut c_void),
    ) -> bool;
}
struct Input<'a> {
    stream: &'a dyn InputStream,
    storage: [u8; 16 * 1024],
}
// Caller carries the actual receiver's Native IO conditions through every callback.
pub(super) unsafe fn create(stream: Option<&dyn InputStream>) -> Result<Arc<Picture>, CallbackFailure> {
    let Some(stream)=stream else {return Err(native_throwable_sdk::illegal_argument_message(None));};
    let mut input = Input {
        stream,
        storage: [0; 16 * 1024],
    };
    let native = unsafe {
        native_hwui_picture_read_stream((&mut input as *mut Input<'_>).cast(), read, skip)
    };
    unsafe { Picture::from_native_owned(native) }
}
// ABI-INTEROP: JavaInputStreamAdaptor
unsafe extern "C" fn read(data: *mut c_void, bytes: *mut u8, length: usize) -> i32 {
    let input = &mut *data.cast::<Input<'_>>();
    match input.stream.read(
        input.storage.as_mut_ptr(),
        input.storage.len(),
        0,
        length as i32,
    ) {
        Ok(count) => {
            if count > 0 {
                std::ptr::copy_nonoverlapping(input.storage.as_ptr(), bytes, count as usize);
            }
            count
        }
        Err(failure) => {
            describe_and_clear(failure, "---- read threw an exception");
            -1
        }
    }
}
// ABI-INTEROP: JavaInputStreamAdaptor
unsafe extern "C" fn skip(data: *mut c_void, size: i64) -> i64 {
    match (*data.cast::<Input<'_>>()).stream.skip(size) {
        Ok(count) => count.max(0),
        Err(failure) => {
            describe_and_clear(failure, "------- skip threw an exception");
            -1
        }
    }
}
struct Output<'a> {
    stream: &'a mut dyn std::io::Write,
    pending: Option<CallbackFailure>,
}
pub(super) fn write(
    native: *mut c_void,
    stream: &mut dyn std::io::Write,
) -> Result<(), CallbackFailure> {
    let mut output = Output {
        stream,
        pending: None,
    };
    let made = unsafe {
        native_hwui_picture_write_stream(
            native,
            (&mut output as *mut Output<'_>).cast(),
            write_bytes,
            flush,
        )
    };
    if let Some(failure) = output.pending {
        return Err(failure);
    }
    if made {
        Ok(())
    } else {
        Err(native_throwable_sdk::runtime_exception_message(None))
    }
}
// ABI-INTEROP: SkJavaOutputStream
unsafe extern "C" fn write_bytes(data: *mut c_void, bytes: *const u8, length: usize) -> bool {
    let output = &mut *data.cast::<Output<'_>>();
    match output
        .stream
        .write_all(std::slice::from_raw_parts(bytes, length))
    {
        Ok(()) => true,
        Err(failure) => {
            describe_and_clear(io_failure(failure), "------- write threw an exception");
            false
        }
    }
}
// ABI-INTEROP: SkJavaOutputStream
unsafe extern "C" fn flush(data: *mut c_void) {
    let output = &mut *data.cast::<Output<'_>>();
    if let Err(failure) = output.stream.flush() {
        output.pending = Some(io_failure(failure));
    }
}
fn io_failure(error: std::io::Error) -> CallbackFailure {
    if let Some(failure) = error
        .get_ref()
        .and_then(|error| error.downcast_ref::<CallbackFailure>())
    {
        return failure.clone();
    }
    if error.get_ref().map_or(false, |error| {
        error.is::<CanonicalFileOutputError>()
    }) {
        let error = error
            .into_inner()
            .expect("original owned Write error source");
        let error = *error
            .downcast::<CanonicalFileOutputError>()
            .expect("same inspected original source");
        return match error.into_uncaught() {
            Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
            Err(error) => CallbackFailure::new(error),
        };
    }
    CallbackFailure::new(error)
}
fn describe_and_clear(failure: CallbackFailure, message: &str) {
    let message: Vec<u16> = message.to_utf16_vec();
    // Original adapter describes and clears ONLY this captured original stream
    // exception. Same Throwable formatter preserves cause/stack/owned payload;
    // no new IOException, current-user fallback or error-text classification.
    if let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) {
        let _ = unsafe { native_system::log_error_with_exception(&message, readout) };
    } else {
        native_system::log_error_record(&message);
    }
    drop(failure);
}
