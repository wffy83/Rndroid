// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original FileUtils.setPermissions pathname branch. No local syscall, policy or logger state.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_file_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_system_resources;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_block_guard_os_abi as os;
#[cfg(target_os = "android")]
pub use crate::native_file_utils_modes::{translate_mode_string_to_posix, translate_mode_posix_to_pfd,
    translate_mode_pfd_to_posix};

#[cfg(target_os = "android")]
mod copy;
#[cfg(target_os = "android")]
pub use copy::{copy_descriptors, copy_file, copy_file_deprecated};
#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream::{self as file_stream, FileInputStream};
#[cfg(target_os = "android")]
use native_core_oj::native_buffered_input_stream::BufferedFileInput as BufferedInputStream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_sdk::FileInputStream;
#[cfg(not(target_os = "android"))]
use native_buffered_input_stream_sdk::BufferedInputStream;

/// Reached setPermissions(FileDescriptor, mode, -1, -1): original Os.fchmod
/// only. ErrnoException logs/returns its errno; other original failures escape
/// without FileUtils.copy's separate rethrowAsIOException catch. The caller
/// retains the same original FileDescriptor through this synchronous call.
/// # Safety
/// fd is the live original FileDescriptor borrowed from its retained stream,
/// not a numeric Linux fd or another owner's opaque allocation.
#[cfg(target_os = "android")]
pub unsafe fn set_permissions_descriptor(fd: *const std::ffi::c_void, mode: i32)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    unsafe { set_permissions_descriptor_with_owner(fd, mode, -1, -1) }
}

/// Original setPermissions(FileDescriptor, mode, uid, gid). chmod precedes
/// conditional chown; each catches only its own ErrnoException and returns errno.
/// # Safety
/// fd is null or the same canonical descriptor, retained through both calls.
#[cfg(target_os = "android")]
pub unsafe fn set_permissions_descriptor_with_owner(fd: *const std::ffi::c_void,
    mode: i32, uid: i32, gid: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
    use native_core_libart::native_block_guard_os as os;
    for operation in ["fchmod", "fchown"] {
        if operation == "fchown" && uid < 0 && gid < 0 { break; }
        let result = if operation == "fchmod" { unsafe { os::fchmod_descriptor(fd, mode) } }
            else { unsafe { os::fchown_descriptor(fd, uid, gid) } };
        if let Err(original) = result {
            return match original.errno() {
                Some(errno) => {
                    let message = format!("Failed to {operation}(): {original}").to_utf16_vec();
                    native_log_println::println_buffer(3, 5, &(*b"FileUtils").map(u16::from), &message);
                    Ok(errno)
                },
                None => Err(copy::original_failure(original.into_original())),
            };
        }
    }
    Ok(0)
}

/// Original deleteContents: remove each child in File.listFiles order, retaining
/// the directory itself and continuing after a child's ordinary false result.
#[cfg(target_os = "android")]
pub fn delete_contents(dir: &native_file_path_client::FilePath)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    let files = dir.list_files().map_err(delete_contents_failure)?;
    let mut success = true;
    if let Some(files) = files {
        for file in files {
            if file.is_directory().map_err(delete_contents_failure)? {
                success &= delete_contents(&file)?;
            }
            // Original &= above never short-circuits; deletion is attempted
            // even when an earlier child or this child's recursion was false.
            if !file.delete().map_err(delete_contents_failure)? {
                let mut message: Vec<u16> = "Failed to delete ".to_utf16_vec();
                message.extend_from_slice(file.as_utf16());
                native_log_println::println(5, &(*b"FileUtils").map(u16::from), &message);
                success = false;
            }
        }
    }
    Ok(success)
}

#[cfg(target_os = "android")]
fn delete_contents_failure(error: native_file_path_client::QueryError)
    -> native_handler_runtime::CallbackFailure {
    match native_file_path_client::OperationError::from(error).into_uncaught() {
        Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(error) => native_handler_runtime::CallbackFailure::new(error),
    }
}

/// The original File/stream failure retained until its caller's catch or uncaught
/// boundary. In particular, close failures replace a preceding read failure.
#[derive(Debug)]
pub enum TextFileError {
    /// Original File.length failure.
    File(native_file_path_client::OperationError),
    /// Original FileInputStream/BufferedInputStream or byte-array allocation error.
    Stream(native_file_path_client::Failure),
    /// Not a substitute exception: the uncommon wrapped negative array-size path
    /// still lacks its original constructor and must not be reported as success.
    NegativeArraySize,
}
impl std::fmt::Display for TextFileError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::File(error) => error.fmt(out), Self::Stream(error) => error.fmt(out),
            Self::NegativeArraySize => out.write_str("FileUtils wrapped negative array-size constructor is not paired") }
    }
}
impl std::error::Error for TextFileError {}
impl TextFileError {
    /// IOException membership is supplied by the original stream producer.
    pub fn is_io(&self) -> bool { matches!(self, Self::Stream(error) if error.is_io()) }
    /// Borrow the same Throwable while the complete error stays alive.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        match self { Self::File(error) => error.exception_readout(),
            Self::Stream(error) => error.exception_readout(), Self::NegativeArraySize => None }
    }
    /// Transfer the original producer lease without guessing a class from a status.
    pub fn into_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        match self { Self::File(error) => error.into_uncaught().map_err(Self::File),
            Self::Stream(error) => error.into_policy_uncaught().map_err(Self::Stream),
            Self::NegativeArraySize => Err(Self::NegativeArraySize) }
    }
}

/// Original readTextFile's positive head branch, with the same File and two streams.
/// The caller's positive limit is evaluated before the original File.length read.
#[cfg(target_os = "android")]
pub fn read_text_file_head(file: &native_file_path_client::FilePath, mut max: i32,
    ellipsis: Option<&[u16]>) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    use native_handler_runtime::CallbackFailure;
    fn stream(error: native_file_path_client::Failure) -> CallbackFailure {
        let error = native_file_path_client::OperationError::from(
            native_file_path_client::QueryError::FileSystem(error));
        match error.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(error) => CallbackFailure::new(error),
        }
    }
    let input = FileInputStream::open_file(file).map_err(stream)?;
    let buffered = BufferedInputStream::new(&input).map_err(stream)?;
    let body = (|| {
        let size = file.length().map_err(|error| {
            let error = native_file_path_client::OperationError::from(error);
            match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            }
        })?;
        // This ordinary Rust entry is the selected positive branch, not a new API default.
        assert!(max > 0, "FileUtils positive-head caller");
        if size > 0 && size < i64::from(max) { max = size as i32; }
        let capacity = max.wrapping_add(1);
        if capacity < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &capacity.to_string().to_utf16_vec()))); }
        let mut data = Vec::new();
        data.try_reserve_exact(capacity as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        data.resize(capacity as usize, 0);
        let length = buffered.read(&mut data).map_err(stream)?;
        if length <= 0 { return Ok(Vec::new()); }
        let used = length.min(max) as usize;
        let mut units = Vec::<u16>::new();
        // Existing StringFactory Android API, using its actual shared UTF-8 decoder.
        // API: C:java.lang.String#<init>(byte[])
        unsafe extern "C" fn receive(context: *mut std::ffi::c_void, units: *const u16, length: usize)
            -> *mut std::ffi::c_void {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(units, length)); }
            std::ptr::null_mut()
        }
        let error = unsafe { native_core_libart::native_string_factory_owner::native_string_sdk_from_bytes(
            data.as_ptr(), used, true, (&mut units as *mut Vec<u16>).cast(), receive) };
        if !error.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(error) }); }
        if length > max {
            if let Some(ellipsis) = ellipsis {
                units.try_reserve(ellipsis.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                units.extend_from_slice(ellipsis);
            }
        }
        Ok(units)
    })();
    // Original finally, not TWR: buffered close failure skips input.close and replaces body.
    buffered.close().map_err(stream)?;
    input.close().map_err(file_stream::file_failure).map_err(stream)?;
    body
}

/// Original readTextFile(file, 0, null) I/O branch. Its current caller reads ASCII
/// kernel statistics; bytes are returned before the original caller's text parse.
/// The same File and buffered stream own all metadata, cursor and descriptor state.
pub fn read_text_file_unbounded_bytes(file: &native_file_path_client::FilePath)
    -> Result<Vec<u8>, TextFileError> {
    #[cfg(target_os = "android")]
    let input = FileInputStream::open_file(file).map_err(TextFileError::Stream)?;
    #[cfg(not(target_os = "android"))]
    let input = FileInputStream::new(file).map_err(TextFileError::Stream)?;
    let buffered = BufferedInputStream::new(&input)
        .map_err(TextFileError::Stream)?;
    let result = (|| {
        let size = file.length().map_err(|error| TextFileError::File(error.into()))?;
        if size > 0 {
            let max = size as i32;
            let length = max.wrapping_add(1);
            if length < 0 { return Err(TextFileError::NegativeArraySize); }
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(length as usize)
                .map_err(|_| TextFileError::Stream(native_file_path_client::Failure::out_of_memory()))?;
            bytes.resize(length as usize, 0);
            let read = buffered.read(&mut bytes).map_err(TextFileError::Stream)?;
            let used = if read <= 0 { 0 } else if read <= max { read } else { max };
            bytes.truncate(used as usize);
            Ok(bytes)
        } else {
            let mut contents = Vec::new();
            let mut bytes = [0; 1024];
            loop {
                let read = buffered.read(&mut bytes).map_err(TextFileError::Stream)?;
                if read > 0 {
                    contents.try_reserve(read as usize)
                        .map_err(|_| TextFileError::Stream(native_file_path_client::Failure::out_of_memory()))?;
                    contents.extend_from_slice(&bytes[..read as usize]);
                }
                if read != 1024 { break; }
            }
            Ok(contents)
        }
    })();
    // Original finally: second close is reached only after BufferedInputStream.close
    // succeeds; either close error replaces a preceding result/error.
    buffered.close().map_err(TextFileError::Stream)?;
    #[cfg(target_os = "android")]
    input.close().map_err(file_stream::file_failure).map_err(TextFileError::Stream)?;
    #[cfg(not(target_os = "android"))]
    input.close().map_err(|error| TextFileError::Stream(error.into_failure()))?;
    result
}

/// A non-ErrnoException from the original Os owner. Retains its original policy payload.
pub struct Failure(os::Error);
// The BlockGuard failure contract allows immutable readout and final destruction on any thread.
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}
impl std::fmt::Debug for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OsFailure").field(&self.0.kind).finish()
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FileUtils non-errno Os failure ({})", self.0.kind)
    }
}
impl std::error::Error for Failure {}
impl Failure {
    /// Transfers an actual policy Throwable without wrapping it as an IOException
    /// or discarding its original class/readout at a FileUtils caller boundary.
    pub fn into_uncaught(mut self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        let Some(readout) = (unsafe { self.0.policy.readout
            .cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied() })
            else { return Err(self); };
        if readout.context.is_null() { return Err(self); }
        Ok(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: self.0.policy.payload,
                destroy: self.0.policy.destroy.take(),
                describe: self.0.policy.describe,
            },
            thread_death: readout.operations.thread_death,
            print_stack: None,
            readout,
        })
    }
}
impl Drop for Failure {
    fn drop(&mut self) {
        unsafe {
            if !self.0.policy.payload.is_null() {
                if let Some(destroy) = self.0.policy.destroy {
                    destroy(self.0.policy.payload);
                }
            }
        }
    }
}
fn outcome(result: os::Error, path: &[u16], operation: &str) -> Result<i32, Failure> {
    match result.kind {
        0 => Ok(0),
        1 => {
            let prefix = format!("Failed to {operation}(");
            let suffix = format!(
                "): android.system.ErrnoException: {}",
                native_errno_exception_message::message(operation, result.errno)
            );
            let mut units = Vec::new();
            units
                .try_reserve(
                    prefix
                        .len()
                        .saturating_add(path.len())
                        .saturating_add(suffix.len()),
                )
                .map_err(|_| Failure(os::Error::new(3, 0)))?;
            units.extend(prefix.encode_utf16());
            units.extend_from_slice(path);
            units.extend(suffix.encode_utf16());
            let _ =
                native_log_println::println_buffer(3, 5, &(*b"FileUtils").map(u16::from), &units);
            Ok(result.errno)
        }
        _ => Err(Failure(result)),
    }
}
/// Original chmod before conditional chown. Errno logs/returns its value; other failures escape.
/// A -1 uid or gid is passed through, and both negative values skip chown entirely.
pub fn set_permissions(path: &[u16], mode: i32, uid: i32, gid: i32) -> Result<i32, Failure> {
    let errno = outcome(
        {
            #[cfg(native_framework_libcore)]
            { crate::native_core_oj::native_core_libart::native_block_guard_os::chmod_path(path, mode) }
            #[cfg(not(native_framework_libcore))]
            unsafe { os::native_block_guard_os_chmod(path.as_ptr(), path.len(), mode) }
        },
        path,
        "chmod",
    )?;
    if errno != 0 {
        return Ok(errno);
    }
    if uid >= 0 || gid >= 0 {
        return outcome(
            {
                #[cfg(native_framework_libcore)]
                { crate::native_core_oj::native_core_libart::native_block_guard_os::chown_path(path, uid, gid) }
                #[cfg(not(native_framework_libcore))]
                unsafe { os::native_block_guard_os_chown(path.as_ptr(), path.len(), uid, gid) }
            },
            path,
            "chown",
        );
    }
    Ok(0)
}

/// Original FileUtils.createDir: mkdir first, then exists/isDirectory. No mkdirs,
/// guessed false on policy failure, or new directory/cache authority is introduced.
pub fn create_dir(dir: &native_file_path_client::FilePath)
    -> Result<bool, native_file_path_client::OperationError> {
    if dir.mkdir()? { return Ok(true); }
    if dir.exists()? { return dir.is_directory().map_err(Into::into); }
    Ok(false)
}
