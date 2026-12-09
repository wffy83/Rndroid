/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1994, 2013, Oracle and/or its affiliates. All rights reserved.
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

//! java.io.File's immutable pathname value. UnixFileSystem retains normalization authority;
//! this client owns only its String units, with no filesystem/cache/policy state. File methods
//! delegate I/O to that shared owner and retain their original control flow and error gates.

#[cfg(not(native_core_oj_image))]
extern crate self as native_file_path_owner;

#[cfg(native_framework_libcore)]
use crate::native_unix_file_system_abi;
use std::sync::Arc;

// The owning filesystem query protects this metadata and its original producer context.
unsafe fn borrowed_policy_readout(pointer: *const std::ffi::c_void)
    -> native_throwable_print_abi::BorrowedException {
    pointer.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE)
}

#[derive(Clone, Debug)]
enum PathString {
    Owned(Arc<Vec<u16>>),
    // Original cached StaticProperty String, kept alive by the shared runtime owner.
    Static(&'static [u16]),
}
impl std::ops::Deref for PathString {
    type Target = [u16];
    fn deref(&self) -> &[u16] {
        match self { Self::Owned(value) => value, Self::Static(value) => value }
    }
}

#[cfg(target_os = "android")]
#[path = "../../unix_file_system/src/lib.rs"]
mod native_unix_file_system;
pub use native_unix_file_system::Query;

/// Original UnixFileSystem.resolve value call for normalized paths; no stat or normalization.
pub fn resolve(parent: &[u16], child: &[u16]) -> Result<Vec<u16>, PathError> {
    let mut units = Vec::new();
    let capacity = parent.len().checked_add(child.len()).and_then(|n| n.checked_add(1))
        .unwrap_or(usize::MAX);
    units.try_reserve_exact(capacity).map_err(PathError::Allocation)?;
    units.resize(capacity, 0);
    let count = native_unix_file_system::resolve(parent, child, &mut units);
    units.truncate(count);
    Ok(units)
}

/// Path value construction and relative-to-absolute resolution errors.
#[derive(Debug)]
pub enum PathError {
    /// Required shared user.dir is unavailable during relative-to-absolute resolution.
    Initialization(native_unix_file_system_abi::InitializationError),
    /// Original File(String) null pathname error.
    Null,
    /// Unable to allocate the pathname's character storage.
    Allocation(std::collections::TryReserveError),
}

/// File's stored path, without canonicalization, stat, or a cwd-dependent absolute conversion.
#[derive(Clone, Debug)]
pub struct FilePath(PathString);

/// File query failures retain the original filesystem outcome, including its policy payload.
/// A caller may inspect the borrowed view but must not destroy its policy separately.
pub enum QueryError {
    /// Original UnixFileSystem policy/allocation/IOException, not a missing directory.
    FileSystem(Query),
    /// File.listFiles array or child pathname allocation failed after list() completed.
    Allocation(std::collections::TryReserveError),
}
impl QueryError {
    /// Borrow the actual policy producer's operations while this Query owns its payload.
    pub fn policy_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        match self {
            Self::FileSystem(query) if query.view().status == 2 => unsafe {
                query.view().policy
                    .map(|policy| borrowed_policy_readout(policy.readout))
            },
            _ => None,
        }
    }
    /// Transfer only an actual BlockGuard policy failure to the existing Handler/Thread
    /// uncaught path. The UnixFileSystem Query continues to own the producer's payload and
    /// releases it once; ordinary errno and allocation outcomes are not invented as policy
    /// exceptions. The original policy readout borrows the same producer payload lifetime.
    pub fn into_policy_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        use native_thread_abi::{Failure, UncaughtFailure};
        use native_throwable_print_abi::{FormatCode, PrintStreamOrWriter};
        use std::ffi::c_void;

        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Query>()));
        }
        unsafe extern "C" fn describe(context: *const c_void, sink: *mut c_void,
            emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
            let query = &*context.cast::<Query>();
            let policy = query.view().policy.expect("policy failure result");
            (policy.describe.expect("retained BlockGuard describer"))(policy.payload, sink, emit);
        }
        unsafe extern "C" fn print(context: *const c_void, target: *const PrintStreamOrWriter)
            -> native_thread_abi::OutputResult {
            let query = &*context.cast::<Query>();
            let readout = borrowed_policy_readout(query.view().policy.expect("policy failure result").readout);
            match readout.operations.print_stack {
                Some(print) if !readout.context.is_null() => print(readout.context, target),
                _ => native_thread_abi::OutputResult::FormatCode(FormatCode::UnsupportedReadout),
            }
        }

        let Self::FileSystem(query) = self else { return Err(self); };
        let view = query.view();
        if view.status != 2 {
            return Err(Self::FileSystem(query));
        }
        let Some(policy) = view.policy else {
            return Err(Self::FileSystem(query));
        };
        let has_description = policy.describe.is_some();
        let readout = unsafe { borrowed_policy_readout(policy.readout) };
        Ok(UncaughtFailure {
            error: Failure { payload: Box::into_raw(Box::new(query)).cast(),
                destroy: Some(release), describe: has_description.then_some(describe) },
            thread_death: readout.operations.thread_death, print_stack: Some(print),
            readout,
        })
    }
}

/// Errors of the composed File.mkdirs/getCanonicalFile control flow. An IOException may be
/// caught by mkdirs; path configuration, policy and allocation failures must propagate.
#[derive(Debug)]
pub enum OperationError {
    /// Failure while creating or resolving a File path value.
    Path(PathError),
    /// Original filesystem operation result, including its owned failure payload/text.
    FileSystem(QueryError),
}
impl From<PathError> for OperationError {
    fn from(error: PathError) -> Self { Self::Path(error) }
}
impl From<QueryError> for OperationError {
    fn from(error: QueryError) -> Self { Self::FileSystem(error) }
}
impl From<QueryError> for std::io::Error {
    fn from(error: QueryError) -> Self { OperationError::from(error).into_io() }
}
impl From<PathError> for std::io::Error {
    fn from(error: PathError) -> Self { OperationError::from(error).into_io() }
}
// Completed filesystem results contain immutable owned text/names and an original BlockGuard
// failure whose ABI permits concurrent readout and destruction on the final holder's thread.
unsafe impl Send for OperationError {}
unsafe impl Sync for OperationError {}
impl OperationError {
    /// Original File query policy only; other path/operation errors are not guessed Throwables.
    pub fn policy_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        match self {
            Self::FileSystem(query) => query.policy_readout(),
            _ => None,
        }
    }
    /// Delegate only an actual File query's policy failure, preserving the same producer.
    /// Path/errno/allocation errors keep their original owned value and category.
    pub fn into_policy_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        match self {
            Self::FileSystem(query) => query.into_policy_uncaught().map_err(Self::FileSystem),
            _ => Err(self),
        }
    }
    /// Membership declared by the original null-path or policy producer; allocation and
    /// unclassified directory-initialization failures must never be caught as RuntimeException.
    pub fn is_runtime_exception(&self) -> bool {
        match self {
            Self::Path(PathError::Null) => true,
            Self::FileSystem(QueryError::FileSystem(query)) if query.view().status == 2 => {
                query.view().policy.map_or(false, |failure| failure.runtime_exception == 1)
            },
            _ => false,
        }
    }
    /// Only the original create/canonical IOException is an I/O catch candidate.
    pub fn is_io(&self) -> bool {
        matches!(self, Self::FileSystem(QueryError::FileSystem(q)) if q.view().status == 4)
    }
    /// Native Read/Write transport retains the original typed owner result as its source.
    pub fn into_io(self) -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::Other, self)
    }
}
impl std::fmt::Debug for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FileSystem(q) => f.debug_tuple("FileSystem").field(&q.view().status).finish(),
            Self::Allocation(e) => e.fmt(f),
        }
    }
}
impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Null => f.write_str("java.lang.NullPointerException"),
            Self::Allocation(_) => f.write_str("java.lang.OutOfMemoryError"),
            Self::Initialization(e) => write!(f, "File user.dir unavailable: code {}, property {}", e.code, e.index),
        }
    }
}
impl std::error::Error for PathError {}
impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Allocation(_) => f.write_str("java.lang.OutOfMemoryError"),
            Self::FileSystem(q) => match q.view().status {
                3 => f.write_str("java.lang.OutOfMemoryError"),
                4 => {
                    f.write_str("java.io.IOException: ")?;
                    for c in char::decode_utf16(q.operation_text().iter().copied()) {
                        match c {
                            Ok(c) => write!(f, "{c}")?,
                            Err(e) => write!(f, "\\u{:04x}", e.unpaired_surrogate())?,
                        }
                    }
                    Ok(())
                }
                2 => unsafe {
                    // The callback supplies the original message, not a fabricated errno/type.
                    unsafe extern "C" fn append(ctx: *mut std::ffi::c_void, p: *const u8, n: usize) {
                        (*ctx.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(p, n));
                    }
                    let failure = q.view().policy.expect("policy failure result");
                    if let Some(describe) = failure.describe {
                        let mut bytes = Vec::<u8>::new();
                        describe(failure.payload, (&mut bytes as *mut Vec<u8>).cast(), append);
                        match std::str::from_utf8(&bytes) {
                            Ok(text) => f.write_str(text),
                            Err(_) => f.write_str("File policy diagnostic is not UTF-8"),
                        }
                    } else { f.write_str("File policy diagnostic unavailable") }
                },
                status => write!(f, "File query status {status}"),
            },
        }
    }
}
impl std::error::Error for QueryError {}
impl std::fmt::Display for OperationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Path(e) => e.fmt(f), Self::FileSystem(e) => e.fmt(f) }
    }
}
impl std::error::Error for OperationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self { Self::Path(e) => e, Self::FileSystem(e) => e })
    }
}
fn operation_value(result: Query) -> Result<i64, QueryError> {
    if result.view().status != 0 { return Err(QueryError::FileSystem(result)); }
    Ok(result.operation_value())
}

impl FilePath {
    /// File.compareTo delegates its same stored paths to the original UnixFileSystem.
    pub fn compare_to(&self, other: &Self) -> std::cmp::Ordering {
        let first = self.as_utf16(); let second = other.as_utf16();
        native_unix_file_system::compare_paths(first,second).cmp(&0)
    }
    /// File.hashCode delegates to the same original UnixFileSystem owner.
    pub fn hash_code(&self) -> i32 {
        native_unix_file_system::hash_path(self.as_utf16())
    }
    /// Native consumers whose paths originate in Unicode strings use the original File
    /// normalization. Byte-only POSIX names are rejected, never lossily replaced.
    pub fn from_native_path(path: &std::path::Path) -> std::io::Result<Self> {
        let value = path.to_str().ok_or_else(|| std::io::Error::new(
            std::io::ErrorKind::InvalidInput, "File caller path is not a Unicode string"))?;
        let mut units = Vec::new();
        units.try_reserve_exact(value.len()).map_err(PathError::Allocation)
            .map_err(|e| OperationError::from(e).into_io())?;
        units.extend(value.encode_utf16());
        Self::new(Some(&units)).map_err(|e| OperationError::from(e).into_io())
    }
    /// Original File.exists: invalid paths return false before read/path policies.
    pub fn exists(&self) -> Result<bool, QueryError> {
        if self.is_invalid() { return Ok(false); }
        operation_value(Query::exists(self.as_utf16())).map(|v| v != 0)
    }
    /// Original File.canRead: invalid path is false before policy; UnixFileSystem checks R_OK.
    /// Only a caught ErrnoException becomes false. Original policy/allocation failure escapes.
    pub fn can_read(&self) -> Result<bool, QueryError> {
        if self.is_invalid() { return Ok(false); }
        operation_value(Query::can_read(self.as_utf16())).map(|v| v != 0)
    }
    /// File.length uses shared Os.stat (unlike native lastModified's non-retrying stat).
    pub fn length(&self) -> Result<i64, QueryError> {
        operation_value(Query::length(self.as_utf16()))
    }
    /// File.getUsableSpace delegates to the same UnixFileSystem, preserving policy failures.
    pub fn usable_space(&self) -> Result<i64, QueryError> {
        if self.is_invalid() { return Ok(0); }
        operation_value(Query::usable_space(self.as_utf16()))
    }
    /// File.getTotalSpace delegates to UnixFileSystem after the original invalid-path gate;
    /// an ordinary statvfs failure returns zero, while BlockGuard failures propagate.
    pub fn total_space(&self) -> Result<i64, QueryError> {
        if self.is_invalid() { return Ok(0); }
        operation_value(Query::total_space(self.as_utf16()))
    }
    /// Create one directory with the original 0777 filtered by umask; no recursive fallback.
    pub fn mkdir(&self) -> Result<bool, QueryError> {
        operation_value(Query::mkdir(self.as_utf16())).map(|v| v != 0)
    }
    /// Atomic original createNewFile: existing name is false; other I/O failures propagate.
    pub fn create_new_file(&self) -> Result<bool, QueryError> {
        operation_value(Query::create_exclusive(self.as_utf16())).map(|v| v != 0)
    }
    /// Original File.delete removes a file, symlink itself, or empty directory only.
    pub fn delete(&self) -> Result<bool, QueryError> {
        operation_value(Query::delete(self.as_utf16())).map(|v| v != 0)
    }
    /// Original File.setReadable(boolean, boolean). The invalid-path gate precedes
    /// UnixFileSystem's write/path policies and its non-retrying stat/chmod algorithm.
    pub fn set_readable(&self, readable: bool, owner_only: bool) -> Result<bool, QueryError> {
        if self.is_invalid() { return Ok(false); }
        operation_value(native_unix_file_system::set_readable(self.as_utf16(), readable, owner_only))
            .map(|value| value != 0)
    }
    /// Same-filesystem rename/replace through the original Os owner. No copy/delete fallback.
    pub fn rename_to(&self, target: &Self) -> Result<bool, QueryError> {
        operation_value(Query::rename(self.as_utf16(), target.as_utf16())).map(|v| v != 0)
    }
    /// Original canonicalize_md algorithm includes unresolved path suffixes. Absolute path
    /// resolution occurs in this File owner, before native canonicalize0; no extra I/O policy.
    pub fn canonical_file(&self) -> Result<Self, OperationError> {
        // Invalid File throws before user.dir/absolute resolution, including relative input.
        let absolute = if self.is_invalid() { self.clone() } else { self.absolute_file()? };
        let result = Query::canonical(absolute.as_utf16());
        if result.view().status != 0 { return Err(QueryError::FileSystem(result).into()); }
        let mut units = Vec::new();
        units.try_reserve_exact(result.operation_text().len()).map_err(PathError::Allocation)?;
        units.extend_from_slice(result.operation_text());
        // getCanonicalFile uses the private path/prefix constructor, without re-normalizing.
        Ok(Self(PathString::Owned(Arc::new(units))))
    }
    /// File.mkdirs preserves exists/mkdir/canonical/parent recursion order. Only canonical
    /// IOException becomes false; thrown policy/allocation failures do not become "missing".
    pub fn mkdirs(&self) -> Result<bool, OperationError> {
        if self.exists()? { return Ok(false); }
        if self.mkdir()? { return Ok(true); }
        let canonical = match self.canonical_file() {
            Ok(value) => value,
            Err(OperationError::FileSystem(QueryError::FileSystem(result)))
                if result.view().status == 4 => return Ok(false),
            Err(error) => return Err(error),
        };
        match canonical.parent_file()? {
            Some(parent) => Ok((parent.mkdirs()? || parent.exists()?) && canonical.mkdir()?),
            None => Ok(false),
        }
    }
    /// Path value construction: null check, then shared filesystem normalization.
    /// NUL is legal in the File value; each I/O consumer applies File.isInvalid at its own gate.
    pub fn new(path: Option<&[u16]>) -> Result<Self, PathError> {
        let path = path.ok_or(PathError::Null)?;
        let mut units = Vec::new();
        units.try_reserve_exact(path.len()).map_err(PathError::Allocation)?;
        units.extend_from_slice(path);
        let count = native_unix_file_system::normalize(&mut units);
        units.truncate(count);
        Ok(Self(PathString::Owned(Arc::new(units))))
    }

    /// Original File(File, String), including the '/' default parent for an empty parent.
    pub fn child(&self, name: Option<&[u16]>) -> Result<Self, PathError> {
        let child = Self::new(name)?;
        let parent = if self.as_utf16().is_empty() { &[47][..] } else { self.as_utf16() };
        resolve(parent, child.as_utf16()).map(|path| Self(PathString::Owned(Arc::new(path))))
    }

    /// File.list(): the returned immutable result owns every name; no open directory remains.
    pub fn list(&self) -> Result<Option<Query>, QueryError> {
        if self.is_invalid() { return Ok(None); }
        let result = Query::run(self.as_utf16(), true);
        match result.view().status {
            0 => Ok(Some(result)),
            1 => Ok(None),
            _ => Err(QueryError::FileSystem(result)),
        }
    }

    /// File.getPath, preserving embedded NUL and unpaired surrogate units.
    pub fn as_utf16(&self) -> &[u16] { &self.0 }

    /// File.getAbsoluteFile: resolve the path, then use File's private constructor without
    /// normalization. Absolute paths retain the same String; empty relative paths retain the
    /// original StaticProperty userDir String. No stat or canonicalization occurs here.
    pub fn absolute_file(&self) -> Result<Self, PathError> {
        if self.prefix_length() != 0 { return Ok(Self(self.0.clone())); }
        let parent = native_unix_file_system::user_dir().map_err(PathError::Initialization)?;
        if self.0.is_empty() { return Ok(Self(PathString::Static(parent))); }
        resolve(parent, self.as_utf16()).map(|value| Self(PathString::Owned(Arc::new(value))))
    }

    /// Original File.isInvalid. The lazy PathStatus cache is folded into this immutable query.
    pub fn is_invalid(&self) -> bool { self.0.contains(&0) }

    /// Original UnixFileSystem.prefixLength for the already-normalized pathname.
    pub fn prefix_length(&self) -> usize { usize::from(self.0.first() == Some(&47)) }

    /// File.listFiles' private File(String child, File parent) constructor: readdir already
    /// supplies a single normalized name, so do not normalize it again or use Path::join.
    pub fn directory_entry(&self, name: &[u16]) -> Result<Self, PathError> {
        resolve(&self.0, name).map(|value| Self(PathString::Owned(Arc::new(value))))
    }

    /// File.getName: the component following the last separator, excluding the root prefix.
    pub fn name(&self) -> &[u16] {
        let start = self.0.iter().rposition(|&unit| unit == 47)
            .map_or(self.prefix_length(), |index| index + 1);
        &self.0[start..]
    }

    /// File.getParent/getParentFile, using the original private File(path, prefixLength)
    /// constructor: the stored substring is not normalized again and causes no filesystem I/O.
    pub fn parent_file(&self) -> Result<Option<Self>, PathError> {
        let prefix = self.prefix_length();
        let end = match self.0.iter().rposition(|&unit| unit == 47) {
            Some(index) if index >= prefix => index,
            _ if prefix > 0 && self.0.len() > prefix => prefix,
            _ => return Ok(None),
        };
        let mut units = Vec::new();
        units.try_reserve_exact(end).map_err(PathError::Allocation)?;
        units.extend_from_slice(&self.0[..end]);
        Ok(Some(Self(PathString::Owned(Arc::new(units)))))
    }

    /// File.listFiles(): materialize ALL child File values before the consumer can inspect
    /// any entry. Preserve readdir order and distinguish an unavailable directory from a
    /// thrown policy/allocation failure. No filesystem callbacks run during child creation.
    pub fn list_files(&self) -> Result<Option<Vec<Self>>, QueryError> {
        if self.is_invalid() { return Ok(None); }
        let result = Query::run(self.as_utf16(), true);
        match result.view().status {
            0 => (),
            1 => return Ok(None),
            _ => return Err(QueryError::FileSystem(result)),
        }
        let mut files = Vec::new();
        files.try_reserve_exact(result.view().count).map_err(QueryError::Allocation)?;
        for index in 0..result.view().count {
            // count and names are one immutable result from the original filesystem owner.
            let name = result.name(index).expect("UnixFileSystem list result count");
            let child = self.directory_entry(name).map_err(|error| match error {
                PathError::Allocation(error) => QueryError::Allocation(error),
                PathError::Null => unreachable!("directory_entry has a non-null name"),
                PathError::Initialization(_) => unreachable!("parent File already owns initialized fs"),
            })?;
            files.push(child);
        }
        Ok(Some(files))
    }

    /// File.isFile(): follows the shared UnixFileSystem policies and BA_REGULAR result.
    pub fn is_file(&self) -> Result<bool, QueryError> {
        if self.is_invalid() { return Ok(false); }
        let result = Query::run(self.as_utf16(), false);
        if result.view().status != 0 { return Err(QueryError::FileSystem(result)); }
        Ok(result.view().attributes & 2 != 0) // FileSystem.BA_REGULAR
    }

    /// File.isDirectory(): policy precedes stat; a normal missing/inaccessible path is false.
    pub fn is_directory(&self) -> Result<bool, QueryError> {
        if self.is_invalid() { return Ok(false); }
        let result = Query::run(self.as_utf16(), false);
        if result.view().status != 0 { return Err(QueryError::FileSystem(result)); }
        Ok(result.view().attributes & 4 != 0) // FileSystem.BA_DIRECTORY
    }

    /// File.lastModified(): invalid paths return zero without policies; otherwise the original
    /// UnixFileSystem read/path callbacks precede stat. Do not replace this with Os.stat:
    /// its errno/interrupt contract differs, and ZIP uses the exact value as its cache key.
    pub fn last_modified(&self) -> Result<i64, QueryError> {
        if self.is_invalid() { return Ok(0); }
        let result = Query::last_modified(self.as_utf16());
        if result.view().status != 0 { return Err(QueryError::FileSystem(result)); }
        Ok(result.modified_value())
    }
}
