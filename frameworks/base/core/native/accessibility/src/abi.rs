// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous constructor inputs only; no Context, queue or singleton is copied by this ABI.
use std::ffi::c_void;
use native_context_abi::StatusRef;
pub type IntegerResult = unsafe extern "C" fn(*mut c_void, i32, StatusRef);
pub type ResourceResult = unsafe extern "C" fn(*mut c_void, u32, bool, StatusRef);
pub type InstanceResult = unsafe extern "C" fn(*mut c_void, *const c_void, StatusRef);
#[repr(C)]
#[derive(Clone)]
pub struct Listener {
    pub object: native_application_abi::SharedReference,
    pub identity_hash: i32,
    // PC's original listener ignores the Manager argument. Only this required consumer form
    // is exposed; the return transfers a shared Runtime failure, never an owner Rust error ABI.
    pub invoke: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}
/// Original AccessibilityStateChangeListener API virtual, retaining its same object.
#[repr(C)]
#[derive(Clone)]
pub struct StateListener {
    /// The same listener object; its fields do not root the whole Application.
    pub object: native_application_abi::SharedReference,
    /// Stable original class identity hash used by this Manager's listener map.
    pub identity_hash: i32,
    /// Nullable return transfers one shared Runtime failure; enabled is the posted original value.
    pub invoke: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
}
#[repr(C)]
pub struct Context {
    pub data: *const c_void,
    pub permission: unsafe extern "C" fn(*const c_void, bool, IntegerResult, *mut c_void),
    pub user: unsafe extern "C" fn(*const c_void) -> i32,
    // Transfers one newly constructed synchronous Handler on the Context's actual main Looper.
    pub new_main_handler: unsafe extern "C" fn(*const c_void) -> *const c_void,
    pub dimension: unsafe extern "C" fn(*const c_void, u32, ResourceResult, *mut c_void),
    pub color: unsafe extern "C" fn(*const c_void, u32, ResourceResult, *mut c_void),
    // ResourceResult carries the original f32 bits for density, not integer rounding.
    pub density: unsafe extern "C" fn(*const c_void, ResourceResult, *mut c_void),
}
