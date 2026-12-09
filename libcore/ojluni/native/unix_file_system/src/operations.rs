/*
 * Copyright (c) 1998, 2018, Oracle and/or its affiliates. All rights reserved.
 * Copyright (C) 2026 The Android Open Source Project
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation. Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! FileRotator/DataStorage's real pathname operations, in the original UnixFileSystem owner.
//! The admitted Android configuration leaves canonical caches disabled (FileSystem.java);
//! Java cache-property initialization and java.home optimization do not become prerequisites.
use super::*;
use native_block_guard_os_abi as os;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_block_guard_os as block_guard;

extern "C" {
    // ABI-INTEROP: original UnixFileSystem.setPermission0 native algorithm.
    fn native_unix_file_system_set_readable(path: *const c_char, enable: bool, owner_only: bool) -> i32;
    fn native_unix_file_system_usable_space(path: *const c_char) -> i64;
    fn native_unix_file_system_total_space(path: *const c_char) -> i64;
    fn native_unix_file_system_mkdir(path: *const c_char) -> i32;
    fn native_unix_file_system_create_exclusive(
        path: *const c_char,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, i32, *const c_char),
    ) -> i32;
    fn native_unix_file_system_canonicalize(
        path: *const c_char,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, i32, *const c_char),
    );
}
#[derive(Clone, Copy)]
pub(super) enum Operation {
    Exists,
    CanRead,
    Mkdir,
    Create,
    Delete,
    Rename,
    Length,
    UsableSpace,
    TotalSpace,
    Canonical,
    SetReadable { enable: bool, owner_only: bool },
}
fn result() -> ResultData {
    ResultData {
        status: 0,
        attributes: 0,
        modified: 0,
        names: Vec::new(),
        failure: guard::Failure::success(),
        value: 0,
        text: Vec::new(),
    }
}
unsafe extern "C" fn receive_text(raw: *mut c_void, status: i32, text: *const c_char) {
    let result = &mut *raw.cast::<ResultData>();
    let length = native_string_utf_length(text);
    if length > i32::MAX as usize || result.text.try_reserve_exact(length).is_err() {
        result.status = 3;
        return;
    }
    result.text.resize(length, 0);
    let used = native_platform_string_decode(text, result.text.as_mut_ptr());
    result.text.truncate(used);
    result.status = status;
}
fn os_result(result: &mut ResultData, error: os::Error) -> bool {
    match error.kind {
        0 => true,
        // Original UnixFileSystem catches only ErrnoException: false or zero, not a
        // different catch for policy/argument/allocation failures from the shared Os owner.
        1 => false,
        3 => {
            result.status = 3;
            false
        }
        5 => {
            result.status = 2;
            result.failure = error.policy;
            false
        }
        _ => unreachable!("nonnull stat/remove/rename path result"),
    }
}
pub(super) unsafe fn run(path: &[u16], target: Option<&[u16]>, operation: Operation) -> ResultData {
    let mut result = result();
    if path.contains(&0) || target.map_or(false, |path| path.contains(&0)) {
        if matches!(operation, Operation::Create | Operation::Canonical) {
            result.status = 4;
            result.text.extend("Invalid file path".encode_utf16());
        }
        return result;
    }
    match operation {
        Operation::Exists | Operation::CanRead => {
            // File.exists uses F_OK; File.canRead uses UnixFileSystem.checkAccess's R_OK.
            // Both enter the same BlockGuardOs read/path callbacks before Linux access.
            let mode = if matches!(operation, Operation::CanRead) { 4 } else { 0 };
            #[cfg(native_framework_libcore)]
            let error = block_guard::access_path(path, mode);
            #[cfg(not(native_framework_libcore))]
            let error = os::native_block_guard_os_access(path.as_ptr(), path.len(), mode);
            result.value = i64::from(os_result(&mut result, error));
        }
        Operation::Delete => {
            #[cfg(native_framework_libcore)]
            let error = block_guard::remove_path(path);
            #[cfg(not(native_framework_libcore))]
            let error = os::native_block_guard_os_remove(path.as_ptr(), path.len());
            result.value = i64::from(os_result(&mut result, error));
        }
        Operation::Rename => {
            let target = target.expect("rename destination File");
            #[cfg(native_framework_libcore)]
            let error = block_guard::rename_path(path, target);
            #[cfg(not(native_framework_libcore))]
            let error = os::native_block_guard_os_rename(
                path.as_ptr(),
                path.len(),
                target.as_ptr(),
                target.len(),
            );
            result.value = i64::from(os_result(&mut result, error));
        }
        Operation::Length => {
            #[cfg(native_framework_libcore)]
            match block_guard::stat_snapshot(path) {
                Ok(stat) => result.value = stat.size,
                Err(error) => { os_result(&mut result, error); }
            }
            #[cfg(not(native_framework_libcore))]
            {
                let mut stat = os::Stat { size: 0, mode: 0, inode: 0,
                    mtime_seconds: 0, mtime_nanoseconds: 0 };
                let error = os::native_block_guard_os_stat(path.as_ptr(), path.len(), &mut stat);
                if os_result(&mut result, error) {
                    result.value = stat.size;
                }
            }
        }
        Operation::Mkdir | Operation::Create | Operation::Canonical | Operation::UsableSpace | Operation::TotalSpace | Operation::SetReadable { .. } => {
            // Direct native canonicalize0 has NO BlockGuard callback in AOSP. The two
            // mutation methods call onWriteToDisk/onPathAccess before platform conversion.
            if !matches!(operation, Operation::Canonical) {
                result.failure =
                    thread_operation(if matches!(operation, Operation::UsableSpace | Operation::TotalSpace) {
                        guard::Operation::Read
                    } else { guard::Operation::Write });
                if result.failure.payload.is_null() {
                    result.failure =
                        path_operation(Some(path));
                }
            }
            if !result.failure.payload.is_null() {
                result.status = 2;
            } else {
                let mut platform = Vec::<u8>::new();
                if let Some(capacity) = path.len().checked_mul(3).and_then(|n| n.checked_add(1)) {
                    if platform.try_reserve_exact(capacity).is_ok() {
                        platform.resize(capacity, 0);
                    }
                }
                if platform.is_empty() {
                    result.status = 3;
                } else {
                    native_platform_string_encode(
                        path.as_ptr(),
                        path.len(),
                        platform.as_mut_ptr().cast(),
                    );
                    let context = (&mut result as *mut ResultData).cast();
                    match operation {
                        Operation::SetReadable { enable, owner_only } => {
                            result.value = i64::from(native_unix_file_system_set_readable(
                                platform.as_ptr().cast(), enable, owner_only));
                        }
                        Operation::UsableSpace => {
                            result.value = native_unix_file_system_usable_space(platform.as_ptr().cast());
                        }
                        Operation::TotalSpace => {
                            result.value = native_unix_file_system_total_space(platform.as_ptr().cast());
                        }
                        Operation::Mkdir => {
                            result.value =
                                i64::from(native_unix_file_system_mkdir(platform.as_ptr().cast()))
                        }
                        Operation::Create => {
                            result.value = i64::from(native_unix_file_system_create_exclusive(
                                platform.as_ptr().cast(),
                                context,
                                receive_text,
                            ))
                        }
                        Operation::Canonical => native_unix_file_system_canonicalize(
                            platform.as_ptr().cast(),
                            context,
                            receive_text,
                        ),
                        _ => unreachable!(),
                    }
                }
            }
        }
    }
    result
}
/// Original UnixFileSystem.setPermission for the READ bit.
pub fn set_readable(path: &[u16], enable: bool, owner_only: bool) -> Query {
    Query::operate(path, None, Operation::SetReadable { enable, owner_only })
}
