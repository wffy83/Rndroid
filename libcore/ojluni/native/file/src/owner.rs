// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UnixFileSystem absolute-path values needed by Uri.fromFile. Not filesystem I/O authority.
//! Original StaticProperty/UnixFileSystem retain System's user.dir, not a second cwd capture.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use native_core_oj::native_file_path_owner;
use std::ffi::c_void;

fn absolute_file(path: &[u16]) -> Result<native_file_path_owner::FilePath, String> {
    let file =
        native_file_path_owner::FilePath::new(Some(path)).map_err(|error| format!("{error:?}"))?;
    file.absolute_file().map_err(|error| format!("{error:?}"))
}

/// Synchronous value callback. Success and failure strings are borrowed only during callback.
/// # Safety
/// path/length is a readable non-null UTF-16 span; callback/context must be valid. Callback
/// borrows the resulting String for this call only, with no UTF-8 round trip or stat.
#[no_mangle]
pub unsafe extern "C" fn native_file_system_absolute_path_utf16(
    path: *const u16,
    length: usize,
    callback: unsafe extern "C" fn(*mut c_void, bool, *const u16, usize),
    context: *mut c_void,
) {
    match absolute_file(std::slice::from_raw_parts(path, length)) {
        Ok(file) => callback(
            context,
            true,
            file.as_utf16().as_ptr(),
            file.as_utf16().len(),
        ),
        Err(error) => {
            let units: Vec<u16> = error.to_utf16_vec();
            callback(context, false, units.as_ptr(), units.len());
        }
    }
}
