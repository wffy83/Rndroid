// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native metadata of the selected original View/Object identity key. This
//! carries the original Weak reference, not a second key table or a View root.
use native_application_abi::Reference;
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone)]
/// Same original weak-key allocation and its resident non-promoting liveness operation.
pub struct IdentityWeakKey{
    /// Actual original Weak reference, not an outward strong View root.
    pub weak:Reference,
    /// Original key allocation identity, not the Weak envelope's address.
    pub identity:usize,
    /// Resident original Weak.get-null test: no promotion, APP callback or drop.
    pub is_alive:unsafe extern "C" fn(*const c_void)->bool,
}
#[repr(C)]
/// Same original stored strong value and independent code returned by its owner.
pub struct Value{
    /// Original value reference, retired before its supplying code.
    pub object:Reference,
}
