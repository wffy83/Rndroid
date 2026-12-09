// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Same-platform declaring projections of the original RelativeLayout objects.
//! These loans contain no View hierarchy, rules algorithm, or parameter state.
use crate::native_view::ViewObject;
use native_handler_runtime::CallbackFailure;

/// Original RelativeLayout.LayoutParams private fields copied by its own copy
/// constructor. Computed layout positions are deliberately not copied.
#[derive(Clone)]
pub struct RelativeRulesCopy {
    /// Current mRules, including any layout-direction resolution already applied.
    pub rules: [i32; 22],
    /// Original mInitialRules used to rebuild the rules during resolution.
    pub initial_rules: [i32; 22],
    /// Original mRulesChanged flag carried by the copy constructor.
    pub rules_changed: bool,
    /// Original mIsRtlCompatibilityMode governing relative-rule fallback.
    pub rtl_compatibility: bool,
    /// Original alignWithParent field used when a referenced sibling is missing.
    pub align_with_parent: bool,
}

/// A synchronous loan of the SAME original RelativeLayout.LayoutParams.
pub trait RelativeLayoutParams: Send + Sync {
    /// None is the original no-resolution getRules(); Some resolves first.
    fn rules(&self, direction: Option<i32>) -> [i32; 22];
    /// Writes the same rules/initial-rules entry and original resolution flags;
    /// an invalid verb preserves the original array-bounds failure.
    fn add_rule(&self, verb: i32, subject: i32) -> Result<(), CallbackFailure>;
    /// Reads the current mRules entry without resolving layout direction;
    /// an invalid verb returns the original array-bounds failure.
    fn get_rule(&self, verb: i32) -> Result<i32, CallbackFailure>;
    /// Reads alignWithParent from this same parameter allocation.
    fn align_with_parent(&self) -> bool;
    /// Stores the original public alignWithParent field without requesting layout.
    fn set_align_with_parent(&self, value: bool);
    /// Reads this same object's computed left, top, right and bottom positions.
    fn position(&self) -> [i32; 4];
    /// Stores the computed left, top, right and bottom on this same object.
    fn set_position(&self, value: [i32; 4]);
    /// Copies only the original copy-constructor rule fields and flags;
    /// computed positions and mNeedsLayoutResolution are not copied.
    fn copy_rules(&self) -> RelativeRulesCopy;
}

/// Explicit protected superclass calls on the same RelativeLayout allocation.
pub trait RelativeLayoutSuperclass {
    /// Original RelativeLayout.getGravity on this concrete allocation.
    fn relative_gravity(&self) -> i32;
    /// Original RelativeLayout.setGravity and its requestLayout side effect.
    fn set_relative_gravity(&self, gravity: i32) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Original main hierarchy and receiver/Context/image remain rooted.
    unsafe fn measure_relative_super(&self, receiver: &dyn ViewObject, width: i32, height: i32)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same main hierarchy and original live children until return.
    unsafe fn layout_relative_super(&self) -> Result<(), CallbackFailure>;
}
