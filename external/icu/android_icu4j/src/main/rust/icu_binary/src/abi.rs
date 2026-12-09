// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ICUBinary package operations on real shared ByteBuffer references.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_direct_buffer_abi::Failure;
/// mapFile's selected file path. Errors retain their original owner payloads; no Java class
/// layout crosses this boundary. Consumers must dispose all transferred references.
#[repr(C)]
pub enum MapFileResult {
    Mapped(*const c_void), // null is the original caught-IOException/absent result
    Open(native_file_input_stream_abi::OpenResult),
    ChannelAllocation { stream: *const c_void, code: i32 },
    Channel { code: i32, failure: Failure },
    Output(native_system_output_abi::CallResult),
    /// Suspended at the existing Cleaner's abnormal boundary, NOT an IOException catch.
    /// Stream/channel and prior error stay retained until the original fatal protocol runs.
    /// Real Cleaner/Runtime/LogManager integration must resolve this before path completion.
    Cleaner { failure: Failure, stream: *const c_void, channel: *const c_void, prior: Failure },
}
#[repr(C)]
pub struct Result {
    /// Owned item view for get; null means absent. validate has no view result.
    pub buffer: *const c_void,
    pub valid: bool,
    /// 0 normal; 1 index/position/limit failure; 2 original buffer failure;
    /// 3 abnormal Cleaner termination (must reach Runtime.exit, never catch as I/O).
    pub code: i32,
    pub buffer_error: i32,
    pub failure: Failure,
}
extern "C" {
    /// Same owned FileData result/cleanup as getData; no single resource is mapped.
    pub fn native_icu_binary_base_names(folder: *const u16, folder_length: usize,
        suffix: *const u16, suffix_length: usize) -> *mut c_void;
    pub fn native_icu_binary_base_names_each(result: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize));
    pub fn native_icu_binary_map_file(path: *const u16, length: usize) -> MapFileResult;
    pub fn native_icu_binary_package_validate(buffer: *const c_void) -> Result;
    pub fn native_icu_binary_package_get(buffer: *const c_void, key: *const u16, length: usize) -> Result;
}

/// Borrowed outcome of the file-data search or complete ICUBinary data lookup.
#[repr(C)]
pub struct FileDataView {
    /// 0 normal (null buffer means not found); 1 allocation; 2 environment/string length;
    /// 3 File path; 4 File query; 5 mapFile; 6 package/buffer failure; 7 required resource absent.
    pub code: i32,
    pub detail: i32,
    pub length: usize,
    pub buffer: *const c_void,
    /// Borrowed original File failure for code 3/4, protected by the same owned Outcome.
    /// This is not a UnixFileSystem View. Never release its payload or readout independently.
    pub query: *const native_file_path_client::FailureReference,
    pub map: *const MapFileResult,
    pub package: *const Result,
    /// Required missing resource name, borrowed for length UTF-16 units when code=7.
    pub resource_name: *const u16,
}
extern "C" {
    /// key is a readable non-null UTF-16 item name. Returns an owned result, never fake absence
    /// on policy/initialization failure. The shared registry retains successful package mappings.
    pub fn native_icu_binary_get_data_from_file(key: *const u16, length: usize) -> *mut c_void;
    /// Original file-first getData. Null resource_name selects ICU_BASE_NAME + '/' + key.
    /// Non-null resource_name is exact module-relative UTF-16. Error/file references use
    /// the same view/take/cleanup/release protocol below; no failure-to-null substitution.
    pub fn native_icu_binary_get_data(key: *const u16, length: usize,
        resource_name: *const u16, resource_length: usize, required: bool) -> *mut c_void;
    pub fn native_icu_binary_file_data_view(result: *const c_void, view: *mut FileDataView);
    /// Disposes an ordinary exception at an actual enclosing catch(Throwable).
    /// False leaves a suspended Cleaner/Runtime outcome entirely untouched; it is
    /// not a thrown exception and must still reach its original fatal consumer.
    /// Does not release the result or its remaining buffers: drain cleanup then release.
    pub fn native_icu_binary_file_data_discard_caught_error(result: *mut c_void) -> bool;
    /// Transfers a successful item view. It shares the original mapped MemoryRef.
    pub fn native_icu_binary_file_data_take_buffer(result: *mut c_void) -> *const c_void;
    /// Transfers mapFile's original error/references to its existing catch/fatal consumer.
    /// Returns false if no such outcome exists; output is untouched in that case.
    pub fn native_icu_binary_file_data_take_map(result: *mut c_void, output: *mut MapFileResult) -> bool;
    /// Releases the result's remaining mappings one at a time. Each non-null failure MUST be
    /// handled at the original Cleaner/Runtime boundary before continuing. False means drained.
    pub fn native_icu_binary_file_data_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    /// After inspection/handling, map outcome transfer and cleanup draining. Returns false and
    /// leaves the result intact if owned file/mapping references still require those steps.
    pub fn native_icu_binary_file_data_release(result: *mut c_void) -> bool;
    /// Same release gate, without consuming the outcome.
    pub fn native_icu_binary_file_data_drained(result: *const c_void) -> bool;
}
