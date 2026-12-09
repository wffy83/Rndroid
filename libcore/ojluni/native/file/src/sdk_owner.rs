// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.io.File API projection onto its original core-oj File/UnixFileSystem owner.

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(not(native_core_oj_image))]
extern crate self as native_file_sdk_owner;
#[cfg(not(native_core_oj_image))]
extern crate native_file_path_owner;

use native_file_path_client::{Failure, FailureReference, FileReference, FileResult, FileOperations,
    FilesReference, FilesResult, NamesReference, NamesResult, Text};
use core_oj_root::native_file_path_owner::{FilePath, PathError, QueryError, OperationError};
use native_throwable_print_abi::BorrowedException;
use native_throwable_text_abi::Description;
use std::{ffi::c_void, sync::Arc};

enum OriginalError { Operation(OperationError), Null(native_handler_runtime::CallbackFailure) }
fn metadata(error: &OperationError) -> (i32, u8, BorrowedException) {
    let status = match error {
        OperationError::Path(PathError::Null) => 5,
        OperationError::Path(PathError::Allocation(_)) | OperationError::FileSystem(QueryError::Allocation(_)) => 3,
        OperationError::Path(PathError::Initialization(_)) => 6,
        OperationError::FileSystem(QueryError::FileSystem(query)) => query.view().status,
    };
    (status, u8::from(error.is_runtime_exception()),
        error.policy_readout().unwrap_or(BorrowedException::UNAVAILABLE))
}
// API: C:java.io.File#<init>(String)
unsafe extern "C" fn release_error(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<OriginalError>()));
}
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn error_description(data: *const c_void) -> Description {
    match &*data.cast::<OriginalError>() {
        OriginalError::Operation(OperationError::FileSystem(QueryError::FileSystem(query))) => query.description(),
        OriginalError::Operation(OperationError::Path(PathError::Allocation(_))
            | OperationError::FileSystem(QueryError::Allocation(_))) => Description::owned_utf16("java.lang.OutOfMemoryError", None),
        OriginalError::Null(failure) => {
            native_throwable_sdk::borrowed_readout(failure).and_then(|readout| readout.root())
                .map_or_else(|| Description::failed(1), |root| (*root.description).duplicate())
        },
        _ => Description::failed(1),
    }
}
// API: M:java.io.File#getPath()
unsafe extern "C" fn no_description(_: *const c_void) -> Description { Description::failed(1) }
fn success() -> FailureReference {
    FailureReference { data: std::ptr::null_mut(), release: None, description: no_description,
        readout: BorrowedException::UNAVAILABLE, status: 0, runtime_exception: 0, errno: 0 }
}
fn failed(error: OperationError) -> FailureReference {
    let (status, runtime_exception, readout) = metadata(&error);
    let original = match error {
        OperationError::Path(PathError::Null) => OriginalError::Null(native_throwable_sdk::null_pointer_failure()),
        error => OriginalError::Operation(error),
    };
    let (runtime_exception, readout) = match &original { OriginalError::Null(failure) => {
        let readout = native_throwable_sdk::borrowed_readout(failure)
            .unwrap_or(BorrowedException::UNAVAILABLE);
        (u8::from(readout.operations.runtime_exception), readout)
    }, _ => (runtime_exception, readout) };
    FailureReference { data: Box::into_raw(Box::new(original)).cast(), release: Some(release_error),
        description: error_description, readout, status, runtime_exception, errno: 0 }
}
fn empty_file() -> FileReference {
    FileReference { data: std::ptr::null(), retain, release, operations: &OPERATIONS }
}
fn projected(result: Result<FilePath, OperationError>) -> FileResult {
    match result {
        Ok(file) => FileResult { file: FileReference { data: Arc::into_raw(Arc::new(file)).cast(),
            retain, release, operations: &OPERATIONS }, error: success() },
        Err(error) => FileResult { file: empty_file(), error: failed(error) },
    }
}
// API: C:java.io.File#<init>(String)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<FilePath>()); }
// API: C:java.io.File#<init>(String)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<FilePath>())); }
/// Retains the SAME original File allocation for another Core owner. This is
/// not a constructor, pathname clone or alternate File issuer.
/// # Safety
/// The borrowed SDK reference is retained through this call and came from this
/// File owner; foreign operation tables and wrapper addresses are not objects.
pub unsafe fn original_file(value: &FileReference)
    -> Result<Arc<FilePath>, native_handler_runtime::CallbackFailure> {
    if value.data.is_null() || !std::ptr::eq(value.operations, &OPERATIONS) {
        return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "canonical java.io.File issuer required")));
    }
    Arc::increment_strong_count(value.data.cast::<FilePath>());
    Ok(Arc::from_raw(value.data.cast::<FilePath>()))
}
// API: M:java.io.File#getPath()
unsafe extern "C" fn path(data: *const c_void) -> Text {
    let units = (*data.cast::<FilePath>()).as_utf16();
    Text { units: units.as_ptr(), length: units.len() }
}
// API: M:java.io.File#getName()
unsafe extern "C" fn name(data: *const c_void) -> Text {
    let units = (*data.cast::<FilePath>()).name();
    Text { units: units.as_ptr(), length: units.len() }
}
fn queried(result: Result<i64, QueryError>, output: *mut i64) -> FailureReference {
    match result { Ok(value) => { unsafe { output.write(value) }; success() },
        Err(error) => failed(error.into()) }
}
// API: M:java.io.File#exists()
unsafe extern "C" fn exists(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).exists().map(i64::from), output)
}
// API: M:java.io.File#canRead()
unsafe extern "C" fn can_read(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).can_read().map(i64::from), output)
}
// API: M:java.io.File#length()
unsafe extern "C" fn length(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).length(), output)
}
// API: M:java.io.File#getUsableSpace()
unsafe extern "C" fn usable_space(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).usable_space(), output)
}
// API: M:java.io.File#getTotalSpace()
unsafe extern "C" fn total_space(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).total_space(), output)
}
// API: M:java.io.File#mkdir()
unsafe extern "C" fn mkdir(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).mkdir().map(i64::from), output)
}
// API: M:java.io.File#createNewFile()
unsafe extern "C" fn create_new_file(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).create_new_file().map(i64::from), output)
}
// API: M:java.io.File#delete()
unsafe extern "C" fn delete(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).delete().map(i64::from), output)
}
// API: M:java.io.File#isFile()
unsafe extern "C" fn is_file(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).is_file().map(i64::from), output)
}
// API: M:java.io.File#isDirectory()
unsafe extern "C" fn is_directory(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).is_directory().map(i64::from), output)
}
// API: M:java.io.File#lastModified()
unsafe extern "C" fn last_modified(data: *const c_void, output: *mut i64) -> FailureReference {
    queried((*data.cast::<FilePath>()).last_modified(), output)
}

// API: M:java.io.File#renameTo(java.io.File)
unsafe extern "C" fn rename(data: *const c_void, target: *const FileReference, output: *mut i64) -> FailureReference {
    if target.is_null() || (*target).data.is_null() { return failed(PathError::Null.into()); }
    queried((*data.cast::<FilePath>()).rename_to(&*(*target).data.cast::<FilePath>()).map(i64::from), output)
}
// API: M:java.io.File#mkdirs()
unsafe extern "C" fn mkdirs(data: *const c_void, output: *mut i64) -> FailureReference {
    match (*data.cast::<FilePath>()).mkdirs() {
        Ok(value) => { output.write(i64::from(value)); success() },
        Err(error) => failed(error),
    }
}
// API: M:java.io.File#getCanonicalFile()
unsafe extern "C" fn canonical(data: *const c_void) -> FileResult {
    projected((*data.cast::<FilePath>()).canonical_file())
}
// API: M:java.io.File#getAbsoluteFile()
unsafe extern "C" fn absolute(data: *const c_void) -> FileResult {
    projected((*data.cast::<FilePath>()).absolute_file().map_err(OperationError::from))
}
// API: M:java.io.File#getParentFile()
unsafe extern "C" fn parent(data: *const c_void) -> FileResult {
    match (*data.cast::<FilePath>()).parent_file() {
        Ok(Some(file)) => projected(Ok(file)),
        Ok(None) => FileResult { file: empty_file(), error: success() },
        Err(error) => projected(Err(error.into())),
    }
}
// API: M:java.io.File#list()
unsafe extern "C" fn release_names(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<core_oj_root::native_file_path_owner::Query>()));
}
// API: M:java.io.File#list()
unsafe extern "C" fn name_at(data: *const c_void, index: usize) -> Text {
    (*data.cast::<core_oj_root::native_file_path_owner::Query>()).name(index)
        .map_or(Text { units: std::ptr::null(), length: 0 },
            |units| Text { units: units.as_ptr(), length: units.len() })
}
// API: M:java.io.File#list()
unsafe extern "C" fn list(data: *const c_void) -> NamesResult {
    let mut names = NamesReference { data: std::ptr::null_mut(), release: release_names,
        name: name_at, count: 0 };
    let error = match (*data.cast::<FilePath>()).list() {
        Ok(Some(query)) => { names.count = query.view().count;
            names.data = Box::into_raw(Box::new(query)).cast(); success() },
        Ok(None) => success(),
        Err(error) => failed(error.into()),
    };
    NamesResult { names, error }
}
// These resident operations own the array returned by File.listFiles, not a new release API.
// API: M:java.io.File#listFiles()
unsafe extern "C" fn release_files(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<Vec<Arc<FilePath>>>()));
}
// API: M:java.io.File#listFiles()
unsafe extern "C" fn file_at(data: *const c_void, index: usize) -> FileReference {
    let file = (&*data.cast::<Vec<Arc<FilePath>>>())[index].clone();
    FileReference { data: Arc::into_raw(file).cast(), retain, release, operations: &OPERATIONS }
}
// API: M:java.io.File#listFiles()
unsafe extern "C" fn list_files(data: *const c_void) -> FilesResult {
    let mut files = FilesReference { data: std::ptr::null_mut(), release: release_files,
        file: file_at, count: 0 };
    // The original private File(child,parent) construction pass completes in FilePath::list_files
    // before any resident child reference is exposed or inspected by the consuming SDK.
    let error = match (*data.cast::<FilePath>()).list_files() {
        Ok(Some(values)) => {
            let mut references = Vec::new();
            match references.try_reserve_exact(values.len()) {
                Ok(()) => {
                    for value in values { references.push(Arc::new(value)); }
                    files.count = references.len();
                    files.data = Box::into_raw(Box::new(references)).cast();
                    success()
                },
                Err(_) => Failure::out_of_memory().into_owned_reference(),
            }
        },
        Ok(None) => success(),
        Err(QueryError::Allocation(_)) => Failure::out_of_memory().into_owned_reference(),
        Err(error) => failed(error.into()),
    };
    FilesResult { files, error }
}
static OPERATIONS: FileOperations = FileOperations { path, name, exists, can_read, length,
    usable_space, total_space, mkdir, create_new_file, delete, rename, canonical, mkdirs,
    list, absolute, parent, is_file, is_directory, last_modified, list_files };

/// Original File(String), retaining its original path/error owner.
/// # Safety
/// Non-null path spans are readable for length. Null is the legal API null input and throws.
// API: C:java.io.File#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_file_sdk_new(path: *const u16, length: usize) -> FileResult {
    let units = if path.is_null() { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(path, length)) };
    projected(FilePath::new(units).map_err(OperationError::from))
}
/// Original File(File,String), including its legal null-parent behavior.
/// # Safety
/// Parent is null or a live producer FileReference. Non-null child spans are readable.
// API: C:java.io.File#<init>(java.io.File,String)
#[no_mangle]
pub unsafe extern "C" fn native_file_sdk_new_child(parent: *const FileReference,
    child: *const u16, length: usize) -> FileResult {
    let child = if child.is_null() { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(child, length)) };
    let result = if parent.is_null() || (*parent).data.is_null() { FilePath::new(child) }
        else { (*(*parent).data.cast::<FilePath>()).child(child) };
    projected(result.map_err(OperationError::from))
}
