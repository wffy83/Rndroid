// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Internal ColorStateList construction/query records, borrowed only for synchronous C calls.
pub use native_framework_resources::typed_array::AttributeValue as NativeColorAttribute;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(not(native_framework_libcore))]
use std::ffi::{c_char, c_void};

#[repr(C)]
/// One constructor state/color pair, with a synchronously borrowed state specification.
pub struct NativeColorEntry {
    /// Signed required and prohibited states in original order.
    pub states: *const i32,
    /// Number of readable elements, including any zero terminators.
    pub state_count: usize,
    /// Packed ARGB color.
    pub color: u32,
}

#[repr(C)]
/// Derived properties computed by the ColorStateList owner.
pub struct NativeColorFacts {
    /// Default color according to onColorsChanged.
    pub default_color: u32,
    /// Whether all colors are opaque, including the vacuous empty-list case.
    pub is_opaque: bool,
    /// Whether unresolved theme attributes were retained by inflation.
    pub can_apply_theme: bool,
    /// ComplexColor base mask OR ColorStateList's own Android configuration mask.
    pub changing_configurations: u32,
    /// Original factory configuration mask, excluding ComplexColor's base mask.
    pub factory_changing_configurations: u32,
}

/// Synchronous resource operations needed by ColorStateList inflation. No callback is retained.
#[cfg(not(native_framework_libcore))]
#[repr(C)]
pub struct NativeColorInflationSource {
    /// Caller-owned Resources/TypedArray scope, borrowed during inflation only.
    pub context: *mut c_void,
    /// Reads the supplied styleable attributes at the current XML item into caller output.
    pub read_attributes: unsafe extern "C" fn(
        *mut c_void,
        *const u32,
        usize,
        *mut NativeColorAttribute,
        *mut c_char,
        usize,
    ) -> bool,
    /// Loads a string-typed attribute through its original ResourcesImpl complex-color cache.
    /// Returns an owned ColorStateList retention handle, never a caller-local replacement.
    pub load_color: unsafe extern "C" fn(*mut c_void, usize, *mut c_char, usize) -> *mut c_void,
}
