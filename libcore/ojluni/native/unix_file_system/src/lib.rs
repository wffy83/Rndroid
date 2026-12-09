/*
 * Copyright (c) 1998, 2018, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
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

//! java.io.UnixFileSystem's read/path policy order around its original native directory calls.
//! File path normalization/invalid-path gate and original ART platform codec are paired here.
#![allow(missing_docs)]
mod fields;
mod operations;
pub use fields::user_dir;
pub use operations::set_readable;
use std::{ffi::c_void, os::raw::c_char};
use native_block_guard_abi as guard;
#[cfg(native_framework_libcore)]
use crate::native_block_guard::{path_operation, thread_operation};
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::{path_operation, thread_operation};
/// Original UnixFileSystem.compare for the two File.getPath String values.
/// No normalization, canonicalization, I/O or policy is performed here.
pub fn compare_paths(first: &[u16], second: &[u16]) -> i32 {
    for (first, second) in first.iter().zip(second) {
        let difference = i32::from(*first) - i32::from(*second);
        if difference != 0 { return difference; }
    }
    first.len() as i32 - second.len() as i32
}
/// Original UnixFileSystem.hashCode: the same path String.hashCode XOR salt.
pub fn hash_path(path: &[u16]) -> i32 {
    path.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31)
        .wrapping_add(i32::from(*unit))) ^ 1_234_321
}
extern "C" {
    fn native_unix_file_system_list(path: *const c_char, context: *mut c_void,
        name: unsafe extern "C" fn(*mut c_void, *const c_char) -> i32) -> i32;
    fn native_unix_file_system_attributes(path: *const c_char) -> i32;
    fn native_unix_file_system_last_modified(path: *const c_char) -> i64;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
}
struct ResultData {
    status: i32, attributes: i32, modified: i64,
    names: Vec<Vec<u16>>, failure: guard::Failure,
    value: i64, text: Vec<u16>,
}
#[derive(Clone, Copy, PartialEq)]
enum QueryOperation { Attributes, List, LastModified }
/// Original UnixFileSystem.normalize, operating on the caller's copied String units.
/// No path validation, filesystem access, policy callback or Unicode conversion occurs here.
pub fn normalize(units: &mut [u16]) -> usize {
    let length = units.len();
    let mut index = 0;
    let mut previous = 0;
    for i in 0..length {
        let current = units[i];
        if current != 47 || previous != 47 {
            units[index] = current;
            index += 1;
        }
        previous = current;
    }
    // Use the ORIGINAL length: multiple slashes alone become empty, not '/'.
    if previous == 47 && length > 1 { index -= 1; }
    index
}
/// UnixFileSystem.resolve for two already-normalized pathnames. An absolute child is NOT
/// a replacement for the parent on Android; this differs from std::path::Path::join.
/// The caller provides space for both paths and the optional separating slash.
pub fn resolve(parent: &[u16], child: &[u16], output: &mut [u16]) -> usize {
    let (first, slash, second) = if child.is_empty() || child == [47] {
        (parent, false, &[][..])
    } else if child[0] == 47 {
        if parent == [47] { (child, false, &[][..]) }
        else { (parent, false, child) }
    } else { (parent, parent != [47], child) };
    output[..first.len()].copy_from_slice(first);
    let mut used = first.len();
    if slash {
        output[used] = 47;
        used += 1;
    }
    output[used..used + second.len()].copy_from_slice(second);
    used + second.len()
}
impl Drop for ResultData {
    fn drop(&mut self) {
        if !self.failure.payload.is_null() {
            if let Some(destroy) = self.failure.destroy { unsafe { destroy(self.failure.payload) } }
        }
    }
}
unsafe extern "C" fn add_name(context: *mut c_void, name: *const c_char) -> i32 {
    let names = &mut *context.cast::<Vec<Vec<u16>>>();
    let mut copy = Vec::new();
    // list0 grows the array before NewStringPlatform; NewStringUTF validates/reports before
    // allocating its UTF-16 value. Reuse the same validation state as Linux_getenv.
    if names.try_reserve(1).is_err() { return 0; }
    let length = native_string_utf_length(name);
    if length > i32::MAX as usize || copy.try_reserve_exact(length).is_err() { return 0; }
    copy.resize(length, 0);
    let length = native_platform_string_decode(name, copy.as_mut_ptr());
    copy.truncate(length);
    names.push(copy);
    1
}
unsafe fn query(input: &[u16], operation: QueryOperation) -> ResultData {
    let list = operation == QueryOperation::List;
    let mut result = ResultData { status: 0, attributes: 0, modified: 0,
        names: Vec::new(), failure: guard::Failure::success(), value: 0, text: Vec::new() };
    let mut normalized = Vec::new();
    if normalized.try_reserve_exact(input.len()).is_err() {
        result.status = 3;
        return result;
    }
    normalized.extend_from_slice(input);
    let count = normalize(&mut normalized);
    normalized.truncate(count);
    // File.isInvalid is checked before entering UnixFileSystem's policy callbacks.
    if normalized.contains(&0) {
        result.status = if list { 1 } else { 0 };
        return result;
    }
    result.failure = thread_operation(guard::Operation::Read);
    if result.failure.payload.is_null() {
        result.failure = path_operation(Some(&normalized));
    }
    if !result.failure.payload.is_null() { result.status = 2; }
    else {
        // Native JNU conversion occurs only after both policy callbacks, as in the original.
        let mut platform = Vec::<u8>::new();
        match normalized.len().checked_mul(3).and_then(|n| n.checked_add(1)) {
            Some(capacity) if platform.try_reserve_exact(capacity).is_ok() => platform.resize(capacity, 0),
            _ => { result.status = 3; return result; },
        }
        native_platform_string_encode(normalized.as_ptr(), normalized.len(), platform.as_mut_ptr().cast());
        let path = platform.as_ptr().cast();
        if list {
        result.status = match native_unix_file_system_list(path, (&mut result.names as *mut Vec<Vec<u16>>).cast(), add_name) {
            1 => 0, 0 => 1, _ => 3,
        };
        if result.status != 0 { result.names.clear(); }
    } else if operation == QueryOperation::LastModified {
        result.modified = native_unix_file_system_last_modified(path);
    } else {
        result.attributes = native_unix_file_system_attributes(path);
        // Original Java portion adds BA_HIDDEN even if stat failed. Use original spelling,
        // not a possibly differently encoded platform path.
        let basename = normalized.rsplit(|&unit| unit == b'/' as u16).next().unwrap_or(&[]);
        if basename.first() == Some(&(b'.' as u16)) { result.attributes |= 8; }
    }
    }
    result
}

/// Borrowed summary of one completed filesystem outcome.
pub struct View<'a> {
    /// 0: result, 1: unavailable directory, 2: policy failure, 3: allocation failure,
    /// 4: IOException with the original operation text.
    pub status: i32,
    pub attributes: i32,
    pub count: usize,
    pub policy: Option<&'a guard::Failure>,
}

/// Owns the original result, including decoded names and any policy failure.
pub struct Query(ResultData);

impl Query {
    fn operate(path: &[u16], target: Option<&[u16]>, operation: operations::Operation) -> Self {
        Self(unsafe { operations::run(path, target, operation) })
    }

    pub fn run(spelling: &[u16], list: bool) -> Self {
        let operation = if list { QueryOperation::List } else { QueryOperation::Attributes };
        Self(unsafe { query(spelling, operation) })
    }

    pub fn last_modified(spelling: &[u16]) -> Self {
        Self(unsafe { query(spelling, QueryOperation::LastModified) })
    }

    pub fn view(&self) -> View<'_> {
        let result = &self.0;
        View {
            status: result.status,
            attributes: result.attributes,
            count: result.names.len(),
            policy: (!result.failure.payload.is_null()).then_some(&result.failure),
        }
    }

    pub fn modified_value(&self) -> i64 {
        self.0.modified
    }

    pub fn operation_value(&self) -> i64 {
        self.0.value
    }

    pub fn operation_text(&self) -> &[u16] {
        &self.0.text
    }

    pub fn name(&self, index: usize) -> Option<&[u16]> {
        self.0.names.get(index).map(Vec::as_slice)
    }

    pub fn description(&self) -> native_throwable_text_abi::Description {
        use native_throwable_text_abi::Description;
        match self.0.status {
            4 => Description::utf16("java.io.IOException", Some(self.operation_text())),
            3 => Description::utf8("java.lang.OutOfMemoryError", None),
            2 => match self.view().policy.and_then(|failure| {
                failure.describe.map(|describe| (failure.payload.cast_const(), describe))
            }) {
                Some((payload, describe)) => unsafe { Description::described("", payload, describe) },
                None => Description::failed(1),
            },
            _ => Description::failed(1),
        }
    }


    pub fn exists(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::Exists)
    }

    pub fn can_read(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::CanRead)
    }

    pub fn mkdir(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::Mkdir)
    }

    pub fn create_exclusive(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::Create)
    }

    pub fn delete(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::Delete)
    }

    pub fn length(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::Length)
    }

    pub fn usable_space(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::UsableSpace)
    }

    pub fn total_space(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::TotalSpace)
    }

    pub fn canonical(path: &[u16]) -> Self {
        Self::operate(path, None, operations::Operation::Canonical)
    }

    pub fn rename(path: &[u16], target: &[u16]) -> Self {
        Self::operate(path, Some(target), operations::Operation::Rename)
    }
}
