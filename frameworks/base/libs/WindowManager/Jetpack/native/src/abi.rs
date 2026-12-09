// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow, explicitly authorized OEM Window Extensions surface. No Framework state is here.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;

/// EmbeddingRule's same original predicate object, retained by the OEM rule instance.
#[repr(C)]
#[derive(Clone)]
pub struct Rule {
    /// The SDK-created rule/predicate and its actual Application/image lease.
    pub object: SharedReference,
    /// Original ActivityRule=0 or SplitPlaceholderRule=1.
    pub kind: u32,
    /// Original nullable tag, borrowed through the synchronous callback.
    pub tag: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)),
    /// SDK ActivityFilter matching stays in the bundled AndroidX owner.
    pub matches_activity: unsafe extern "C" fn(*const c_void, *const ActivityView, *mut bool) -> *mut c_void,
    /// Original ActivityRule.alwaysExpand; other rules return false.
    pub always_expand: bool,
    /// SplitRule parent bounds and default attributes, not a width-based availability guess.
    pub min_width_dp: i32,
    /// Original SplitRule minHeightDp, zero in Settings' selected initialization.
    pub min_height_dp: i32,
    /// Original minimum smallest parent width.
    pub min_smallest_width_dp: i32,
    /// Original portrait constraint; zero is ALWAYS_ALLOW.
    pub max_aspect_ratio_portrait: f32,
    /// Original default landscape constraint, independently retained.
    pub max_aspect_ratio_landscape: f32,
    /// Original split ratio.
    pub split_ratio: f32,
    /// Original SplitAttributes direction (LOCALE=3), not a computed screen direction.
    pub layout_direction: i32,
    /// Original SplitPlaceholderRule sticky flag.
    pub sticky: bool,
    /// Original finish-primary behavior.
    pub finish_primary_with_placeholder: i32,
    /// Same SDK-owned placeholder Intent. The allocating predicate keeps its object;
    /// a future nonempty launch must use its original Parcelable, not recreate its name.
    pub placeholder_intent: SharedReference,
    /// Explicit nullable object bit; no Rust enum layout crosses the OEM boundary.
    pub has_placeholder_intent: bool,
    /// Resident original Application/code lease. Declared last so every foreign
    /// predicate/Intent release returns before its allocating code is released.
    pub source: SharedReference,
}

/// Borrowed same-Activity predicate argument. Operations are evaluated lazily, so an
/// unmatched component does not read getIntent/action. No foreign Rust layout crosses.
#[repr(C)]
pub struct ActivityView {
    /// Borrowed actual Activity object, retained by the invoking original lifecycle call.
    pub activity: *const Reference,
    /// Synchronous original nullable getComponentName followed by its immutable strings.
    pub component: unsafe extern "C" fn(*const Reference, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, *const u16, usize, bool)) -> *mut c_void,
    /// Original nullable Activity.getIntent()?.getAction, after component matching.
    pub intent_action: unsafe extern "C" fn(*const Reference, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)) -> *mut c_void,
    /// Original fallback Activity.getIntent followed by nullable Intent.getComponent.
    /// The final two flags distinguish a null component from a null Intent.
    pub intent_component: unsafe extern "C" fn(*const Reference, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, *const u16, usize, bool, bool)) -> *mut c_void,
    /// Original Intent.getPackage, only after the component fallback failed with null component.
    pub intent_package: unsafe extern "C" fn(*const Reference, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)) -> *mut c_void,
}

/// Original java.util.function.Consumer<List<SplitInfo>>, not a new split-state authority.
#[repr(C)]
pub struct SplitCallback {
    /// One transferred, retained consumer reference including its allocating code.
    pub object: SharedReference,
    /// Borrowed descriptors are valid only during this synchronous callback.
    pub accept: unsafe extern "C" fn(*const c_void, *const SplitInfo, usize) -> *mut c_void,
    /// Resident original Application/code lease, released after the foreign consumer.
    pub source: SharedReference,
}

/// One original split state; Activity stacks retain actual Android object references.
#[repr(C)]
pub struct SplitInfo {
    /// Primary Activity objects, not names or serialized replacement components.
    pub primary: *const Reference,
    /// Number of borrowed primary references.
    pub primary_len: usize,
    /// Secondary Activity objects.
    pub secondary: *const Reference,
    /// Number of borrowed secondary references.
    pub secondary_len: usize,
    /// Original split ratio.
    pub ratio: f32,
}
