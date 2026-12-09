// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewGroup.OnHierarchyChangeListener and same actual captures.
use native_application_abi::Reference;
use std::ffi::c_void;
/// Same original hierarchy listener and the fields its callbacks actually capture.
#[repr(C)]
pub struct Listener{
    /// Original listener allocation issued by its constructor.
    pub instance:Reference,
    /// Original child-added callback, borrowing the actual parent and child.
    pub added:unsafe extern "C" fn(*const c_void,*const Reference,*const Reference)->*mut c_void,
    /// Original child-removed callback with those same API object arguments.
    pub removed:unsafe extern "C" fn(*const c_void,*const Reference,*const Reference)->*mut c_void,
}
