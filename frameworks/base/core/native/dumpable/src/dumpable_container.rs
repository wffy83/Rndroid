// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original frameworks/base/core/java/android/util/DumpableContainer.java.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_dumpable::Dumpable;
use native_core_oj::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original container interface; both operations remain abstract.
///
/// Holding table: no reference fields or static state. The incoming Arc is
/// borrowed for the synchronous call. A successful add lets the original
/// container owner clone that SAME allocation into its own member storage;
/// remove releases that member at the original removal boundary. This trait
/// neither owns entries nor supplies cleanup/registration behavior.
///
/// Arc preserves object-reference identity (Arc::ptr_eq), without requiring
/// Send/Sync, a Java Object identity field, a token table or a class hierarchy.
pub trait DumpableContainer {
    /// Add under the current UTF-16 name; an existing name leaves the original
    /// entry untouched and returns false. Null/name/callback failures belong to
    /// the actual implementation and travel as the same CallbackFailure.
    /// The source Javadoc says IllegalArgumentException for a null name;
    /// AOSP DumpableContainerImpl actually throws NullPointerException. This
    /// abstract interface imposes neither a replacement check nor a new error.
    fn add_dumpable(&self, dumpable: Option<&Arc<dyn Dumpable>>)
        -> Result<bool, CallbackFailure>;

    /// Remove only the entry with the same current name AND allocation identity.
    /// A missing name/entry or another allocation with that name returns false
    /// in the original implementation; callback errors are not swallowed.
    fn remove_dumpable(&self, dumpable: Option<&Arc<dyn Dumpable>>)
        -> Result<bool, CallbackFailure>;
}
