// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Borrowed original ViewTreeObserver listener arguments; no APP Rust layout crosses.
use native_application_abi::Reference;
use std::ffi::c_void;
#[path="observer_window_listener_abi.rs"]
pub mod window_events;
pub use window_events::WindowListener;

/// One actual original OnDrawListener/OnPreDrawListener receiver.
#[repr(C)]
pub struct Listener {
    /// Same APP allocation, retained only on its original main owner.
    pub instance: Reference,
    /// Proven actual enclosing View field, not an arbitrary opaque closure scan.
    pub enclosing: *const super::object_abi::Weak,
    /// Original listener's finite declaring-name metadata, borrowed for this call.
    pub class_name: *const u16,
    /// Original UTF-16 length; copied before add returns.
    pub class_name_length: usize,
    /// Original callback. Draw ignores the boolean; pre-draw uses the actual result.
    pub invoke: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
}
