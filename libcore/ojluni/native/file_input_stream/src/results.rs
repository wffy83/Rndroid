// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FileInputStream constructor and seek results shared with its existing native interfaces.
#[cfg(native_framework_libcore)]
pub use crate::native_unix_file_system_abi::InitializationError;
#[cfg(not(native_framework_libcore))]
pub use native_unix_file_system_abi::InitializationError;
use std::ffi::c_void;
/// FileInputStream.skip/skip0 result. Only kind=3 owns a policy failure; the caller retains
/// the original exception rather than turning a StrictMode callback into an IOException.
#[repr(C)]
pub struct SkipResult {
    pub count: i64,
    /// 0 skipped; 1 first SEEK_CUR returned ESPIPE (InputStream.skip fallback);
    /// 2 Stream Closed; 3 original BlockGuard failure; 4 seek IOException(errno).
    pub kind: i32,
    pub errno: i32,
    pub policy: native_block_guard_abi::Failure,
}
impl SkipResult {
    pub fn plain(kind: i32, count: i64, errno: i32) -> Self {
        Self { count, kind, errno, policy: native_block_guard_abi::Failure::success() }
    }
}
#[repr(C)]
pub struct OpenResult {
    pub stream: *const c_void,
    /// 0 success; 1 null path; 2 invalid File pathname; 3 allocation; 4 original IoBridge error;
    /// 5 null FileDescriptor ("fdObj == null"); 6 directory resolution failure transport;
    /// 7 original failure of constructing a local constructor exception.
    /// Pathname construction no longer initializes properties and does not emit code 6.
    pub code: i32,
    /// Code 4 owns the original IoUtils result, with its existing view/release ABI.
    /// Codes 1/2/3/5/7 own a boxed native_thread_abi::UncaughtFailure captured at
    /// the FIS constructor throw; client::Error borrows its readout and releases
    /// that same original payload once. Success and code 6 keep this slot null.
    pub io_error: *mut c_void,
    /// Present only for code=6. Not FileNotFound/IOException; no separately owned payload.
    pub initialization: InitializationError,
}
