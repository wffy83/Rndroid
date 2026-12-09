// Copyright (C) 2012 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete frameworks/base/core/java/android/os/SELinux.java and the data
//! boundary of core/jni/android_os_SELinux.cpp. The stateless Java utility and
//! its empty constructor become ordinary Rust functions. Policy, labels, AVC,
//! kernel permission checks and per-thread fscreate remain in shared libselinux.
//!
//! Original JNI registration's log callback and enablement snapshot remain in
//! the original C++ owner, initialized when Framework is loaded. Enforcement is
//! read live; this owner never changes it. The file-label handle remains that
//! owner's one process-shared lazy atomic cache, including retry after failure.
//! All calls run synchronously on the caller's existing OS/Binder thread and
//! identity. No Binder operation, worker, callback dispatch or filesystem cache
//! is introduced. Paths/contexts retain the original platform-string codec.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::{ffi::CStr, os::raw::{c_char, c_int, c_uint, c_void}, ptr::NonNull};

type Result<T> = std::result::Result<T, CallbackFailure>;

// Keep in sync with external/selinux/libselinux/include/selinux/android.h.
const SELINUX_ANDROID_RESTORECON_NOCHANGE: c_uint = 1;
const SELINUX_ANDROID_RESTORECON_VERBOSE: c_uint = 2;
const SELINUX_ANDROID_RESTORECON_RECURSE: c_uint = 4;
const SELINUX_ANDROID_RESTORECON_FORCE: c_uint = 8;
const SELINUX_ANDROID_RESTORECON_DATADATA: c_uint = 16;
const SELINUX_ANDROID_RESTORECON_SKIPCE: c_uint = 32;
const SELINUX_ANDROID_RESTORECON_CROSS_FILESYSTEMS: c_uint = 64;
const SELINUX_ANDROID_RESTORECON_SKIP_SEHASH: c_uint = 128;

extern "C" {
    // Original mature C interfaces, not new Android ABI or Rust-owner bridges.
    fn security_getenforce() -> c_int;
    fn selinux_android_restorecon(path: *const c_char, flags: c_uint) -> c_int;
    fn selabel_lookup(handle: *mut c_void, context: *mut *mut c_char,
        path: *const c_char, mode: c_int) -> c_int;
    fn freecon(context: *mut c_char);
    fn setfscreatecon(context: *const c_char) -> c_int;
    fn setfilecon(path: *const c_char, context: *const c_char) -> c_int;
    fn getfilecon(path: *const c_char, context: *mut *mut c_char) -> c_int;
    fn fgetfilecon(fd: c_int, context: *mut *mut c_char) -> c_int;
    fn getpeercon(fd: c_int, context: *mut *mut c_char) -> c_int;
    fn getcon(context: *mut *mut c_char) -> c_int;
    fn getpidcon(pid: c_int, context: *mut *mut c_char) -> c_int;
    fn selinux_check_access(subject: *const c_char, object: *const c_char,
        class: *const c_char, permission: *const c_char, audit_data: *mut c_void) -> c_int;
    fn native_platform_string_encoded_length(units: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(units: *const u16, length: usize, output: *mut c_char) -> usize;
    fn __android_log_print(priority: c_int, tag: *const c_char, format: *const c_char, ...) -> c_int;
    fn strerror(error: c_int) -> *const c_char;
    // Only actual original C++ state crosses this language boundary.
    fn native_selinux_enabled() -> bool;
    fn native_selinux_file_label_handle() -> *mut c_void;
}

/// Original registration-time enablement snapshot. This does not write policy.
pub fn is_selinux_enabled() -> bool { unsafe { native_selinux_enabled() } }
/// Original live enforcing query, independent of the cached enablement flag.
pub fn is_selinux_enforced() -> bool { unsafe { security_getenforce() == 1 } }

/// Original libselinux allocation, immutable after publication.
///
/// Holding table: context / member / owned C context returned by libselinux /
/// final value drop calls freecon, including conversion/error paths. It has no
/// thread-affine state and does not own the process-shared selabel handle.
/// Package's existing same-thread fscreate scope may use this immutable value
/// directly without the old Java String copy and a second platform encoding.
pub struct FileLabel(NonNull<c_char>);
impl FileLabel {
    /// Original NewStringUTF conversion, including malformed-input reporting,
    /// modified UTF-8 and four-byte supplementary input in the shared codec.
    pub fn to_utf16(&self) -> Result<Vec<u16>> {
        native_core_libart::native_string_factory_owner::from_platform_c_str(
            unsafe { CStr::from_ptr(self.0.as_ptr()) })
    }
}
impl Drop for FileLabel {
    fn drop(&mut self) { unsafe { freecon(self.0.as_ptr()); } }
}

// Original ScopedUtfChars/GetStringUTFChars. In particular, supplementary pairs
// use the original four-byte form, NUL remains C0 80 and isolated surrogates are
// retained; no Rust UTF-8 replacement or independent codec is substituted.
fn platform_chars(units: &[u16]) -> Result<Vec<u8>> {
    let length = unsafe { native_platform_string_encoded_length(units.as_ptr(), units.len()) };
    let capacity = length.checked_add(1).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    bytes.resize(capacity, 0);
    unsafe { native_platform_string_encode(units.as_ptr(), units.len(), bytes.as_mut_ptr().cast()); }
    Ok(bytes)
}
fn nonnull_chars(units: Option<&[u16]>) -> Result<Vec<u8>> {
    platform_chars(units.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
fn lookup_file_label(path: Option<&[u16]>) -> Result<Option<FileLabel>> {
    if !is_selinux_enabled() {
        crate::native_log_output::error(crate::native_log_output::MAIN, "SELinuxJNI",
            "fileSelabelLookup => SELinux is disabled");
        return Ok(None);
    }
    let path = path.ok_or_else(|| {
        crate::native_log_output::error(crate::native_log_output::MAIN, "SELinuxJNI",
            "fileSelabelLookup => got null path.");
        native_throwable_sdk::null_pointer_message(Some(
            &"Trying to get security context of a null path.".to_utf16_vec()))
    })?;
    // The original lookup replaces even a GetStringUTFChars allocation failure
    // with this NPE. Preserve that unusual error path and its diagnostic.
    let path = platform_chars(path).map_err(|_allocation| {
        crate::native_log_output::error(crate::native_log_output::MAIN, "SELinuxJNI",
            "fileSelabelLookup => Got null path");
        native_throwable_sdk::null_pointer_message(Some(
            &"Trying to get security context of a null path.".to_utf16_vec()))
    })?;
    let handle = unsafe { native_selinux_file_label_handle() };
    if handle.is_null() {
        crate::native_log_output::error(crate::native_log_output::MAIN, "SELinuxJNI",
            "fileSelabelLookup => Failed to get SEHandle");
        return Ok(None);
    }
    let mut context = std::ptr::null_mut();
    let status = unsafe { selabel_lookup(handle, &mut context, path.as_ptr().cast(), 0o100000) };
    let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    if status != 0 {
        unsafe { __android_log_print(6, b"SELinuxJNI\0".as_ptr().cast(),
            b"fileSelabelLookup => selabel_lookup for %s failed: %d\0".as_ptr().cast(),
            path.as_ptr().cast::<c_char>(), error); }
        return Ok(None);
    }
    Ok(NonNull::new(context).map(FileLabel))
}
/// Complete nullable String API, including its disabled-before-null ordering.
pub fn file_selabel_lookup(path: Option<&[u16]>) -> Result<Option<Vec<u16>>> {
    lookup_file_label(path)?.as_ref().map(FileLabel::to_utf16).transpose()
}
/// The actual Package consumer's non-null, immutable native context form.
pub fn file_label_lookup(path: &[u16]) -> Result<Option<FileLabel>> {
    lookup_file_label(Some(path))
}

/// Actual Package fscreate scope, borrowing its immutable native label. None
/// restores the calling thread's policy default. No scope is moved or cached.
pub fn set_fs_create_context(context: Option<&FileLabel>) -> bool {
    if !is_selinux_enabled() { return false; }
    unsafe { setfscreatecon(context.map_or(std::ptr::null(), |value| value.0.as_ptr())) == 0 }
}
/// Complete original nullable String API. Conversion/allocation occurs only
/// when enabled; null itself is the supported reset operation on this thread.
pub fn set_fs_create_context_utf16(context: Option<&[u16]>) -> Result<bool> {
    if !is_selinux_enabled() { return Ok(false); }
    let context = context.map(platform_chars).transpose()?;
    Ok(unsafe { setfscreatecon(context.as_ref().map_or(std::ptr::null(),
        |value| value.as_ptr().cast())) == 0 })
}
/// Original path-before-context conversion and permission/error result. No
/// prevalidation bypasses the kernel/libselinux policy or changes its identity.
pub fn set_file_context(path: Option<&[u16]>, context: Option<&[u16]>) -> Result<bool> {
    if !is_selinux_enabled() { return Ok(false); }
    let path = nonnull_chars(path)?;
    let context = nonnull_chars(context)?;
    let status = unsafe { setfilecon(path.as_ptr().cast(), context.as_ptr().cast()) };
    if status != 0 {
        let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        unsafe { __android_log_print(6, b"SELinuxJNI\0".as_ptr().cast(),
            b"setFileCon(%s, %s) => %d, err: %s\0".as_ptr().cast(),
            path.as_ptr().cast::<c_char>(), context.as_ptr().cast::<c_char>(), status, strerror(error)); }
    }
    Ok(status == 0)
}
// All original getters free the returned allocation even on native failure or
// NewStringUTF error. There is no descriptor dup/close or cached context value.
fn read_context(read: impl FnOnce(*mut *mut c_char) -> c_int) -> Result<Option<Vec<u16>>> {
    let mut context = std::ptr::null_mut();
    let status = read(&mut context);
    let context = NonNull::new(context).map(FileLabel);
    if status == -1 { return Ok(None); }
    context.as_ref().map(FileLabel::to_utf16).transpose()
}
/// Original pathname getter, returning null on an underlying OS/library error.
pub fn get_file_context(path: Option<&[u16]>) -> Result<Option<Vec<u16>>> {
    if !is_selinux_enabled() { return Ok(None); }
    let path = nonnull_chars(path)?;
    read_context(|context| unsafe { getfilecon(path.as_ptr().cast(), context) })
}
fn fd_context(descriptor: Option<c_int>, socket: bool) -> Result<Option<Vec<u16>>> {
    if !is_selinux_enabled() { return Ok(None); }
    let descriptor = descriptor.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
        &"Trying to check security context of a null FileDescriptor.".to_utf16_vec())))?;
    read_context(|context| unsafe {
        if socket { getpeercon(descriptor, context) } else { fgetfilecon(descriptor, context) }
    })
}
/// Original FD-object getter after its same-object getInt$ snapshot. None is a
/// null object; Some(-1) remains a closed descriptor and returns native failure.
/// The caller retains its actual FD owner through this synchronous borrow;
/// neither this function nor the original JNI acquires OS descriptor ownership.
pub fn get_file_context_fd(descriptor: Option<c_int>) -> Result<Option<Vec<u16>>> {
    fd_context(descriptor, false)
}
/// Same descriptor lifetime/null/invalid distinction for a peer socket. The
/// actual peer credentials and permission check stay in the kernel/libselinux.
pub fn get_peer_context(descriptor: Option<c_int>) -> Result<Option<Vec<u16>>> {
    fd_context(descriptor, true)
}
/// Original current-process security context.
pub fn get_context() -> Result<Option<Vec<u16>>> {
    if !is_selinux_enabled() { return Ok(None); }
    read_context(|context| unsafe { getcon(context) })
}
/// Original pid_t conversion, permissions and nullable result. No PID lookup,
/// identity substitution, retry or process ownership is added.
pub fn get_pid_context(pid: i32) -> Result<Option<Vec<u16>>> {
    if !is_selinux_enabled() { return Ok(None); }
    read_context(|context| unsafe { getpidcon(pid, context) })
}
/// Original four left-to-right ScopedUtfChars conversions and AVC request.
/// Disabled SELinux grants before checking null. In permissive mode this still
/// asks libselinux; its policy checks and audit remain active.
pub fn check_selinux_access(subject: Option<&[u16]>, object: Option<&[u16]>,
    class: Option<&[u16]>, permission: Option<&[u16]>) -> Result<bool> {
    if !is_selinux_enabled() { return Ok(true); }
    let subject = nonnull_chars(subject)?;
    let object = nonnull_chars(object)?;
    let class = nonnull_chars(class)?;
    let permission = nonnull_chars(permission)?;
    Ok(unsafe { selinux_check_access(subject.as_ptr().cast(), object.as_ptr().cast(),
        class.as_ptr().cast(), permission.as_ptr().cast(), std::ptr::null_mut()) == 0 })
}
// Private JNI overload. Disabled returns true before pathname conversion. The
// public String wrapper below has its own unconditional null check first.
fn native_restorecon(path: Option<&[u16]>, flags: c_uint) -> Result<bool> {
    if !is_selinux_enabled() { return Ok(true); }
    let path = nonnull_chars(path)?;
    Ok(unsafe { selinux_android_restorecon(path.as_ptr().cast(), flags) == 0 })
}
/// Original String overload: null throws even when SELinux is disabled.
pub fn restorecon(path: Option<&[u16]>) -> Result<bool> {
    let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    native_restorecon(Some(path), 0)
}
/// Original File overload. File canonicalization executes even if disabled.
pub fn restorecon_file(file: Option<&FilePath>) -> Result<bool> { restorecon_file_flags(file, 0) }
/// Original recursive File overload, including RECURSE | SKIP_SEHASH only.
pub fn restorecon_recursive(file: Option<&FilePath>) -> Result<bool> {
    restorecon_file_flags(file, SELINUX_ANDROID_RESTORECON_RECURSE | SELINUX_ANDROID_RESTORECON_SKIP_SEHASH)
}
fn restorecon_file_flags(file: Option<&FilePath>, flags: c_uint) -> Result<bool> {
    let file = file.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to invoke virtual method 'java.lang.String java.io.File.getCanonicalPath()' on a null object reference"
            .to_utf16_vec())))?;
    let canonical = match file.canonical_file() {
        Ok(canonical) => canonical,
        Err(error) => {
            let caught = error.is_io();
            let original = match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            };
            if !caught { return Err(original); }
            let mut message = "Error getting canonical path. Restorecon failed for ".to_utf16_vec();
            message.extend_from_slice(file.as_utf16());
            let readout = native_throwable_sdk::borrowed_readout(&original).ok_or_else(|| original.clone())?;
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::SYSTEM, 6,
                &"SELinux".to_utf16_vec(), &message, readout) }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            return Ok(false);
        },
    };
    native_restorecon(Some(canonical.as_utf16()), flags)
}
