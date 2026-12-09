// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FileWriter allocation, folded only into CoreOj. The mature
//! FileOutputStream/StreamEncoder implementation and its errors are reused.

use native_application_abi::Reference;
use crate::native_file_writer::{Error, FileWriter as StreamWriter};
use native_handler_runtime::CallbackFailure;

fn file_length_error() -> crate::native_core_oj::native_file_output_stream::Error {
    crate::native_core_oj::native_file_output_stream::Error::ArrayLength
}

use std::{ffi::c_void, mem::ManuallyDrop, sync::Arc};

/// Same original Writer allocation and StreamEncoder, owned once by CoreOj.
pub struct FileWriter {
    stream: ManuallyDrop<StreamWriter>,
}
impl FileWriter {
    /// Original PrintWriter.lock=out refers to THIS FileWriter object monitor,
    /// not the separate FileOutputStream/StreamEncoder synchronization object.
    pub fn with_object_lock<T>(&self, body: impl FnOnce() -> T) -> T {
        self.stream.with_object_lock(body)
    }
    /// Writes through this same FileWriter's original encoder.
    pub fn write_units(&self, units: &[u16]) -> Result<(), Error> { self.stream.write_units(units) }
    /// Flushes this same original Writer.
    pub fn flush(&self) -> Result<(), Error> { self.stream.flush() }
    /// Explicit original close, distinct from unreachable-object retirement.
    pub fn close(&self) -> Result<(), Error> { self.stream.close() }
}
impl Drop for FileWriter {
    fn drop(&mut self) {
        // An unreachable FileWriter does not imply Writer.close(). Only its
        // actual FOS finalizer is allowed to close the underlying descriptor.
        unsafe { ManuallyDrop::take(&mut self.stream) }.retire_without_flush();
    }
}

/// Preserve the existing concrete file/encoder producer, not error text.
pub fn original_error(mut error: Error) -> CallbackFailure {
    match &mut error {
        Error::File(value) => {
            let value = std::mem::replace(value, file_length_error());
            match value.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(original) => CallbackFailure::new(original),
            }
        },
        Error::Stream(value) => {
            let value = std::mem::replace(value, native_stream_encoder_abi::StreamResult::success());
            native_throwable_sdk::callback_failure_from_print_completion(
                native_throwable_print_abi::CallResult::Print(native_stream_encoder_abi::CloseResult {
                    primary: value, suppressed: native_stream_encoder_abi::StreamResult::success() }))
        },
        Error::Length(_) => CallbackFailure::new(error),
    }
}

/// Same-platform original Writer reference, without a Rust-owner C bridge.
/// # Safety
/// The API argument is borrowed live through this check/retain operation.
pub unsafe fn from_reference(reference: &Reference) -> Result<Arc<FileWriter>, CallbackFailure> {
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(UnpairedWriter));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<FileWriter>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<FileWriter>()))
}
// API: C:java.io.FileWriter#<init>(java.io.File,boolean)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<FileWriter>()); }
// API: C:java.io.FileWriter#<init>(java.io.File,boolean)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<FileWriter>())); }

/// # Safety
/// File is a live original File API reference; output is exclusively writable.
// API: C:java.io.FileWriter#<init>(java.io.File,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_file_writer_sdk_open(file: *const native_file_path_client::FileReference,
    append: bool, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let file = file.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let file = native_file_path_client::FilePath::from_borrowed_reference(file);
        let stream = StreamWriter::open(file.as_utf16(), append).map_err(original_error)?;
        Ok::<_, CallbackFailure>(FileWriter { stream: ManuallyDrop::new(stream) })
    })();
    match result {
        Ok(writer) => { output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(writer)).cast(), retain, release, REFERENCE_CLASS.identity()) });
            std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
#[derive(Debug)]
struct UnpairedWriter;
impl std::fmt::Display for UnpairedWriter {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("unpaired non-FileWriter argument on selected PrintWriter constructor")
    }
}
impl std::error::Error for UnpairedWriter {}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
