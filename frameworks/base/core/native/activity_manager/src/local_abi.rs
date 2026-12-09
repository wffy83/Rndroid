// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IActivityManager's original local-interface operations, not another AMS authority.
use native_context_abi::StatusRef;
use std::ffi::c_void;

/// Shared descriptor of the one original public activity service.
pub const DESCRIPTOR: &str = "android.app.IActivityManager";
/// API-34 generated Stub transaction, verified against this tree's built AOSP Stub.
pub const NOTIFY_CLEARTEXT_NETWORK: u32 = 179;
/// API-34 generated Stub transaction, verified against the built AOSP Stub.
pub const GET_MEMORY_TRIM_LEVEL: u32 = 197;
/// API-34 generated IActivityManager.Stub FIRST_CALL_TRANSACTION + 94.
pub const HANDLE_INCOMING_USER: u32 = 95;
/// Original API-34 generated Stub, framework-minus-apex aidl0.srcjar FIRST+203.
pub const SET_RENDER_THREAD: u32 = 204;
/// Original API-34 IActivityManager.Stub FIRST_CALL_TRANSACTION + 204.
pub const SET_HAS_TOP_UI: u32 = 205;

/// Borrowed nullable text used only during the original incoming-user query.
#[repr(C)]
pub struct IncomingUserText {
    /// Null denotes Java null; an empty non-null string retains its non-null pointer.
    pub data: *const u8,
    /// UTF-8 byte count of the live input.
    pub length: usize,
}
impl IncomingUserText {
    /// The caller keeps `value` alive until the synchronous query returns.
    pub fn borrowed(value: Option<&str>) -> Self {
        Self { data: value.map_or(std::ptr::null(), str::as_ptr),
            length: value.map_or(0, str::len) }
    }
}

/// Exact IActivityManager.handleIncomingUser arguments, without changing Binder identity.
#[repr(C)]
pub struct IncomingUserArguments {
    /// Original caller-supplied PID, not a recapture inside AMS.
    pub calling_pid: i32,
    /// Original caller-supplied UID.
    pub calling_uid: i32,
    /// Requested concrete or special user ID.
    pub user_id: i32,
    /// Whether original USER_ALL is permitted.
    pub allow_all: bool,
    /// Selects ALLOW_FULL_ONLY rather than ALLOW_NON_FULL.
    pub require_full: bool,
    /// Nullable operation label used by the original denial message.
    pub name: IncomingUserText,
    /// Nullable caller package, including null versus empty attribution.
    pub caller_package: IncomingUserText,
}

/// Owner-specific narrow ABI. Inputs and StatusRef are borrowed for the synchronous call.
#[repr(C)]
pub struct ActivityManagerLocal {
    /// Same-process notifyCleartextNetwork; the AMS owner queues its original message.
    pub notify_cleartext_network: unsafe extern "C" fn(
        context: *mut c_void, uid: i32, packet: *const u8, length: usize,
        complete: unsafe extern "C" fn(*mut c_void, StatusRef), output: *mut c_void),
    /// Same-process memory query; permission/identity and AMS locking stay with the service.
    pub get_memory_trim_level: unsafe extern "C" fn(
        context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, StatusRef, i32), output: *mut c_void),
    /// Same original AMS/UserController query as the public Binder transaction.
    pub handle_incoming_user: unsafe extern "C" fn(
        context: *mut c_void, arguments: *const IncomingUserArguments,
        complete: unsafe extern "C" fn(*mut c_void, StatusRef, i32), output: *mut c_void),
    /// Original hidden platform method. Same-cohort Rust local call, not a C ABI.
    pub set_render_thread: unsafe fn(context: *mut c_void, tid: i32)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Same-cohort access to the AMS hasTopUi authority and permission gate.
    pub set_has_top_ui: unsafe fn(context: *mut c_void, enabled: bool)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// The system_server caller of IActivityManager.unlockUser2 uses the original local listener.
    pub unlock_user: unsafe fn(context: *mut c_void, user: i32,
        listener: &crate::native_progress_reporter::ProgressListener) -> binder::Result<bool>,
}
