// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite declaration facts of the SAME actual Context object. No Android
//! class registry, reflection, lookup cache or Activity replacement lives here.
use native_application_abi::Reference;
use std::{ffi::c_void,sync::Arc};

/// Original inward component source, with the existing per-allocation field
/// ancestry. Keeping this metadata does not retain the outward Activity.
#[derive(Clone)]
pub struct Component {
    /// Same real component allocation, not Reference.data/lease identity.
    pub allocation_identity:usize,
    /// Resident weak metadata from that original Activity() allocation.
    pub object:Reference,
    /// Promote its already-paired complete component; no APP payload borrow.
    pub root:unsafe extern "C" fn(*const c_void,bool,*mut bool,*mut Reference)->*mut c_void,
    /// Same actual component field backedge, including pre-Root construction.
    pub field_source:Reference,
}
/// Actual immutable declaring facts; name is the factory's concrete class,
/// never the requested XML/manifest alias or an inferred current Activity.
pub struct ContextClass {
    /// Concrete declaration copied once at original component pairing.
    pub name:Arc<Vec<u16>>,
    /// Original ContextWrapper ancestry, not a test of an arbitrary pointer.
    pub is_wrapper:bool,
    /// Present only for this same original Activity declaration.
    pub component:Option<Component>,
}
