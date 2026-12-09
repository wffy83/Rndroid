// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/FileUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Original FileUtils.copy(File,File) and its actually reached stream/FD overloads.
//! File/stream, policy, syscall and Throwable authority remain in their original owners.

#[cfg(native_framework_libcore)]
use crate::native_file_output_stream_abi;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream as file_stream;
#[cfg(native_framework_libcore)]
use file_stream::sdk as file_sdk;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_sdk as file_sdk;

use native_core_oj::native_file_output_stream as output_stream;
#[cfg(native_framework_libcore)]
use output_stream::sdk as output_sdk;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_sdk as output_sdk;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_block_guard_os as os;
use native_file_path_client::{Failure, FilePath, FileReference};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
};

type Result<T> = std::result::Result<T, CallbackFailure>;
/// Selected original default copy(InputStream,OutputStream), FIS -> BAOS.
/// # Safety
/// Arguments borrow their actual constructor-issued API descriptors through
/// RETURN; count is exclusively writable and written only after success.
// API: M:android.os.FileUtils#copy(java.io.InputStream,java.io.OutputStream)
#[no_mangle]
pub unsafe extern "C" fn native_file_utils_copy_input_to_byte_array(
    input:*const file_sdk::Reference,
    output:*const native_application_abi::Reference,count:*mut i64)->*mut c_void{
    // BAOS is not a FileOutputStream, so the original FD optimization predicate
    // is false. Allocation/read/write/EOF use the SAME original userspace loop.
    let result=userspace(|bytes|{
        let input=input.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        let result=((*input.operations).read)(input.data,bytes.as_mut_ptr(),bytes.len(),bytes.len() as i32);
        if result.error.failure.status==0{Ok(result.count)}
        else{Err(stream_failure(Failure::from_owned(result.error.failure)))}
    },|bytes|{
        let output=output.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        native_core_oj::native_byte_array_output_stream::sdk_owner::borrowed(output)?.write_bytes(bytes)
    });
    match result{Ok(value)=>{count.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Selected original default copy(InputStream,OutputStream), same Asset -> FOS.
/// # Safety
/// Same synchronous issuer/argument/output contract as the selected FIS/BAOS call.
// API: M:android.os.FileUtils#copy(java.io.InputStream,java.io.OutputStream)
#[no_mangle]
pub unsafe extern "C" fn native_file_utils_copy_asset_to_output(
    input:*const native_application_abi::Reference,
    output:*const output_sdk::Reference,count:*mut i64)->*mut c_void{
    let result=userspace(|bytes|{
        let input=input.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        crate::native_system_resources::borrowed_asset_input_stream(input)?.read(Some(bytes))
    },|bytes|{
        let output=output.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        let result=((*output.operations).write)(output.data,bytes.as_ptr(),bytes.len(),bytes.len() as i32);
        if result.failure.status==0{Ok(())}else{Err(stream_failure(Failure::from_owned(result.failure)))}
    });
    match result{Ok(value)=>{count.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
const COPY_CHECKPOINT_BYTES: i64 = 524_288;
// Original OsConstants S_IFMT/S_IFREG/S_IFIFO predicates.
const S_IFMT: u32 = 0o170000;
const S_IFREG: u32 = 0o100000;
const S_IFIFO: u32 = 0o010000;
const SPLICE_F_MOVE: i32 = 1;
const SPLICE_F_MORE: i32 = 4;
const EINVAL: i32 = 22;
const ENOSYS: i32 = 38;
// Original private class field. There is no issued production writer in FileUtils.java.
static ENABLE_COPY_OPTIMIZATIONS: AtomicBool = AtomicBool::new(true);

fn stream_failure(error: Failure) -> CallbackFailure {
    match error.into_policy_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn input_failure(error: file_stream::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn output_failure(error: native_file_output_stream_abi::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

// Unknown producer failures must remain owned and opaque, not acquire IOException membership.
struct OriginalGuard(native_block_guard_abi::Failure);
unsafe impl Send for OriginalGuard {}
unsafe impl Sync for OriginalGuard {}
impl Drop for OriginalGuard {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy {
            unsafe {
                destroy(self.0.payload);
            }
        }
    }
}
impl std::fmt::Display for OriginalGuard {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Companion sink for this API's same original failure, not a Throwable constructor.
        // API: M:android.os.FileUtils#copy(java.io.File,java.io.File)
        unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
            if length != 0 {
                (*context.cast::<Vec<u8>>())
                    .extend_from_slice(std::slice::from_raw_parts(bytes, length));
            }
        }
        if let Some(describe) = self.0.describe {
            let mut bytes = Vec::new();
            unsafe {
                describe(self.0.payload, (&mut bytes as *mut Vec<u8>).cast(), receive);
            }
            output
                .write_str(std::str::from_utf8(&bytes).expect("original producer UTF-8 diagnostic"))
        } else {
            output.write_str("Original Os failure readout unavailable")
        }
    }
}
impl std::fmt::Debug for OriginalGuard {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for OriginalGuard {}
pub(super) fn original_failure(original: native_block_guard_abi::Failure) -> CallbackFailure {
    let readout = unsafe {
        original
            .readout
            .cast::<native_throwable_print_abi::BorrowedException>()
            .as_ref()
            .copied()
    };
    if let Some(readout) = readout.filter(|readout| !readout.context.is_null()) {
        unsafe {
            CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure {
                    payload: original.payload,
                    destroy: original.destroy,
                    describe: original.describe,
                },
                thread_death: readout.operations.thread_death,
                print_stack: None,
                readout,
            })
        }
    } else {
        CallbackFailure::new(OriginalGuard(original))
    }
}
fn os_failure(error: os::DescriptorIoFailure) -> CallbackFailure {
    // Only the original ErrnoException catch invokes rethrowAsIOException.
    // Other errors, including InterruptedIOException and ThreadPolicy, keep their original class.
    if let Some(original) = error.rethrow_as_io() {
        original_failure(original)
    } else {
        original_failure(error.into_original())
    }
}

fn finish_resource<T>(primary: Result<T>, close: Result<()>) -> Result<T> {
    match (primary, close) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Err(primary), Err(close)) => {
            let readout = throwable::borrowed_readout(&primary);
            let cause = readout.and_then(|_| throwable::retained_cause(&close));
            if let (Some(readout), Some(cause)) = (readout, cause) {
                match unsafe { throwable::add_suppressed(readout, cause) } {
                    Ok(()) => Err(primary),
                    Err(error) => {
                        Err(error)
                    }
                }
            } else {
                // Preserve both genuine failures if the primary has no Throwable readout.
                Err(primary)
            }
        }
    }
}

/// Original FileUtils.copy(File,File), with null cancellation/executor/listener.
pub fn copy_file(from: &FilePath, to: &FilePath) -> Result<i64> {
    unsafe { copy_references(from.as_reference(), to.as_reference()) }
}

/// Original legacy FileUtils.copyFile used by WallpaperCropper and its data parser.
pub fn copy_file_deprecated(from: &FilePath, to: &FilePath) -> Result<bool> {
    let result = (|| {
        let input = file_stream::FileInputStream::open_file(from).map_err(stream_failure)?;
        let copied = (|| {
            if to.exists().map_err(super::delete_contents_failure)? {
                let _ = to.delete().map_err(super::delete_contents_failure)?;
            }
            let output = output_stream::FileOutputStream::open_file(to).map_err(stream_failure)?;
            let body = copy_streams(&input, &output).and_then(|_| unsafe {
                os::fsync_descriptor(output.file_descriptor()).map_err(os_failure)
            });
            finish_resource(body, output.close().map_err(output_stream::api_failure).map_err(stream_failure))
        })();
        finish_resource(copied, input.close().map_err(file_stream::file_failure).map_err(stream_failure))
    })();
    match result {
        Ok(()) => Ok(true),
        Err(error) if throwable::has_catch_membership(&error, throwable::CatchMembership::IOException) => Ok(false),
        Err(error) => Err(error),
    }
}

unsafe fn copy_references(from: *const FileReference, to: *const FileReference) -> Result<i64> {
    let input = file_stream::FileInputStream::from_file_reference(from)
        .map_err(stream_failure)?;
    let primary = (|| {
        let output = output_stream::FileOutputStream::from_file_reference(to)
            .map_err(stream_failure)?;
        let primary = copy_streams(&input, &output);
        finish_resource(primary, output.close().map_err(output_stream::api_failure).map_err(stream_failure))
    })();
    finish_resource(primary, input.close().map_err(file_stream::file_failure).map_err(stream_failure))
}

fn copy_streams(input: &file_stream::FileInputStream,
    output: &output_stream::FileOutputStream) -> Result<i64> {
    if ENABLE_COPY_OPTIMIZATIONS.load(Ordering::Relaxed) {
        let input_fd = input.borrowed_descriptor();
        let output_fd = output.file_descriptor();
        unsafe { copy_descriptors(input_fd, output_fd) }
    } else {
        userspace(
            |bytes| input.read(bytes).map_err(file_stream::file_failure).map_err(stream_failure),
            |bytes| output.write(bytes).map_err(output_stream::api_failure).map_err(stream_failure),
        )
    }
}

/// Original copy(FileDescriptor,FileDescriptor), with its default null callbacks.
/// # Safety
/// Both producer-issued descriptor objects and their stream owners remain live until return.
pub unsafe fn copy_descriptors(input: *const c_void, output: *const c_void) -> Result<i64> {
    if ENABLE_COPY_OPTIMIZATIONS.load(Ordering::Relaxed) {
        let input_stat = os::copy_fstat(input).map_err(os_failure)?;
        let output_stat = os::copy_fstat(output).map_err(os_failure)?;
        if input_stat.mode & S_IFMT == S_IFREG && output_stat.mode & S_IFMT == S_IFREG {
            match kernel_copy(input, output, false) {
                Ok(count) => return Ok(count),
                Err(error) if matches!(error.errno(), Some(EINVAL | ENOSYS)) => {
                    // Only EINVAL/ENOSYS are caught. Positions already advanced by prior
                    // sendfile chunks are preserved; the original fallback returns its own count.
                    let result = userspace_descriptors(input, output);
                    drop(error);
                    return result;
                }
                Err(error) => return Err(os_failure(error)),
            }
        } else if input_stat.mode & S_IFMT == S_IFIFO || output_stat.mode & S_IFMT == S_IFIFO {
            return kernel_copy(input, output, true).map_err(os_failure);
        }
    }
    userspace_descriptors(input, output)
}
unsafe fn kernel_copy(
    input: *const c_void,
    output: *const c_void,
    splice: bool,
) -> std::result::Result<i64, os::DescriptorIoFailure> {
    let mut progress = 0_i64;
    let mut count = i64::MAX;
    loop {
        let requested = count.min(COPY_CHECKPOINT_BYTES);
        let read = if splice {
            os::copy_splice(input, output, requested, SPLICE_F_MOVE | SPLICE_F_MORE)?
        } else {
            os::copy_sendfile(output, input, requested)?
        };
        if read == 0 {
            return Ok(progress);
        }
        progress = progress.wrapping_add(read);
        count = count.wrapping_sub(read);
        // This overload's signal/executor/listener are all null at every checkpoint and at EOF.
    }
}
unsafe fn userspace_descriptors(input: *const c_void, output: *const c_void) -> Result<i64> {
    // Original FD overload constructs NEW non-owning stream wrappers; it neither
    // reuses the pathname streams' IoTrackers nor closes these descriptors here.
    let input = file_stream::FileInputStream::from_borrowed_descriptor(input)
        .map_err(input_failure)?;
    let output = crate::native_core_oj::native_file_output_stream::FileOutputStream::borrowed_descriptor(output)
        .map_err(output_failure)?;
    userspace(
        |bytes| input.read(bytes).map_err(input_failure),
        |bytes| output.write(bytes).map_err(output_failure),
    )
}
fn userspace(
    mut read: impl FnMut(&mut [u8]) -> Result<i32>,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<i64> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(8192)
        .map_err(|_| throwable::out_of_memory_failure())?;
    buffer.resize(8192, 0);
    let mut progress = 0_i64;
    loop {
        let count = read(&mut buffer)?;
        if count == -1 {
            return Ok(progress);
        }
        write(&buffer[..count as usize])?;
        progress = progress.wrapping_add(i64::from(count));
    }
}

/// Original FileUtils.copy(File,File) API, retaining original File objects and one failure handle.
/// # Safety
/// Arguments are null or borrowed original File references. count is writable on success.
// API: M:android.os.FileUtils#copy(java.io.File,java.io.File)
#[no_mangle]
pub unsafe extern "C" fn native_file_utils_copy(
    from: *const FileReference,
    to: *const FileReference,
    count: *mut i64,
) -> *mut c_void {
    match copy_references(from, to) {
        Ok(value) => {
            count.write(value);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
