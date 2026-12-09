// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure public Property SDK reference. Values and identity remain in Framework's immutable owner.
use native_application_abi::Reference;
use std::ffi::c_void;

/// Original Property object with its own lifetime and selected public operations.
#[repr(C)]
#[derive(Clone)]
pub struct PropertyReference {
    /// One retained reference issued by the original Framework Property allocator.
    pub object: Reference,
    /// Original Property.isBoolean, not a caller-side projected false/absent state.
    pub is_boolean: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original getBoolean: false for a present non-Boolean property.
    pub get_boolean: unsafe extern "C" fn(*const c_void) -> bool,
}

/// Opaque actual Property object; this client has no manifest or PackageManager state.
#[derive(Clone)]
pub struct Property(PropertyReference);
impl Property {
    /// Adopts the getter's one original reference; no additional retain is performed.
    pub fn from_reference(reference: PropertyReference) -> Self { Self(reference) }
    /// Original Property.isBoolean on the same returned immutable object.
    pub fn is_boolean(&self) -> bool { unsafe { (self.0.is_boolean)(self.0.object.as_ptr()) } }
    /// Original Property.getBoolean on the same object, distinct from its type test.
    pub fn get_boolean(&self) -> bool { unsafe { (self.0.get_boolean)(self.0.object.as_ptr()) } }
}
