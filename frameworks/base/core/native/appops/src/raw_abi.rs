// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsManager / original AppOps local Binder C boundary.
#![allow(missing_docs)]
pub use native_context_abi::StatusRef;
use std::ffi::c_void;
pub const PUBLIC_DESCRIPTOR: &str = "com.android.internal.app.IAppOpsService";
pub type ResultCallback = unsafe extern "C" fn(*mut c_void, i32, StatusRef, u8);
/// Nullable UTF-8 element, borrowed only for a synchronous call.
#[repr(C)]
pub struct NullablePackage {
    pub bytes: *const u8,
    pub length: usize,
    pub present: bool,
}
impl NullablePackage {
    pub fn borrow(value: &Option<String>) -> Self {
        let bytes = value.as_deref().unwrap_or("").as_bytes();
        Self { bytes: bytes.as_ptr(), length: bytes.len(), present: value.is_some() }
    }
}
/// # Safety
/// Present arrays/elements remain valid for the call; absent values are not dereferenced.
pub unsafe fn copy_packages(values: *const NullablePackage, length: usize, present: bool)
    -> Option<Vec<Option<String>>> {
    if !present { return None; }
    let values = if length == 0 { &[] } else { std::slice::from_raw_parts(values, length) };
    Some(values.iter().map(|value| if value.present {
        let bytes = if value.length == 0 { &[] } else {
            std::slice::from_raw_parts(value.bytes, value.length)
        };
        Some(std::str::from_utf8(bytes).expect("AppOps package UTF-8").to_owned())
    } else { None }).collect())
}
/// Borrowed request Parcel and listener; only an explicitly cloned listener may outlive query.
pub type HistoricalQuery = unsafe extern "C" fn(*const c_void, *mut c_void,
    *const HistoricalListener, ResultCallback, *mut c_void);
/// Original listener/executor capture. Result Parcel is borrowed for delivery only; its
/// allocating image retains/releases all captured objects. Null history is encoded in Parcel.
#[repr(C)]
#[derive(Clone)]
pub struct HistoricalListener {
    pub reference: native_application_abi::SharedReference,
    pub deliver: unsafe extern "C" fn(*const c_void, *mut c_void, ResultCallback, *mut c_void),
}
#[repr(C)]
pub struct RawAppOpsTable {
    pub check_package:
        unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, ResultCallback, *mut c_void),
    pub check:
        unsafe extern "C" fn(*mut c_void, i32, i32, *const u8, usize, ResultCallback, *mut c_void),
    // 0/1 start/stop started; 2/3 start/stop noted. callback is a borrowed AIBinder.
    pub watch: unsafe extern "C" fn(*mut c_void, u8, *const i32, usize,
        *mut c_void, ResultCallback, *mut c_void),
    // 0/1 start/stop mode. The callback is the same borrowed Binder on both calls;
    // nullable package is distinct from a present empty string.
    pub mode_watch: unsafe extern "C" fn(*mut c_void, u8, i32, *const u8, usize, bool,
        i32, *mut c_void, ResultCallback, *mut c_void),
    // Borrowed token, nullable package/tag distinguished from present empty strings.
    pub finish: unsafe extern "C" fn(*mut c_void, *mut c_void, i32, i32,
        *const u8, usize, bool, *const u8, usize, bool, ResultCallback, *mut c_void),
    pub historical: HistoricalQuery,
    pub should_collect_notes: unsafe extern "C" fn(*mut c_void, i32, ResultCallback, *mut c_void),
    // Original three-argument startOpNoThrow consumer: same token, null attribution/message,
    // startIfModeDefault=false; collection policy is selected by the shared Manager first.
    pub start: unsafe extern "C" fn(*mut c_void, *mut c_void, i32, i32,
        *const u8, usize, bool, ResultCallback, *mut c_void),
    // AppOpsManager.checkOp calls ordinary checkOperation, not checkOperationRaw.
    pub check_ordinary:
        unsafe extern "C" fn(*mut c_void, i32, i32, *const u8, usize, ResultCallback, *mut c_void),
    pub set_audio_restriction: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32,
        *const NullablePackage, usize, bool, ResultCallback, *mut c_void),
}

/// Borrowed callback arguments; op_name is present only for noted callbacks, nullable
/// attribution is distinguished from a present empty string. No pointer escapes the call.
#[repr(C)]
pub struct WatchEvent {
    pub code: i32, pub uid: i32,
    pub package: *const u8, pub package_len: usize,
    pub attribution: *const u8, pub attribution_len: usize, pub has_attribution: bool,
    pub flags: i32, pub mode: i32,
    pub started_type: i32, pub attribution_flags: i32, pub attribution_chain_id: i32,
    pub op_name: *const u8, pub op_name_len: usize,
}
pub type WatchCallback = unsafe extern "C" fn(*const c_void, *const WatchEvent,
    ResultCallback, *mut c_void);
pub const STARTED_DESCRIPTOR: &str = "com.android.server.appop.nativeappops.INativeAppOpsStartedCallback";
pub const NOTED_DESCRIPTOR: &str = "com.android.server.appop.nativeappops.INativeAppOpsNotedCallback";
#[repr(C)]
pub struct WatchCallbackTable { pub deliver: WatchCallback }

/// Nullable package and name stay borrowed for one synchronous mode notification.
#[repr(C)]
pub struct ModeWatchEvent {
    pub code: i32,
    pub uid: i32,
    pub user_id: i32,
    pub package: *const u8,
    pub package_len: usize,
    pub has_package: bool,
    pub op_name: *const u8,
    pub op_name_len: usize,
}
pub type ModeWatchCallback = unsafe extern "C" fn(*const c_void, *const ModeWatchEvent,
    ResultCallback, *mut c_void);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModeWatchCallbacks {
    pub internal: ModeWatchCallback,
    pub public: ModeWatchCallback,
}
pub const MODE_DESCRIPTOR: &str = "com.android.server.appop.nativeappops.INativeAppOpsModeCallback";
/// Original Java `IAppOpsCallback` descriptor, distinct from the typed Native callback.
pub const LEGACY_MODE_DESCRIPTOR: &str = "com.android.internal.app.IAppOpsCallback";
#[repr(C)]
pub struct ModeCallbackTable { pub deliver: ModeWatchCallback }
