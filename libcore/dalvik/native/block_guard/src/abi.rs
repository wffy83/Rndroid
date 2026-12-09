// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow BlockGuard callback/ownership ABI. No Java policy or exception hierarchy.
#![allow(missing_docs)]
use std::ffi::c_void;

pub type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);

/// A callback failure retains its original owner's payload, destructor and diagnostic access.
/// A null payload denotes success. On failure, ownership passes to the caller, which must call
/// destroy exactly once. It is not an errno and must not be caught as an I/O failure.
/// Like the original throwable reference, a retained failure may be shared across threads.
/// Its payload must support concurrent diagnostic access and destruction on the final holder's
/// thread; callbacks must not unwind. The creating owner is responsible for this contract.
#[repr(C)]
pub struct Failure {
    pub payload: *mut c_void,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    pub describe: Option<unsafe extern "C" fn(*const c_void, *mut c_void, Text)>,
    /// Original producer's catch membership: 0 not yet classified, 1 RuntimeException,
    /// 2 known non-RuntimeException. Unknown must propagate, not be guessed from text.
    pub runtime_exception: u8,
    /// Opaque borrowed pointer to the producer's existing BorrowedException metadata. Null
    /// means unavailable. The payload protects both this metadata and its original Throwable
    /// context until destroy; neither may be released separately or recaptured at a consumer.
    /// Only consumers of the shared Throwable print ABI interpret the pointed-to layout.
    pub readout: *const c_void,
}
impl Failure {
    pub const fn success() -> Self {
        Self { payload: std::ptr::null_mut(), destroy: None, describe: None, runtime_exception: 2,
            readout: std::ptr::null() }
    }
}

#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Operation { Write = 0, Read = 1, Network = 2, UnbufferedIo = 3, ExplicitGc = 4 }

/// Context ownership transfers to create_thread_policy; it is released in its allocator owner.
/// Context must permit policy references to be shared across threads, like the original Policy
/// reference; callbacks run on the invoking thread and must not unwind through C.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ThreadCallbacks {
    pub context: *mut c_void,
    /// Identity of the declaring context type, or null for opaque policies.
    pub class: *const c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, Operation) -> Failure,
    pub release: unsafe extern "C" fn(*mut c_void),
}

/// VM context and callbacks must support concurrent use. Path is borrowed UTF-16; null is
/// preserved for the policy to handle. No BlockGuard lock remains held across the callback.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VmCallbacks {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> Failure,
    pub release: unsafe extern "C" fn(*mut c_void),
}

extern "C" {
    pub fn native_block_guard_create_thread_policy(callbacks: ThreadCallbacks) -> *const c_void;
    pub fn native_block_guard_release_thread_policy(policy: *const c_void);
    pub fn native_block_guard_get_thread_policy() -> *const c_void;
    // Borrow the implementation context only for its declaring type. The acquired
    // policy reference must remain live through every use of the returned pointer.
    pub fn native_block_guard_thread_policy_context(policy: *const c_void,
        class: *const c_void) -> *mut c_void;
    // Null rejects without modifying state; LAX has a separate explicit setter.
    pub fn native_block_guard_set_thread_policy(policy: *const c_void) -> bool;
    pub fn native_block_guard_set_thread_lax();
    fn native_block_guard_on_thread_operation(operation: Operation) -> Failure;
    pub fn native_block_guard_create_vm_policy(callbacks: VmCallbacks) -> *const c_void;
    pub fn native_block_guard_set_vm_policy(policy: *const c_void) -> bool;
    pub fn native_block_guard_set_vm_lax();
    pub fn native_block_guard_on_path_access(path: *const u16, length: usize) -> Failure;
}

/// Dispatch through the legacy policy provider outside the merged device Framework.
#[inline]
pub fn thread_operation(operation: Operation) -> Failure {
    unsafe { native_block_guard_on_thread_operation(operation) }
}

/// Borrow the original nullable UTF-16 path for the synchronous legacy policy callback.
#[inline]
pub fn path_operation(path: Option<&[u16]>) -> Failure {
    let (units, length) = path.map_or((std::ptr::null(), 0), |path| (path.as_ptr(), path.len()));
    unsafe { native_block_guard_on_path_access(units, length) }
}
