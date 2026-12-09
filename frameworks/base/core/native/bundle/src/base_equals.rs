// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Bundle.java
// Copyright (C) 2007 The Android Open Source Project

//! BaseBundle's original loose comparison, shared by Bundle and PersistableBundle.
use native_handler_runtime::CallbackFailure;

/// Original BaseBundle field operations on an actual subclass. This same-platform Rust
/// projection stores no state and is not an APP class hierarchy or comparison registry.
pub trait BaseBundleEquality: Sized {
    /// Tests the original Bundle object's allocation identity, before any field read.
    fn same_object(&self, other: &Self) -> bool;
    /// Reads the original definitely-empty state without forcing a parcelled value to a map.
    fn definitely_empty(&self) -> bool;
    /// Reads whether the original value is still parcelled, including EMPTY_PARCEL.
    fn parcelled(&self) -> bool;
    /// Compares both original parcelled bodies with Parcel.compareData, leaving cursors intact.
    fn parcelled_equals(&self, other: &Self) -> Result<bool, CallbackFailure>;
    /// Applies original map Objects.equals semantics only after both values are already maps.
    fn map_equals(&self, other: &Self) -> Result<bool, CallbackFailure>;
}

/// BaseBundle.kindofEquals(a,b), then its original instance method. Do not unpack a
/// serialized bundle to compare it to a live map; false negatives are intentional here.
pub fn base_bundle_kindof_equals<T: BaseBundleEquality>(left: Option<&T>, right: Option<&T>)
    -> Result<bool, CallbackFailure> {
    let (left, right) = match (left, right) {
        (None, None) => return Ok(true),
        (Some(left), Some(right)) => (left, right),
        _ => return Ok(false),
    };
    if left.same_object(right) { return Ok(true); }
    if left.definitely_empty() && right.definitely_empty() { return Ok(true); }
    let parcelled = left.parcelled();
    if parcelled != right.parcelled() { return Ok(false); }
    if parcelled { left.parcelled_equals(right) } else { left.map_equals(right) }
}

impl super::Bundle {
    /// Same original BaseBundle static comparison for the admitted Bundle representation.
    pub fn kindof_equals(left: Option<&Self>, right: Option<&Self>)
        -> Result<bool, CallbackFailure> {
        base_bundle_kindof_equals(left, right)
    }
}

impl BaseBundleEquality for super::Bundle {
    fn same_object(&self, other: &Self) -> bool { std::sync::Arc::ptr_eq(&self.0, &other.0) }
    fn definitely_empty(&self) -> bool { self.is_empty() }
    fn parcelled(&self) -> bool {
        matches!(self.0.as_ref(), super::Payload::Parcelled { .. })
            && self.0.sync_booleans().lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }
    fn parcelled_equals(&self, other: &Self) -> Result<bool, CallbackFailure> {
        let (super::Payload::Parcelled { data: left, .. },
            super::Payload::Parcelled { data: right, .. }) = (self.0.as_ref(), other.0.as_ref())
            else { return Ok(false); };
        // No creator/callback is invoked by compareData. Lock address order prevents a
        // native AB/BA deadlock without changing either original parcel or its position.
        let compare = || {
            let left = left.enter();
            let right = right.enter();
            native_binder_death::proxy::compare_data(left.borrowed_ref(), right.borrowed_ref()) == 0
        };
        if (std::sync::Arc::as_ptr(&self.0) as usize) < (std::sync::Arc::as_ptr(&other.0) as usize) {
            Ok(compare())
        } else {
            let right = right.enter();
            let left = left.enter();
            Ok(native_binder_death::proxy::compare_data(left.borrowed_ref(), right.borrowed_ref()) == 0)
        }
    }
    fn map_equals(&self, other: &Self) -> Result<bool, CallbackFailure> {
        if matches!(self.0.as_ref(), super::Payload::Empty { .. })
            && matches!(other.0.as_ref(), super::Payload::Empty { .. }) {
            let left = self.0.sync_booleans().lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let right = other.0.sync_booleans().lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let size = |values: &[(String, Option<bool>)]|
                values.iter().filter(|(_, value)| value.is_some()).count();
            if size(&left) != size(&right) { return Ok(false); }
            return Ok(left.iter().filter_map(|(name, value)| value.map(|value| (name, value)))
                .all(|(name, value)| right.iter().any(|(other, actual)|
                    other == name && *actual == Some(value))));
        }
        // JobInfo's actual transientExtras producer is EMPTY.deepCopy; this positive mutable
        // Sync-map family has no current JobInfo issuer and is not a fabricated inequality.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "BaseBundle nonempty mutable Bundle map equality is not paired")))
    }
}
