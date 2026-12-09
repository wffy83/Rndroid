// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUBinary's one process-wide data-file list. File and mapping operations remain with
//! their original owners; no C++ ICU default cache, class loader or copied package data.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{native_icu_binary_package_get, native_icu_binary_package_validate};
use native_android_data_files as paths;
use native_direct_buffer_abi as buffer;
use native_file_path_client::{FilePath, PathError, QueryError};
use native_icu_binary_abi::{Failure, FileDataView, MapFileResult, Result as PackageResult};
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, collections::TryReserveError, ffi::c_void, ptr};

enum DataFile {
    Single { item: Vec<u16>, path: FilePath },
    Package(*const c_void),
}
// Published package views have immutable position/order. All list mutation and temporary
// references are protected by FILES; reads return separate views of the original MemoryRef.
unsafe impl Send for DataFile {}
struct Registry { files: Vec<DataFile>, loading: bool, loaded: bool }
static FILES: ReentrantMutex<RefCell<Registry>> = ReentrantMutex::new(RefCell::new(
    Registry { files: Vec::new(), loading: false, loaded: false }));

enum Error {
    Allocation(TryReserveError),
    Environment(paths::Error),
    Path(PathError),
    Query(QueryError),
    Map(MapFileResult),
    Package(PackageResult),
    MissingResource(Vec<u16>),
}
struct Outcome {
    names: Vec<Vec<u16>>,
    buffer: *const c_void,
    error: Option<Error>,
    // An unpublished/rejected mapping and failed initialization's partial list. Their final
    // releases can fail at Cleaner, so never hide them in Drop or discard a fatal outcome.
    extra: *const c_void,
    rollback: Vec<DataFile>,
}
impl Outcome {
    fn empty() -> Self {
        Self { names: Vec::new(), buffer: ptr::null(), error: None, extra: ptr::null(), rollback: Vec::new() }
    }
}
/// # Safety
/// result is exclusively owned and its ordinary exception was caught by the original
/// enclosing caller. No borrowed error metadata may be used after a true return.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_file_data_discard_caught_error(result: *mut c_void) -> bool {
    let out = &mut *result.cast::<Outcome>();
    if matches!(&out.error, Some(Error::Map(MapFileResult::Cleaner { .. })))
        || matches!(&out.error, Some(Error::Package(value)) if value.code == 3) { return false; }
    // Each original ABI has its own Failure type; invoke its own destructor
    // without converting payload layouts between buffer and stream owners.
    macro_rules! discard { ($failure:expr) => {{
        let failure = $failure;
        if !failure.payload.is_null() { failure.destroy.expect("original caught exception owner")(failure.payload); }
    }}; }
    match out.error.take() {
        Some(Error::Map(value)) => match value {
            MapFileResult::Open(open) => {
                if !open.io_error.is_null() { native_io_utils_abi::native_io_utils_release(open.io_error); }
            }
            MapFileResult::ChannelAllocation { stream, .. } => {
                // Original getChannel is outside the inner finally. Releasing the
                // abandoned FIS invokes its own finalization, not a foreign close.
                native_file_input_stream_abi::native_file_input_stream_release(stream);
            }
            MapFileResult::Channel { failure, .. } => discard!(failure),
            MapFileResult::Output(value) => match value {
                native_system_output_abi::CallResult::Print(value) => {
                    discard!(value.primary.output.failure); discard!(value.suppressed.output.failure);
                }
                native_system_output_abi::CallResult::Format(f) => discard!(f),
                _ => (),
            },
            MapFileResult::Mapped(_) | MapFileResult::Cleaner { .. } => unreachable!("not a caught map exception"),
        },
        Some(Error::Package(value)) => discard!(value.failure),
        // QueryError drops its original FileSystem/policy result; all other errors
        // carry only value metadata. Remaining rollback buffers stay in out.
        _ => (),
    }
    true
}
fn append(out: &mut Vec<u16>, value: &[u16]) -> Result<(), Error> {
    out.try_reserve(value.len()).map_err(Error::Allocation)?;
    out.extend_from_slice(value);
    Ok(())
}
fn add_folder(registry: &RefCell<Registry>, folder: FilePath, item: &mut Vec<u16>,
    outcome: &mut Outcome) -> Result<(), Error> {
    // Materialize every File child before inspecting the first one, preserving File.listFiles.
    let children = match folder.list_files().map_err(Error::Query)? {
        Some(files) if !files.is_empty() => files,
        _ => return Ok(()),
    };
    if !item.is_empty() { append(item, &[47])?; }
    let prefix = item.len();
    for path in children {
        if path.name().ends_with(&[46, 116, 120, 116]) { continue; } // .txt
        append(item, path.name())?;
        if path.is_directory().map_err(Error::Query)? {
            add_folder(registry, path, item, outcome)?;
        } else if path.name().ends_with(&[46, 100, 97, 116]) { // .dat
            let spelling = path.as_utf16();
            let mapped = unsafe { crate::file::native_icu_binary_map_file(spelling.as_ptr(), spelling.len()) };
            match mapped {
                MapFileResult::Mapped(bytes) if !bytes.is_null() => {
                    outcome.extra = bytes;
                    let result = unsafe { native_icu_binary_package_validate(bytes) };
                    if result.code != 0 { return Err(Error::Package(result)); }
                    if result.valid {
                        let mut state = registry.borrow_mut();
                        state.files.try_reserve(1).map_err(Error::Allocation)?;
                        state.files.push(DataFile::Package(bytes));
                        outcome.extra = ptr::null();
                    } else {
                        outcome.extra = ptr::null();
                        let failure = unsafe { buffer::native_direct_buffer_release(bytes) };
                        if !failure.payload.is_null() {
                            return Err(Error::Package(PackageResult { buffer: ptr::null(), valid: false,
                                code: 3, buffer_error: 0, failure }));
                        }
                    }
                }
                MapFileResult::Mapped(_) => (), // mapFile already performed its IOException catch.
                failure => return Err(Error::Map(failure)),
            }
        } else {
            let mut name = Vec::new();
            append(&mut name, item)?;
            let mut state = registry.borrow_mut();
            state.files.try_reserve(1).map_err(Error::Allocation)?;
            state.files.push(DataFile::Single { item: name, path });
        }
        item.truncate(prefix);
    }
    Ok(())
}
fn load(registry: &RefCell<Registry>, outcome: &mut Outcome) -> Result<(), Error> {
    let path = paths::generate_icu_data_path().map_err(Error::Environment)?;
    for part in path.split(|&unit| unit == 58) {
        // Java String.trim removes <= U+0020, not Rust's Unicode whitespace set.
        let start = part.iter().position(|&unit| unit > 32).unwrap_or(part.len());
        let end = part.iter().rposition(|&unit| unit > 32).map_or(start, |index| index + 1);
        let mut part = &part[start..end];
        if part.last() == Some(&47) { part = &part[..part.len() - 1]; }
        if part.is_empty() { continue; }
        let folder = FilePath::new(Some(part)).map_err(Error::Path)?;
        add_folder(registry, folder, &mut Vec::new(), outcome)?;
    }
    Ok(())
}
fn initialize(registry: &RefCell<Registry>, outcome: &mut Outcome) -> bool {
    let initialize = { let state = registry.borrow(); !state.loaded && !state.loading };
    if initialize {
        registry.borrow_mut().loading = true;
        let result = load(registry, outcome);
        let mut state = registry.borrow_mut();
        state.loading = false;
        match result {
            Ok(()) => state.loaded = true,
            Err(error) => {
                outcome.error = Some(error);
                outcome.rollback = std::mem::take(&mut state.files);
                return false;
            }
        }
    }
    true
}
unsafe fn get(key: &[u16]) -> Outcome {
    let registry = FILES.lock();
    let mut outcome = Outcome::empty();
    if !initialize(&registry, &mut outcome) { return outcome; }
    // The original initialization serializes loading, not subsequent single-file I/O.
    // A reentrant call releases only its own recursive lock level here.
    drop(registry);
    // A same-thread policy callback during initialization sees the already-published prefix,
    // just as the original list. Never hold a RefCell borrow across filesystem/policy calls.
    let mut index = 0;
    loop {
        let entry = {
            let registry = FILES.lock();
            let state = registry.borrow();
            match state.files.get(index) {
                None => break,
                Some(DataFile::Single { item, path }) if item == key => Some(Ok(path.clone())),
                Some(DataFile::Single { .. }) => None,
                Some(DataFile::Package(bytes)) => Some(Err(*bytes)),
            }
        };
        index += 1;
        match entry {
            Some(Ok(path)) => {
                let spelling = path.as_utf16();
                match crate::file::native_icu_binary_map_file(spelling.as_ptr(), spelling.len()) {
                    MapFileResult::Mapped(bytes) => outcome.buffer = bytes,
                    failure => { outcome.error = Some(Error::Map(failure)); break; }
                }
            }
            Some(Err(bytes)) => {
                let result = native_icu_binary_package_get(bytes, key.as_ptr(), key.len());
                if result.code != 0 { outcome.error = Some(Error::Package(result)); break; }
                outcome.buffer = result.buffer;
            }
            None => (),
        }
        if !outcome.buffer.is_null() { break; }
    }
    outcome
}
/// # Safety
/// Inputs are non-null borrowed UTF-16. The result uses the existing explicit
/// FileData cleanup protocol, including initialization rollback and fatal failures.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_base_names(folder: *const u16, folder_length: usize,
    suffix: *const u16, suffix_length: usize) -> *mut c_void {
    let folder = std::slice::from_raw_parts(folder, folder_length);
    let suffix = std::slice::from_raw_parts(suffix, suffix_length);
    let mut out = Outcome::empty();
    let registry = FILES.lock();
    if initialize(&registry, &mut out) {
        drop(registry);
        let mut index = 0;
        loop {
            let entry = {
                let registry = FILES.lock();
                let entry = match registry.borrow().files.get(index) {
                    None => break,
                    Some(DataFile::Single { item, .. }) => Ok(item.clone()),
                    Some(DataFile::Package(bytes)) => Err(*bytes),
                };
                entry
            };
            index += 1;
            match entry {
                Ok(item) => {
                    // SingleDataFile has this original slash check even for folder="".
                    if item.len() > folder.len() + suffix.len() && item.starts_with(folder)
                        && item.ends_with(suffix) && item[folder.len()] == 47
                        && !item[folder.len() + 1..].contains(&47) {
                        out.names.push(item[folder.len() + 1..item.len() - suffix.len()].to_vec());
                    }
                }
                Err(bytes) => {
                    let input = native_icu_binary_format::mapped::MappedBytes::borrow(bytes);
                    let state = input.state();
                    let package = native_icu_binary_format::Package::from_validated(&input,
                        state.position as usize, state.big_endian, super::PACKAGE_NAME.len());
                    if let Err(error) = package.base_names(folder, suffix, |name| out.names.push(name.to_vec())) {
                        out.error = Some(Error::Package(super::error(error))); break;
                    }
                }
            }
        }
    }
    Box::into_raw(Box::new(out)).cast()
}
/// # Safety
/// Result remains owned while the synchronous consumer receives each borrowed name.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_base_names_each(result: *const c_void,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) {
    for name in &(*result.cast::<Outcome>()).names { receive(context, name.as_ptr(), name.len()); }
}
/// # Safety
/// key is a borrowed non-null UTF-16 span. Returned result must be consumed through this ABI.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_get_data_from_file(key: *const u16, length: usize) -> *mut c_void {
    Box::into_raw(Box::new(get(std::slice::from_raw_parts(key, length)))).cast()
}
/// # Safety
/// key is a readable non-null UTF-16 span. Non-null resource_name follows the same contract.
/// Result owns its references; the direct buffer borrows ICUData's linked module storage.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_get_data(key: *const u16, length: usize,
    resource_name: *const u16, resource_length: usize, required: bool) -> *mut c_void {
    let key = std::slice::from_raw_parts(key, length);
    let mut result = get(key);
    if result.error.is_none() && result.buffer.is_null() {
        let mut name = Vec::new();
        let constructed = if resource_name.is_null() {
            // Original ICU_BASE_NAME, from ICUData.ICU_DATA_PATH and VersionInfo's data path.
            let base: Vec<u16> = "android/icu/impl/data/icudt72b/".to_utf16_vec();
            append(&mut name, &base).and_then(|()| append(&mut name, key))
        } else {
            append(&mut name, std::slice::from_raw_parts(resource_name, resource_length))
        };
        match constructed {
            Err(error) => result.error = Some(error),
            Ok(()) => {
                let resource = native_icu_data_abi::native_icu_data_resource(name.as_ptr(), name.len(), required);
                if resource.code == 0 {
                    // The compiled module already owns read-only bytes. There is no JAR stream
                    // to allocate/read/close; each caller still gets independent buffer state.
                    result.buffer = buffer::native_direct_buffer_mapped(resource.data as i64,
                        resource.length as i32, ptr::null());
                } else if resource.code == 2 { result.error = Some(Error::MissingResource(name)); }
            }
        }
    }
    Box::into_raw(Box::new(result)).cast()
}
/// # Safety
/// result is live and view writable; all pointers in view borrow the result.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_file_data_view(result: *const c_void, view: *mut FileDataView) {
    let result = &*result.cast::<Outcome>();
    let mut value = FileDataView { code: 0, detail: 0, length: 0, buffer: result.buffer,
        query: ptr::null(), map: ptr::null(), package: ptr::null(), resource_name: ptr::null() };
    match &result.error {
        None => (),
        Some(Error::Allocation(_)) => value.code = 1,
        Some(Error::Environment(error)) => { value.code = 2; match error {
            paths::Error::Environment(error) => { value.detail = error.code; value.length = error.length; }
            paths::Error::StringLength(length) => { value.detail = 2; value.length = *length; }
            paths::Error::Allocation(_) => value.code = 1,
        } }
        Some(Error::Path(error)) => { value.code = 3; value.detail = match error {
            PathError::Null(error) => { value.query = error.as_reference(); 1 },
            PathError::Allocation(error) => { value.query = error.as_reference(); 2 },
            PathError::Initialization(error) => { value.query = error.as_reference(); error.status() },
        }; }
        Some(Error::Query(error)) => { value.code = 4; match error {
            QueryError::FileSystem(error) => { value.query = error.as_reference(); value.detail = error.status(); },
            QueryError::Allocation(error) => { value.query = error.as_reference(); value.detail = 1; },
        } }
        Some(Error::Map(error)) => { value.code = 5; value.map = error; }
        Some(Error::Package(error)) => { value.code = 6; value.package = error; }
        Some(Error::MissingResource(name)) => {
            value.code = 7; value.resource_name = name.as_ptr(); value.length = name.len();
        }
    }
    *view = value;
}
/// # Safety
/// result is exclusively borrowed; caller consumes the returned buffer reference.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_file_data_take_buffer(result: *mut c_void) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).buffer, ptr::null())
}
/// # Safety
/// result is exclusively borrowed and output writable. Caller owns the transferred map outcome.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_file_data_take_map(result: *mut c_void, output: *mut MapFileResult) -> bool {
    let result = &mut *result.cast::<Outcome>();
    if !matches!(result.error, Some(Error::Map(_))) { return false; }
    if let Some(Error::Map(error)) = result.error.take() { *output = error; }
    true
}
/// # Safety
/// result is exclusively borrowed and failure writable. Each returned failure transfers its
/// original Cleaner payload; the caller must route it before proceeding with more cleanup.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_file_data_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool {
    let result = &mut *result.cast::<Outcome>();
    let bytes = if !result.buffer.is_null() { std::mem::replace(&mut result.buffer, ptr::null()) }
    else if !result.extra.is_null() { std::mem::replace(&mut result.extra, ptr::null()) }
    else { loop { match result.rollback.pop() {
        Some(DataFile::Package(bytes)) => break bytes,
        Some(DataFile::Single { .. }) => (),
        None => return false,
    } } };
    *failure = buffer::native_direct_buffer_release(bytes);
    true
}
/// # Safety
/// result is exclusively owned; borrowed errors have been handled before final disposal.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_file_data_release(result: *mut c_void) -> bool {
    if !native_icu_binary_file_data_drained(result) { return false; }
    let mut value = Box::from_raw(result.cast::<Outcome>());
    if let Some(Error::Package(error)) = value.error.take() {
        if !error.failure.payload.is_null() { error.failure.destroy.expect("original error owner")(error.failure.payload); }
    }
    true
}
/// Preflights the existing release gate without consuming any owned state.
/// # Safety
/// result borrows a live FileData outcome without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_file_data_drained(result: *const c_void) -> bool {
    let value = &*result.cast::<Outcome>();
    value.buffer.is_null() && value.extra.is_null() && value.rollback.is_empty()
        && !matches!(value.error, Some(Error::Map(_)))
}
